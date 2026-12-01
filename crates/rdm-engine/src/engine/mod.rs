//! 分段下载引擎。使用 tokio 异步运行时驱动多连接直链下载与 HLS 切片下载。
//!
//! 模块拆分：
//! - `mod.rs`：[`DownloadEngine`] 入口、共享状态/信号、限流与进度通知、SHA-256 校验与文件发布
//! - `direct`：HTTP 多连接分段下载、动态切分与断点续传管线
//! - `hls_runner`：HLS 播放列表解析、AES-128 解密、切片缓存拼接与容器封装管线

mod direct;
mod hls_runner;
#[cfg(test)]
mod tests;

use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::header::HeaderMap;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use rdm_domain::{DownloadTask, Segment, TaskStatus};
use rdm_http::ProviderRegistry;
use rdm_storage::DownloadDatabase;

use crate::error::EngineError;
use crate::files::publish_part_file;
use crate::hls;
use crate::postprocess::PostProcess;
use crate::rate_limit::RateLimiter;

pub(super) const MIN_SEGMENT_SIZE: u64 = 512 * 1024;
/// 繁忙分段仅在剩余至少 `2 * MIN_SPLIT_SIZE` 时才会被切分，因此两半
/// 都值得一次请求，且切分落地时网络中已有的块（远小于一半）不会
/// 跨越新的末端。
pub(super) const MIN_SPLIT_SIZE: u64 = 1024 * 1024;

// 速度样本按 50 ms 分桶折叠，窗口为 3 s。
const SPEED_BUCKETS_PER_SECOND: u64 = 20;
const SPEED_WINDOW_BUCKETS: u64 = 3 * SPEED_BUCKETS_PER_SECOND;

const UI_NOTIFY_INTERVAL: Duration = Duration::from_millis(200);
pub(super) const DB_SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// 每次受限的进度更新都会调用，传入任务快照与当前速度（字节/秒）。
pub type UpdateCallback = Arc<dyn Fn(DownloadTask, f64) + Send + Sync>;

/// 暂停/取消/失败信号，在引擎与其工作器之间共享。
pub(super) struct Signals {
    pause: AtomicBool,
    cancel: AtomicBool,
    failure: AtomicBool,
    /// 任意信号触发时取消，以中断阻塞的读取。
    pub(super) token: CancellationToken,
}

impl Signals {
    fn new() -> Self {
        Self {
            pause: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            failure: AtomicBool::new(false),
            token: CancellationToken::new(),
        }
    }

    fn request_pause(&self) {
        self.pause.store(true, Ordering::SeqCst);
        self.token.cancel();
    }

    fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.token.cancel();
    }

    pub(super) fn set_failure(&self) {
        self.failure.store(true, Ordering::SeqCst);
        self.token.cancel();
    }

    pub(super) fn is_canceled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub(super) fn is_paused(&self) -> bool {
        self.pause.load(Ordering::SeqCst)
    }

    pub(super) fn should_abort(&self) -> bool {
        self.is_paused() || self.is_canceled() || self.failure.load(Ordering::SeqCst)
    }
}

/// 从外部暂停或取消正在运行的引擎的句柄。
#[derive(Clone)]
pub struct EngineHandle {
    signals: Arc<Signals>,
}

impl EngineHandle {
    /// 请求暂停；运行将以 `Paused` 状态结束。
    pub fn pause(&self) {
        self.signals.request_pause();
    }

    /// 请求取消；运行将以 `Canceled` 状态结束。
    pub fn cancel(&self) {
        self.signals.request_cancel();
    }
}

/// 工作器之间共享的可变下载状态，由一个互斥锁保护。
pub(super) struct EngineState {
    pub(super) task: DownloadTask,
    pub(super) segments: Vec<Segment>,
    pub(super) pending: VecDeque<u32>,
    pub(super) active: HashSet<u32>,
    pub(super) resume_segments: Vec<Segment>,
    start: Instant,
    samples: VecDeque<(u64, u64)>,
    samples_total: u64,
}

impl EngineState {
    fn new(task: DownloadTask) -> Self {
        Self {
            task,
            segments: Vec::new(),
            pending: VecDeque::new(),
            active: HashSet::new(),
            resume_segments: Vec::new(),
            start: Instant::now(),
            samples: VecDeque::new(),
            samples_total: 0,
        }
    }

    pub(super) fn record_sample(&mut self, amount: u64) {
        let bucket = (self.start.elapsed().as_secs_f64() * SPEED_BUCKETS_PER_SECOND as f64) as u64;
        match self.samples.back_mut() {
            Some(last) if last.0 == bucket => last.1 += amount,
            _ => self.samples.push_back((bucket, amount)),
        }
        self.samples_total += amount;
        let cutoff = bucket.saturating_sub(SPEED_WINDOW_BUCKETS);
        while let Some(front) = self.samples.front() {
            if front.0 < cutoff {
                self.samples_total -= self.samples.pop_front().unwrap().1;
            } else {
                break;
            }
        }
    }

    fn current_speed(&self) -> f64 {
        let Some(front) = self.samples.front() else {
            return 0.0;
        };
        let now = self.start.elapsed().as_secs_f64() * SPEED_BUCKETS_PER_SECOND as f64;
        let elapsed = (now - front.0 as f64).max(1.0) / SPEED_BUCKETS_PER_SECOND as f64;
        self.samples_total as f64 / elapsed
    }

    /// 窃取最繁忙活动分段的后半部分，返回 `(受害者, 新建)` 索引。
    /// 受害者继续流式传输其裁剪后的范围，因此不会重复写入任何字节。
    /// 调用方持有状态锁。
    pub(super) fn split_largest_active(&mut self) -> Option<(u32, u32)> {
        if !(self.task.supports_ranges && self.task.total_size.unwrap_or(0) > 0) {
            return None;
        }
        let mut victim: Option<u32> = None;
        let mut victim_remaining = 0u64;
        for segment in &self.segments {
            if !self.active.contains(&segment.index) {
                continue;
            }
            let Some(end) = segment.end else { continue };
            let next_byte = segment.next_byte();
            if end < next_byte {
                continue;
            }
            let remaining = end - next_byte + 1;
            if remaining > victim_remaining {
                victim_remaining = remaining;
                victim = Some(segment.index);
            }
        }
        let victim_index = victim?;
        if victim_remaining < 2 * MIN_SPLIT_SIZE {
            return None;
        }
        let split_at = self.segments[victim_index as usize].next_byte() + victim_remaining / 2;
        let created_index = self.segments.len() as u32;
        let created = Segment {
            task_id: self.task.id.clone(),
            index: created_index,
            start: split_at,
            end: self.segments[victim_index as usize].end,
            downloaded: 0,
        };
        self.segments[victim_index as usize].end = Some(split_at - 1);
        self.segments.push(created);
        self.active.insert(created_index);
        Some((victim_index, created_index))
    }
}

struct NotifyState {
    last_ui: Instant,
    last_db: Instant,
}

/// 一个已配置、准备运行的单任务下载。
pub struct DownloadEngine {
    task: DownloadTask,
    database: Arc<DownloadDatabase>,
    limiter: Arc<RateLimiter>,
    providers: Arc<ProviderRegistry>,
    client: reqwest::Client,
    callback: UpdateCallback,
    retry_count: u32,
    signals: Arc<Signals>,
    postprocess: Option<PostProcess>,
}

impl DownloadEngine {
    /// 创建引擎。`client` 应按任务的连接数配置（例如通过 `rdm_http::build_client`）。
    pub fn new(
        task: DownloadTask,
        database: Arc<DownloadDatabase>,
        limiter: Arc<RateLimiter>,
        providers: Arc<ProviderRegistry>,
        client: reqwest::Client,
        callback: UpdateCallback,
        retry_count: u32,
    ) -> Self {
        Self {
            task,
            database,
            limiter,
            providers,
            client,
            callback,
            retry_count,
            signals: Arc::new(Signals::new()),
            postprocess: None,
        }
    }

    /// 配置 HLS 后处理（把下载得到的裸流封装/转码为标准 `.mp4`）。
    /// `None`（默认）表示保留裸流。
    pub fn with_postprocess(mut self, postprocess: Option<PostProcess>) -> Self {
        self.postprocess = postprocess;
        self
    }

    /// 运行时暂停/取消此引擎的句柄。
    pub fn handle(&self) -> EngineHandle {
        EngineHandle {
            signals: Arc::clone(&self.signals),
        }
    }

    /// 运行下载直至完成，返回最终任务。错误通过任务的状态/错误字段报告，
    /// 不会 panic。
    pub async fn run(self) -> DownloadTask {
        let prepared = match self.providers.prepare(&self.task) {
            Ok(prepared) => prepared,
            Err(error) => return self.fail_immediately(error.to_string()),
        };
        let prepared_headers = match prepared.request_headers() {
            Ok(headers) => headers,
            Err(error) => return self.fail_immediately(error.to_string()),
        };
        let inner = Arc::new(EngineInner {
            database: self.database,
            limiter: self.limiter,
            client: self.client,
            callback: self.callback,
            retry_count: self.retry_count,
            signals: self.signals,
            postprocess: self.postprocess,
            prepared_headers,
            download_url: Mutex::new(prepared.url.clone()),
            state: Mutex::new(EngineState::new(self.task)),
            notify: Mutex::new(NotifyState {
                last_ui: Instant::now() - DB_SAVE_INTERVAL,
                last_db: Instant::now() - DB_SAVE_INTERVAL,
            }),
        });

        let result = if hls::is_hls_url(&prepared.url) {
            inner.execute_hls(&prepared).await
        } else {
            inner.execute_direct(&prepared).await
        };

        match result {
            Ok(()) => {}
            Err(EngineError::Interrupted) => {
                inner.finalize_status(inner.aborted_status(), None);
            }
            Err(error) => {
                if inner.signals.is_paused() || inner.signals.is_canceled() {
                    inner.finalize_status(inner.aborted_status(), None);
                } else {
                    inner.finalize_status(TaskStatus::Failed, Some(error.to_string()));
                }
            }
        }
        let final_task = inner.state().task.clone();
        final_task
    }

    fn fail_immediately(self, error: String) -> DownloadTask {
        let mut task = self.task;
        task.status = TaskStatus::Failed;
        task.updated_at = unix_time();
        task.error = Some(error.clone());
        if let Err(persist_error) = self.database.save_task(&task) {
            log::error!("Could not persist immediate task failure: {persist_error}");
            task.error = Some(format!(
                "{error}; additionally failed to persist state: {persist_error}"
            ));
        }
        (self.callback)(task.clone(), 0.0);
        task
    }
}

pub(super) struct EngineInner {
    pub(super) database: Arc<DownloadDatabase>,
    pub(super) limiter: Arc<RateLimiter>,
    pub(super) client: reqwest::Client,
    callback: UpdateCallback,
    pub(super) retry_count: u32,
    pub(super) signals: Arc<Signals>,
    pub(super) postprocess: Option<PostProcess>,
    pub(super) prepared_headers: HeaderMap,
    download_url: Mutex<String>,
    state: Mutex<EngineState>,
    notify: Mutex<NotifyState>,
}

impl EngineInner {
    pub(super) fn state(&self) -> MutexGuard<'_, EngineState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn download_url(&self) -> String {
        self.download_url
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(super) fn set_download_url(&self, url: String) {
        *self
            .download_url
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = url;
    }

    fn aborted_status(&self) -> TaskStatus {
        if self.signals.is_canceled() {
            TaskStatus::Canceled
        } else {
            TaskStatus::Paused
        }
    }

    pub(super) fn check_interrupted(&self) -> Result<(), EngineError> {
        if self.signals.should_abort() {
            Err(EngineError::Interrupted)
        } else {
            Ok(())
        }
    }

    pub(super) fn publish_output(&self, task: &mut DownloadTask) -> Result<(), EngineError> {
        let (path, identity) = self
            .database
            .task_file(&task.id)?
            .ok_or_else(|| EngineError::Download("缺少下载文件归属记录".into()))?;
        if path != task.part_path()
            || crate::files::file_identity(&std::fs::File::open(path)?)? != identity
        {
            return Err(EngineError::Download(
                "临时文件已被替换，无法发布下载".into(),
            ));
        }
        publish_part_file(task)?;
        self.database
            .record_task_file(&task.id, &task.output_path(), &identity)?;
        Ok(())
    }

    pub(super) fn record_task_file(&self, id: &str, path: &Path) -> Result<(), EngineError> {
        let id_on_disk = crate::files::file_identity(&std::fs::File::open(path)?)?;
        self.database.record_task_file(id, path, &id_on_disk)?;
        Ok(())
    }

    pub(super) async fn send_interruptible(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, EngineError> {
        tokio::select! {
            biased;
            _ = self.signals.token.cancelled() => Err(EngineError::Interrupted),
            result = builder.send() => Ok(result?),
        }
    }

    pub(super) async fn interruptible_sleep(&self, seconds: u64) -> Result<(), EngineError> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < deadline {
            self.check_interrupted()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            tokio::time::sleep(remaining.min(Duration::from_millis(100))).await;
        }
        Ok(())
    }

    pub(super) fn discard_partial(
        &self,
        task_id: &str,
        part_path: &Path,
    ) -> Result<(), EngineError> {
        self.database.save_segments(task_id, &[])?;
        self.state().task.downloaded = 0;
        let _ = std::fs::remove_file(part_path);
        Ok(())
    }

    pub(super) async fn verify_sha256(
        &self,
        task_id: &str,
        part_path: &Path,
        expected_sha: &str,
    ) -> Result<(), EngineError> {
        self.set_status(TaskStatus::Verifying, None)?;
        let actual_sha = self.calculate_sha256(part_path).await?;
        self.state().task.actual_sha256 = Some(actual_sha.clone());
        if actual_sha != expected_sha {
            // 字节已完整但错误；丢弃它们，以便重试从头开始，
            // 而非重新哈希同一损坏文件。
            self.discard_partial(task_id, part_path)?;
            return Err(EngineError::Download(format!(
                "SHA-256 verification failed (expected {expected_sha}, got {actual_sha})"
            )));
        }
        Ok(())
    }

    /// 在异步运行时外哈希完成的文件：读取和摘要多 GB 文件是纯阻塞工作，
    /// 因此它在阻塞池上运行，而非阻塞 tokio 工作线程。
    /// 无锁读取是安全的，因为每个分段工作器已在 `finish` 时加入。
    async fn calculate_sha256(&self, path: &Path) -> Result<String, EngineError> {
        let path = path.to_path_buf();
        let signals = Arc::clone(&self.signals);
        tokio::task::spawn_blocking(move || -> Result<String, EngineError> {
            let mut file = std::fs::File::open(&path)?;
            let mut hasher = Sha256::new();
            let mut buffer = vec![0u8; 1024 * 1024];
            loop {
                if signals.should_abort() {
                    return Err(EngineError::Interrupted);
                }
                let read = file.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
            Ok(to_hex(&hasher.finalize()))
        })
        .await
        .map_err(|error| EngineError::Download(format!("hashing task failed: {error}")))?
    }

    pub(super) fn set_status(
        &self,
        status: TaskStatus,
        error: Option<String>,
    ) -> Result<(), EngineError> {
        {
            let mut st = self.state();
            st.task.status = status;
            st.task.error = error;
        }
        self.notify(true)
    }

    fn finalize_status(&self, status: TaskStatus, error: Option<String>) {
        if let Err(persist_error) = self.set_status(status, error.clone()) {
            log::error!("Could not persist terminal task status: {persist_error}");
            let message = match error {
                Some(error) => {
                    format!("{error}; additionally failed to persist state: {persist_error}")
                }
                None => format!("Failed to persist task state: {persist_error}"),
            };
            let snapshot = {
                let mut st = self.state();
                st.task.status = TaskStatus::Failed;
                st.task.error = Some(message);
                st.task.updated_at = unix_time();
                st.task.clone()
            };
            (self.callback)(snapshot, 0.0);
        }
    }

    /// 受限的进度扇出：最多每秒持久化一次任务，最多每 200 ms 调用一次
    /// 回调（强制时立即）。
    pub(super) fn notify(&self, force: bool) -> Result<(), EngineError> {
        let now = Instant::now();
        let save_to_db;
        {
            let mut notify = self
                .notify
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !force && now.duration_since(notify.last_ui) < UI_NOTIFY_INTERVAL {
                return Ok(());
            }
            notify.last_ui = now;
            save_to_db = force || now.duration_since(notify.last_db) >= DB_SAVE_INTERVAL;
            if save_to_db {
                notify.last_db = now;
            }
        }
        let (snapshot, speed) = {
            let mut st = self.state();
            st.task.updated_at = unix_time();
            (st.task.clone(), st.current_speed())
        };
        if save_to_db {
            if let Err(error) = self.database.save_task(&snapshot) {
                if force {
                    return Err(error.into());
                }
                log::warn!(
                    "Could not persist progress for task {}: {error}",
                    snapshot.id
                );
            }
        }
        (self.callback)(snapshot, speed);
        Ok(())
    }
}

pub(super) fn file_extension(filename: &str) -> Option<&str> {
    let (_, ext) = filename.rsplit_once('.')?;
    if ext.is_empty()
        || ext.len() > 12
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(ext)
}

pub(super) fn append_extension(filename: String, ext: &str) -> String {
    let suffix = format!(".{ext}");
    let max_base = 240usize.saturating_sub(suffix.chars().count());
    let base = filename.chars().take(max_base).collect::<String>();
    format!("{base}{suffix}")
}

pub(super) fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        hex.push(HEX[(byte >> 4) as usize] as char);
        hex.push(HEX[(byte & 0x0f) as usize] as char);
    }
    hex
}

fn unix_time() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

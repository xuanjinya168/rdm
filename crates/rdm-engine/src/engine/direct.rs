//! HTTP/HTTPS 多连接分段直链下载管线（探测、续传、动态切分、校验与发布）。

use std::collections::VecDeque;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, IF_RANGE, RANGE};
use tokio::task::JoinSet;

use rdm_domain::segments::{build_segments, valid_resume_segments};
use rdm_domain::validation::sanitize_filename;
use rdm_domain::{Segment, TaskStatus};
use rdm_http::{parse_content_range, probe_url, ContentRange, PreparedDownload, ProbeResult};

use crate::error::EngineError;
use crate::files::reserve_identified_part;
use crate::sparse::mark_sparse;

use super::{
    append_extension, file_extension, EngineInner, DB_SAVE_INTERVAL, MIN_SEGMENT_SIZE,
    MIN_SPLIT_SIZE,
};

/// 在请求前快照的每分段值，因此在网络读取期间不持有锁。
struct SegmentRequest {
    next_byte: u64,
    end: Option<u64>,
    total_size: Option<u64>,
    expects_partial: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    part_path: PathBuf,
}

impl EngineInner {
    pub(super) async fn execute_direct(
        self: &Arc<Self>,
        prepared: &PreparedDownload,
    ) -> Result<(), EngineError> {
        self.set_status(TaskStatus::Probing, None)?;
        let probe = probe_url(&self.client, &prepared.url, &self.prepared_headers).await?;
        self.set_download_url(probe.final_url.clone());
        self.prepare_task(&probe)?;
        self.prepare_segments()?;
        self.check_interrupted()?;
        self.set_status(TaskStatus::Downloading, None)?;
        self.download_segments().await?;
        if self.signals.is_canceled() {
            self.set_status(TaskStatus::Canceled, None)?;
        } else if self.signals.is_paused() {
            self.set_status(TaskStatus::Paused, None)?;
        } else {
            self.finish().await?;
        }
        Ok(())
    }

    /// 决定续传还是重新下载，预留输出名并更新元数据。
    fn prepare_task(&self, probe: &ProbeResult) -> Result<(), EngineError> {
        let (old_size, old_etag, old_modified, task_id, destination, had_filename, filename) = {
            let st = self.state();
            (
                st.task.total_size,
                st.task.etag.clone(),
                st.task.last_modified.clone(),
                st.task.id.clone(),
                st.task.destination.clone(),
                !st.task.filename.is_empty(),
                st.task.filename.clone(),
            )
        };
        let metadata_changed = (old_size.is_some() && old_size != probe.total_size)
            || (old_etag.is_some() && old_etag.as_deref() != probe.etag.as_deref())
            || (old_modified.is_some()
                && old_modified.as_deref() != probe.last_modified.as_deref());

        let existing = self.database.load_segments(&task_id)?;
        {
            let mut st = self.state();
            st.task.total_size = probe.total_size;
            st.task.supports_ranges = probe.supports_ranges;
            st.task.etag = probe.etag.clone();
            st.task.last_modified = probe.last_modified.clone();
            st.task.actual_sha256 = None;
            st.task.filename = if had_filename {
                filename_with_probe_extension(&filename, &probe.filename)
            } else {
                sanitize_filename(&probe.filename)
            };
        }

        let (output_path, part_path) = {
            let st = self.state();
            (st.task.output_path(), st.task.part_path())
        };
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part_exists = part_path.exists();
        let recorded = self.database.task_file(&task_id)?;
        let owns_part = if let Some((path, identity)) = recorded {
            path == part_path
                && std::fs::File::open(&part_path)
                    .and_then(|file| crate::files::file_identity(&file))
                    .is_ok_and(|id| id == identity)
        } else {
            // Existing pre-migration resumable tasks used their persisted segment map.
            !existing.is_empty() && filename == self.state().task.filename
        };
        let can_resume = owns_part
            && probe.supports_ranges
            && !output_path.exists()
            && part_exists
            && !existing.is_empty()
            && !metadata_changed
            && valid_resume_segments(
                &existing,
                probe.total_size,
                std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0),
            );

        if can_resume {
            self.record_task_file(&task_id, &part_path)?;
            self.state().resume_segments = existing;
        } else {
            self.database.save_segments(&task_id, &[])?;
            self.state().task.downloaded = 0;
            if part_exists && owns_part {
                std::fs::remove_file(&part_path)?;
            }
            let current_filename = self.state().task.filename.clone();
            let (name, path, identity) =
                reserve_identified_part(Path::new(&destination), &current_filename)?;
            self.database.record_task_file(&task_id, &path, &identity)?;
            let mut st = self.state();
            st.task.filename = name;
            st.resume_segments = Vec::new();
        }
        self.state().task.error = None;
        self.notify(true)?;
        Ok(())
    }

    /// 构建（或恢复）分段列表并准备 `.part` 文件。
    fn prepare_segments(&self) -> Result<(), EngineError> {
        let resume = std::mem::take(&mut self.state().resume_segments);
        if !resume.is_empty() {
            let downloaded: u64 = resume.iter().map(|s| s.downloaded).sum();
            let mut st = self.state();
            st.task.downloaded = downloaded;
            st.segments = resume;
            drop(st);
            self.notify(true)?;
            return Ok(());
        }

        let (task_id, total, supports, connections, part_path) = {
            let st = self.state();
            (
                st.task.id.clone(),
                st.task.total_size,
                st.task.supports_ranges,
                st.task.connections,
                st.task.part_path(),
            )
        };
        let segments = build_segments(&task_id, total, supports, connections, MIN_SEGMENT_SIZE);
        self.state().task.downloaded = 0;
        self.database.save_segments(&task_id, &segments)?;

        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&part_path)?;
        file.set_len(0)?;
        if let Some(total) = total {
            if total > 0 {
                mark_sparse(&file);
                file.set_len(total)?;
            }
        }
        drop(file);

        self.state().segments = segments;
        self.notify(true)?;
        Ok(())
    }

    async fn download_segments(self: &Arc<Self>) -> Result<(), EngineError> {
        {
            let mut st = self.state();
            let pending: VecDeque<u32> = st
                .segments
                .iter()
                .filter(|s| !s.complete())
                .map(|s| s.index)
                .collect();
            if pending.is_empty() {
                return Ok(());
            }
            st.pending = pending;
            st.active.clear();
        }

        let workers = self.worker_count();
        let mut set = JoinSet::new();
        for _ in 0..workers {
            let me = Arc::clone(self);
            set.spawn(async move { me.segment_worker().await });
        }

        let mut first_error: Option<EngineError> = None;
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(())) | Ok(Err(EngineError::Interrupted)) => {}
                Ok(Err(error)) => {
                    first_error.get_or_insert(error);
                }
                Err(join_error) => {
                    first_error.get_or_insert_with(|| {
                        EngineError::Download(format!("worker task failed: {join_error}"))
                    });
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn worker_count(&self) -> u32 {
        let st = self.state();
        let pending: Vec<&Segment> = st.segments.iter().filter(|s| !s.complete()).collect();
        if st.task.supports_ranges && st.task.total_size.unwrap_or(0) > 0 {
            let remaining: u64 = pending
                .iter()
                .map(|s| s.size().unwrap_or(0) - s.downloaded)
                .sum();
            // 工作器数多于待处理分段是有用的：空闲工作器立即切分繁忙分段，
            // 因此只有一个大段残留的续传下载仍可并行化。
            let ideal = (pending.len() as u64).max(remaining / MIN_SPLIT_SIZE);
            (st.task.connections as u64).min(ideal).max(1) as u32
        } else {
            1
        }
    }

    async fn segment_worker(&self) -> Result<(), EngineError> {
        loop {
            self.check_interrupted()?;
            let index = match self.next_segment()? {
                Some(index) => index,
                None => return Ok(()),
            };
            let outcome = self.download_segment(index).await;
            self.state().active.remove(&index);
            if let Err(error) = outcome {
                if !matches!(error, EngineError::Interrupted) {
                    self.signals.set_failure();
                }
                return Err(error);
            }
        }
    }

    fn next_segment(&self) -> Result<Option<u32>, EngineError> {
        let mut st = self.state();
        while let Some(index) = st.pending.pop_front() {
            if st.segments[index as usize].complete() {
                continue;
            }
            st.active.insert(index);
            return Ok(Some(index));
        }
        let Some((victim_index, created_index)) = st.split_largest_active() else {
            return Ok(None);
        };
        // 在锁内持久化：同一受害者的两次快速切分必须按应用顺序提交，
        // 否则崩溃可能为续传留下重叠范围。
        let victim = st.segments[victim_index as usize].clone();
        let created = st.segments[created_index as usize].clone();
        self.database.split_segment(&victim, &created)?;
        Ok(Some(created_index))
    }

    async fn download_segment(&self, index: u32) -> Result<(), EngineError> {
        let mut attempts = 0u32;
        loop {
            self.check_interrupted()?;
            let result = self.download_segment_once(index).await;
            let segment = self.state().segments[index as usize].clone();
            self.database.update_segment(&segment)?;
            match result {
                Ok(()) => return Ok(()),
                Err(EngineError::Interrupted) => return Err(EngineError::Interrupted),
                Err(error) => {
                    // 暂停/取消会让任何进行中的 I/O 错误变为中断，
                    // 而非下载失败。
                    if self.signals.should_abort() {
                        return Err(EngineError::Interrupted);
                    }
                    if !error.is_retryable() {
                        return Err(error);
                    }
                    if attempts >= self.retry_count {
                        return Err(EngineError::Download(format!(
                            "Segment {} failed: {error}",
                            index + 1
                        )));
                    }
                    attempts += 1;
                    self.interruptible_sleep(2u64.pow(attempts - 1).min(8))
                        .await?;
                }
            }
        }
    }

    async fn download_segment_once(&self, index: u32) -> Result<(), EngineError> {
        let request = {
            let st = self.state();
            let segment = &st.segments[index as usize];
            SegmentRequest {
                next_byte: segment.next_byte(),
                end: segment.end,
                total_size: st.task.total_size,
                expects_partial: st.task.supports_ranges,
                etag: st.task.etag.clone(),
                last_modified: st.task.last_modified.clone(),
                part_path: st.task.part_path(),
            }
        };
        if let Some(end) = request.end {
            if request.next_byte > end {
                return Ok(());
            }
        }

        let mut builder = self.client.get(self.download_url());
        builder = builder.headers(self.prepared_headers.clone());
        if request.expects_partial {
            let end = request.end.map(|e| e.to_string()).unwrap_or_default();
            builder = builder.header(RANGE, format!("bytes={}-{}", request.next_byte, end));
            if let Some(etag) = &request.etag {
                builder = builder.header(IF_RANGE, etag.as_str());
            } else if let Some(modified) = &request.last_modified {
                builder = builder.header(IF_RANGE, modified.as_str());
            }
        }

        let response = self.send_interruptible(builder).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(EngineError::Download(format!(
                "HTTP status {}",
                status.as_u16()
            )));
        }
        if request.expects_partial && status.as_u16() != 206 {
            return Err(EngineError::Download(
                "Server stopped honoring byte-range requests".into(),
            ));
        }
        let response_range_len = if request.expects_partial {
            Some(validate_partial_response(&response, &request)?)
        } else {
            None
        };
        if !request.expects_partial && request.next_byte != 0 {
            return Err(EngineError::Download(
                "This server does not support resuming".into(),
            ));
        }

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&request.part_path)?;
        file.seek(SeekFrom::Start(request.next_byte))?;

        let mut stream = response.bytes_stream();
        let mut checkpoint = Instant::now();
        let mut response_bytes = 0u64;
        loop {
            let item = tokio::select! {
                biased;
                _ = self.signals.token.cancelled() => return Err(EngineError::Interrupted),
                item = stream.next() => item,
            };
            let chunk = match item {
                Some(Ok(chunk)) => chunk,
                Some(Err(error)) => return Err(EngineError::Reqwest(error)),
                None => break,
            };
            self.check_interrupted()?;
            if chunk.is_empty() {
                continue;
            }
            response_bytes = response_bytes.saturating_add(chunk.len() as u64);
            if response_range_len.is_some_and(|expected| response_bytes > expected) {
                return Err(EngineError::Download(format!(
                    "Ranged response body exceeded Content-Range length ({response_bytes} bytes)"
                )));
            }

            let chunk = self.trim_chunk(index, chunk);
            if chunk.is_empty() {
                break;
            }
            let amount = chunk.len() as u64;
            let signals = Arc::clone(&self.signals);
            if !self
                .limiter
                .acquire(amount, move || signals.should_abort())
                .await
            {
                return Err(EngineError::Interrupted);
            }
            file.write_all(&chunk)?;
            {
                let mut st = self.state();
                st.segments[index as usize].downloaded += amount;
                st.task.downloaded += amount;
                st.record_sample(amount);
            }
            if checkpoint.elapsed() >= DB_SAVE_INTERVAL {
                let segment = self.state().segments[index as usize].clone();
                if let Err(error) = self.database.update_segment(&segment) {
                    log::warn!(
                        "Could not persist progress for task {} segment {}: {error}",
                        segment.task_id,
                        segment.index
                    );
                }
                checkpoint = Instant::now();
            }
            let _ = self.notify(false);
        }

        let (downloaded, size) = {
            let st = self.state();
            let segment = &st.segments[index as usize];
            (segment.downloaded, segment.size())
        };
        let current_end = self.state().segments[index as usize].end;
        if current_end == request.end
            && response_range_len.is_some_and(|expected| response_bytes != expected)
        {
            return Err(EngineError::Download(format!(
                "Ranged response body length mismatch ({response_bytes}/{} bytes)",
                response_range_len.unwrap_or_default()
            )));
        }
        if let Some(size) = size {
            if downloaded != size {
                return Err(EngineError::Download(format!(
                    "Segment ended early ({downloaded}/{size} bytes)"
                )));
            }
        }
        Ok(())
    }

    /// 根据分段当前末端裁剪刚读取的块，并发切分可能已将其缩小。
    /// 无剩余时返回空。
    fn trim_chunk(&self, index: u32, chunk: Bytes) -> Bytes {
        let st = self.state();
        let segment = &st.segments[index as usize];
        let Some(end) = segment.end else {
            return chunk;
        };
        let next_byte = segment.next_byte();
        if end < next_byte {
            return Bytes::new();
        }
        let remaining = end - next_byte + 1;
        if (chunk.len() as u64) > remaining {
            chunk.slice(0..remaining as usize)
        } else {
            chunk
        }
    }

    async fn finish(&self) -> Result<(), EngineError> {
        let (expected, actual, part_path, expected_sha, task_id) = {
            let st = self.state();
            let actual: u64 = st.segments.iter().map(|s| s.downloaded).sum();
            (
                st.task.total_size,
                actual,
                st.task.part_path(),
                st.task.expected_sha256.clone(),
                st.task.id.clone(),
            )
        };
        if let Some(expected) = expected {
            if actual != expected {
                return Err(EngineError::Download(format!(
                    "Size verification failed ({actual}/{expected} bytes)"
                )));
            }
        }
        if !part_path.exists() {
            return Err(EngineError::Download(
                "Temporary download file is missing".into(),
            ));
        }
        if let Some(expected_sha) = expected_sha {
            self.verify_sha256(&task_id, &part_path, &expected_sha)
                .await?;
        }

        let mut task = self.state().task.clone();
        self.publish_output(&mut task)?;
        {
            let mut st = self.state();
            st.task.filename = task.filename;
            st.task.downloaded = actual;
        }
        self.set_status(TaskStatus::Completed, None)?;
        Ok(())
    }
}

fn validate_partial_response(
    response: &reqwest::Response,
    request: &SegmentRequest,
) -> Result<u64, EngineError> {
    let value = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| EngineError::Download("206 response omitted Content-Range".into()))?;
    let ContentRange::Bytes { start, end, total } = parse_content_range(value)
        .ok_or_else(|| EngineError::Download(format!("Invalid Content-Range: {value}")))?
    else {
        return Err(EngineError::Download(format!(
            "Unexpected unsatisfied Content-Range in 206 response: {value}"
        )));
    };
    if start != request.next_byte {
        return Err(EngineError::Download(format!(
            "Content-Range starts at {start}, expected {}",
            request.next_byte
        )));
    }
    if request.end.is_some_and(|requested_end| end > requested_end) {
        return Err(EngineError::Download(format!(
            "Content-Range ends at {end}, beyond requested end {}",
            request.end.unwrap_or_default()
        )));
    }
    if let Some(expected_total) = request.total_size {
        if total != Some(expected_total) {
            return Err(EngineError::Download(format!(
                "Content-Range total {:?} does not match expected size {expected_total}",
                total
            )));
        }
    }
    let range_len = end - start + 1;
    if let Some(content_length) = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
    {
        if content_length != range_len {
            return Err(EngineError::Download(format!(
                "Content-Length {content_length} does not match Content-Range length {range_len}"
            )));
        }
    }
    Ok(range_len)
}

pub(super) fn filename_with_probe_extension(requested: &str, probed: &str) -> String {
    let filename = sanitize_filename(requested);
    if file_extension(&filename).is_some() {
        return filename;
    }
    match file_extension(probed) {
        Some(ext) => append_extension(filename, ext),
        None => filename,
    }
}

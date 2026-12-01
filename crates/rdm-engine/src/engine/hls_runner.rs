//! HLS（m3u8）下载管线：播放列表递归解析、AES-128 解密、并发分片缓存、拼接与容器封装。

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use reqwest::header::RANGE;
use url::Url;

use rdm_domain::validation::sanitize_filename;
use rdm_domain::TaskStatus;
use rdm_http::PreparedDownload;

use crate::error::EngineError;
use crate::files::reserve_identified_part;
use crate::hls::{self, ByteRange, MediaPlaylist, Playlist};
use crate::postprocess;

use super::{append_extension, file_extension, EngineInner};

impl EngineInner {
    pub(super) async fn execute_hls(
        self: &Arc<Self>,
        prepared: &PreparedDownload,
    ) -> Result<(), EngineError> {
        self.set_status(TaskStatus::Probing, None)?;
        let (media_url, mut media) = self.resolve_hls_media_playlist(&prepared.url).await?;
        self.set_download_url(media_url.clone());

        let concurrency = self.hls_concurrency(media.segments.len());
        // 并发 HEAD 探测分片大小，得到精确的总字节数用于进度估算。
        // 探测失败的分片 size 保持 None，total_size() 随之为 None（退化为不定长下载）。
        hls::probe_segment_sizes(
            &self.client,
            &self.prepared_headers,
            &mut media,
            concurrency,
        )
        .await;
        let total_size = media.total_size();
        let fmp4 = media.init_segment.is_some();
        let requested_filename = {
            let st = self.state();
            (!st.task.filename.is_empty()).then(|| st.task.filename.clone())
        };

        self.prepare_hls_task(&media_url, total_size, fmp4, requested_filename)?;
        self.check_interrupted()?;
        self.set_status(TaskStatus::Downloading, None)?;

        let temp_dir = self.hls_temp_dir();
        if temp_dir.exists() {
            std::fs::remove_dir_all(&temp_dir)?;
        }
        std::fs::create_dir_all(&temp_dir)?;

        let result = async {
            let keys = self.fetch_hls_keys(&media).await?;
            let actual_bytes = self
                .download_hls_segments_to_cache(&media, &keys, &temp_dir, total_size)
                .await?;
            let concatenated_bytes = self.concatenate_hls_segments(&media, &temp_dir)?;
            if concatenated_bytes != actual_bytes {
                return Err(EngineError::Download(format!(
                    "HLS concatenated size mismatch ({concatenated_bytes}/{actual_bytes} bytes)"
                )));
            }
            // 把拼接出的裸流（.ts/.m4s）封装或转码为标准 .mp4（按配置，可能用 GPU）。
            // 返回最终落盘文件的字节数（转码会改变体积）。
            self.finalize_container(fmp4).await
        }
        .await;

        match result {
            Ok(actual_bytes) => {
                std::fs::remove_dir_all(&temp_dir)?;
                self.finish_hls(actual_bytes).await?;
            }
            Err(error) => {
                if let Err(cleanup_error) = std::fs::remove_dir_all(&temp_dir) {
                    log::warn!(
                        "Could not remove HLS temporary directory {}: {cleanup_error}",
                        temp_dir.display()
                    );
                }
                let (task_id, part_path) = {
                    let st = self.state();
                    (st.task.id.clone(), st.task.part_path())
                };
                let _ = self.discard_partial(&task_id, &part_path);
                return Err(error);
            }
        }
        Ok(())
    }

    async fn resolve_hls_media_playlist(
        &self,
        initial_url: &str,
    ) -> Result<(String, MediaPlaylist), EngineError> {
        let mut url = initial_url.to_string();
        for _ in 0..5 {
            self.check_interrupted()?;
            let content = self.fetch_hls_text(&url).await?;
            match hls::parse_playlist(&content, &url)? {
                Playlist::Media(media) => return Ok((url, media)),
                Playlist::Master(master) => {
                    let variant = master.best_variant().ok_or_else(|| {
                        EngineError::Download("HLS master playlist has no variants".into())
                    })?;
                    url = variant.uri.clone();
                }
            }
        }
        Err(EngineError::Download(
            "HLS master playlist nesting is too deep".into(),
        ))
    }

    async fn fetch_hls_text(&self, url: &str) -> Result<String, EngineError> {
        let mut builder = self.client.get(url);
        builder = builder.headers(self.prepared_headers.clone());
        let response = self.send_interruptible(builder).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(EngineError::Download(format!(
                "HTTP status {} while fetching HLS playlist",
                status.as_u16()
            )));
        }
        let bytes = self.read_hls_body(response, false).await?;
        String::from_utf8(bytes)
            .map_err(|_| EngineError::Download("HLS playlist is not valid UTF-8".into()))
    }

    fn prepare_hls_task(
        &self,
        playlist_url: &str,
        total_size: Option<u64>,
        fmp4: bool,
        requested_filename: Option<String>,
    ) -> Result<(), EngineError> {
        let (task_id, destination) = {
            let st = self.state();
            (st.task.id.clone(), st.task.destination.clone())
        };
        self.database.save_segments(&task_id, &[])?;
        let requested = hls_output_filename(playlist_url, requested_filename, fmp4);
        let (name, path, identity) = reserve_identified_part(Path::new(&destination), &requested)?;
        self.database.record_task_file(&task_id, &path, &identity)?;
        {
            let mut st = self.state();
            st.task.filename = name;
            st.task.total_size = total_size;
            st.task.downloaded = 0;
            st.task.supports_ranges = false;
            st.task.etag = None;
            st.task.last_modified = None;
            st.task.actual_sha256 = None;
            st.task.error = None;
        }
        self.notify(true)?;
        Ok(())
    }

    fn hls_temp_dir(&self) -> PathBuf {
        let st = self.state();
        Path::new(&st.task.destination).join(format!(".rdm-{}-hls", st.task.id))
    }

    async fn fetch_hls_keys(
        &self,
        media: &MediaPlaylist,
    ) -> Result<HashMap<String, [u8; 16]>, EngineError> {
        let mut keys = HashMap::new();
        for segment in &media.segments {
            let Some(encryption) = &segment.encryption else {
                continue;
            };
            if keys.contains_key(&encryption.uri) {
                continue;
            }
            self.check_interrupted()?;
            let mut builder = self.client.get(&encryption.uri);
            builder = builder.headers(self.prepared_headers.clone());
            let response = self.send_interruptible(builder).await?;
            let status = response.status();
            if !status.is_success() {
                return Err(EngineError::Download(format!(
                    "HTTP status {} while fetching HLS AES-128 key",
                    status.as_u16()
                )));
            }
            let bytes = self.read_hls_body(response, false).await?;
            if bytes.len() != 16 {
                return Err(hls::HlsError::InvalidKeyLength(bytes.len()).into());
            }
            let mut key = [0u8; 16];
            key.copy_from_slice(&bytes);
            keys.insert(encryption.uri.clone(), key);
        }
        Ok(keys)
    }

    async fn download_hls_segments_to_cache(
        &self,
        media: &MediaPlaylist,
        keys: &HashMap<String, [u8; 16]>,
        temp_dir: &Path,
        total_size: Option<u64>,
    ) -> Result<u64, EngineError> {
        let mut actual_bytes = 0u64;
        let mut downloaded_bytes = 0u64;

        // fMP4：先下载初始化分片（#EXT-X-MAP），它必须前置拼接才能播放。
        // 初始化分片按 HLS 规范不加密。
        if let Some(init) = &media.init_segment {
            self.check_interrupted()?;
            let init_bytes = self
                .download_hls_segment(None, &init.uri, init.byte_range)
                .await?;
            std::fs::write(hls_init_path(temp_dir), &init_bytes)?;
            let len = init_bytes.len() as u64;
            actual_bytes = actual_bytes.saturating_add(len);
            downloaded_bytes = downloaded_bytes.saturating_add(len);
            {
                let mut st = self.state();
                st.task.total_size = total_size;
                st.task.downloaded = downloaded_bytes;
            }
            self.notify(true)?;
        }

        // 媒体分片彼此独立，可并发下载。buffer_unordered 在单个任务上并发驱动
        // 至多 concurrency 个分片请求（仅在 await 点交错），因此多个 HTTP 请求
        // 可同时在途、以网络延迟相互重叠，又不会让 EngineState（std::sync::Mutex）
        // 跨 await 持有或被并行争用。每片解密后写入按 index 命名的临时文件，
        // 完成顺序无关，最后由 concatenate_hls_segments 按 index 顺序拼接（init 在最前）。
        // 用 Range<usize> 而非 segments.iter() 驱动流：借用切片迭代器会让 future
        // 触发「slice::Iter 生命周期不够一般」的 rustc 限制（在 tokio::spawn 的引擎
        // 任务里会编译失败），改为按下标在闭包内取分片即可规避。
        let concurrency = self.hls_concurrency(media.segments.len());
        let mut downloads = futures_util::stream::iter(0..media.segments.len())
            .map(|i| {
                let segment = &media.segments[i];
                async move {
                    self.check_interrupted()?;
                    let encrypted_or_plain = self
                        .download_hls_segment(Some(segment.index), &segment.uri, segment.byte_range)
                        .await?;
                    let decoded = if let Some(encryption) = &segment.encryption {
                        let key = keys.get(&encryption.uri).ok_or_else(|| {
                            EngineError::Download(format!(
                                "Missing HLS AES-128 key {}",
                                encryption.uri
                            ))
                        })?;
                        let iv = segment.iv().ok_or_else(|| {
                            EngineError::Download("Missing HLS AES-128 IV".to_string())
                        })?;
                        hls::decrypt_aes128_cbc(&encrypted_or_plain, key, &iv)?
                    } else {
                        encrypted_or_plain
                    };
                    std::fs::write(hls_segment_path(temp_dir, segment.index), &decoded)?;
                    Ok::<u64, EngineError>(decoded.len() as u64)
                }
            })
            .buffer_unordered(concurrency);

        // 分片完成顺序不确定，但进度累加与完整性校验都与顺序无关。
        // 任一分片出错即向上传播；丢弃 stream 会取消其余在途请求。
        while let Some(result) = downloads.next().await {
            let len = result?;
            actual_bytes = actual_bytes.saturating_add(len);
            downloaded_bytes = downloaded_bytes.saturating_add(len);
            {
                let mut st = self.state();
                st.task.total_size = total_size;
                st.task.downloaded = downloaded_bytes;
            }
            self.notify(true)?;
        }
        Ok(actual_bytes)
    }

    /// HLS 分片下载并发度：受 connections 限制，但不超过分片数，
    /// 且至少为 1。
    fn hls_concurrency(&self, segment_count: usize) -> usize {
        let connections = self.state().task.connections as usize;
        connections.min(segment_count.max(1)).max(1)
    }

    /// 下载单个媒体分片（`index` 为 1 基序号的来源）或 init 段（`index` 为 None），
    /// 失败时按 `retry_count` 重试。`byte_range` 存在时以 HTTP Range 仅请求该区间。
    async fn download_hls_segment(
        &self,
        index: Option<usize>,
        uri: &str,
        byte_range: Option<ByteRange>,
    ) -> Result<Vec<u8>, EngineError> {
        let mut attempts = 0u32;
        loop {
            self.check_interrupted()?;
            let result = self.download_hls_segment_once(uri, byte_range).await;
            match result {
                Ok(bytes) => return Ok(bytes),
                Err(EngineError::Interrupted) => return Err(EngineError::Interrupted),
                Err(error) => {
                    if self.signals.should_abort() {
                        return Err(EngineError::Interrupted);
                    }
                    if !error.is_retryable() || attempts >= self.retry_count {
                        let label = match index {
                            Some(index) => format!("HLS segment {}", index + 1),
                            None => "HLS init segment".to_string(),
                        };
                        return Err(EngineError::Download(format!("{label} failed: {error}")));
                    }
                    attempts += 1;
                    self.interruptible_sleep(2u64.pow(attempts - 1).min(8))
                        .await?;
                }
            }
        }
    }

    async fn download_hls_segment_once(
        &self,
        uri: &str,
        byte_range: Option<ByteRange>,
    ) -> Result<Vec<u8>, EngineError> {
        let mut builder = self.client.get(uri);
        builder = builder.headers(self.prepared_headers.clone());
        if let Some(range) = byte_range {
            builder = builder.header(RANGE, range.http_range_value());
        }
        let response = self.send_interruptible(builder).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(EngineError::Download(format!(
                "HTTP status {} while fetching HLS segment",
                status.as_u16()
            )));
        }
        let body = self.read_hls_body(response, true).await?;
        // 请求了区间但服务器以 200 返回全量时，自行裁剪，避免拼接出错误内容。
        if let Some(range) = byte_range {
            if status == reqwest::StatusCode::OK {
                return Ok(range.slice(&body).to_vec());
            }
        }
        Ok(body)
    }

    async fn read_hls_body(
        &self,
        response: reqwest::Response,
        count_speed: bool,
    ) -> Result<Vec<u8>, EngineError> {
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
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
            let amount = chunk.len() as u64;
            let signals = Arc::clone(&self.signals);
            if !self
                .limiter
                .acquire(amount, move || signals.should_abort())
                .await
            {
                return Err(EngineError::Interrupted);
            }
            if count_speed {
                self.state().record_sample(amount);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    fn concatenate_hls_segments(
        &self,
        media: &MediaPlaylist,
        temp_dir: &Path,
    ) -> Result<u64, EngineError> {
        let part_path = self.state().task.part_path();
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&part_path)?;
        let mut total = 0u64;
        // fMP4：初始化分片必须前置拼接，否则拼接出的分片无法解复用播放。
        if media.init_segment.is_some() {
            self.check_interrupted()?;
            let init_path = hls_init_path(temp_dir);
            let bytes = std::fs::read(&init_path)?;
            output.write_all(&bytes)?;
            total = total.saturating_add(bytes.len() as u64);
        }
        for segment in &media.segments {
            self.check_interrupted()?;
            let segment_path = hls_segment_path(temp_dir, segment.index);
            let bytes = std::fs::read(&segment_path)?;
            output.write_all(&bytes)?;
            total = total.saturating_add(bytes.len() as u64);
        }
        Ok(total)
    }

    /// 下载并拼接完成后，按 [`PostProcess`] 配置把裸流（`.ts`/`.m4s`）
    /// 封装（remux，无损）或转码为标准 `.mp4`。未配置或 `Off` 时保持裸流。
    /// 返回最终落盘文件的字节数（转码会改变体积）。
    async fn finalize_container(&self, fmp4: bool) -> Result<u64, EngineError> {
        let raw_part = self.state().task.part_path();
        let raw_size = std::fs::metadata(&raw_part).map(|m| m.len()).unwrap_or(0);
        let Some(post) = self.postprocess.as_ref().filter(|p| p.produces_mp4()) else {
            return Ok(raw_size);
        };
        self.check_interrupted()?;

        let (destination, raw_name) = {
            let st = self.state();
            (st.task.destination.clone(), st.task.filename.clone())
        };
        let mp4_name = with_replaced_extension(&raw_name, "mp4");
        let (reserved, mp4_part, identity) =
            reserve_identified_part(Path::new(&destination), &mp4_name)?;

        match postprocess::finalize(post, &raw_part, &mp4_part, fmp4).await {
            Ok(true) => {
                let mp4_size = std::fs::metadata(&mp4_part).map(|m| m.len()).unwrap_or(0);
                let _ = std::fs::remove_file(&raw_part);
                let task_id = self.state().task.id.clone();
                self.database
                    .record_task_file(&task_id, &mp4_part, &identity)?;
                self.state().task.filename = reserved;
                Ok(mp4_size)
            }
            // produces_mp4() 已过滤 Off，理论上不会到这里；保险起见保留裸流。
            Ok(false) => {
                let _ = std::fs::remove_file(&mp4_part);
                Ok(raw_size)
            }
            Err(message) => {
                let _ = std::fs::remove_file(&mp4_part);
                Err(EngineError::Download(format!("HLS 转封装失败：{message}")))
            }
        }
    }

    async fn finish_hls(&self, actual: u64) -> Result<(), EngineError> {
        let (part_path, expected_sha, task_id) = {
            let st = self.state();
            (
                st.task.part_path(),
                st.task.expected_sha256.clone(),
                st.task.id.clone(),
            )
        };
        if !part_path.exists() {
            return Err(EngineError::Download(
                "Temporary HLS download file is missing".into(),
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
            st.task.total_size = Some(actual);
        }
        self.database.save_segments(&task_id, &[])?;
        self.set_status(TaskStatus::Completed, None)?;
        Ok(())
    }
}

fn hls_output_filename(playlist_url: &str, requested: Option<String>, fmp4: bool) -> String {
    let base = match requested {
        Some(filename) => sanitize_filename(&filename),
        None => {
            let from_url = Url::parse(playlist_url)
                .ok()
                .and_then(|parsed| {
                    parsed.path_segments().and_then(|mut segments| {
                        segments
                            .rfind(|segment| !segment.is_empty())
                            .map(str::to_string)
                    })
                })
                .unwrap_or_else(|| "download".to_string());
            sanitize_filename(&from_url)
        }
    };
    with_hls_extension(base, fmp4)
}

/// 把 HLS 输出文件名强制为合适的容器扩展名：
/// fMP4/CMAF → `.m4s`，MPEG-TS → `.ts`。
fn with_hls_extension(filename: String, fmp4: bool) -> String {
    let target = if fmp4 { "m4s" } else { "ts" };
    if let Some(ext) = file_extension(&filename) {
        let stem_len = filename.len().saturating_sub(ext.len() + 1);
        return format!("{}.{target}", &filename[..stem_len]);
    }
    append_extension(filename, target)
}

/// 把文件名的扩展名替换为 `ext`（无扩展名则追加）。用于裸流名 → `.mp4`。
fn with_replaced_extension(filename: &str, ext: &str) -> String {
    match file_extension(filename) {
        Some(old) => {
            let stem_len = filename.len().saturating_sub(old.len() + 1);
            format!("{}.{ext}", &filename[..stem_len])
        }
        None => format!("{filename}.{ext}"),
    }
}

fn hls_segment_path(temp_dir: &Path, index: usize) -> PathBuf {
    // 扩展名仅用于临时文件区分，拼接后统一由 with_hls_extension 决定输出名。
    temp_dir.join(format!("{index:08}.seg"))
}

/// fMP4 初始化分片（#EXT-X-MAP）的临时缓存路径；拼接时位于最前。
fn hls_init_path(temp_dir: &Path) -> PathBuf {
    temp_dir.join("init.seg")
}

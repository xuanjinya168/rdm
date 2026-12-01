use super::direct::filename_with_probe_extension;
use super::*;
use aes::Aes128;
use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use rdm_http::PreparedDownload;
use rdm_http::{DownloadProvider, HttpError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

type Aes128CbcEncryptor = cbc::Encryptor<Aes128>;

fn make_data(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    to_hex(&hasher.finalize())
}

#[test]
fn explicit_filename_without_extension_reuses_probed_extension() {
    assert_eq!(
        filename_with_probe_extension("custom name", "download.jpg"),
        "custom name.jpg"
    );
    assert_eq!(
        filename_with_probe_extension("already.png", "download.jpg"),
        "already.png"
    );
    assert_eq!(
        filename_with_probe_extension("bad/name", "download.mp4"),
        "bad_name.mp4"
    );
    assert_eq!(
        filename_with_probe_extension("custom", "download"),
        "custom"
    );
}

async fn start_server(data: Arc<Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let _ = handle_connection(&mut socket, &data).await;
            });
        }
    });
    format!("http://{addr}")
}

struct HlsFixtureResponse {
    body: Vec<u8>,
    content_type: &'static str,
    content_length: bool,
}

impl HlsFixtureResponse {
    fn text(body: impl Into<String>) -> Self {
        Self {
            body: body.into().into_bytes(),
            content_type: "application/vnd.apple.mpegurl",
            content_length: true,
        }
    }

    fn binary(body: Vec<u8>, content_length: bool) -> Self {
        Self {
            body,
            content_type: "application/octet-stream",
            content_length,
        }
    }
}

async fn start_hls_server(routes: std::collections::HashMap<String, HlsFixtureResponse>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let _ = handle_hls_connection(&mut socket, &routes).await;
            });
        }
    });
    format!("http://{addr}")
}

async fn handle_hls_connection(
    socket: &mut TcpStream,
    routes: &std::collections::HashMap<String, HlsFixtureResponse>,
) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let request_line = text.lines().next().unwrap_or_default();
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts.next().unwrap_or("GET");
    let raw_path = request_parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or(raw_path);

    let Some(response) = routes.get(path) else {
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        return Ok(());
    };

    // 服务端兑现 Range 请求（206 + 区间切片），让 byte-range 分片下载被真实验证。
    if let Some((start, end)) = parse_range_header(&text, response.body.len()) {
        let slice = response.body.get(start..=end).unwrap_or(&[]);
        let mut headers = String::from("HTTP/1.1 206 Partial Content\r\n");
        headers.push_str(&format!("Content-Type: {}\r\n", response.content_type));
        headers.push_str(&format!("Content-Length: {}\r\n", slice.len()));
        headers.push_str(&format!(
            "Content-Range: bytes {start}-{end}/{}\r\n",
            response.body.len()
        ));
        headers.push_str("Connection: close\r\n\r\n");
        socket.write_all(headers.as_bytes()).await?;
        if method != "HEAD" {
            socket.write_all(slice).await?;
        }
        return Ok(());
    }

    let mut headers = String::from("HTTP/1.1 200 OK\r\n");
    headers.push_str(&format!("Content-Type: {}\r\n", response.content_type));
    if response.content_length {
        headers.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    }
    headers.push_str("Connection: close\r\n\r\n");
    socket.write_all(headers.as_bytes()).await?;
    if method != "HEAD" {
        socket.write_all(&response.body).await?;
    }
    Ok(())
}

/// 解析 `Range: bytes=start-end` 头，返回含两端的字节下标；缺失或非法时为 None。
fn parse_range_header(request: &str, body_len: usize) -> Option<(usize, usize)> {
    let value = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim())
    })?;
    let spec = value.strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start: usize = start.trim().parse().ok()?;
    let end = end.trim();
    let end = if end.is_empty() {
        body_len.saturating_sub(1)
    } else {
        end.parse().ok()?
    };
    let end = end.min(body_len.saturating_sub(1));
    if start > end {
        return None;
    }
    Some((start, end))
}

async fn handle_connection(socket: &mut TcpStream, data: &[u8]) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts.next().unwrap_or("GET");
    let path = request_parts.next().unwrap_or("/");
    let mut range = None;
    let mut authorization = None;
    for line in lines {
        if let Some(value) = line
            .strip_prefix("Range:")
            .or_else(|| line.strip_prefix("range:"))
        {
            range = Some(value.trim().to_string());
        }
        if let Some(value) = line
            .strip_prefix("Authorization:")
            .or_else(|| line.strip_prefix("authorization:"))
        {
            authorization = Some(value.trim().to_string());
        }
    }
    if path.contains("private") && authorization.as_deref() != Some("Bearer test-token") {
        socket
            .write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await?;
        return Ok(());
    }

    let total = data.len();
    let honor_range = !path.contains("no-range");
    let mut start = 0usize;
    let mut end = total.saturating_sub(1);
    let mut partial = false;
    if honor_range {
        if let Some(spec) = range.as_deref().and_then(|r| r.strip_prefix("bytes=")) {
            let mut bounds = spec.splitn(2, '-');
            start = bounds.next().unwrap_or("").parse().unwrap_or(0);
            let last = bounds.next().unwrap_or("");
            if !last.is_empty() {
                end = last
                    .parse::<usize>()
                    .unwrap_or(end)
                    .min(total.saturating_sub(1));
            }
            if start > end {
                let response = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(response.as_bytes()).await?;
                return Ok(());
            }
            partial = true;
        }
    }

    let body = &data[start..=end];
    let mut headers = String::new();
    headers.push_str(if partial {
        "HTTP/1.1 206 Partial Content\r\n"
    } else {
        "HTTP/1.1 200 OK\r\n"
    });
    headers.push_str("Content-Type: application/octet-stream\r\n");
    headers.push_str("Content-Disposition: attachment; filename=\"fixture.bin\"\r\n");
    if !path.contains("short-body") {
        let content_length = if path.contains("wrong-length") {
            body.len().saturating_add(1)
        } else {
            body.len()
        };
        headers.push_str(&format!("Content-Length: {content_length}\r\n"));
    }
    headers.push_str("ETag: \"v1\"\r\n");
    if honor_range {
        headers.push_str("Accept-Ranges: bytes\r\n");
    }
    if partial && !path.contains("missing-range") {
        let (header_start, header_end) = if path.contains("wrong-range") {
            (start.saturating_add(1), end.saturating_add(1))
        } else {
            (start, end)
        };
        let header_total = if path.contains("wrong-total") && !(start == 0 && end == 0) {
            total.saturating_add(1)
        } else {
            total
        };
        headers.push_str(&format!(
            "Content-Range: bytes {header_start}-{header_end}/{header_total}\r\n"
        ));
    }
    headers.push_str("Connection: close\r\n\r\n");
    socket.write_all(headers.as_bytes()).await?;
    if method != "HEAD" {
        let body = if path.contains("short-body") && !body.is_empty() {
            &body[..body.len() - 1]
        } else {
            body
        };
        socket.write_all(body).await?;
    }
    Ok(())
}

fn no_proxy_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn setup(
    dir: &Path,
) -> (
    Arc<DownloadDatabase>,
    Arc<RateLimiter>,
    Arc<ProviderRegistry>,
) {
    let database = Arc::new(DownloadDatabase::open(Some(dir.join("downloads.db"))).unwrap());
    (
        database,
        Arc::new(RateLimiter::new(0)),
        Arc::new(ProviderRegistry::default()),
    )
}

fn encrypt_hls_segment(plain: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Vec<u8> {
    Aes128CbcEncryptor::new(key.into(), iv.into()).encrypt_padded_vec_mut::<Pkcs7>(plain)
}

async fn run_task(url: &str, dir: &Path, connections: u32) -> DownloadTask {
    let (database, limiter, providers) = setup(dir);
    let task = DownloadTask::create(url, dir, connections, "", "").unwrap();
    database.save_task(&task).unwrap();
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        limiter,
        providers,
        no_proxy_client(),
        Arc::new(|_, _| {}),
        2,
    );
    engine.run().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloads_aes128_hls_without_segment_content_length() {
    let key = [0x31u8; 16];
    let iv = [0x42u8; 16];
    let chunks = [
        b"first clear transport-stream payload".to_vec(),
        b"second payload that is intentionally longer".to_vec(),
        b"third payload".to_vec(),
    ];
    let expected = chunks.concat();
    let encrypted = chunks
        .iter()
        .map(|chunk| encrypt_hls_segment(chunk, &key, &iv))
        .collect::<Vec<_>>();
    let routes = std::collections::HashMap::from([
        (
            "/enc/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:8
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x42424242424242424242424242424242
#EXTINF:8.0,
seg0.ts
#EXTINF:8.0,
seg1.ts
#EXTINF:8.0,
seg2.ts
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/enc/key.bin".to_string(),
            HlsFixtureResponse::binary(key.to_vec(), true),
        ),
        (
            "/enc/seg0.ts".to_string(),
            HlsFixtureResponse::binary(encrypted[0].clone(), false),
        ),
        (
            "/enc/seg1.ts".to_string(),
            HlsFixtureResponse::binary(encrypted[1].clone(), false),
        ),
        (
            "/enc/seg2.ts".to_string(),
            HlsFixtureResponse::binary(encrypted[2].clone(), false),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/enc/index.m3u8"), dir.path(), 8).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(final_task.filename, "index.ts");
    assert_eq!(final_task.total_size, Some(expected.len() as u64));
    assert_eq!(final_task.downloaded, expected.len() as u64);
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
    assert!(!dir
        .path()
        .join(format!(".rdm-{}-hls", final_task.id))
        .exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloads_plain_vod_hls() {
    let chunks = [
        b"plain segment zero".to_vec(),
        b"plain segment one".to_vec(),
        b"plain segment two".to_vec(),
    ];
    let expected = chunks.concat();
    let routes = std::collections::HashMap::from([
        (
            "/plain/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXTINF:4.0,
seg0.ts
#EXTINF:4.0,
seg1.ts
#EXTINF:4.0,
seg2.ts
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/plain/seg0.ts".to_string(),
            HlsFixtureResponse::binary(chunks[0].clone(), false),
        ),
        (
            "/plain/seg1.ts".to_string(),
            HlsFixtureResponse::binary(chunks[1].clone(), false),
        ),
        (
            "/plain/seg2.ts".to_string(),
            HlsFixtureResponse::binary(chunks[2].clone(), false),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/plain/index.m3u8"), dir.path(), 4).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn master_hls_selects_highest_bandwidth_variant() {
    let low = b"low quality bytes".to_vec();
    let high_chunks = [b"high quality ".to_vec(), b"transport stream".to_vec()];
    let expected = high_chunks.concat();
    let routes = std::collections::HashMap::from([
        (
            "/master.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=200000,RESOLUTION=640x360
low/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=1200000,RESOLUTION=1920x1080
high/index.m3u8
",
            ),
        ),
        (
            "/low/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXTINF:4.0,
seg.ts
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/low/seg.ts".to_string(),
            HlsFixtureResponse::binary(low, false),
        ),
        (
            "/high/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXTINF:4.0,
seg0.ts
#EXTINF:4.0,
seg1.ts
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/high/seg0.ts".to_string(),
            HlsFixtureResponse::binary(high_chunks[0].clone(), false),
        ),
        (
            "/high/seg1.ts".to_string(),
            HlsFixtureResponse::binary(high_chunks[1].clone(), false),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/master.m3u8"), dir.path(), 4).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloads_fmp4_hls_and_prepends_init_segment() {
    // fMP4/CMAF：#EXT-X-MAP 声明的初始化分片必须前置拼接，
    // 否则拼接出的分片无法解复用播放。
    let init_bytes = b"ftypisom...init payload".to_vec();
    let chunks = [
        b"moof...first mdat".to_vec(),
        b"moof...second mdat".to_vec(),
    ];
    let expected = init_bytes
        .iter()
        .chain(chunks[0].iter())
        .chain(chunks[1].iter())
        .copied()
        .collect::<Vec<_>>();
    let routes = std::collections::HashMap::from([
        (
            "/fmp4/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXT-X-MAP:URI=\"init.mp4\"
#EXTINF:4.0,
seg0.m4s
#EXTINF:4.0,
seg1.m4s
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/fmp4/init.mp4".to_string(),
            HlsFixtureResponse::binary(init_bytes.clone(), false),
        ),
        (
            "/fmp4/seg0.m4s".to_string(),
            HlsFixtureResponse::binary(chunks[0].clone(), false),
        ),
        (
            "/fmp4/seg1.m4s".to_string(),
            HlsFixtureResponse::binary(chunks[1].clone(), false),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/fmp4/index.m3u8"), dir.path(), 4).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    // fMP4 输出强制使用 .m4s 扩展名（而非源 .m3u8）。
    assert_eq!(final_task.filename, "index.m4s");
    // 初始化分片字节被前置拼接，随后才是媒体分片。
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hls_probes_segment_sizes_for_exact_total() {
    // 分片携带 Content-Length：HEAD 探测应取得真实字节数，
    // 最终任务的 total_size/downloaded 与拼接后的实际字节数一致。
    let chunks = [
        b"exact-size segment zero".to_vec(),
        b"exact-size segment one".to_vec(),
    ];
    let expected = chunks.concat();
    let routes = std::collections::HashMap::from([
        (
            "/sized/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXTINF:4.0,
seg0.ts
#EXTINF:4.0,
seg1.ts
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/sized/seg0.ts".to_string(),
            HlsFixtureResponse::binary(chunks[0].clone(), true),
        ),
        (
            "/sized/seg1.ts".to_string(),
            HlsFixtureResponse::binary(chunks[1].clone(), true),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/sized/index.m3u8"), dir.path(), 4).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(final_task.total_size, Some(expected.len() as u64));
    assert_eq!(final_task.downloaded, expected.len() as u64);
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloads_byterange_hls_from_single_resource() {
    // 多段共享同一资源文件、靠 #EXT-X-BYTERANGE 区分；下载须按区间请求并按序拼接。
    // init=[0,1000)，seg0=[1000,2000)，seg1=[2000,3000)，拼接应还原整文件。
    let resource = make_data(3000);
    let expected = resource.clone();
    let routes = std::collections::HashMap::from([
        (
            "/br/index.m3u8".to_string(),
            HlsFixtureResponse::text(
                "#EXTM3U
#EXT-X-TARGETDURATION:4
#EXT-X-MAP:URI=\"media.bin\",BYTERANGE=\"1000@0\"
#EXTINF:4.0,
#EXT-X-BYTERANGE:1000@1000
media.bin
#EXTINF:4.0,
#EXT-X-BYTERANGE:1000
media.bin
#EXT-X-ENDLIST
",
            ),
        ),
        (
            "/br/media.bin".to_string(),
            HlsFixtureResponse::binary(resource.clone(), true),
        ),
    ]);
    let base = start_hls_server(routes).await;
    let dir = tempfile::tempdir().unwrap();

    let final_task = run_task(&format!("{base}/br/index.m3u8"), dir.path(), 4).await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    // 三个区间长度已知，无需 HEAD：总大小直接来自区间长度之和。
    assert_eq!(final_task.total_size, Some(expected.len() as u64));
    assert_eq!(final_task.downloaded, expected.len() as u64);
    // 按区间请求并按序拼接 → 还原整文件；若忽略 Range 会拼出多份全量副本。
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn downloads_multiple_segments_and_verifies_checksum() {
    let data = Arc::new(make_data(2 * 1024 * 1024));
    let sha = sha256_hex(&data);
    let base = start_server(Arc::clone(&data)).await;
    let dir = tempfile::tempdir().unwrap();
    let (database, limiter, providers) = setup(dir.path());

    let task = DownloadTask::create(&format!("{base}/file.bin"), dir.path(), 4, "", &sha).unwrap();
    database.save_task(&task).unwrap();
    let callback: UpdateCallback = Arc::new(|_, _| {});
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        limiter,
        providers,
        no_proxy_client(),
        callback,
        4,
    );

    let final_task = engine.run().await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(final_task.filename, "fixture.bin");
    let output = dir.path().join(&final_task.filename);
    assert_eq!(std::fs::read(&output).unwrap(), *data);
    assert_eq!(final_task.actual_sha256.as_deref(), Some(sha.as_str()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falls_back_to_single_stream_without_ranges() {
    let data = Arc::new(make_data(900 * 1024));
    let base = start_server(Arc::clone(&data)).await;
    let dir = tempfile::tempdir().unwrap();
    let (database, limiter, providers) = setup(dir.path());

    let task =
        DownloadTask::create(&format!("{base}/no-range.bin"), dir.path(), 8, "", "").unwrap();
    database.save_task(&task).unwrap();
    let callback: UpdateCallback = Arc::new(|_, _| {});
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        limiter,
        providers,
        no_proxy_client(),
        callback,
        4,
    );

    let final_task = engine.run().await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert!(!final_task.supports_ranges);
    let output = dir.path().join(&final_task.filename);
    assert_eq!(std::fs::read(&output).unwrap(), *data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejects_checksum_mismatch() {
    let data = Arc::new(make_data(1024 * 1024));
    let base = start_server(Arc::clone(&data)).await;
    let dir = tempfile::tempdir().unwrap();
    let (database, limiter, providers) = setup(dir.path());

    let wrong_sha = "0".repeat(64);
    let task =
        DownloadTask::create(&format!("{base}/file.bin"), dir.path(), 2, "", &wrong_sha).unwrap();
    database.save_task(&task).unwrap();
    let callback: UpdateCallback = Arc::new(|_, _| {});
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        limiter,
        providers,
        no_proxy_client(),
        callback,
        1,
    );

    let final_task = engine.run().await;

    assert_eq!(final_task.status, TaskStatus::Failed);
    assert!(final_task
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("SHA-256"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejects_misaligned_content_range() {
    let data = Arc::new(make_data(1024 * 1024));
    let base = start_server(Arc::clone(&data)).await;
    let dir = tempfile::tempdir().unwrap();
    let (database, limiter, providers) = setup(dir.path());

    let task =
        DownloadTask::create(&format!("{base}/wrong-range.bin"), dir.path(), 2, "", "").unwrap();
    database.save_task(&task).unwrap();
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        limiter,
        providers,
        no_proxy_client(),
        Arc::new(|_, _| {}),
        0,
    );

    let final_task = engine.run().await;

    assert_eq!(final_task.status, TaskStatus::Failed);
    assert!(final_task
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("Content-Range"));
    assert!(!final_task.output_path().exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejects_other_inconsistent_ranged_responses() {
    let data = Arc::new(make_data(1024 * 1024));
    let base = start_server(Arc::clone(&data)).await;

    for path in [
        "wrong-total.bin",
        "wrong-length.bin",
        "short-body.bin",
        "missing-range.bin",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (database, limiter, providers) = setup(dir.path());
        let task = DownloadTask::create(&format!("{base}/{path}"), dir.path(), 2, "", "").unwrap();
        database.save_task(&task).unwrap();
        let engine = DownloadEngine::new(
            task,
            Arc::clone(&database),
            limiter,
            providers,
            no_proxy_client(),
            Arc::new(|_, _| {}),
            0,
        );

        let final_task = engine.run().await;

        assert_eq!(
            final_task.status,
            TaskStatus::Failed,
            "{path} unexpectedly succeeded"
        );
        assert!(!final_task.output_path().exists());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_headers_are_used_for_probe_and_segments() {
    struct AuthProvider;

    impl DownloadProvider for AuthProvider {
        fn name(&self) -> &str {
            "auth-test"
        }

        fn can_handle(&self, _url: &str) -> bool {
            true
        }

        fn prepare(&self, task: &DownloadTask) -> Result<PreparedDownload, HttpError> {
            Ok(PreparedDownload {
                url: task.url.clone(),
                headers: vec![("Authorization".to_string(), "Bearer test-token".to_string())],
            })
        }
    }

    let data = Arc::new(make_data(1024 * 1024));
    let base = start_server(Arc::clone(&data)).await;
    let dir = tempfile::tempdir().unwrap();
    let database = Arc::new(DownloadDatabase::open(Some(dir.path().join("downloads.db"))).unwrap());
    let providers = Arc::new(ProviderRegistry::new(vec![Box::new(AuthProvider)]));
    let task = DownloadTask::create(&format!("{base}/private.bin"), dir.path(), 2, "", "").unwrap();
    database.save_task(&task).unwrap();
    let engine = DownloadEngine::new(
        task,
        Arc::clone(&database),
        Arc::new(RateLimiter::new(0)),
        providers,
        no_proxy_client(),
        Arc::new(|_, _| {}),
        0,
    );

    let final_task = engine.run().await;

    assert_eq!(
        final_task.status,
        TaskStatus::Completed,
        "error: {:?}",
        final_task.error
    );
    assert_eq!(std::fs::read(final_task.output_path()).unwrap(), *data);
}

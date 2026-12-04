//! 下载核心冒烟矩阵。
//!
//! 把 `SMOKE_TEST.md` 第 2 节「下载核心」的 13 条人工验收项改写为自包含的
//! 集成测试：内置一个进程内 HTTP 服务器（不依赖 `tools/smoke-server.mjs`、
//! 不访问真实网络），通过 `rdm-service` 的公开 API 驱动 [`DownloadManager`]，
//! 覆盖真实的下载链路 —— 探测、多连接分段、暂停/续传、SHA-256 校验、
//! 文件发布以及记录/文件删除。
//!
//! 每个验收项对应一个独立的测试，测试名与验收项一一对应；`#[ignore]` 的
//! 测试记录了当前实现与验收描述不一致的地方（见该测试上的注释）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use rdm_domain::config::AppSettings;
use rdm_domain::{DownloadTask, TaskStatus};
use rdm_http::ProviderRegistry;
use rdm_service::DownloadManager;
use rdm_storage::DownloadDatabase;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// 慢速路由的文件大小。6 MiB 配 4 个连接得到 4 个 1.5 MiB 分段，低于引擎的
/// 动态切分阈值（`2 * MIN_SPLIT_SIZE` = 2 MiB），因此暂停/续传期间分段表
/// 保持稳定，续传断言是确定性的。
const SLOW_SIZE: usize = 6 * 1024 * 1024;
/// 慢速路由每次写出的块大小与块间延迟（单连接约 640 KiB/s）。
const SLOW_CHUNK: usize = 16 * 1024;
const SLOW_DELAY: Duration = Duration::from_millis(25);
/// 慢速路由每个响应写出这么多字节后停住，等待测试放行。
///
/// 闸门让「暂停 / 取消 / 退出」必然发生在下载未完成时：4 个分段各停在一个
/// 响应的 512 KiB 处，合计 2 MiB，远小于 6 MiB，因此与机器负载无关。
const GATED_BYTES: u64 = 512 * 1024;

const WAIT_STEP: Duration = Duration::from_millis(20);
const WAIT_ATTEMPTS: usize = 1500;

// ---------------------------------------------------------------------------
// 进程内测试服务器
// ---------------------------------------------------------------------------

/// 放行慢速路由的闸门：默认关闭，测试在需要继续传输时打开。
#[derive(Clone)]
struct Gate {
    open: watch::Sender<bool>,
}

impl Gate {
    fn new() -> Self {
        Self {
            open: watch::channel(false).0,
        }
    }

    /// 放行：所有等待中的响应继续写出剩余字节。
    fn release(&self) {
        // `send` 在没有订阅者时是空操作，而放行时旧连接可能已经全部断开，
        // 因此必须用 `send_replace` 强制写入新值。
        self.open.send_replace(true);
    }

    async fn wait(&self) {
        let mut open = self.open.subscribe();
        // watch 会保留最新值，因此即使订阅晚于 release() 也不会丢信号。
        let _ = open.wait_for(|released| *released).await;
    }
}

/// 慢速响应：先按块慢速写出 `gated_bytes`，停住等待闸门，放行后全速写出剩余部分。
#[derive(Clone)]
struct Slow {
    chunk: usize,
    delay: Duration,
    gated_bytes: u64,
    gate: Gate,
}

/// 一条测试路由的行为。
enum Route {
    /// 静态文件。`ranges` 为 false 时忽略 `Range` 头并始终返回 200 全量；
    /// `slow` 为 `Some` 时按块慢速发送并在闸门处停住，用于暂停 / 取消 / 续传场景。
    File {
        data: Arc<Vec<u8>>,
        ranges: bool,
        slow: Option<Slow>,
    },
    /// 302 重定向到 `location`。
    Redirect { location: String },
    /// 固定返回某个状态码（服务端错误）。
    Status(u16),
    /// 探测请求（`HEAD` 与 `bytes=0-0`）成功，其余分段请求返回 500。
    SegmentsFail { data: Arc<Vec<u8>> },
}

impl Route {
    fn file(data: Arc<Vec<u8>>, ranges: bool) -> Self {
        Self::File {
            data,
            ranges,
            slow: None,
        }
    }

    fn slow(data: Arc<Vec<u8>>, gate: Gate) -> Self {
        Self::File {
            data,
            ranges: true,
            slow: Some(Slow {
                chunk: SLOW_CHUNK,
                delay: SLOW_DELAY,
                gated_bytes: GATED_BYTES,
                gate,
            }),
        }
    }
}

/// 解析后的 `Range` 请求头。
enum RangeRequest {
    /// 没有 `Range` 头（或无法解析），应返回全量。
    None,
    /// 可以满足的闭区间。
    Satisfiable(usize, usize),
    /// 越界区间，应返回 416。
    Unsatisfiable,
}

/// 解析 `Range: bytes=start-end`；`end` 省略时取文件末尾。
fn parse_range(value: Option<&str>, total: usize) -> RangeRequest {
    let Some(spec) = value.and_then(|value| value.strip_prefix("bytes=")) else {
        return RangeRequest::None;
    };
    let mut bounds = spec.splitn(2, '-');
    let Some(start) = bounds
        .next()
        .unwrap_or_default()
        .trim()
        .parse::<usize>()
        .ok()
    else {
        return RangeRequest::None;
    };
    if start >= total {
        return RangeRequest::Unsatisfiable;
    }
    let requested_end = bounds.next().unwrap_or_default().trim();
    let end = if requested_end.is_empty() {
        total - 1
    } else {
        requested_end
            .parse::<usize>()
            .unwrap_or(total - 1)
            .min(total - 1)
    };
    if start > end {
        return RangeRequest::Unsatisfiable;
    }
    RangeRequest::Satisfiable(start, end)
}

/// 服务器记录的一次请求。
#[derive(Clone, Debug)]
struct RecordedRequest {
    /// 请求到达（请求头解析完成）时的序号，用作阶段分界。
    arrival: usize,
    method: String,
    path: String,
    range: Option<String>,
    status: u16,
    /// 实际写出的响应体字节数；客户端提前断开时记为 0。
    served: u64,
}

impl RecordedRequest {
    /// `Range` 头的起始偏移（没有 `Range` 头时为 0）。
    fn range_start(&self) -> u64 {
        self.range
            .as_deref()
            .and_then(|range| range.strip_prefix("bytes="))
            .and_then(|spec| spec.split('-').next())
            .and_then(|start| start.trim().parse().ok())
            .unwrap_or(0)
    }
}

/// 一次待写出的响应。
struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Arc<Vec<u8>>,
    slow: Option<Slow>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_string(), "text/plain".to_string())],
            body: Arc::new(body.as_bytes().to_vec()),
            slow: None,
        }
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        302 => "Found",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

fn attachment_headers(path: &str, ranges: bool) -> Vec<(String, String)> {
    let filename = path.trim_start_matches('/');
    let mut headers = vec![
        (
            "Content-Type".to_string(),
            "application/octet-stream".to_string(),
        ),
        (
            "Content-Disposition".to_string(),
            format!("attachment; filename=\"{filename}\""),
        ),
    ];
    if ranges {
        headers.push(("ETag".to_string(), "\"v1\"".to_string()));
        headers.push(("Accept-Ranges".to_string(), "bytes".to_string()));
    }
    headers
}

fn full_response(path: &str, data: &Arc<Vec<u8>>, ranges: bool, slow: Option<Slow>) -> Response {
    Response {
        status: 200,
        headers: attachment_headers(path, ranges),
        body: Arc::clone(data),
        slow,
    }
}

fn ranged_response(
    path: &str,
    data: &Arc<Vec<u8>>,
    start: usize,
    end: usize,
    slow: Option<Slow>,
) -> Response {
    let mut headers = attachment_headers(path, true);
    headers.push((
        "Content-Range".to_string(),
        format!("bytes {start}-{end}/{}", data.len()),
    ));
    Response {
        status: 206,
        headers,
        body: Arc::new(data[start..=end].to_vec()),
        slow,
    }
}

fn build_response(
    route: Option<&Route>,
    method: &str,
    path: &str,
    range: Option<&str>,
) -> Response {
    let Some(route) = route else {
        return Response::text(404, "not found\n");
    };
    match route {
        Route::Status(status) => Response::text(*status, "intentional failure\n"),
        Route::Redirect { location } => Response {
            status: 302,
            headers: vec![("Location".to_string(), location.clone())],
            body: Arc::new(Vec::new()),
            slow: None,
        },
        Route::SegmentsFail { data } => {
            if method == "HEAD" {
                full_response(path, data, true, None)
            } else if range == Some("bytes=0-0") {
                ranged_response(path, data, 0, 0, None)
            } else {
                Response::text(500, "intentional failure\n")
            }
        }
        Route::File { data, ranges, slow } => {
            if !ranges {
                return full_response(path, data, false, slow.clone());
            }
            match parse_range(range, data.len()) {
                RangeRequest::None => full_response(path, data, true, slow.clone()),
                RangeRequest::Satisfiable(start, end) => {
                    ranged_response(path, data, start, end, slow.clone())
                }
                RangeRequest::Unsatisfiable => Response {
                    status: 416,
                    headers: vec![(
                        "Content-Range".to_string(),
                        format!("bytes */{}", data.len()),
                    )],
                    body: Arc::new(Vec::new()),
                    slow: None,
                },
            }
        }
    }
}

/// 读取到请求头结束（`\r\n\r\n`）；连接提前关闭时返回 `None`。
async fn read_head(socket: &mut TcpStream) -> std::io::Result<Option<String>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            return Ok(Some(String::from_utf8_lossy(&buffer).into_owned()));
        }
        if buffer.len() > 64 * 1024 {
            return Ok(None);
        }
    }
}

/// 写出响应并返回实际写出的响应体字节数。
async fn write_response(
    socket: &mut TcpStream,
    method: &str,
    response: &Response,
) -> std::io::Result<u64> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason_phrase(response.status)
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    head.push_str("Connection: close\r\n\r\n");
    socket.write_all(head.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(0);
    }
    match &response.slow {
        None => {
            socket.write_all(&response.body).await?;
            Ok(response.body.len() as u64)
        }
        Some(slow) => {
            let mut served = 0u64;
            let mut gated = false;
            for chunk in response.body.chunks(slow.chunk.max(1)) {
                socket.write_all(chunk).await?;
                served += chunk.len() as u64;
                if gated {
                    // 闸门已放行：剩余部分全速写出。
                    continue;
                }
                if served >= slow.gated_bytes {
                    gated = true;
                    slow.gate.wait().await;
                } else {
                    tokio::time::sleep(slow.delay).await;
                }
            }
            Ok(served)
        }
    }
}

async fn serve(
    socket: &mut TcpStream,
    routes: &HashMap<String, Route>,
    arrived: &AtomicUsize,
    log: &Mutex<Vec<RecordedRequest>>,
) -> std::io::Result<()> {
    let Some(head) = read_head(socket).await? else {
        return Ok(());
    };
    let arrival = arrived.fetch_add(1, Ordering::SeqCst);
    let mut lines = head.lines();
    let mut request_line = lines.next().unwrap_or_default().split_whitespace();
    let method = request_line.next().unwrap_or("GET").to_string();
    let target = request_line.next().unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().to_string())
    });

    let response = build_response(routes.get(&path), &method, &path, range.as_deref());
    // 客户端提前断开（暂停 / 取消 / 退出）时已写出的字节数不再可靠，记为 0。
    let served = write_response(socket, &method, &response)
        .await
        .unwrap_or_default();
    log.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(RecordedRequest {
            arrival,
            method,
            path,
            range,
            status: response.status,
            served,
        });
    Ok(())
}

/// 监听回环端口的进程内 HTTP 服务器。
struct TestServer {
    base: String,
    arrived: Arc<AtomicUsize>,
    log: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl TestServer {
    async fn start(routes: Vec<(&str, Route)>) -> Self {
        let routes: Arc<HashMap<String, Route>> = Arc::new(
            routes
                .into_iter()
                .map(|(path, route)| (path.to_string(), route))
                .collect(),
        );
        let arrived = Arc::new(AtomicUsize::new(0));
        let log = Arc::new(Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (task_routes, task_arrived, task_log) =
            (Arc::clone(&routes), Arc::clone(&arrived), Arc::clone(&log));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let routes = Arc::clone(&task_routes);
                let arrived = Arc::clone(&task_arrived);
                let log = Arc::clone(&task_log);
                tokio::spawn(async move {
                    let _ = serve(&mut socket, &routes, &arrived, &log).await;
                });
            }
        });
        Self {
            base: format!("http://{addr}"),
            arrived,
            log,
        }
    }

    fn uri(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// 已到达的请求数；与 [`Self::requests_since`] 配合划分阶段。
    fn mark(&self) -> usize {
        self.arrived.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn requests_since(&self, mark: usize) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|request| request.arrival >= mark)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 测试脚手架
// ---------------------------------------------------------------------------

/// 与 `tools/smoke-server.mjs` 相同的确定性字节模式。
fn fixture(size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| ((index * 31 + 17) % 251) as u8)
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 回环测试服务器不应经过主机上可能存在的 `HTTP_PROXY`（例如本地 VPN）。
fn bypass_host_proxy() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    });
}

/// 一个临时下载目录 + 数据库 + 管理器。
struct Harness {
    dir: tempfile::TempDir,
    database: Arc<DownloadDatabase>,
    manager: DownloadManager,
}

fn harness(settings: AppSettings) -> Harness {
    bypass_host_proxy();
    let dir = tempfile::tempdir().unwrap();
    let database = Arc::new(DownloadDatabase::open(Some(dir.path().join("downloads.db"))).unwrap());
    let settings = AppSettings {
        download_dir: dir.path().to_string_lossy().into_owned(),
        ..settings
    };
    let manager = DownloadManager::new(
        Arc::clone(&database),
        settings,
        Arc::new(ProviderRegistry::default()),
    )
    .unwrap();
    Harness {
        dir,
        database,
        manager,
    }
}

impl Harness {
    fn destination(&self) -> &Path {
        self.dir.path()
    }

    /// 数据库中该任务的持久化快照。
    fn stored(&self, task_id: &str) -> Option<DownloadTask> {
        self.database
            .load_tasks()
            .unwrap()
            .into_iter()
            .find(|task| task.id == task_id)
    }
}

fn describe(task: Option<DownloadTask>) -> String {
    match task {
        Some(task) => format!(
            "status={:?} downloaded={} error={:?}",
            task.status, task.downloaded, task.error
        ),
        None => "任务不存在".to_string(),
    }
}

async fn wait_for_status(
    manager: &DownloadManager,
    task_id: &str,
    status: TaskStatus,
) -> DownloadTask {
    for _ in 0..WAIT_ATTEMPTS {
        if let Some(task) = manager.get_task(task_id) {
            if task.status == status {
                return task;
            }
        }
        tokio::time::sleep(WAIT_STEP).await;
    }
    panic!(
        "任务 {task_id} 未进入 {status:?}：{}",
        describe(manager.get_task(task_id))
    );
}

async fn wait_for_progress(
    manager: &DownloadManager,
    task_id: &str,
    at_least: u64,
) -> DownloadTask {
    for _ in 0..WAIT_ATTEMPTS {
        if let Some(task) = manager.get_task(task_id) {
            if task.downloaded >= at_least {
                return task;
            }
        }
        tokio::time::sleep(WAIT_STEP).await;
    }
    panic!(
        "任务 {task_id} 的进度未达到 {at_least} 字节：{}",
        describe(manager.get_task(task_id))
    );
}

/// 重新排队一个已暂停的任务。
///
/// 引擎句柄在 `run()` 返回之后才会从管理器移除，而任务状态在此之前就已
/// 写成 `Paused`；此时 `start()` 是空操作。因此轮询到任务真正离开 `Paused`。
async fn restart(manager: &DownloadManager, task_id: &str) {
    for _ in 0..WAIT_ATTEMPTS {
        manager.start(task_id).unwrap();
        if manager.get_task(task_id).map(|task| task.status) != Some(TaskStatus::Paused) {
            return;
        }
        tokio::time::sleep(WAIT_STEP).await;
    }
    panic!(
        "任务 {task_id} 未能重新排队：{}",
        describe(manager.get_task(task_id))
    );
}

/// 删除任务；引擎句柄尚未释放时 `delete` 返回 `false`，因此轮询到成功。
async fn delete_released(manager: &DownloadManager, task_id: &str, delete_file: bool) -> bool {
    for _ in 0..WAIT_ATTEMPTS {
        if manager.delete(task_id, delete_file).unwrap() {
            return true;
        }
        tokio::time::sleep(WAIT_STEP).await;
    }
    panic!("任务 {task_id} 的引擎句柄一直未释放，无法删除");
}

/// 下载目录里除数据库文件外不应留下任何文件（最终文件或 `.part`）。
fn assert_only_database(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            name.starts_with("downloads.db"),
            "下载目录中不应留下 {name}"
        );
    }
}

// ---------------------------------------------------------------------------
// 验收项 1：多连接下载
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn multi_connection_download_splits_file_into_parallel_ranges() {
    let data = Arc::new(fixture(4 * 1024 * 1024));
    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(4),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;

    assert_eq!(done.error, None);
    assert_eq!(done.filename, "range.bin");
    assert!(done.supports_ranges);
    assert_eq!(done.downloaded, data.len() as u64);
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    // 分段表：多于一段，且首尾相接地覆盖整个文件。
    let mut segments = harness.database.load_segments(&task.id).unwrap();
    assert!(
        segments.len() >= 2,
        "应使用多连接分段，实际只有 {} 段",
        segments.len()
    );
    segments.sort_by_key(|segment| segment.start);
    let mut covered = 0u64;
    for segment in &segments {
        assert_eq!(segment.start, covered, "分段必须首尾相接且不重叠");
        covered = segment.end.unwrap() + 1;
    }
    assert_eq!(covered, data.len() as u64);

    // 服务端确实收到了多个分段 Range 请求（探测用的 bytes=0-0 除外）。
    let ranged: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET" && request.range.as_deref() != Some("bytes=0-0"))
        .collect();
    assert!(ranged.len() >= 2, "应发出多个分段请求，实际：{ranged:?}");
    assert!(ranged.iter().all(|request| request.status == 206));

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 2：暂停与继续
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_freezes_progress_and_resume_continues_from_saved_offset() {
    let data = Arc::new(fixture(SLOW_SIZE));
    let gate = Gate::new();
    let server = TestServer::start(vec![(
        "/slow.bin",
        Route::slow(Arc::clone(&data), gate.clone()),
    )])
    .await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/slow.bin"),
            harness.destination(),
            Some(4),
            "",
            "",
        )
        .unwrap();
    wait_for_progress(&harness.manager, &task.id, 256 * 1024).await;
    harness.manager.pause(&task.id).unwrap();
    let paused = wait_for_status(&harness.manager, &task.id, TaskStatus::Paused).await;
    assert!(paused.downloaded > 0);
    assert!(!paused.output_path().exists(), "暂停时不得发布最终文件");

    // 等待一段时间后进度不再变化（冒烟清单要求等 5 秒，这里取 1.5 秒）。
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let later = harness.manager.get_task(&task.id).unwrap();
    assert_eq!(later.status, TaskStatus::Paused);
    assert_eq!(
        later.downloaded, paused.downloaded,
        "暂停后进度不应继续变化"
    );

    // 落盘的分段进度与任务进度一致，续传才能从断点继续。
    let persisted: u64 = harness
        .database
        .load_segments(&task.id)
        .unwrap()
        .iter()
        .map(|segment| segment.downloaded)
        .sum();
    assert_eq!(persisted, paused.downloaded);

    // 放行闸门后继续：应从断点续传，而不是从零重新下载。
    gate.release();
    restart(&harness.manager, &task.id).await;
    let mark = server.mark();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;
    assert_eq!(done.error, None);
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    let resumed = server.requests_since(mark);
    assert!(
        resumed.iter().any(|request| request.range_start() > 0),
        "续传应从非零偏移开始：{resumed:?}"
    );
    let served: u64 = resumed.iter().map(|request| request.served).sum();
    assert!(
        served < data.len() as u64,
        "续传不应重新下载整个文件（服务端写出 {served} 字节）"
    );

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 3：重启续传
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restarting_the_manager_resumes_from_persisted_offset() {
    let data = Arc::new(fixture(SLOW_SIZE));
    let gate = Gate::new();
    let server = TestServer::start(vec![(
        "/slow.bin",
        Route::slow(Arc::clone(&data), gate.clone()),
    )])
    .await;
    bypass_host_proxy();
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("downloads.db");
    let settings = AppSettings {
        download_dir: dir.path().to_string_lossy().into_owned(),
        ..AppSettings::default()
    };

    // 第一次运行：下载中途「退出 RDM」（shutdown 会暂停运行中的下载并落盘）。
    let (task_id, downloaded) = {
        let database = Arc::new(DownloadDatabase::open(Some(db_path.clone())).unwrap());
        let manager = DownloadManager::new(
            Arc::clone(&database),
            settings.clone(),
            Arc::new(ProviderRegistry::default()),
        )
        .unwrap();
        let task = manager
            .add_download(&server.uri("/slow.bin"), dir.path(), Some(4), "", "")
            .unwrap();
        wait_for_progress(&manager, &task.id, 256 * 1024).await;
        manager.shutdown().await;
        let paused = manager.get_task(&task.id).unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);
        assert!(paused.downloaded > 0);
        database.close();
        (task.id.clone(), paused.downloaded)
    };
    let mark = server.mark();
    gate.release();

    // 第二次运行：重新打开同一个数据库，相当于重新启动 RDM。
    let database = Arc::new(DownloadDatabase::open(Some(db_path)).unwrap());
    let manager = DownloadManager::new(
        Arc::clone(&database),
        settings,
        Arc::new(ProviderRegistry::default()),
    )
    .unwrap();
    let restored = manager
        .get_task(&task_id)
        .expect("重启后任务应从数据库恢复");
    assert_eq!(restored.status, TaskStatus::Paused);
    assert_eq!(restored.downloaded, downloaded);

    manager.start(&task_id).unwrap();
    let done = wait_for_status(&manager, &task_id, TaskStatus::Completed).await;
    assert_eq!(done.error, None);
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    let resumed = server.requests_since(mark);
    assert!(
        resumed.iter().any(|request| request.range_start() > 0),
        "重启续传应从非零偏移开始：{resumed:?}"
    );
    let served: u64 = resumed.iter().map(|request| request.served).sum();
    assert!(
        served < data.len() as u64,
        "重启续传不应从零开始（服务端写出 {served} 字节）"
    );

    manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 4：无 Range 降级
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_range_server_falls_back_to_single_connection() {
    let data = Arc::new(fixture(900 * 1024));
    let server = TestServer::start(vec![(
        "/no-range.bin",
        Route::file(Arc::clone(&data), false),
    )])
    .await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/no-range.bin"),
            harness.destination(),
            Some(8),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;

    assert_eq!(done.error, None);
    assert!(!done.supports_ranges, "应识别为不支持 Range");
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    let segments = harness.database.load_segments(&task.id).unwrap();
    assert_eq!(segments.len(), 1, "不支持 Range 时必须退化为单连接");
    assert_eq!(segments[0].end, Some(data.len() as u64 - 1));

    let requests = server.requests();
    assert!(
        requests.iter().all(|request| request.status != 206),
        "不支持 Range 的服务器不应返回 206：{requests:?}"
    );
    let plain_gets = requests
        .iter()
        .filter(|request| request.method == "GET" && request.range.is_none())
        .count();
    assert_eq!(plain_gets, 1, "应只发出一次不带 Range 的下载请求");

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 5：空文件
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_file_downloads_as_zero_byte_file() {
    let server = TestServer::start(vec![(
        "/empty.bin",
        Route::file(Arc::new(Vec::new()), true),
    )])
    .await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/empty.bin"),
            harness.destination(),
            Some(4),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;

    assert_eq!(done.error, None);
    assert_eq!(done.filename, "empty.bin");
    assert_eq!(done.total_size, Some(0));
    assert_eq!(done.downloaded, 0);
    assert_eq!(std::fs::metadata(done.output_path()).unwrap().len(), 0);
    assert!(!done.part_path().exists(), "发布后不应残留 .part 文件");

    // 探测阶段的 416 + `Content-Range: bytes */0` 被接受为「空文件」。
    assert!(server
        .requests()
        .iter()
        .any(|request| request.status == 416));

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 6：重定向
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirect_is_followed_and_final_metadata_is_used() {
    let data = Arc::new(fixture(2 * 1024 * 1024));
    let server = TestServer::start(vec![
        (
            "/redirect.bin",
            Route::Redirect {
                location: "/range.bin".to_string(),
            },
        ),
        ("/range.bin", Route::file(Arc::clone(&data), true)),
    ])
    .await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/redirect.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;

    assert_eq!(done.error, None);
    assert_eq!(done.filename, "range.bin", "应使用重定向目标的文件名");
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);
    assert!(
        server
            .requests()
            .iter()
            .any(|request| request.path == "/redirect.bin"),
        "应请求过重定向地址"
    );
    assert!(!harness.destination().join("redirect.bin").exists());

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 7：服务端错误
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_error_fails_task_and_manager_stays_usable() {
    let data = Arc::new(fixture(1024 * 1024));
    let server = TestServer::start(vec![
        ("/error.bin", Route::Status(500)),
        ("/range.bin", Route::file(Arc::clone(&data), true)),
    ])
    .await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/error.bin"),
            harness.destination(),
            Some(2),
            "error.bin",
            "",
        )
        .unwrap();
    let failed = wait_for_status(&harness.manager, &task.id, TaskStatus::Failed).await;

    let error = failed.error.clone().unwrap_or_default();
    assert!(error.contains("500"), "错误信息应包含状态码：{error}");
    assert!(!failed.output_path().exists());
    assert!(!failed.part_path().exists());
    assert_only_database(harness.destination());
    assert_eq!(
        harness.stored(&task.id).map(|task| task.status),
        Some(TaskStatus::Failed),
        "失败状态应已落库"
    );

    // 「界面可继续操作」：失败之后仍能新建并完成新的下载。
    let next = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &next.id, TaskStatus::Completed).await;
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    harness.manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn segment_errors_are_retried_before_task_fails() {
    let data = Arc::new(fixture(1024 * 1024));
    let server = TestServer::start(vec![(
        "/flaky.bin",
        Route::SegmentsFail {
            data: Arc::clone(&data),
        },
    )])
    .await;
    let harness = harness(AppSettings {
        retry_count: 1,
        ..AppSettings::default()
    });

    let task = harness
        .manager
        .add_download(
            &server.uri("/flaky.bin"),
            harness.destination(),
            Some(1),
            "",
            "",
        )
        .unwrap();
    let failed = wait_for_status(&harness.manager, &task.id, TaskStatus::Failed).await;

    let error = failed.error.clone().unwrap_or_default();
    assert!(error.contains("500"), "错误信息应包含状态码：{error}");
    assert!(!failed.output_path().exists());
    let server_errors = server
        .requests()
        .iter()
        .filter(|request| request.status == 500)
        .count();
    assert!(
        server_errors >= 2,
        "分段失败应至少重试一次（服务端共返回 {server_errors} 次 500）"
    );

    harness.manager.shutdown().await;
}

/// 冒烟清单对 `/error.bin` 的描述是「重试后进入失败状态」，但探测阶段的
/// 5xx 目前不会重试：只有分段请求才按 `retry_count` 重试（见
/// [`segment_errors_are_retried_before_task_fails`]）。此处保留期望中的行为，
/// 待实现补上探测重试后去掉 `#[ignore]`。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "探测阶段的 5xx 不重试，与 SMOKE_TEST.md「重试后进入失败」的描述不符"]
async fn probe_errors_are_retried_before_task_fails() {
    let server = TestServer::start(vec![("/error.bin", Route::Status(500))]).await;
    let harness = harness(AppSettings {
        retry_count: 1,
        ..AppSettings::default()
    });

    let task = harness
        .manager
        .add_download(
            &server.uri("/error.bin"),
            harness.destination(),
            Some(1),
            "",
            "",
        )
        .unwrap();
    wait_for_status(&harness.manager, &task.id, TaskStatus::Failed).await;

    let probes = server
        .requests()
        .iter()
        .filter(|request| request.method == "GET")
        .count();
    assert!(probes >= 2, "探测失败应重试一次（实际 {probes} 次探测）");

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 8：SHA-256 正确
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn correct_sha256_completes_and_records_actual_hash() {
    let data = Arc::new(fixture(2 * 1024 * 1024));
    let sha = sha256_hex(&data);
    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(4),
            "",
            &sha,
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;

    assert_eq!(done.error, None);
    assert_eq!(done.expected_sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(done.actual_sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(std::fs::read(done.output_path()).unwrap(), *data);

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 9：SHA-256 错误
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_sha256_fails_without_publishing_final_file() {
    let data = Arc::new(fixture(2 * 1024 * 1024));
    let sha = sha256_hex(&data);
    // 与冒烟清单一致：把 SHA-256 的最后一位改掉。
    let mut wrong = sha.clone();
    let last = wrong.pop().unwrap_or('0');
    wrong.push(if last == '0' { '1' } else { '0' });
    assert_ne!(wrong, sha);

    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(4),
            "",
            &wrong,
        )
        .unwrap();
    let failed = wait_for_status(&harness.manager, &task.id, TaskStatus::Failed).await;

    let error = failed.error.clone().unwrap_or_default();
    assert!(error.contains("SHA-256"), "错误信息应说明校验失败：{error}");
    assert_eq!(failed.actual_sha256.as_deref(), Some(sha.as_str()));
    assert!(!failed.output_path().exists(), "校验失败不得发布最终文件");
    assert!(!failed.part_path().exists(), "校验失败应丢弃临时文件");
    assert_eq!(failed.downloaded, 0, "丢弃的字节不应再计入进度");

    // 下载目录里除数据库外不应留下任何文件。
    assert_only_database(harness.destination());

    assert!(delete_released(&harness.manager, &task.id, false).await);

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 10：文件重名
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn duplicate_filename_does_not_overwrite_existing_file() {
    let data = Arc::new(fixture(1024 * 1024));
    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let first = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let first_done = wait_for_status(&harness.manager, &first.id, TaskStatus::Completed).await;
    assert_eq!(first_done.filename, "range.bin");
    assert_eq!(std::fs::read(first_done.output_path()).unwrap(), *data);

    let second = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let second_done = wait_for_status(&harness.manager, &second.id, TaskStatus::Completed).await;

    assert_ne!(second_done.filename, first_done.filename);
    assert_eq!(second_done.filename, "range (1).bin");
    assert_eq!(std::fs::read(second_done.output_path()).unwrap(), *data);
    // 第一次下载的文件仍在且内容未被覆盖。
    assert!(first_done.output_path().exists());
    assert_eq!(std::fs::read(first_done.output_path()).unwrap(), *data);

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 11：取消任务
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_stops_download_and_task_can_be_deleted() {
    let data = Arc::new(fixture(SLOW_SIZE));
    let gate = Gate::new();
    let server = TestServer::start(vec![("/slow.bin", Route::slow(Arc::clone(&data), gate))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/slow.bin"),
            harness.destination(),
            Some(4),
            "",
            "",
        )
        .unwrap();
    wait_for_progress(&harness.manager, &task.id, 256 * 1024).await;
    harness.manager.cancel(&task.id).unwrap();
    let canceled = wait_for_status(&harness.manager, &task.id, TaskStatus::Canceled).await;

    assert_eq!(canceled.error, None);
    assert!(canceled.downloaded > 0);
    assert!(!canceled.output_path().exists(), "取消后不得发布最终文件");
    assert_eq!(
        harness.stored(&task.id).map(|task| task.status),
        Some(TaskStatus::Canceled),
        "取消状态应已落库"
    );

    assert!(delete_released(&harness.manager, &task.id, false).await);
    assert!(harness.manager.get_task(&task.id).is_none());
    assert!(harness.stored(&task.id).is_none());

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 12：删除记录（保留文件）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_record_only_keeps_downloaded_file() {
    let data = Arc::new(fixture(1024 * 1024));
    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;
    let output = done.output_path();

    assert!(delete_released(&harness.manager, &task.id, false).await);

    assert!(output.exists(), "仅删记录时已完成文件必须保留");
    assert_eq!(std::fs::read(&output).unwrap(), *data);
    assert!(harness.manager.get_task(&task.id).is_none());
    assert!(harness.stored(&task.id).is_none());

    harness.manager.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收项 13：删除文件（记录和文件都删）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_file_removes_record_and_output() {
    let data = Arc::new(fixture(1024 * 1024));
    let server =
        TestServer::start(vec![("/range.bin", Route::file(Arc::clone(&data), true))]).await;
    let harness = harness(AppSettings::default());

    let task = harness
        .manager
        .add_download(
            &server.uri("/range.bin"),
            harness.destination(),
            Some(2),
            "",
            "",
        )
        .unwrap();
    let done = wait_for_status(&harness.manager, &task.id, TaskStatus::Completed).await;
    let output = done.output_path();
    assert!(output.exists());

    assert!(delete_released(&harness.manager, &task.id, true).await);

    assert!(!output.exists(), "删除文件后输出文件必须消失");
    assert!(!done.part_path().exists());
    assert!(harness.manager.get_task(&task.id).is_none());
    assert!(harness.stored(&task.id).is_none());

    harness.manager.shutdown().await;
}

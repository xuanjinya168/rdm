//! 软件内自动检查与静默更新模块（基于 GitHub Releases）。
//!
//! 流程：通过 `HEAD /releases/latest` 获取最新标签（避开 api.github.com 的匿名限流）→
//! 如有新版本则拉取 `SHA256SUMS.txt` 定位 Windows 安装包 → 流式下载并校验 SHA-256 →
//! 静默启动 Inno Setup 安装程序完成覆盖升级并自动重启新版本。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context as _, Result};
use eframe::egui;
use rdm_resolver::ProxyConfig;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::session;

pub const REPO: &str = "xuanjinya168/rdm";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 启动后稍作延迟执行首次静默检查，之后按固定周期检查。
const FIRST_AUTO_CHECK_DELAY: Duration = Duration::from_secs(8);
const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub installer_url: String,
    pub installer_name: String,
    pub expected_sha256: String,
}

#[derive(Debug, Clone, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_at: String,
    },
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Ready {
        info: ReleaseInfo,
        installer: PathBuf,
    },
    Failed(String),
}

impl UpdateStatus {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. })
    }

    pub fn has_new_version(&self) -> bool {
        matches!(self, Self::Available(_) | Self::Ready { .. })
    }
}

pub struct Updater {
    status: Arc<Mutex<UpdateStatus>>,
    next_auto_check: Instant,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            status: Arc::default(),
            next_auto_check: Instant::now() + FIRST_AUTO_CHECK_DELAY,
        }
    }
}

impl Updater {
    pub fn status(&self) -> UpdateStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn has_new_version(&self) -> bool {
        self.status().has_new_version()
    }

    fn set(status: &Arc<Mutex<UpdateStatus>>, ctx: &egui::Context, new: UpdateStatus) {
        if let Ok(mut s) = status.lock() {
            *s = new;
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// 若已到达下次自动检查时间且开关开启，则在后台静默检查更新。
    pub fn tick_auto_check(&mut self, enabled: bool, proxy: ProxyConfig, ctx: &egui::Context) {
        if !enabled || Instant::now() < self.next_auto_check {
            return;
        }
        self.next_auto_check = Instant::now() + AUTO_CHECK_INTERVAL;
        if matches!(
            self.status(),
            UpdateStatus::Idle | UpdateStatus::UpToDate { .. }
        ) {
            self.check(proxy, ctx, true);
        }
    }

    /// 向 GitHub Releases 查询最新版本；`silent = true` 时忽略网络错误以免打扰用户。
    pub fn check(&self, proxy: ProxyConfig, ctx: &egui::Context, silent: bool) {
        if self.status().is_busy() {
            return;
        }
        let status = Arc::clone(&self.status);
        let ctx = ctx.clone();
        let prev = self.status();
        Self::set(&status, &ctx, UpdateStatus::Checking);
        session::runtime().spawn(async move {
            let new = match fetch_latest(&proxy).await {
                Ok(Some(info)) => {
                    log::info!("发现新版本 v{}（当前 v{CURRENT_VERSION}）", info.version);
                    UpdateStatus::Available(info)
                }
                Ok(None) => UpdateStatus::UpToDate {
                    checked_at: local_hhmm(),
                },
                Err(error) => {
                    log::warn!("检查更新失败：{error:#}");
                    if silent {
                        prev
                    } else {
                        UpdateStatus::Failed(format!("检查更新失败：{error:#}"))
                    }
                }
            };
            Self::set(&status, &ctx, new);
        });
    }

    /// 流式下载安装包并校验 SHA-256。
    pub fn download(&self, proxy: ProxyConfig, ctx: &egui::Context, info: ReleaseInfo) {
        if self.status().is_busy() {
            return;
        }
        let status = Arc::clone(&self.status);
        let ctx = ctx.clone();
        Self::set(
            &status,
            &ctx,
            UpdateStatus::Downloading {
                info: info.clone(),
                downloaded: 0,
                total: None,
            },
        );
        session::runtime().spawn(async move {
            let new = match download_and_verify(&proxy, &info, &status, &ctx).await {
                Ok(installer) => {
                    log::info!("新版本安装包已下载并校验：{}", installer.display());
                    UpdateStatus::Ready { info, installer }
                }
                Err(error) => {
                    log::warn!("下载更新失败：{error:#}");
                    UpdateStatus::Failed(format!("下载更新失败：{error:#}"))
                }
            };
            Self::set(&status, &ctx, new);
        });
    }
}

fn build_http_client(proxy: &ProxyConfig, follow_redirects: bool) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("RDM/{CURRENT_VERSION}"))
        .connect_timeout(Duration::from_secs(15));
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if proxy.is_active() {
        match reqwest::Proxy::all(&proxy.url) {
            Ok(mut p) => {
                if !proxy.username.is_empty() {
                    p = p.basic_auth(&proxy.username, &proxy.password);
                }
                builder = builder.proxy(p);
            }
            Err(error) => log::warn!("检查更新忽略无效代理 {:?}: {error}", proxy.url),
        }
    }
    builder.build().context("创建 HTTP 客户端失败")
}

async fn fetch_latest(proxy: &ProxyConfig) -> Result<Option<ReleaseInfo>> {
    let no_redirect = build_http_client(proxy, false)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let latest_url = format!("https://github.com/{REPO}/releases/latest?_t={ts}");
    let resp = tokio::time::timeout(
        Duration::from_secs(20),
        no_redirect
            .head(&latest_url)
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .send(),
    )
    .await
    .context("连接 GitHub 超时")??;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_redirection() {
        bail!("GitHub 返回异常状态码 {}", resp.status());
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| anyhow!("GitHub 重定向缺少 Location 头"))?;
    let Some(tag) = parse_tag_from_location(location) else {
        return Ok(None);
    };

    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, CURRENT_VERSION) {
        return Ok(None);
    }

    let client = build_http_client(proxy, true)?;
    let sums_url = format!("https://github.com/{REPO}/releases/download/{tag}/SHA256SUMS.txt");
    let sums_resp = tokio::time::timeout(Duration::from_secs(20), client.get(&sums_url).send())
        .await
        .context("获取 SHA256SUMS.txt 超时")??;
    if sums_resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("新版本 v{version} 缺少 SHA256SUMS.txt 校验文件");
    }
    let sums = sums_resp
        .error_for_status()
        .context("下载 SHA256SUMS.txt 失败")?
        .text()
        .await
        .context("读取 SHA256SUMS.txt 失败")?;

    let (installer_name, expected_sha256) =
        find_asset_in_sha256sums(&sums, "-windows-x64-setup.exe").ok_or_else(|| {
            anyhow!("新版本 v{version} 未提供 Windows 安装包，请打开更新说明手动下载")
        })?;

    Ok(Some(ReleaseInfo {
        version,
        html_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
        installer_url: format!(
            "https://github.com/{REPO}/releases/download/{tag}/{installer_name}"
        ),
        installer_name,
        expected_sha256,
    }))
}

async fn download_and_verify(
    proxy: &ProxyConfig,
    info: &ReleaseInfo,
    status: &Arc<Mutex<UpdateStatus>>,
    ctx: &egui::Context,
) -> Result<PathBuf> {
    let client = build_http_client(proxy, true)?;
    let dir = std::env::temp_dir().join("rdm-update");
    tokio::fs::create_dir_all(&dir)
        .await
        .context("创建更新临时目录失败")?;
    let final_path = dir.join(&info.installer_name);
    let part_path = dir.join(format!("{}.part", info.installer_name));

    let mut resp = client
        .get(&info.installer_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .context("下载安装包失败")?;
    let total = resp.content_length();
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .context("创建临时文件失败")?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_report = Instant::now();

    loop {
        let chunk = tokio::time::timeout(Duration::from_secs(30), resp.chunk())
            .await
            .context("下载超时（30 秒无数据）")?
            .context("下载中断")?;
        let Some(chunk) = chunk else { break };
        hasher.update(&chunk);
        file.write_all(&chunk).await.context("写入临时文件失败")?;
        downloaded += chunk.len() as u64;
        if last_report.elapsed() >= Duration::from_millis(150) {
            last_report = Instant::now();
            Updater::set(
                status,
                ctx,
                UpdateStatus::Downloading {
                    info: info.clone(),
                    downloaded,
                    total,
                },
            );
        }
    }
    file.flush().await.ok();
    drop(file);

    if let Some(t) = total {
        if t != downloaded {
            let _ = tokio::fs::remove_file(&part_path).await;
            bail!("下载不完整（{downloaded}/{t} 字节）");
        }
    }
    let actual = hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(&info.expected_sha256) {
        let _ = tokio::fs::remove_file(&part_path).await;
        bail!("安装包校验失败（SHA-256 不匹配），已丢弃");
    }

    let _ = tokio::fs::remove_file(&final_path).await;
    tokio::fs::rename(&part_path, &final_path)
        .await
        .context("保存安装包失败")?;
    Ok(final_path)
}

/// 静默启动 Inno Setup 安装程序完成覆盖升级并自动重新拉起新版本。
pub fn launch_installer(installer: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: isize,
                op: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> isize;
        }
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let op = wide("open".as_ref());
        let file = wide(installer.as_os_str());
        let args = "/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS";
        let params = wide(args.as_ref());
        const SW_SHOWNORMAL: i32 = 1;
        let rc = unsafe {
            ShellExecuteW(
                0,
                op.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc <= 32 {
            bail!("启动安装程序失败（错误码 {rc}）");
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = installer;
        bail!("仅支持 Windows 自动更新")
    }
}

/// 判断当前可执行文件是否位于标准安装目录（`%LOCALAPPDATA%\Programs\RDM` 或 `Program Files`）。
pub fn is_installed_copy() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy().to_lowercase();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let user_dir = PathBuf::from(local)
            .join("Programs")
            .join("RDM")
            .to_string_lossy()
            .to_lowercase();
        if exe.starts_with(&user_dir) {
            return true;
        }
    }
    ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .any(|dir| exe.starts_with(&dir.to_lowercase()))
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = url;
    }
}

fn local_hhmm() -> String {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe {
            GetLocalTime(&mut st);
        }
        format!("{:02}:{:02}", st.hour, st.minute)
    }
    #[cfg(not(target_os = "windows"))]
    {
        "刚刚".to_string()
    }
}

fn parse_tag_from_location(location: &str) -> Option<String> {
    let rest = location.split_once("/releases/tag/")?.1;
    let tag = rest.split(['?', '#', '/']).next().unwrap_or("").trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

fn find_asset_in_sha256sums(text: &str, suffix: &str) -> Option<(String, String)> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let valid_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (valid_hash && name.ends_with(suffix)).then(|| (name.to_string(), hash.to_string()))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_newer(candidate: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    }
    let (mut a, mut b) = (parts(candidate), parts(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("0.3.2", "0.3.1"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.3.1", "0.3.1"));
        assert!(!is_newer("0.3.0", "0.3.1"));
        assert!(!is_newer("0.3.1-beta", "0.3.1"));
    }

    #[test]
    fn sums_parsing() {
        let h = "a".repeat(64);
        let text = format!("{h}  rdm-v0.3.2-windows-x64-setup.exe\n{h} *rdm-portable.zip\n");
        assert_eq!(
            find_asset_in_sha256sums(&text, "-windows-x64-setup.exe"),
            Some(("rdm-v0.3.2-windows-x64-setup.exe".into(), h.clone()))
        );
        assert_eq!(
            find_asset_in_sha256sums(&text, ".zip"),
            Some(("rdm-portable.zip".into(), h))
        );
        assert_eq!(find_asset_in_sha256sums(&text, ".msi"), None);
    }

    #[test]
    fn redirect_tag_parsing() {
        assert_eq!(
            parse_tag_from_location("https://github.com/xuanjinya168/rdm/releases/tag/v0.3.2"),
            Some("v0.3.2".into())
        );
        assert_eq!(
            parse_tag_from_location("/xuanjinya168/rdm/releases/tag/v1.0.0?foo=1"),
            Some("v1.0.0".into())
        );
        assert_eq!(
            parse_tag_from_location("https://github.com/xuanjinya168/rdm/releases"),
            None
        );
    }
}

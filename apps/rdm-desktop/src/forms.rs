use rdm_domain::config::AppSettings;
use rdm_domain::validation::{is_http_url, is_valid_windows_filename, normalize_sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadForm {
    pub url: String,
    pub destination: String,
    pub connections: u32,
    pub filename: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsForm {
    pub download_dir: String,
    pub max_active_downloads: i64,
    pub default_connections: i64,
    pub retry_count: i64,
    pub speed_limit_bytes: i64,
    pub clipboard_monitoring: bool,
    pub minimize_to_tray: bool,
    pub hls_transcode: bool,
    pub theme: String,
    pub proxy_enabled: bool,
    pub proxy_url: String,
    pub proxy_username: String,
    pub proxy_password: String,
}

pub fn validate_download_form(
    url: &str,
    destination: &str,
    filename: &str,
    connections: u32,
    sha256: &str,
) -> Result<DownloadForm, String> {
    let url = url.trim().to_string();
    let destination = destination.trim().to_string();
    let filename = filename.trim().to_string();

    if !is_http_url(&url) {
        return Err("请输入有效的 HTTP 或 HTTPS 地址。".into());
    }
    if destination.is_empty() {
        return Err("请选择保存目录。".into());
    }
    if !filename.is_empty() && !is_valid_windows_filename(&filename) {
        return Err("文件名不符合 Windows 命名规则。".into());
    }
    let checksum = normalize_sha256(sha256).map_err(|_| "SHA-256 必须是 64 位十六进制字符。")?;

    Ok(DownloadForm {
        url,
        destination,
        connections,
        filename,
        sha256: checksum.unwrap_or_default(),
    })
}

pub fn validate_settings_form(
    download_dir: &str,
    max_active: i64,
    connections: i64,
    retry: i64,
    speed_kb: i64,
    clipboard: bool,
    tray: bool,
    hls_transcode: bool,
    theme: &str,
    proxy_enabled: bool,
    proxy_url: &str,
    proxy_username: &str,
    proxy_password: &str,
) -> Result<AppSettings, String> {
    let download_dir = download_dir.trim().to_string();
    let proxy_url = proxy_url.trim().to_string();

    if download_dir.is_empty() {
        return Err("请选择默认下载目录。".into());
    }
    if proxy_enabled && proxy_url.is_empty() {
        return Err("已启用代理，请填写代理地址。".into());
    }
    if !proxy_url.is_empty()
        && !proxy_url.to_ascii_lowercase().starts_with("http://")
        && !proxy_url.to_ascii_lowercase().starts_with("https://")
        && !proxy_url.to_ascii_lowercase().starts_with("socks5://")
        && !proxy_url.to_ascii_lowercase().starts_with("socks5h://")
    {
        return Err("代理地址需以 http://、https:// 或 socks5:// 开头。".into());
    }

    Ok(AppSettings {
        download_dir,
        max_active_downloads: max_active,
        default_connections: connections,
        retry_count: retry,
        speed_limit_bytes: speed_kb * 1024,
        clipboard_monitoring: clipboard,
        minimize_to_tray: tray,
        hls_transcode,
        theme: theme.to_string(),
        proxy_enabled,
        proxy_url,
        proxy_username: proxy_username.trim().to_string(),
        proxy_password: proxy_password.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_form_normalizes_a_valid_request() {
        let form = validate_download_form(
            " https://example.com/archive.zip ",
            " C:\\Downloads ",
            " archive.zip ",
            8,
            "",
        )
        .unwrap();
        assert_eq!(
            form,
            DownloadForm {
                url: "https://example.com/archive.zip".into(),
                destination: "C:\\Downloads".into(),
                connections: 8,
                filename: "archive.zip".into(),
                sha256: String::new(),
            }
        );
    }

    #[test]
    fn download_form_rejects_unsupported_urls_and_reserved_names() {
        assert!(validate_download_form(
            "ftp://example.com/a",
            "C:\\Downloads",
            "a.zip",
            8,
            ""
        )
        .unwrap_err()
        .contains("HTTP"));
        assert!(validate_download_form(
            "https://example.com/a",
            "C:\\Downloads",
            "NUL.txt",
            8,
            ""
        )
        .unwrap_err()
        .contains("Windows"));
    }

    #[test]
    fn download_form_normalizes_sha256() {
        let checksum = "AB".repeat(32);
        let form = validate_download_form(
            "https://example.com/a",
            "C:\\Downloads",
            "a.zip",
            8,
            &checksum,
        )
        .unwrap();
        assert_eq!(form.sha256, checksum.to_lowercase());
        assert!(validate_download_form(
            "https://example.com/a",
            "C:\\Downloads",
            "a.zip",
            8,
            "abc"
        )
        .unwrap_err()
        .contains("64"));
    }

    #[test]
    fn settings_form_maps_units() {
        let settings = validate_settings_form(
            " C:\\Downloads ",
            3,
            8,
            4,
            1024,
            true,
            false,
            false,
            "dark",
            false,
            "",
            "",
            "",
        )
        .unwrap();
        assert_eq!(settings.download_dir, "C:\\Downloads");
        assert_eq!(settings.speed_limit_bytes, 1024 * 1024);
        assert!(!settings.minimize_to_tray);
    }

    #[test]
    fn settings_form_requires_proxy_url_when_enabled() {
        assert!(validate_settings_form(
            "C:\\Downloads",
            3,
            8,
            4,
            0,
            true,
            true,
            false,
            "dark",
            true,
            "",
            "",
            "",
        )
        .unwrap_err()
        .contains("代理地址"));
    }

    #[test]
    fn settings_form_accepts_http_and_socks_proxies() {
        assert!(validate_settings_form(
            "C:\\Downloads",
            3,
            8,
            4,
            0,
            true,
            true,
            false,
            "dark",
            true,
            "http://127.0.0.1:7890",
            "",
            "",
        )
        .is_ok());
        assert!(validate_settings_form(
            "C:\\Downloads",
            3,
            8,
            4,
            0,
            true,
            true,
            false,
            "dark",
            true,
            "socks5://127.0.0.1:1080",
            "",
            "",
        )
        .is_ok());
        assert!(validate_settings_form(
            "C:\\Downloads",
            3,
            8,
            4,
            0,
            true,
            true,
            false,
            "dark",
            true,
            "ftp://127.0.0.1",
            "",
            "",
        )
        .unwrap_err()
        .to_ascii_lowercase()
        .contains("http"));
    }
}

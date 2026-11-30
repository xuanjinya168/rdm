//! 浏览器扩展与桌面端之间的本地 HTTP 桥（仅监听 127.0.0.1）。

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rdm_domain::validation::is_http_url;
use serde::{Deserialize, Serialize};

use crate::service::AppService;

pub const BRIDGE_PORT: u16 = 43721;
const MAX_CANDIDATES: usize = 100;
const MAX_URL_LEN: usize = 4096;
const MAX_FILENAME_LEN: usize = 255;
const MAX_SHORT_FIELD_LEN: usize = 32;
const MAX_PAGE_TITLE_LEN: usize = 200;

pub trait HostSink: Send + Sync {
    fn show_main_window(&self);
    fn emit_external_download(&self, payload: ExternalDownload);
    fn emit_sniffed_media(&self, payload: SniffedMedia);
    fn emit_launch(&self, url: Option<String>);
}

#[derive(Debug, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub destination: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub connections: Option<u32>,
    #[serde(default)]
    #[allow(dead_code)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExternalDownload {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referrer: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCandidatesRequest {
    #[serde(default)]
    pub candidates: Vec<MediaCandidateInput>,
    #[serde(default)]
    pub page_title: Option<String>,
    #[serde(default)]
    pub page_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCandidateInput {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub ext: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub page_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SniffedMedia {
    pub candidates: Vec<SniffedCandidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SniffedCandidate {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ext: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LaunchRequest {
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

#[derive(Debug, Serialize)]
struct AcceptedResponse {
    status: &'static str,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

pub async fn serve(service: Arc<AppService>) {
    let router = Router::new()
        .route("/health", get(health))
        .route("/launch", post(launch_handler).options(no_content))
        .route(
            "/downloads",
            post(create_download_handler).options(no_content),
        )
        .route(
            "/media-candidates",
            post(create_media_candidates_handler).options(no_content),
        )
        .layer(middleware::from_fn(cors_layer))
        .with_state(service);

    let addr = SocketAddr::from(([127, 0, 0, 1], BRIDGE_PORT));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!("Failed to bind browser bridge on {addr}: {error}");
            return;
        }
    };
    tracing::info!("RDM browser bridge listening on http://{addr}");
    if let Err(error) = axum::serve(listener, router).await {
        tracing::error!("Browser bridge stopped: {error}");
    }
}

fn validate_request(req: &DownloadRequest) -> Result<ExternalDownload, ErrorResponse> {
    let url = req.url.trim().to_string();
    if url.is_empty() {
        return Err(ErrorResponse {
            error: "缺少 url。".to_string(),
        });
    }
    if !is_http_url(&url) {
        return Err(ErrorResponse {
            error: "url 必须是合法的 http/https 链接。".to_string(),
        });
    }
    let filename = req
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    Ok(ExternalDownload {
        url,
        filename,
        referrer: clean_http_url(&req.referrer),
    })
}

fn clean_field(s: &Option<String>, max: usize) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.chars().count() <= max)
        .map(str::to_string)
}

fn clean_http_url(s: &Option<String>) -> Option<String> {
    let value = s.as_deref()?.trim();
    if value.is_empty() || value.len() > MAX_URL_LEN || !is_http_url(value) {
        return None;
    }
    Some(value.to_string())
}

fn validate_media_candidates(req: &MediaCandidatesRequest) -> Result<SniffedMedia, ErrorResponse> {
    let mut candidates = Vec::new();
    let page_url = clean_http_url(&req.page_url);
    for c in &req.candidates {
        if candidates.len() >= MAX_CANDIDATES {
            break;
        }
        let url = c.url.trim().to_string();
        if url.is_empty() || url.len() > MAX_URL_LEN || !is_http_url(&url) {
            continue;
        }
        candidates.push(SniffedCandidate {
            url,
            filename: clean_field(&c.filename, MAX_FILENAME_LEN),
            kind: clean_field(&c.kind, MAX_SHORT_FIELD_LEN),
            ext: clean_field(&c.ext, MAX_SHORT_FIELD_LEN),
            width: c.width,
            height: c.height,
            duration: c.duration,
            bytes: c.bytes,
            page_url: clean_http_url(&c.page_url).or_else(|| page_url.clone()),
        });
    }

    if candidates.is_empty() {
        return Err(ErrorResponse {
            error: "没有有效的媒体候选。".to_string(),
        });
    }

    let page_title = req
        .page_title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.chars().take(MAX_PAGE_TITLE_LEN).collect::<String>());

    Ok(SniffedMedia {
        candidates,
        page_title,
        page_url,
    })
}

async fn health() -> impl IntoResponse {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn launch_handler(
    State(service): State<Arc<AppService>>,
    Json(req): Json<LaunchRequest>,
) -> Response {
    service.events.emit_launch(req.url.filter(|url| is_http_url(url)));
    (
        StatusCode::ACCEPTED,
        Json(AcceptedResponse {
            status: "accepted",
        }),
    )
        .into_response()
}

async fn create_download_handler(
    State(service): State<Arc<AppService>>,
    Json(req): Json<DownloadRequest>,
) -> Response {
    match validate_request(&req) {
        Ok(payload) => {
            service.events.emit_external_download(payload);
            (
                StatusCode::ACCEPTED,
                Json(AcceptedResponse {
                    status: "accepted; awaiting user confirmation",
                }),
            )
                .into_response()
        }
        Err(body) => (StatusCode::BAD_REQUEST, Json(body)).into_response(),
    }
}

async fn create_media_candidates_handler(
    State(service): State<Arc<AppService>>,
    Json(req): Json<MediaCandidatesRequest>,
) -> Response {
    match validate_media_candidates(&req) {
        Ok(payload) => {
            service.events.emit_sniffed_media(payload);
            (
                StatusCode::ACCEPTED,
                Json(AcceptedResponse {
                    status: "accepted; awaiting user confirmation",
                }),
            )
                .into_response()
        }
        Err(body) => (StatusCode::BAD_REQUEST, Json(body)).into_response(),
    }
}

async fn no_content() -> StatusCode {
    StatusCode::NO_CONTENT
}

fn is_extension_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://")
        || origin.starts_with("moz-extension://")
        || origin.starts_with("safari-web-extension://")
}

async fn cors_layer(req: Request, next: Next) -> Response {
    let origin = req
        .headers()
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    if let Some(ref o) = origin {
        if !is_extension_origin(o) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }

    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    if let Some(o) = origin {
        if let Ok(value) = HeaderValue::from_str(&o) {
            headers.insert(
                HeaderName::from_static("access-control-allow-origin"),
                value,
            );
            headers.insert(HeaderName::from_static("vary"), HeaderValue::from_static("Origin"));
        }
    }
    headers.insert(
        HeaderName::from_static("access-control-allow-headers"),
        HeaderValue::from_static("Content-Type"),
    );
    headers.insert(
        HeaderName::from_static("access-control-allow-methods"),
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(url: &str) -> DownloadRequest {
        DownloadRequest {
            url: url.to_string(),
            filename: None,
            referrer: None,
            destination: None,
            connections: None,
            sha256: None,
        }
    }

    #[test]
    fn validate_accepts_http_url() {
        let payload = validate_request(&req("https://example.com/file.zip")).unwrap();
        assert_eq!(payload.url, "https://example.com/file.zip");
        assert!(payload.filename.is_none());
    }

    #[test]
    fn validate_preserves_valid_referrer() {
        let mut request = req("https://cdn.example.com/video/index.m3u8");
        request.referrer = Some("https://jable.tv/videos/example/".to_string());
        let payload = validate_request(&request).unwrap();
        assert_eq!(
            payload.referrer.as_deref(),
            Some("https://jable.tv/videos/example/")
        );
    }

    #[test]
    fn validate_preserves_filename() {
        let request = DownloadRequest {
            url: "https://example.com/video.mp4".to_string(),
            filename: Some("  movie.mp4  ".to_string()),
            referrer: None,
            destination: None,
            connections: None,
            sha256: None,
        };
        let payload = validate_request(&request).unwrap();
        assert_eq!(payload.filename.as_deref(), Some("movie.mp4"));
    }

    #[test]
    fn validate_drops_blank_filename() {
        let request = DownloadRequest {
            url: "https://example.com/x.bin".to_string(),
            filename: Some("   ".to_string()),
            referrer: None,
            destination: None,
            connections: None,
            sha256: None,
        };
        let payload = validate_request(&request).unwrap();
        assert!(payload.filename.is_none());
    }

    #[test]
    fn validate_rejects_missing_url() {
        assert!(!validate_request(&req("   ")).unwrap_err().error.is_empty());
    }

    #[test]
    fn validate_rejects_non_http_url() {
        assert!(validate_request(&req("ftp://example.com/x")).is_err());
        assert!(validate_request(&req("not a url")).is_err());
    }

    #[test]
    fn external_download_serializes() {
        let payload = ExternalDownload {
            url: "https://example.com/a".to_string(),
            filename: Some("a.zip".to_string()),
            referrer: Some("https://example.com/page".to_string()),
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["url"], "https://example.com/a");
        assert_eq!(json["filename"], "a.zip");
    }

    fn candidate(url: &str) -> MediaCandidateInput {
        MediaCandidateInput {
            url: url.to_string(),
            filename: None,
            kind: None,
            ext: None,
            width: None,
            height: None,
            duration: None,
            bytes: None,
            page_url: None,
        }
    }

    fn candidates_req(urls: &[&str]) -> MediaCandidatesRequest {
        MediaCandidatesRequest {
            candidates: urls.iter().map(|u| candidate(u)).collect(),
            page_title: None,
            page_url: None,
        }
    }

    #[test]
    fn media_candidates_keeps_only_http_urls() {
        let req = candidates_req(&[
            "https://example.com/a.mp4",
            "ftp://example.com/b.mp4",
            "blob:https://example.com/c",
            "   ",
            "http://example.com/d.jpg",
        ]);
        let payload = validate_media_candidates(&req).unwrap();
        let urls: Vec<_> = payload.candidates.iter().map(|c| c.url.as_str()).collect();
        assert_eq!(urls, ["https://example.com/a.mp4", "http://example.com/d.jpg"]);
    }

    #[test]
    fn media_candidates_rejects_when_all_invalid() {
        assert!(validate_media_candidates(&candidates_req(&["javascript:void(0)"])).is_err());
        assert!(validate_media_candidates(&candidates_req(&[])).is_err());
    }

    #[test]
    fn media_candidates_caps_count_at_max() {
        let urls: Vec<String> = (0..150).map(|i| format!("https://x.com/{i}.mp4")).collect();
        let req = MediaCandidatesRequest {
            candidates: urls.iter().map(|u| candidate(u)).collect(),
            page_title: None,
            page_url: None,
        };
        assert_eq!(validate_media_candidates(&req).unwrap().candidates.len(), MAX_CANDIDATES);
    }

    #[test]
    fn extension_origin_recognized_web_origin_rejected() {
        assert!(is_extension_origin("chrome-extension://abcdefghijklmnop"));
        assert!(!is_extension_origin("https://evil.com"));
        assert!(!is_extension_origin("http://127.0.0.1:43721"));
    }
}

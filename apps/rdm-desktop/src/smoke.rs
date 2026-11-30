//! 仅在 `RDM_SMOKE_CONTROL=1` 时开启的本机控制面，替代原来的 Tauri CDP invoke。

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rdm_domain::config::AppSettings;
use serde::Deserialize;

use crate::service::AppService;

pub const SMOKE_PORT: u16 = 43722;

#[derive(Debug, Deserialize)]
struct AddBody {
    url: String,
    #[serde(default)]
    destination: Option<String>,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    connections: Option<u32>,
    #[serde(default)]
    referrer: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeleteBody {
    #[serde(default)]
    delete_file: bool,
}

#[derive(Debug, Deserialize)]
struct CloseAddBody {
    #[serde(default)]
    confirm: bool,
}

pub async fn serve(service: Arc<AppService>) {
    let router = Router::new()
        .route("/health", get(health))
        .route("/tasks", get(list_tasks))
        .route("/downloads", post(add_download))
        .route("/tasks/:id/start", post(start_task))
        .route("/tasks/:id/pause", post(pause_task))
        .route("/tasks/:id/cancel", post(cancel_task))
        .route("/tasks/:id/delete", post(delete_task))
        .route("/settings", get(get_settings).put(save_settings))
        .route("/ui", get(ui_state))
        .route("/ui/close-add", post(close_add))
        .with_state(service);

    let addr = SocketAddr::from(([127, 0, 0, 1], SMOKE_PORT));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!("Failed to bind smoke control on {addr}: {error}");
            return;
        }
    };
    tracing::info!("RDM smoke control listening on http://{addr}");
    if let Err(error) = axum::serve(listener, router).await {
        tracing::error!("Smoke control stopped: {error}");
    }
}

async fn health(State(service): State<Arc<AppService>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "ui": service.ui_snapshot(),
    }))
}

async fn list_tasks(State(service): State<Arc<AppService>>) -> impl IntoResponse {
    Json(service.manager.all_tasks())
}

async fn add_download(
    State(service): State<Arc<AppService>>,
    Json(body): Json<AddBody>,
) -> Response {
    match service.add_download(
        &body.url,
        body.destination.as_deref(),
        body.connections,
        body.filename.as_deref().unwrap_or(""),
        body.sha256.as_deref().unwrap_or(""),
        body.referrer.as_deref().unwrap_or(""),
    ) {
        Ok(task) => {
            service.update_ui(|ui| {
                ui.add_open = false;
                ui.add_url.clear();
            });
            (StatusCode::CREATED, Json(task)).into_response()
        }
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn start_task(State(service): State<Arc<AppService>>, Path(id): Path<String>) -> Response {
    map_unit(service.manager.start(&id))
}

async fn pause_task(State(service): State<Arc<AppService>>, Path(id): Path<String>) -> Response {
    map_unit(service.manager.pause(&id))
}

async fn cancel_task(State(service): State<Arc<AppService>>, Path(id): Path<String>) -> Response {
    map_unit(service.manager.cancel(&id))
}

async fn delete_task(
    State(service): State<Arc<AppService>>,
    Path(id): Path<String>,
    Json(body): Json<DeleteBody>,
) -> Response {
    match service.manager.delete(&id, body.delete_file) {
        Ok(deleted) => (StatusCode::OK, Json(serde_json::json!({ "deleted": deleted }))).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn get_settings(State(service): State<Arc<AppService>>) -> impl IntoResponse {
    Json(service.settings())
}

async fn save_settings(
    State(service): State<Arc<AppService>>,
    Json(settings): Json<AppSettings>,
) -> Response {
    match service.save_settings(settings) {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn ui_state(State(service): State<Arc<AppService>>) -> impl IntoResponse {
    Json(service.ui_snapshot())
}

async fn close_add(
    State(service): State<Arc<AppService>>,
    Json(_body): Json<CloseAddBody>,
) -> impl IntoResponse {
    service.update_ui(|ui| {
        ui.add_open = false;
        ui.add_url.clear();
        ui.add_filename.clear();
        ui.add_referrer.clear();
    });
    StatusCode::NO_CONTENT
}

fn map_unit(result: Result<(), rdm_service::ServiceError>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

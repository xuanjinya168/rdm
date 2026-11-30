//! RDM 桌面应用：GPUI 界面 + Tokio 下载内核。

pub mod bridge;
pub mod events;
pub mod format;
pub mod forms;
pub mod host;
pub mod runtime;
pub mod service;
pub mod smoke;
pub mod tasks;
pub mod ui;

use std::sync::Arc;

use anyhow::Context;
use gpui_kit::*;
use rdm_domain::validation::is_http_url;
use tracing_subscriber::EnvFilter;

use crate::host::ffmpeg::locate_ffmpeg;
use crate::host::single_instance::{handoff_to_running_instance, InstanceGuard};
use crate::runtime::Runtime;
use crate::service::AppService;
use crate::ui::root::RootView;
use crate::ui::theme::apply_theme;

/// 组装运行时、下载管理器和 GPUI 窗口。
pub fn run() -> anyhow::Result<()> {
    let launch_url = first_http_url(std::env::args());
    let instance = match InstanceGuard::acquire() {
        Some(guard) => guard,
        None => {
            handoff_to_running_instance(launch_url.as_deref());
            return Ok(());
        }
    };

    init_logging()?;

    let runtime = Arc::new(Runtime::new());
    let ffmpeg = locate_ffmpeg();
    let service = runtime.block_on(async {
        AppService::start(runtime.clone(), ffmpeg, launch_url.clone()).await
    })?;

    let service_for_bridge = service.clone();
    runtime.spawn(async move {
        crate::bridge::serve(service_for_bridge).await;
    });

    if std::env::var_os("RDM_SMOKE_CONTROL").is_some() {
        let service_for_smoke = service.clone();
        runtime.spawn(async move {
            crate::smoke::serve(service_for_smoke).await;
        });
    }

    let host_service = service.clone();
    host::tray::spawn(host_service.clone());
    host::clipboard::spawn(host_service);

    let window_service = service.clone();
    gpui_kit::application().run(move |cx| {
        let _instance = instance;
        gpui_kit::init(cx);
        apply_theme(&window_service.settings().theme, cx);

        let bounds = Bounds::centered(None, size(px(1040.0), px(680.0)), cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("RDM".into()),
                    appears_transparent: false,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(720.0), px(480.0))),
                ..Default::default()
            },
            cx,
            move |window, cx| cx.new(|cx| RootView::new(window_service, window, cx)),
        )
        .expect("failed to open the RDM window");
    });
    Ok(())
}

fn init_logging() -> anyhow::Result<()> {
    let log_dir = rdm_domain::config::app_data_dir().join("logs");
    std::fs::create_dir_all(&log_dir).context("create log directory")?;
    let file_appender = tracing_appender::rolling::never(&log_dir, "rdm.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
    // Keep the guard alive for the process lifetime.
    std::mem::forget(guard);

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_writer(non_blocking)
        .with_ansi(false)
        .init();
    tracing::info!("RDM desktop starting");
    Ok(())
}

fn first_http_url(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().find(|arg| is_http_url(arg))
}

/// 供单测与启动共用的 URL 提取。
pub fn take_first_http_url(args: &[String]) -> Option<String> {
    first_http_url(args.iter().cloned())
}

#[cfg(test)]
mod tests {
    use super::take_first_http_url;

    #[test]
    fn finds_first_http_argument() {
        let args = [
            "rdm-desktop".into(),
            "--flag".into(),
            "https://example.com/a.zip".into(),
            "http://127.0.0.1/b".into(),
        ];
        assert_eq!(
            take_first_http_url(&args).as_deref(),
            Some("https://example.com/a.zip")
        );
    }
}

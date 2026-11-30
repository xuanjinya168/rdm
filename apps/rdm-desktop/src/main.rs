//! RDM 桌面应用。界面由 eframe / egui 绘制，下载、解析和浏览器桥都在本进程内。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod events;
mod format;
mod forms;
mod icons;
mod session;
mod shell;
mod tasks;
mod theme;
mod updater;
mod views;
mod widgets;
mod window;

use std::sync::Arc;

use eframe::egui;
use rdm_domain::validation::is_http_url;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let launch_url = std::env::args().skip(1).find(|arg| is_http_url(arg));
    if !shell::acquire_single_instance() {
        if !shell::handoff_to_running(launch_url.as_deref()) {
            log::error!("RDM 已在运行，但没有连上本地桥（127.0.0.1:43721）。");
            std::process::exit(1);
        }
        return;
    }

    let session = match session::bootstrap(launch_url) {
        Ok(session) => session,
        Err(error) => {
            log::error!("RDM 启动失败：{error}");
            std::process::exit(1);
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window::MAIN_WINDOW_TITLE)
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size([1060.0, 680.0])
            .with_min_inner_size([860.0, 540.0])
            .with_icon(Arc::new(theme::build_app_icon())),
        centered: true,
        persist_window: false,
        ..Default::default()
    };

    let result = eframe::run_native(
        window::MAIN_WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(app::RdmApp::new(cc, session)))),
    );
    if let Err(error) = &result {
        log::error!("eframe 异常退出：{error}");
    }
    window::hard_exit(if result.is_ok() { 0 } else { 1 })
}

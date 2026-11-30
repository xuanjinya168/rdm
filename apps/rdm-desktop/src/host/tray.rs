use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::events::AppEvent;
use crate::service::AppService;

pub fn spawn(service: Arc<AppService>) {
    service.runtime.spawn_blocking(move || {
        if let Err(error) = run(service) {
            tracing::error!("Tray icon failed: {error:#}");
        }
    });
}

fn run(service: Arc<AppService>) -> anyhow::Result<()> {
    let show = MenuItem::new("显示主窗口", true, None);
    let new_download = MenuItem::new("新建下载", true, None);
    let quit = MenuItem::new("退出", true, None);
    let menu = Menu::with_items(&[&show, &new_download, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .with_tooltip("RDM 下载管理器")
        .with_menu(Box::new(menu));
    if let Some(icon) = load_icon() {
        builder = builder.with_icon(icon);
    }
    let _tray = builder.build()?;

    let show_id = show.id().clone();
    let new_id = new_download.id().clone();
    let quit_id = quit.id().clone();

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    loop {
        if let Ok(event) = menu_rx.try_recv() {
            if event.id == show_id {
                service.events.emit(AppEvent::ShowWindow);
            } else if event.id == new_id {
                service.events.emit(AppEvent::ShowWindow);
                service.events.emit(AppEvent::NewDownload);
            } else if event.id == quit_id {
                service.events.emit(AppEvent::Quit);
            }
        }
        if let Ok(TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }) = tray_rx.try_recv()
        {
            service.events.emit(AppEvent::ShowWindow);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
}

fn load_icon() -> Option<tray_icon::Icon> {
    // A 16x16 teal square so the tray has a visible mark without shipping PNG assets.
    let mut rgba = vec![0_u8; 16 * 16 * 4];
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.copy_from_slice(&[15, 118, 110, 255]);
    }
    tray_icon::Icon::from_rgba(rgba, 16, 16).ok()
}

use std::sync::Arc;
use std::time::Duration;

use arboard::Clipboard;
use rdm_domain::validation::is_http_url;

use crate::events::AppEvent;
use crate::service::AppService;

pub fn spawn(service: Arc<AppService>) {
    service.runtime.spawn(async move {
        let mut last = String::new();
        let mut clipboard = Clipboard::new().ok();
        loop {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            if !service.settings().clipboard_monitoring {
                continue;
            }
            let Some(board) = clipboard.as_mut() else {
                clipboard = Clipboard::new().ok();
                continue;
            };
            let Ok(text) = board.get_text() else {
                continue;
            };
            let text = text.trim().to_string();
            if text.is_empty() || text == last || !is_http_url(&text) {
                continue;
            }
            last = text.clone();
            service.events.emit(AppEvent::OpenAdd {
                url: text,
                filename: None,
                referrer: None,
            });
        }
    });
}

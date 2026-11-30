use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use rdm_domain::DownloadTask;

use crate::bridge::{ExternalDownload, SniffedMedia};

/// 进程内事件，替代原来的 Tauri emit。
#[derive(Debug, Clone)]
pub enum AppEvent {
    TaskUpdate { task: DownloadTask, speed: f64 },
    OpenAdd { url: String, filename: Option<String>, referrer: Option<String> },
    NewDownload,
    SniffedMedia(SniffedMedia),
    ShowWindow,
    Quit,
}

#[derive(Clone)]
pub struct EventBus {
    tx: Sender<AppEvent>,
    rx: Arc<Mutex<Receiver<AppEvent>>>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx: Arc::new(Mutex::new(rx)),
        }
    }

    pub fn emit(&self, event: AppEvent) {
        let _ = self.tx.send(event);
    }

    pub fn drain(&self) -> Vec<AppEvent> {
        let rx = self.rx.lock().expect("event bus lock");
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn emit_external_download(&self, payload: ExternalDownload) {
        crate::bridge::HostSink::emit_external_download(self, payload);
    }

    pub fn emit_sniffed_media(&self, payload: SniffedMedia) {
        crate::bridge::HostSink::emit_sniffed_media(self, payload);
    }

    pub fn emit_launch(&self, url: Option<String>) {
        crate::bridge::HostSink::emit_launch(self, url);
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::bridge::HostSink for EventBus {
    fn show_main_window(&self) {
        self.emit(AppEvent::ShowWindow);
    }

    fn emit_external_download(&self, payload: ExternalDownload) {
        self.emit(AppEvent::ShowWindow);
        self.emit(AppEvent::OpenAdd {
            url: payload.url,
            filename: payload.filename,
            referrer: payload.referrer,
        });
    }

    fn emit_sniffed_media(&self, payload: SniffedMedia) {
        self.emit(AppEvent::ShowWindow);
        self.emit(AppEvent::SniffedMedia(payload));
    }

    fn emit_launch(&self, url: Option<String>) {
        self.emit(AppEvent::ShowWindow);
        match url.filter(|value| !value.is_empty()) {
            Some(url) => self.emit(AppEvent::OpenAdd {
                url,
                filename: None,
                referrer: None,
            }),
            None => self.emit(AppEvent::NewDownload),
        }
    }
}

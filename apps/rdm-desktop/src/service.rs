use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use rdm_domain::config::{AppSettings, SettingsStore};
use rdm_domain::DownloadTask;
use rdm_http::ProviderRegistry;
use rdm_resolver::{ProxyConfig, ResolvedPost, ResolverRegistry};
use rdm_service::DownloadManager;
use rdm_storage::DownloadDatabase;
use serde::Serialize;

use crate::events::{AppEvent, EventBus};
use crate::runtime::Runtime;

#[derive(Debug, Clone, Serialize)]
pub struct UiSnapshot {
    pub add_open: bool,
    pub add_url: String,
    pub add_filename: String,
    pub add_referrer: String,
    pub theme: String,
    pub page: String,
    pub version: &'static str,
}

impl UiSnapshot {
    fn new(settings: &AppSettings, launch_url: Option<&str>) -> Self {
        Self {
            add_open: launch_url.is_some(),
            add_url: launch_url.unwrap_or("").to_string(),
            add_filename: String::new(),
            add_referrer: String::new(),
            theme: settings.theme.clone(),
            page: "downloads".into(),
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

/// UI、扩展桥、托盘和冒烟控制面共用的应用服务。
#[derive(Clone)]
pub struct AppService {
    pub manager: DownloadManager,
    pub settings_store: SettingsStore,
    pub runtime: Arc<Runtime>,
    pub events: EventBus,
    resolvers: Arc<Mutex<Arc<ResolverRegistry>>>,
    force_quit: Arc<AtomicBool>,
    ui: Arc<Mutex<UiSnapshot>>,
}

impl AppService {
    pub async fn start(
        runtime: Arc<Runtime>,
        ffmpeg: Option<PathBuf>,
        launch_url: Option<String>,
    ) -> anyhow::Result<Self> {
        let database = Arc::new(DownloadDatabase::open(None).context("open download database")?);
        let settings_store = SettingsStore::new(None);
        let settings = settings_store.load();
        let manager = DownloadManager::new(
            database,
            settings.clone(),
            Arc::new(ProviderRegistry::default()),
        )
        .map(|manager| manager.with_ffmpeg(ffmpeg))
        .context("start download manager")?;

        let events = EventBus::new();
        let listener_events = events.clone();
        manager.add_listener(Arc::new(move |task, speed| {
            listener_events.emit(AppEvent::TaskUpdate { task, speed });
        }));

        let resolvers = ResolverRegistry::new(proxy_from_settings(&settings))
            .context("create media resolvers")?;

        if let Some(url) = launch_url.as_deref() {
            events.emit(AppEvent::OpenAdd {
                url: url.to_string(),
                filename: None,
                referrer: None,
            });
        }

        Ok(Self {
            manager,
            settings_store,
            runtime,
            events,
            resolvers: Arc::new(Mutex::new(Arc::new(resolvers))),
            force_quit: Arc::new(AtomicBool::new(false)),
            ui: Arc::new(Mutex::new(UiSnapshot::new(&settings, launch_url.as_deref()))),
        })
    }

    pub fn settings(&self) -> AppSettings {
        self.manager.settings()
    }

    pub fn save_settings(&self, settings: AppSettings) -> anyhow::Result<AppSettings> {
        let old_proxy = proxy_from_settings(&self.manager.settings());
        let validated = self
            .settings_store
            .save(&settings)
            .context("persist settings")?;
        self.manager.update_settings(validated.clone());
        if proxy_from_settings(&validated) != old_proxy {
            self.rebuild_resolvers(&validated);
        }
        self.update_ui(|ui| ui.theme = validated.theme.clone());
        Ok(validated)
    }

    pub fn add_download(
        &self,
        url: &str,
        destination: Option<&str>,
        connections: Option<u32>,
        filename: &str,
        sha256: &str,
        referrer: &str,
    ) -> anyhow::Result<DownloadTask> {
        let destination = destination
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(self.manager.settings().download_dir));
        self.manager
            .add_download_with_referrer(
                url,
                destination.as_path(),
                connections,
                filename,
                sha256,
                referrer,
            )
            .map_err(|error| anyhow::anyhow!(error.to_string()))
    }

    pub fn reveal_task(&self, id: &str) -> anyhow::Result<()> {
        crate::host::opener::reveal_task(&self.manager, id)
    }

    pub async fn resolve_media(&self, url: &str) -> anyhow::Result<ResolvedPost> {
        let resolvers = self.resolvers.lock().expect("resolver lock").clone();
        resolvers
            .resolve(url.trim())
            .await
            .map_err(|error| anyhow::anyhow!(error.to_string()))
    }

    pub fn request_quit(&self) {
        if self.force_quit.swap(true, Ordering::SeqCst) {
            return;
        }
        let manager = self.manager.clone();
        self.runtime.spawn(async move {
            tracing::info!("Shutting down: persisting in-flight downloads");
            manager.shutdown().await;
            std::process::exit(0);
        });
    }

    pub fn should_minimize_to_tray(&self) -> bool {
        self.manager.settings().minimize_to_tray && !self.force_quit.load(Ordering::SeqCst)
    }

    pub fn ui_snapshot(&self) -> UiSnapshot {
        self.ui.lock().expect("ui snapshot lock").clone()
    }

    pub fn update_ui(&self, update: impl FnOnce(&mut UiSnapshot)) {
        let mut ui = self.ui.lock().expect("ui snapshot lock");
        update(&mut ui);
    }

    pub fn pick_directory(&self, current: &str) -> Option<String> {
        let current = current.to_string();
        self.runtime
            .block_on(self.runtime.spawn_blocking(move || {
                rfd::FileDialog::new()
                    .set_directory(Path::new(&current))
                    .pick_folder()
                    .map(|path| path.to_string_lossy().into_owned())
            }))
            .ok()
            .flatten()
    }

    fn rebuild_resolvers(&self, settings: &AppSettings) {
        match ResolverRegistry::new(proxy_from_settings(settings)) {
            Ok(registry) => {
                *self.resolvers.lock().expect("resolver lock") = Arc::new(registry);
            }
            Err(error) => tracing::error!("Failed to rebuild media resolvers: {error}"),
        }
    }
}

pub fn proxy_from_settings(settings: &AppSettings) -> ProxyConfig {
    if settings.proxy_enabled {
        ProxyConfig {
            url: settings.proxy_url.clone(),
            username: settings.proxy_username.clone(),
            password: settings.proxy_password.clone(),
        }
    } else {
        ProxyConfig::default()
    }
}

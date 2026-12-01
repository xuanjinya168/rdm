//! RDM 主应用状态机：事件消费、剪贴板监控、无边框壳与快捷键分发。

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Pos2, Rect, Stroke,
    StrokeKind, Vec2,
};
use rdm_bridge::{BridgeCommand, SniffedCandidate, SniffedMedia};
use rdm_domain::config::{AppSettings, SettingsStore};
use rdm_domain::validation::is_http_url;
use rdm_domain::{DownloadTask, TaskStatus};
use rdm_resolver::{ResolvedPost, ResolverRegistry};
use rdm_service::{DownloadManager, MediaToolsStatus};

use crate::events::AppEvent;
use crate::forms::{validate_download, validate_settings, DownloadForm, SettingsForm};
use crate::session::{self, wake_ui, RepaintHandle, Session};
use crate::shell;
use crate::tasks::{can_delete, matches_filter, merge_task_snapshots, TaskFilter};
use crate::theme::{apply_theme, configure_fonts, ThemeMode, ThemePalette};
use crate::updater::{self, Updater};
use crate::window;

pub const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

pub const CONNECTIONS: [u32; 8] = [1, 2, 4, 8, 12, 16, 24, 32];
pub const ACTIVE_LIMITS: [i64; 9] = [1, 2, 3, 4, 5, 8, 10, 15, 20];
pub const RETRIES: [i64; 9] = [0, 1, 2, 3, 4, 5, 8, 10, 20];
pub const SPEEDS_KB: [i64; 9] = [0, 512, 1024, 2048, 5120, 10240, 20480, 51200, 102400];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Downloads,
    Media,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsSection {
    Downloads,
    Network,
    Appearance,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MessageKind {
    Info,
    Error,
    Success,
}

#[derive(Clone)]
pub struct ToastState {
    pub message: String,
    pub kind: MessageKind,
    pub created_at: Instant,
}

pub struct MediaState {
    pub url: String,
    pub save_dir: String,
    pub loading: bool,
    pub inflight: Option<String>,
    pub message: String,
    pub kind: MessageKind,
    pub post: Option<ResolvedPost>,
    pub queued: HashSet<usize>,
}

impl MediaState {
    pub fn new(download_dir: String) -> Self {
        Self {
            url: String::new(),
            save_dir: download_dir,
            loading: false,
            inflight: None,
            message: String::new(),
            kind: MessageKind::Info,
            post: None,
            queued: HashSet::new(),
        }
    }
}

pub struct SniffedUi {
    pub title: Option<String>,
    pub page_url: Option<String>,
    pub save_dir: String,
    pub items: Vec<SniffedCandidate>,
    pub selected: HashSet<usize>,
    pub queued: HashSet<usize>,
    pub message: String,
}

pub struct AddDialogState {
    pub url: String,
    pub destination: String,
    pub filename: String,
    pub connections: u32,
    pub sha256: String,
    pub referrer: String,
    pub error: String,
    pub focus_url: bool,
}

pub struct DeleteDialogState {
    pub targets: Vec<DownloadTask>,
    pub with_files: bool,
}

/// 同一时刻仅允许展示一个模态确认窗，从类型层面避免遮罩叠层与互斥漏判。
pub enum ActiveModal {
    Add(AddDialogState),
    Sniffed(SniffedUi),
    Detail(String),
    Delete(DeleteDialogState),
}

pub struct SettingsDraft {
    pub section: SettingsSection,
    pub download_dir: String,
    pub max_active: i64,
    pub connections: i64,
    pub retry: i64,
    pub speed_kb: i64,
    pub clipboard: bool,
    pub tray: bool,
    pub hls_transcode: bool,
    pub auto_check_update: bool,
    pub theme: ThemeMode,
    pub proxy_enabled: bool,
    pub proxy_url: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub show_proxy_pass: bool,
    pub error: String,
}

impl SettingsDraft {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            section: SettingsSection::Downloads,
            download_dir: settings.download_dir.clone(),
            max_active: settings.max_active_downloads,
            connections: settings.default_connections,
            retry: settings.retry_count,
            speed_kb: settings.speed_limit_bytes / 1024,
            clipboard: settings.clipboard_monitoring,
            tray: settings.minimize_to_tray,
            hls_transcode: settings.hls_transcode,
            auto_check_update: settings.auto_check_update,
            theme: ThemeMode::from_setting(&settings.theme),
            proxy_enabled: settings.proxy_enabled,
            proxy_url: settings.proxy_url.clone(),
            proxy_username: settings.proxy_username.clone(),
            proxy_password: settings.proxy_password.clone(),
            show_proxy_pass: false,
            error: String::new(),
        }
    }

    /// 组合“当前草稿中的非代理参数 + 已生效的代理参数”，用于即改即存。
    fn non_proxy_form(&self, current: &AppSettings) -> SettingsForm {
        SettingsForm {
            download_dir: self.download_dir.clone(),
            max_active: self.max_active,
            connections: self.connections,
            retry: self.retry,
            speed_kb: self.speed_kb,
            clipboard: self.clipboard,
            tray: self.tray,
            hls_transcode: self.hls_transcode,
            auto_check_update: self.auto_check_update,
            theme: self.theme.as_str().to_string(),
            proxy_enabled: current.proxy_enabled,
            proxy_url: current.proxy_url.clone(),
            proxy_username: current.proxy_username.clone(),
            proxy_password: current.proxy_password.clone(),
        }
    }

    /// 组合“已生效的非代理参数 + 当前草稿中的代理参数”，用于显式应用网络代理。
    fn proxy_form(&self, current: &AppSettings) -> SettingsForm {
        SettingsForm {
            download_dir: current.download_dir.clone(),
            max_active: current.max_active_downloads,
            connections: current.default_connections,
            retry: current.retry_count,
            speed_kb: current.speed_limit_bytes / 1024,
            clipboard: current.clipboard_monitoring,
            tray: current.minimize_to_tray,
            hls_transcode: current.hls_transcode,
            auto_check_update: current.auto_check_update,
            theme: current.theme.clone(),
            proxy_enabled: self.proxy_enabled,
            proxy_url: self.proxy_url.clone(),
            proxy_username: self.proxy_username.clone(),
            proxy_password: self.proxy_password.clone(),
        }
    }

    fn sync_proxy_from(&mut self, settings: &AppSettings) {
        self.proxy_enabled = settings.proxy_enabled;
        self.proxy_url = settings.proxy_url.clone();
        self.proxy_username = settings.proxy_username.clone();
        self.proxy_password = settings.proxy_password.clone();
    }
}

pub struct RdmApp {
    pub manager: DownloadManager,
    pub settings_store: SettingsStore,
    pub settings: AppSettings,
    pub theme_mode: ThemeMode,
    pub resolvers: Arc<Mutex<Arc<ResolverRegistry>>>,
    pub event_tx: Sender<AppEvent>,
    pub event_rx: Receiver<AppEvent>,
    pub repaint: RepaintHandle,
    pub tray_installed: bool,

    pub tasks: Vec<DownloadTask>,
    pub speeds: HashMap<String, f64>,
    pub page: Page,
    pub filter: TaskFilter,
    pub task_search: String,
    pub focused: Option<String>,
    pub selected: HashSet<String>,

    pub quick_url: String,
    pub pending_clipboard: Option<String>,
    pub pending_bridge: VecDeque<BridgeCommand>,

    pub media: MediaState,
    pub modal: Option<ActiveModal>,
    pub settings_draft: SettingsDraft,
    pub proxy_dirty: bool,
    pub updater: Updater,

    pub toast: Option<ToastState>,
    pub window_hidden_to_tray: bool,
    pub quitting: bool,
    pub really_quit: bool,
    pub last_clip_poll: Instant,
    pub last_clipboard: String,
}

impl RdmApp {
    pub fn new(cc: &eframe::CreationContext<'_>, session: Session) -> Self {
        configure_fonts(&cc.egui_ctx);
        let theme_mode = ThemeMode::from_setting(&session.settings.theme);
        apply_theme(&cc.egui_ctx, ThemePalette::from_mode(theme_mode));
        let _ = session.repaint.set(cc.egui_ctx.clone());
        let tray_installed =
            shell::install_tray(session.event_tx.clone(), Arc::clone(&session.repaint));

        let tasks = session.manager.all_tasks();
        let settings_draft = SettingsDraft::from_settings(&session.settings);
        let media = MediaState::new(session.settings.download_dir.clone());
        let launch_url = session.launch_url;
        // UX-02：启动时先记录当前剪贴板内容，避免把启动前已存在的旧链接误抓出来。
        let initial_clipboard = read_clipboard_text().unwrap_or_default();

        let mut app = Self {
            manager: session.manager,
            settings_store: session.settings_store,
            settings: session.settings,
            theme_mode,
            resolvers: session.resolvers,
            event_tx: session.event_tx,
            event_rx: session.event_rx,
            repaint: session.repaint,
            tray_installed,
            tasks,
            speeds: HashMap::new(),
            page: Page::Downloads,
            filter: TaskFilter::All,
            task_search: String::new(),
            focused: None,
            selected: HashSet::new(),
            quick_url: String::new(),
            pending_clipboard: None,
            pending_bridge: VecDeque::new(),
            media,
            modal: None,
            settings_draft,
            proxy_dirty: false,
            updater: Updater::default(),
            toast: None,
            window_hidden_to_tray: false,
            quitting: false,
            really_quit: false,
            last_clip_poll: Instant::now(),
            last_clipboard: initial_clipboard,
        };

        if let Some(url) = launch_url {
            app.open_add(&url, "", "");
        }
        app
    }

    pub fn show_toast(&mut self, kind: MessageKind, message: impl Into<String>) {
        self.toast = Some(ToastState {
            message: message.into(),
            kind,
            created_at: Instant::now(),
        });
    }

    pub fn toast_info(&mut self, message: impl Into<String>) {
        self.show_toast(MessageKind::Info, message);
    }

    pub fn toast_success(&mut self, message: impl Into<String>) {
        self.show_toast(MessageKind::Success, message);
    }

    pub fn toast_error(&mut self, message: impl Into<String>) {
        self.show_toast(MessageKind::Error, message);
    }

    pub fn active_summary(&self) -> (usize, f64) {
        let mut count = 0usize;
        let mut speed = 0.0_f64;
        for task in &self.tasks {
            if task.status.is_active() {
                count += 1;
                speed += self.speeds.get(&task.id).copied().unwrap_or(0.0);
            }
        }
        (count, speed)
    }

    pub fn open_add(&mut self, url: &str, filename: &str, referrer: &str) {
        let mut connections = self.settings.default_connections.clamp(1, 32) as u32;
        if !CONNECTIONS.contains(&connections) {
            connections = 8;
        }
        self.page = Page::Downloads;
        self.modal = Some(ActiveModal::Add(AddDialogState {
            url: url.to_string(),
            destination: self.settings.download_dir.clone(),
            filename: filename.to_string(),
            connections,
            sha256: String::new(),
            referrer: referrer.to_string(),
            error: String::new(),
            focus_url: true,
        }));
    }

    pub fn open_detail(&mut self, task_id: String) {
        self.modal = Some(ActiveModal::Detail(task_id));
    }

    /// UX-08：快速添加一步直下（使用默认目录与连接数）；需要自定义参数时走「新建…」(Ctrl+N)。
    pub fn quick_add(&mut self) {
        let url = self.quick_url.trim().to_string();
        if !is_http_url(&url) {
            self.toast_error("请输入有效的 HTTP 或 HTTPS 地址。");
            return;
        }
        let dest = self.settings.download_dir.clone();
        match self.enqueue_to(&url, "", "", &dest) {
            Ok(()) => {
                self.quick_url.clear();
                if self.pending_clipboard.as_deref() == Some(url.as_str()) {
                    self.pending_clipboard = None;
                }
                if matches!(self.filter, TaskFilter::Completed | TaskFilter::Other) {
                    self.filter = TaskFilter::All;
                }
                self.toast_success("已直接开始下载");
            }
            Err(error) => self.toast_error(format!("添加失败：{error}")),
        }
    }

    pub fn close_modal(&mut self) {
        self.modal = None;
        self.pop_next_bridge_prompt();
    }

    /// UX-09：依次弹出排队中的浏览器扩展请求，避免覆盖用户正在操作的弹窗。
    pub fn pop_next_bridge_prompt(&mut self) {
        if self.modal.is_some() {
            return;
        }
        while let Some(cmd) = self.pending_bridge.pop_front() {
            match cmd {
                BridgeCommand::ExternalDownload(download) => {
                    self.open_add(
                        &download.url,
                        download.filename.as_deref().unwrap_or(""),
                        download.referrer.as_deref().unwrap_or(""),
                    );
                    return;
                }
                BridgeCommand::SniffedMedia(media) => {
                    self.open_sniffed(media);
                    return;
                }
                BridgeCommand::Activate => {}
            }
        }
    }

    fn open_sniffed(&mut self, media: SniffedMedia) {
        let selected = media
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, item)| downloadable(item))
            .map(|(index, _)| index)
            .collect();
        self.modal = Some(ActiveModal::Sniffed(SniffedUi {
            title: media.page_title,
            page_url: media.page_url,
            save_dir: self.settings.download_dir.clone(),
            items: media.candidates,
            selected,
            queued: HashSet::new(),
            message: String::new(),
        }));
        self.page = Page::Downloads;
    }

    pub fn submit_add(&mut self) {
        let Some(ActiveModal::Add(dialog)) = self.modal.as_ref() else {
            return;
        };
        let form = DownloadForm {
            url: dialog.url.clone(),
            destination: dialog.destination.clone(),
            filename: dialog.filename.clone(),
            connections: dialog.connections,
            sha256: dialog.sha256.clone(),
        };
        let referrer = dialog.referrer.clone();
        let value = match validate_download(&form) {
            Ok(value) => value,
            Err(error) => {
                if let Some(ActiveModal::Add(dialog)) = self.modal.as_mut() {
                    dialog.error = error;
                }
                return;
            }
        };
        match self.manager.add_download_with_referrer(
            &value.url,
            Path::new(&value.destination),
            Some(value.connections),
            &value.filename,
            &value.sha256,
            &referrer,
        ) {
            Ok(task) => {
                self.upsert(task);
                self.modal = None;
                if matches!(self.filter, TaskFilter::Completed | TaskFilter::Other) {
                    self.filter = TaskFilter::All;
                }
                self.toast_success("已添加到下载队列");
                self.pop_next_bridge_prompt();
            }
            Err(error) => {
                if let Some(ActiveModal::Add(dialog)) = self.modal.as_mut() {
                    dialog.error = error.to_string();
                }
            }
        }
    }

    pub fn upsert(&mut self, task: DownloadTask) {
        if let Some(slot) = self.tasks.iter_mut().find(|item| item.id == task.id) {
            *slot = task;
        } else {
            self.tasks.push(task);
        }
    }

    pub fn has_url(&self, url: &str) -> bool {
        let trimmed = url.trim();
        !trimmed.is_empty() && self.tasks.iter().any(|task| task.url.trim() == trimmed)
    }

    pub fn enqueue_to(
        &mut self,
        url: &str,
        filename: &str,
        referrer: &str,
        destination: &str,
    ) -> Result<(), String> {
        let dir = destination.trim();
        let dest = if dir.is_empty() {
            Path::new(&self.settings.download_dir)
        } else {
            Path::new(dir)
        };
        let task = self
            .manager
            .add_download_with_referrer(url, dest, None, filename, "", referrer)
            .map_err(|error| error.to_string())?;
        self.upsert(task);
        Ok(())
    }

    pub fn visible_indices(&self) -> Vec<usize> {
        let needle = self.task_search.trim().to_lowercase();
        let mut tasks: Vec<_> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, task)| matches_filter(task, self.filter))
            .filter(|(_, task)| {
                if needle.is_empty() {
                    return true;
                }
                display_name(task).to_lowercase().contains(&needle)
                    || task.url.to_lowercase().contains(&needle)
            })
            .map(|(index, _)| index)
            .collect();
        tasks.sort_by(|&a, &b| {
            self.tasks[b]
                .created_at
                .total_cmp(&self.tasks[a].created_at)
        });
        tasks
    }

    /// UX-03：切换筛选或搜索后仅保留当前可见任务的选择态，杜绝误删隐藏任务。
    pub fn prune_hidden_selection(&mut self) {
        let visible_ids: HashSet<String> = self
            .visible_indices()
            .into_iter()
            .map(|i| self.tasks[i].id.clone())
            .collect();
        self.selected.retain(|id| visible_ids.contains(id));
        if self
            .focused
            .as_ref()
            .is_some_and(|id| !visible_ids.contains(id))
        {
            self.focused = None;
        }
    }

    pub fn clear_completed(&mut self) {
        let completed_ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|task| task.status == TaskStatus::Completed)
            .map(|task| task.id.clone())
            .collect();
        if completed_ids.is_empty() {
            self.toast_info("当前没有可清理的已完成记录");
            return;
        }
        let mut removed = HashSet::new();
        for id in completed_ids {
            if matches!(self.manager.delete(&id, false), Ok(true)) {
                removed.insert(id);
            }
        }
        self.tasks.retain(|task| !removed.contains(&task.id));
        self.selected.retain(|id| !removed.contains(id));
        if self.focused.as_ref().is_some_and(|id| removed.contains(id)) {
            self.focused = None;
        }
        if matches!(&self.modal, Some(ActiveModal::Detail(id)) if removed.contains(id)) {
            self.modal = None;
        }
        self.toast_success(format!(
            "已清理 {} 条已完成记录（保留本地文件）",
            removed.len()
        ));
    }

    pub fn focused_task(&self) -> Option<DownloadTask> {
        let id = self.focused.as_ref()?;
        self.tasks.iter().find(|task| &task.id == id).cloned()
    }

    pub fn selected_tasks(&self) -> Vec<DownloadTask> {
        self.tasks
            .iter()
            .filter(|task| self.selected.contains(&task.id))
            .cloned()
            .collect()
    }

    pub fn targets(&self, can: fn(&DownloadTask) -> bool) -> Vec<String> {
        let visible_ids: HashSet<String> = self
            .visible_indices()
            .into_iter()
            .map(|i| self.tasks[i].id.clone())
            .collect();
        let pool = if self.selected.is_empty() {
            self.focused_task().into_iter().collect::<Vec<_>>()
        } else {
            self.selected_tasks()
        };
        pool.into_iter()
            .filter(|task| visible_ids.contains(&task.id))
            .filter(can)
            .map(|task| task.id)
            .collect()
    }

    pub fn run_targets(
        &mut self,
        can: fn(&DownloadTask) -> bool,
        op: impl Fn(&DownloadManager, &str) -> Result<(), String>,
    ) {
        let ids = self.targets(can);
        if ids.is_empty() {
            return;
        }
        let mut failed = 0;
        for id in ids {
            if op(&self.manager, &id).is_err() {
                failed += 1;
            }
        }
        if failed > 0 {
            self.toast_error(format!("{failed} 个任务操作失败。"));
        }
    }

    pub fn request_delete(&mut self, tasks: Vec<DownloadTask>) {
        let deletable: Vec<_> = tasks.into_iter().filter(can_delete).collect();
        if deletable.is_empty() {
            self.toast_error("请先暂停或取消任务再删除。");
            return;
        }
        self.modal = Some(ActiveModal::Delete(DeleteDialogState {
            targets: deletable,
            with_files: false,
        }));
    }

    pub fn confirm_delete(&mut self, with_file: bool) {
        let targets = match self.modal.take() {
            Some(ActiveModal::Delete(state)) => state.targets,
            other => {
                self.modal = other;
                return;
            }
        };
        let mut removed = HashSet::new();
        let mut errors = Vec::new();
        for task in targets {
            match self.manager.delete(&task.id, with_file) {
                Ok(true) => {
                    removed.insert(task.id);
                }
                Ok(false) => errors.push(format!("{} 仍在进行中", display_name(&task))),
                Err(err) => errors.push(err.to_string()),
            }
        }
        self.tasks.retain(|task| !removed.contains(&task.id));
        self.selected.retain(|id| !removed.contains(id));
        if self.focused.as_ref().is_some_and(|id| removed.contains(id)) {
            self.focused = None;
        }
        if let Some(first) = errors.first() {
            self.toast_error(format!("{} 个任务删除失败。{first}", errors.len()));
        } else if !removed.is_empty() {
            self.toast_success(if with_file {
                "已删除任务及本地文件"
            } else {
                "已删除任务记录"
            });
        }
        self.pop_next_bridge_prompt();
    }

    /// UX-04：切回设置页保留未应用的代理草稿，不再静默重置。
    pub fn open_settings_page(&mut self) {
        self.page = Page::Settings;
    }

    pub fn toggle_theme_now(&mut self, ctx: &egui::Context) {
        let next = self.theme_mode.toggled();
        self.theme_mode = next;
        self.settings_draft.theme = next;
        apply_theme(ctx, ThemePalette::from_mode(next));

        let mut updated = self.settings.clone();
        updated.theme = next.as_str().to_string();
        let _ = self.persist_settings(ctx, &updated);
    }

    /// UX-04：下载参数、开关和主题改动即刻落盘，不受未提交代理草稿阻塞。
    pub fn save_instant_settings(&mut self, ctx: &egui::Context) {
        let form = self.settings_draft.non_proxy_form(&self.settings);
        let draft = match validate_settings(&form) {
            Ok(draft) => draft,
            Err(error) => {
                self.settings_draft.error = error;
                return;
            }
        };
        match self.persist_settings(ctx, &draft) {
            Ok(()) => {
                self.settings_draft.error.clear();
                self.toast_success("设置已自动保存");
            }
            Err(error) => self.settings_draft.error = error,
        }
    }

    /// UX-04：切换代理开关（关闭立即生效；开启时代理地址有效则立即生效，否则提示填写地址）。
    pub fn toggle_proxy_enabled(&mut self, ctx: &egui::Context) {
        if !self.settings_draft.proxy_enabled {
            let mut updated = self.settings.clone();
            updated.proxy_enabled = false;
            match self.persist_settings(ctx, &updated) {
                Ok(()) => {
                    self.settings_draft.error.clear();
                    self.refresh_proxy_dirty();
                    self.toast_success("代理已关闭");
                }
                Err(error) => self.settings_draft.error = error,
            }
        } else if self.settings_draft.proxy_url.trim().is_empty() {
            self.proxy_dirty = true;
            self.settings_draft.error = "请先填写代理地址，再点击「应用代理配置」。".to_string();
        } else {
            self.apply_proxy_settings(ctx);
        }
    }

    /// UX-04：校验并应用网络代理表单（代理地址、用户名、密码与开关）。
    pub fn apply_proxy_settings(&mut self, ctx: &egui::Context) {
        let form = self.settings_draft.proxy_form(&self.settings);
        let draft = match validate_settings(&form) {
            Ok(draft) => draft,
            Err(error) => {
                self.settings_draft.error = error;
                self.proxy_dirty = true;
                return;
            }
        };
        match self.persist_settings(ctx, &draft) {
            Ok(()) => {
                self.settings_draft.sync_proxy_from(&self.settings);
                self.proxy_dirty = false;
                self.settings_draft.error.clear();
                self.toast_success("代理配置已应用");
            }
            Err(error) => self.settings_draft.error = error,
        }
    }

    pub fn reset_proxy_draft(&mut self) {
        self.settings_draft.sync_proxy_from(&self.settings);
        self.settings_draft.error.clear();
        self.proxy_dirty = false;
        self.toast_success("已还原代理草稿");
    }

    pub fn refresh_proxy_dirty(&mut self) {
        self.proxy_dirty = self.settings_draft.proxy_enabled != self.settings.proxy_enabled
            || self.settings_draft.proxy_url.trim() != self.settings.proxy_url.trim()
            || self.settings_draft.proxy_username.trim() != self.settings.proxy_username.trim()
            || self.settings_draft.proxy_password != self.settings.proxy_password;
    }

    /// 将校验通过的设置持久化到磁盘，并同步给管理器、媒体解析器与界面主题。
    fn persist_settings(
        &mut self,
        ctx: &egui::Context,
        candidate: &AppSettings,
    ) -> Result<(), String> {
        let old_dir = self.settings.download_dir.clone();
        let old_proxy = self.settings.proxy_config();
        let saved = self
            .settings_store
            .save(candidate)
            .map_err(|error| error.to_string())?;
        self.manager.update_settings(saved.clone());
        if saved.proxy_config() != old_proxy {
            self.rebuild_resolvers(&saved);
        }
        self.theme_mode = ThemeMode::from_setting(&saved.theme);
        apply_theme(ctx, ThemePalette::from_mode(self.theme_mode));
        if self.media.save_dir == old_dir {
            self.media.save_dir = saved.download_dir.clone();
        }
        self.settings = saved;
        Ok(())
    }

    fn lock_resolvers(&self) -> MutexGuard<'_, Arc<ResolverRegistry>> {
        self.resolvers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn rebuild_resolvers(&self, saved: &AppSettings) {
        match ResolverRegistry::new(saved.proxy_config()) {
            Ok(registry) => *self.lock_resolvers() = Arc::new(registry),
            Err(error) => log::error!("Failed to rebuild media resolvers: {error}"),
        }
    }

    pub fn resolve_media(&mut self) {
        let url = self.media.url.trim().to_string();
        if !is_http_url(&url) {
            self.media.message = "请输入有效的网页或媒体地址。".to_string();
            self.media.kind = MessageKind::Error;
            return;
        }
        self.media.loading = true;
        self.media.inflight = Some(url.clone());
        self.media.message = "正在解析链接…".to_string();
        self.media.kind = MessageKind::Info;
        self.media.post = None;
        self.media.queued.clear();
        let resolvers = Arc::clone(&self.resolvers);
        let tx = self.event_tx.clone();
        let repaint = Arc::clone(&self.repaint);
        std::thread::spawn(move || {
            let result = session::runtime().block_on(async {
                let registry = resolvers
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                registry
                    .resolve(&url)
                    .await
                    .map_err(|error| error.to_string())
            });
            let _ = tx.send(AppEvent::MediaResolved { url, result });
            wake_ui(&repaint);
        });
    }

    pub fn download_sniffed(&mut self) {
        let Some(ActiveModal::Sniffed(state)) = self.modal.as_ref() else {
            return;
        };
        let save_dir = state.save_dir.clone();
        let fallback_referrer = state.page_url.clone();
        let targets: Vec<(usize, SniffedCandidate)> = state
            .selected
            .iter()
            .copied()
            .filter(|index| !state.queued.contains(index))
            .filter_map(|index| state.items.get(index).cloned().map(|item| (index, item)))
            .collect();
        let mut ok = 0;
        let mut failed = 0;
        for (index, item) in targets {
            if !downloadable(&item) {
                continue;
            }
            let referrer = item
                .page_url
                .clone()
                .or_else(|| fallback_referrer.clone())
                .unwrap_or_default();
            let filename = item.filename.clone().unwrap_or_default();
            match self.enqueue_to(&item.url, &filename, &referrer, &save_dir) {
                Ok(()) => {
                    if let Some(ActiveModal::Sniffed(state)) = self.modal.as_mut() {
                        state.queued.insert(index);
                        state.selected.remove(&index);
                    }
                    ok += 1;
                }
                Err(_) => failed += 1,
            }
        }
        if ok > 0 && failed == 0 {
            self.modal = None;
            self.page = Page::Downloads;
            if matches!(self.filter, TaskFilter::Completed | TaskFilter::Other) {
                self.filter = TaskFilter::All;
            }
            self.toast_success(format!("已将 {ok} 项加入下载中心"));
            self.pop_next_bridge_prompt();
        } else if let Some(ActiveModal::Sniffed(state)) = self.modal.as_mut() {
            state.message = if failed == 0 {
                format!("已将 {ok} 项加入下载中心。")
            } else {
                format!("已加入 {ok} 项，失败 {failed} 项。")
            };
        }
    }

    pub fn install_update(&mut self, installer: &Path) {
        match updater::launch_installer(installer) {
            Ok(()) => {
                // 立即优雅关闭自身、落盘下载进度并释放单实例锁，让安装程序无缝替换并重启新版本。
                self.begin_shutdown();
            }
            Err(error) => {
                self.toast_error(format!("启动更新安装失败：{error:#}"));
            }
        }
    }

    pub fn begin_shutdown(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        session::shutdown(
            self.manager.clone(),
            self.event_tx.clone(),
            Arc::clone(&self.repaint),
        );
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                AppEvent::Progress { task, speed } => self.apply_progress(task, speed),
                AppEvent::Bridge(BridgeCommand::Activate) => {
                    self.window_hidden_to_tray = false;
                    window::restore_main_window();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                AppEvent::Bridge(BridgeCommand::ExternalDownload(download)) => {
                    self.window_hidden_to_tray = false;
                    window::restore_main_window();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    if self.modal.is_some() {
                        self.pending_bridge
                            .push_back(BridgeCommand::ExternalDownload(download));
                        self.toast_info(format!(
                            "当前有未关闭弹窗，扩展请求已排入待确认队列（{}）",
                            self.pending_bridge.len()
                        ));
                    } else {
                        self.open_add(
                            &download.url,
                            download.filename.as_deref().unwrap_or(""),
                            download.referrer.as_deref().unwrap_or(""),
                        );
                    }
                }
                AppEvent::Bridge(BridgeCommand::SniffedMedia(media)) => {
                    self.window_hidden_to_tray = false;
                    window::restore_main_window();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    if self.modal.is_some() {
                        self.pending_bridge
                            .push_back(BridgeCommand::SniffedMedia(media));
                        self.toast_info(format!(
                            "当前有未关闭弹窗，嗅探媒体已排入待确认队列（{}）",
                            self.pending_bridge.len()
                        ));
                    } else {
                        self.open_sniffed(media);
                    }
                }
                AppEvent::MediaResolved { url, result } => {
                    if self.media.inflight.as_deref() != Some(url.as_str()) {
                        continue;
                    }
                    self.media.loading = false;
                    self.media.inflight = None;
                    match result {
                        Ok(post) => {
                            let count = post.media.len();
                            self.media.post = Some(post);
                            self.media.queued.clear();
                            self.media.message = format!("解析成功，找到 {count} 个媒体文件。");
                            self.media.kind = MessageKind::Success;
                        }
                        Err(error) => {
                            self.media.post = None;
                            self.media.message = error;
                            self.media.kind = MessageKind::Error;
                        }
                    }
                }
                AppEvent::NewDownload => {
                    self.window_hidden_to_tray = false;
                    window::restore_main_window();
                    self.open_add("", "", "");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                AppEvent::Quit => self.begin_shutdown(),
                AppEvent::ShutdownFinished => {
                    self.really_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn apply_progress(&mut self, task: DownloadTask, speed: f64) {
        if self.manager.get_task(&task.id).is_none() {
            return;
        }
        let previous = self
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .map(|item| item.status);
        if previous.is_some() && previous != Some(task.status) {
            match task.status {
                TaskStatus::Completed => shell::notify("下载完成", &display_name(&task)),
                TaskStatus::Failed => shell::notify("下载失败", &display_name(&task)),
                _ => {}
            }
        }
        let id = task.id.clone();
        self.tasks = merge_task_snapshots(std::mem::take(&mut self.tasks), [task]);
        self.speeds.insert(id, speed);
    }

    /// UX-02：礼貌的剪贴板监控——不覆盖输入框，改为展示轻提示条供用户一键填入/下载/忽略。
    fn poll_clipboard(&mut self) {
        if !self.settings.clipboard_monitoring {
            return;
        }
        if self.last_clip_poll.elapsed() < Duration::from_millis(1200) {
            return;
        }
        self.last_clip_poll = Instant::now();
        let Some(text) = read_clipboard_text() else {
            return;
        };
        if text.is_empty() || text == self.last_clipboard || !is_http_url(&text) {
            return;
        }
        self.last_clipboard = text.clone();
        self.pending_clipboard = Some(text);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let editing_text = ctx.wants_keyboard_input();

        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
            self.open_add("", "", "");
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Q)) {
            self.begin_shutdown();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num1)) {
            self.page = Page::Downloads;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num2)) {
            self.page = Page::Media;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num3))
            || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma))
        {
            self.open_settings_page();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if ctx.memory(|m| m.any_popup_open()) {
                ctx.memory_mut(|m| m.close_popup());
            } else if self.modal.is_some() {
                self.close_modal();
            }
        }
        if !editing_text
            && self.page == Page::Downloads
            && self.modal.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete))
        {
            let visible_ids: HashSet<String> = self
                .visible_indices()
                .into_iter()
                .map(|i| self.tasks[i].id.clone())
                .collect();
            let targets: Vec<_> = if self.selected.is_empty() {
                self.focused_task().into_iter().collect()
            } else {
                self.selected_tasks()
            }
            .into_iter()
            .filter(|task| visible_ids.contains(&task.id))
            .collect();
            if !targets.is_empty() {
                self.request_delete(targets);
            }
        }
    }
}

impl eframe::App for RdmApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        ThemePalette::from_mode(self.theme_mode)
            .bg_root
            .to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if ctx.input(|i| i.focused) && !is_minimized {
            self.window_hidden_to_tray = false;
        }

        self.poll_events(ctx);
        self.poll_clipboard();
        self.updater.tick_auto_check(
            self.settings.auto_check_update,
            self.settings.proxy_config(),
            ctx,
        );

        if ctx.input(|i| i.viewport().close_requested()) && !self.really_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.settings.minimize_to_tray && self.tray_installed && !self.quitting {
                self.window_hidden_to_tray = true;
                window::hide_window_to_tray();
            } else {
                self.begin_shutdown();
            }
        }

        let p = ThemePalette::from_mode(self.theme_mode);
        let (active_count, _) = self.active_summary();

        // 有活跃下载、解析中、更新中、Toast 展示、工具探测中或开启剪贴板监控时保持适度低频唤醒。
        if active_count > 0
            || self.media.loading
            || self.updater.status().is_busy()
            || self.toast.is_some()
            || self.quitting
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if self.manager.media_tools_status() == MediaToolsStatus::Probing {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if self.settings.clipboard_monitoring {
            ctx.request_repaint_after(Duration::from_millis(1200));
        }

        let main_offscreen = ctx.input(|i| {
            i.viewport()
                .outer_rect
                .is_some_and(|r| r.min.x < -8000.0 || r.min.y < -8000.0)
        });
        let main_visible = !(is_minimized || main_offscreen);
        if !main_visible {
            std::thread::sleep(Duration::from_millis(24));
            return;
        }

        self.handle_shortcuts(ctx);

        let mut toast_workspace_rect = Rect::NOTHING;

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let total_rect = ui.max_rect();
                let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let radius = if is_maximized { 0u8 } else { 8u8 };

                let native_dwm_round = window::ensure_main_window_region(
                    is_maximized,
                    radius as f32,
                    p.border_strong,
                    p.bg_root,
                    ctx.pixels_per_point(),
                );
                let paint_radius = if native_dwm_round { 0u8 } else { radius };

                if !is_maximized {
                    window::handle_frameless_resize(ctx, total_rect);
                }

                let sidebar_w = 68.0;
                let split_x = total_rect.min.x + sidebar_w;
                let sidebar_rect =
                    Rect::from_min_max(total_rect.min, Pos2::new(split_x, total_rect.max.y));
                let right_rect =
                    Rect::from_min_max(Pos2::new(split_x, total_rect.min.y), total_rect.max);
                toast_workspace_rect = right_rect;

                ui.painter().rect_filled(
                    sidebar_rect,
                    CornerRadius {
                        nw: paint_radius,
                        sw: paint_radius,
                        ne: 0,
                        se: 0,
                    },
                    p.bg_sidebar,
                );
                ui.painter().rect_filled(
                    right_rect,
                    CornerRadius {
                        nw: 0,
                        sw: 0,
                        ne: paint_radius,
                        se: paint_radius,
                    },
                    p.bg_root,
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(split_x, total_rect.min.y + 1.0),
                        Pos2::new(split_x, total_rect.max.y - 1.0),
                    ],
                    Stroke::new(1.0_f32, p.border_subtle),
                );

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    ui.allocate_ui_with_layout(
                        Vec2::new(sidebar_w, total_rect.height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            Frame::new()
                                .inner_margin(Margin::symmetric(8, 14))
                                .show(ui, |ui| {
                                    ui.set_width(52.0);
                                    ui.set_min_height((total_rect.height() - 28.0).max(200.0));
                                    self.render_sidebar(ui, ctx, p);
                                });
                        },
                    );

                    let right_w = (total_rect.width() - sidebar_w).max(460.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, total_rect.height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            Frame::new()
                                .inner_margin(Margin::symmetric(20, 14))
                                .show(ui, |ui| {
                                    ui.set_width((right_w - 40.0).max(400.0));
                                    ui.set_min_height((total_rect.height() - 28.0).max(200.0));
                                    self.render_right_workspace(ui, ctx, p);
                                });
                        },
                    );
                });

                if !is_maximized && !native_dwm_round {
                    ui.painter().rect_stroke(
                        total_rect,
                        CornerRadius::same(radius),
                        Stroke::new(1.0_f32, p.border_strong),
                        StrokeKind::Inside,
                    );
                }
            });

        self.render_modals(ctx, p);

        if toast_workspace_rect.is_positive() {
            self.render_toast_overlay(ctx, toast_workspace_rect, p);
        }
    }
}

fn read_clipboard_text() -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let text = clipboard.get_text().ok()?;
    Some(text.trim().to_string())
}

pub fn display_name(task: &DownloadTask) -> String {
    if task.filename.is_empty() {
        task.url.clone()
    } else {
        task.filename.clone()
    }
}

pub fn downloadable(item: &SniffedCandidate) -> bool {
    if item.kind.as_deref() != Some("manifest") {
        return true;
    }
    item.ext
        .as_deref()
        .unwrap_or("")
        .eq_ignore_ascii_case("m3u8")
}

pub fn connection_label(count: u32) -> String {
    if count == 8 {
        format!("{count} 个连接（推荐）")
    } else {
        format!("{count} 个连接")
    }
}

pub fn active_label(count: i64) -> String {
    if count == 3 {
        format!("{count} 个任务（推荐）")
    } else {
        format!("{count} 个任务")
    }
}

pub fn retry_label(count: i64) -> String {
    if count == 0 {
        "不重试".to_string()
    } else if count == 4 {
        format!("{count} 次（推荐）")
    } else {
        format!("{count} 次")
    }
}

pub fn speed_label(kb: i64) -> String {
    if kb == 0 {
        "不限速".to_string()
    } else if kb % 1024 == 0 {
        format!("{} MB/s", kb / 1024)
    } else {
        format!("{kb} KB/s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_draft_splits_instant_and_proxy_forms() {
        let saved = AppSettings {
            download_dir: "D:/Saved".to_string(),
            max_active_downloads: 3,
            proxy_enabled: false,
            proxy_url: "http://old:7890".to_string(),
            ..AppSettings::default()
        };
        let mut draft = SettingsDraft::from_settings(&saved);
        draft.download_dir = "D:/Draft".to_string();
        draft.max_active = 6;
        draft.proxy_enabled = true;
        draft.proxy_url = "http://new:7890".to_string();

        // 即改即存表单不携带未提交的代理草稿
        let instant = draft.non_proxy_form(&saved);
        assert_eq!(instant.download_dir, "D:/Draft");
        assert_eq!(instant.max_active, 6);
        assert!(!instant.proxy_enabled);
        assert_eq!(instant.proxy_url, "http://old:7890");

        // 代理表单不覆盖已保存的非代理设置
        let proxy = draft.proxy_form(&saved);
        assert_eq!(proxy.download_dir, "D:/Saved");
        assert_eq!(proxy.max_active, 3);
        assert!(proxy.proxy_enabled);
        assert_eq!(proxy.proxy_url, "http://new:7890");

        draft.sync_proxy_from(&saved);
        assert!(!draft.proxy_enabled);
        assert_eq!(draft.proxy_url, "http://old:7890");
    }
}

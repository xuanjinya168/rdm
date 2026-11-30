use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::*;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use rdm_domain::{DownloadTask, TaskStatus};
use rdm_resolver::ResolvedPost;

use crate::bridge::SniffedMedia;
use crate::events::AppEvent;
use crate::host::notify;
use crate::service::AppService;
use crate::tasks::{can_delete_task, TaskFilter};

use super::{add_dialog, downloads, media, settings, sniffed};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Downloads,
    Media,
}

pub struct RootView {
    pub service: Arc<AppService>,
    pub tasks: Vec<DownloadTask>,
    pub speeds: HashMap<String, f64>,
    pub last_status: HashMap<String, TaskStatus>,
    pub filter: TaskFilter,
    pub selected: HashSet<String>,
    pub focused: Option<String>,
    pub page: Page,
    pub error: String,
    pub add_open: bool,
    pub add_referrer: String,
    pub settings_open: bool,
    pub delete_targets: Vec<DownloadTask>,
    pub sniffed: Option<SniffedMedia>,
    pub media_result: Option<ResolvedPost>,
    pub media_busy: bool,
    pub media_message: String,
    pub settings_section: &'static str,
    pub settings_clipboard: bool,
    pub settings_tray: bool,
    pub settings_hls: bool,
    pub settings_theme: String,
    pub settings_proxy: bool,
    pub settings_active: i64,
    pub settings_connections: i64,
    pub settings_retry: i64,
    pub settings_speed_kb: i64,
    pub add_connections: u32,
    pub quick_url: Entity<InputState>,
    pub add_url: Entity<InputState>,
    pub add_dest: Entity<InputState>,
    pub add_filename: Entity<InputState>,
    pub add_sha256: Entity<InputState>,
    pub settings_dir: Entity<InputState>,
    pub settings_proxy_url: Entity<InputState>,
    pub settings_proxy_user: Entity<InputState>,
    pub settings_proxy_pass: Entity<InputState>,
    pub media_url: Entity<InputState>,
    pending_add: Option<(String, String, String)>,
    need_show: bool,
}

impl RootView {
    pub fn new(service: Arc<AppService>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = service.settings();
        let launch = service.ui_snapshot();
        let tasks = service.manager.all_tasks();
        let last_status = tasks
            .iter()
            .map(|task| (task.id.clone(), task.status))
            .collect();

        let quick_url = input(window, cx, "粘贴文件地址，按 Enter 添加", "");
        let add_url = input(window, cx, "https://example.com/file.zip", &launch.add_url);
        let add_dest = input(window, cx, "", &settings.download_dir);
        let add_filename = input(window, cx, "留空则从服务器自动识别", &launch.add_filename);
        let add_sha256 = input(window, cx, "可选，64 位十六进制", "");
        let settings_dir = input(window, cx, "", &settings.download_dir);
        let settings_proxy_url = input(window, cx, "http://127.0.0.1:7890", &settings.proxy_url);
        let settings_proxy_user = input(window, cx, "", &settings.proxy_username);
        let settings_proxy_pass = input(window, cx, "", &settings.proxy_password);
        let media_url = input(window, cx, "帖子或媒体地址", "");

        let this = Self {
            service: service.clone(),
            tasks,
            speeds: HashMap::new(),
            last_status,
            filter: TaskFilter::All,
            selected: HashSet::new(),
            focused: None,
            page: Page::Downloads,
            error: String::new(),
            add_open: launch.add_open,
            add_referrer: launch.add_referrer,
            settings_open: false,
            delete_targets: Vec::new(),
            sniffed: None,
            media_result: None,
            media_busy: false,
            media_message: String::new(),
            settings_section: "downloads",
            settings_clipboard: settings.clipboard_monitoring,
            settings_tray: settings.minimize_to_tray,
            settings_hls: settings.hls_transcode,
            settings_theme: settings.theme,
            settings_proxy: settings.proxy_enabled,
            settings_active: settings.max_active_downloads,
            settings_connections: settings.default_connections,
            settings_retry: settings.retry_count,
            settings_speed_kb: settings.speed_limit_bytes / 1024,
            add_connections: settings.default_connections.max(1) as u32,
            quick_url,
            add_url,
            add_dest,
            add_filename,
            add_sha256,
            settings_dir,
            settings_proxy_url,
            settings_proxy_user,
            settings_proxy_pass,
            media_url,
            pending_add: None,
            need_show: false,
        };

        window.on_window_should_close(cx, {
            let service = service.clone();
            move |window, _cx| {
                if service.should_minimize_to_tray() {
                    crate::host::window::hide_native_window(window);
                    false
                } else {
                    service.request_quit();
                    false
                }
            }
        });

        cx.spawn(async move |this, mut cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if this
                    .update(&mut cx, |view, cx| view.drain_events(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        this
    }

    fn drain_events(&mut self, cx: &mut Context<Self>) {
        for event in self.service.events.drain() {
            match event {
                AppEvent::TaskUpdate { task, speed } => self.apply_update(task, speed, cx),
                AppEvent::OpenAdd {
                    url,
                    filename,
                    referrer,
                } => {
                    self.pending_add = Some((
                        url,
                        filename.unwrap_or_default(),
                        referrer.unwrap_or_default(),
                    ));
                    self.add_open = true;
                    self.page = Page::Downloads;
                    cx.notify();
                }
                AppEvent::NewDownload => {
                    self.pending_add = Some((String::new(), String::new(), String::new()));
                    self.add_open = true;
                    self.page = Page::Downloads;
                    cx.notify();
                }
                AppEvent::SniffedMedia(payload) => {
                    self.page = Page::Downloads;
                    self.sniffed = Some(payload);
                    cx.notify();
                }
                AppEvent::ShowWindow => {
                    self.need_show = true;
                    cx.notify();
                }
                AppEvent::Quit => self.service.request_quit(),
            }
        }
    }

    fn apply_update(&mut self, task: DownloadTask, speed: f64, cx: &mut Context<Self>) {
        let previous = self.last_status.insert(task.id.clone(), task.status);
        notify::task_status_changed(previous, &task);
        if let Some(existing) = self.tasks.iter_mut().find(|item| item.id == task.id) {
            *existing = task.clone();
        } else {
            self.tasks.push(task.clone());
        }
        self.speeds.insert(task.id.clone(), speed);
        cx.notify();
    }

    pub fn open_add(
        &mut self,
        url: &str,
        filename: &str,
        referrer: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = Page::Downloads;
        self.add_open = true;
        self.add_referrer = referrer.to_string();
        set_value(&self.add_url, url, window, cx);
        set_value(&self.add_filename, filename, window, cx);
        if value(&self.add_dest, cx).is_empty() {
            set_value(
                &self.add_dest,
                &self.service.settings().download_dir,
                window,
                cx,
            );
        }
        self.service.update_ui(|ui| {
            ui.add_open = true;
            ui.add_url = url.to_string();
            ui.add_filename = filename.to_string();
            ui.add_referrer = referrer.to_string();
            ui.page = "downloads".into();
        });
        cx.notify();
    }

    pub fn close_add(&mut self, cx: &mut Context<Self>) {
        self.add_open = false;
        self.add_referrer.clear();
        self.service.update_ui(|ui| {
            ui.add_open = false;
            ui.add_url.clear();
            ui.add_filename.clear();
            ui.add_referrer.clear();
        });
        cx.notify();
    }

    pub fn submit_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match crate::forms::validate_download_form(
            &value(&self.add_url, cx),
            &value(&self.add_dest, cx),
            &value(&self.add_filename, cx),
            self.add_connections,
            &value(&self.add_sha256, cx),
        ) {
            Ok(form) => match self.service.add_download(
                &form.url,
                Some(&form.destination),
                Some(form.connections),
                &form.filename,
                &form.sha256,
                &self.add_referrer,
            ) {
                Ok(task) => {
                    self.apply_update(task, 0.0, cx);
                    self.close_add(cx);
                    self.error.clear();
                }
                Err(error) => self.error = error.to_string(),
            },
            Err(error) => self.error = error,
        }
        cx.notify();
    }

    pub fn quick_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = value(&self.quick_url, cx);
        if rdm_domain::validation::is_http_url(&url) {
            set_value(&self.quick_url, "", window, cx);
            self.open_add(&url, "", "", window, cx);
            self.error.clear();
        } else {
            self.error = "请输入有效的 HTTP 或 HTTPS 地址。".into();
            cx.notify();
        }
    }

    pub fn request_delete(&mut self, targets: Vec<DownloadTask>, cx: &mut Context<Self>) {
        let deletable: Vec<_> = targets.into_iter().filter(can_delete_task).collect();
        if deletable.is_empty() {
            self.error = "请先暂停或取消任务再删除。".into();
        } else {
            self.error.clear();
            self.delete_targets = deletable;
        }
        cx.notify();
    }

    pub fn confirm_delete(&mut self, delete_file: bool, cx: &mut Context<Self>) {
        let targets = std::mem::take(&mut self.delete_targets);
        let mut failed = 0;
        for task in targets {
            match self.service.manager.delete(&task.id, delete_file) {
                Ok(true) => {
                    self.tasks.retain(|item| item.id != task.id);
                    self.selected.remove(&task.id);
                    if self.focused.as_deref() == Some(task.id.as_str()) {
                        self.focused = None;
                    }
                }
                _ => failed += 1,
            }
        }
        if failed > 0 {
            self.error = format!("{failed} 个任务删除失败或仍在进行中。");
        }
        cx.notify();
    }

    pub fn run_selected(
        &mut self,
        can_run: impl Fn(&DownloadTask) -> bool,
        call: impl Fn(&RootView, &str),
        cx: &mut Context<Self>,
    ) {
        self.error.clear();
        let ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|task| self.selected.contains(&task.id) && can_run(task))
            .map(|task| task.id.clone())
            .collect();
        for id in ids {
            call(self, &id);
        }
        cx.notify();
    }

    pub fn start_task(&self, id: &str) {
        if let Err(error) = self.service.manager.start(id) {
            tracing::warn!("start failed: {error}");
        }
    }

    pub fn pause_task(&self, id: &str) {
        if let Err(error) = self.service.manager.pause(id) {
            tracing::warn!("pause failed: {error}");
        }
    }

    pub fn cancel_task(&self, id: &str) {
        if let Err(error) = self.service.manager.cancel(id) {
            tracing::warn!("cancel failed: {error}");
        }
    }

    pub fn visible_tasks(&self) -> Vec<&DownloadTask> {
        let mut tasks: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| crate::tasks::matches_task_filter(task, self.filter))
            .collect();
        tasks.sort_by(|a, b| b.created_at.total_cmp(&a.created_at));
        tasks
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((url, filename, referrer)) = self.pending_add.take() {
            self.open_add(&url, &filename, &referrer, window, cx);
        }
        if self.need_show {
            self.need_show = false;
            window.activate_window();
        }
        let theme = cx.theme();
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex().flex_1().size_full().child(self.render_sidebar(cx)).child(
                    v_flex()
                        .flex_1()
                        .h_full()
                        .p_4()
                        .gap_3()
                        .child(self.render_toolbar(cx))
                        .child(match self.page {
                            Page::Downloads => downloads::render(self, cx).into_any_element(),
                            Page::Media => media::render(self, window, cx).into_any_element(),
                        }),
                ),
            )
            .when(self.add_open, |this| this.child(add_dialog::render(self, cx)))
            .when(self.settings_open, |this| this.child(settings::render(self, cx)))
            .when(self.sniffed.is_some(), |this| this.child(sniffed::render(self, cx)))
            .when(!self.delete_targets.is_empty(), |this| {
                this.child(self.render_delete_dialog(cx))
            })
    }
}

impl RootView {
    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let downloads_active = self.page == Page::Downloads;
        let media_active = self.page == Page::Media;
        v_flex()
            .w(px(200.0))
            .h_full()
            .p_3()
            .gap_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(div().text_xs().child("工作台"))
            .child(
                super::widgets::option_chip("nav-downloads", "下载中心", downloads_active).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.page = Page::Downloads;
                        this.service.update_ui(|ui| ui.page = "downloads".into());
                        cx.notify();
                    }),
                ),
            )
            .child(
                super::widgets::option_chip("nav-media", "媒体解析", media_active).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.page = Page::Media;
                        this.service.update_ui(|ui| ui.page = "media".into());
                        cx.notify();
                    },
                )),
            )
            .child(div().flex_1())
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().font_semibold().child("下载引擎"))
                    .child(div().text_xs().child("本地服务运行中")),
            )
            .child(div().text_xs().child(format!("RDM {}", env!("CARGO_PKG_VERSION"))))
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .justify_between()
            .child(div().text_lg().font_semibold().child(match self.page {
                Page::Downloads => "下载中心",
                Page::Media => "媒体解析",
            }))
            .child(
                Button::new("open-settings")
                    .ghost()
                    .label("设置")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings_open = true;
                        let settings = this.service.settings();
                        this.settings_clipboard = settings.clipboard_monitoring;
                        this.settings_tray = settings.minimize_to_tray;
                        this.settings_hls = settings.hls_transcode;
                        this.settings_theme = settings.theme.clone();
                        this.settings_proxy = settings.proxy_enabled;
                        this.settings_active = settings.max_active_downloads;
                        this.settings_connections = settings.default_connections;
                        this.settings_retry = settings.retry_count;
                        this.settings_speed_kb = settings.speed_limit_bytes / 1024;
                        set_value(&this.settings_dir, &settings.download_dir, window, cx);
                        set_value(&this.settings_proxy_url, &settings.proxy_url, window, cx);
                        set_value(&this.settings_proxy_user, &settings.proxy_username, window, cx);
                        set_value(&this.settings_proxy_pass, &settings.proxy_password, window, cx);
                        cx.notify();
                    })),
            )
    }

    fn render_delete_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        overlay_dialog(
            "删除任务",
            format!("将删除 {} 个任务。", self.delete_targets.len()),
            h_flex()
                .gap_2()
                .child(
                    Button::new("del-cancel")
                        .ghost()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.delete_targets.clear();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("del-record")
                        .label("仅删记录")
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_delete(false, cx))),
                )
                .child(
                    Button::new("del-file")
                        .danger()
                        .label("删除文件")
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_delete(true, cx))),
                ),
        )
    }
}

pub fn overlay_dialog(
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    actions: impl IntoElement,
) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::black().opacity(0.45))
        .child(
            v_flex()
                .w(px(480.0))
                .p_5()
                .gap_3()
                .rounded_lg()
                .bg(gpui::white())
                .shadow_md()
                .child(div().text_lg().font_semibold().child(title.into()))
                .child(div().child(body.into()))
                .child(actions),
        )
}

fn input(
    window: &mut Window,
    cx: &mut Context<RootView>,
    placeholder: &str,
    value: &str,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder.to_string());
        if !value.is_empty() {
            state.set_value(value, window, cx);
        }
        state
    })
}

pub fn value(entity: &Entity<InputState>, cx: &App) -> String {
    entity.read(cx).value().to_string()
}

pub fn set_value(
    entity: &Entity<InputState>,
    text: &str,
    window: &mut Window,
    cx: &mut Context<RootView>,
) {
    entity.update(cx, |state, cx| {
        state.set_value(text, window, cx);
    });
}

//! 偏好设置页：即改即存下载参数、ffmpeg/GPU 工具链就绪状态、独立网络代理表单与外观/扩展指引。

use eframe::egui::{
    self, Align, CornerRadius, FontId, Frame, Key, Layout, Margin, RichText, Stroke, Vec2,
};
use rdm_service::MediaToolsStatus;

use crate::app::{
    active_label, connection_label, retry_label, speed_label, RdmApp, SettingsSection,
    ACTIVE_LIMITS, CONNECTIONS, RETRIES, SPEEDS_KB,
};
use crate::session;
use crate::shell;
use crate::theme::{font_bold, font_mono, ThemeMode, ThemePalette, FONT_BODY, FONT_SM, FONT_XS};
use crate::updater::{self, UpdateStatus, CURRENT_VERSION};
use crate::widgets::{
    aligned_row, card_frame, elide_text, hairline_divider, pill, primary_btn, segmented_control,
    select_dropdown, soft_btn, text_input, toggle_switch,
};

impl RdmApp {
    pub fn render_settings_page(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: ThemePalette,
    ) {
        let sections = [
            (SettingsSection::Downloads, "下载设置".to_string()),
            (SettingsSection::Network, "网络代理".to_string()),
            (SettingsSection::Appearance, "外观与更新".to_string()),
        ];

        aligned_row(ui, 34.0, |ui| {
            if let Some(next) = segmented_control(
                ui,
                "settings_sections",
                self.settings_draft.section,
                &sections,
                Vec2::new(348.0, 32.0),
                FONT_SM,
                p,
            ) {
                self.settings_draft.section = next;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.proxy_dirty {
                    pill(ui, "代理草稿未应用", p.warn_soft, p.warn_text);
                }
            });
        });

        let card_h = (ui.available_height() - 34.0).max(240.0);
        card_frame(p).show(ui, |ui| {
            ui.set_min_height((card_h - 28.0).max(200.0));
            egui::ScrollArea::vertical()
                .id_salt("rdm_settings_scroll")
                .max_height((card_h - 28.0).max(200.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    match self.settings_draft.section {
                        SettingsSection::Downloads => self.render_downloads_settings(ui, ctx, p),
                        SettingsSection::Network => self.render_network_settings(ui, ctx, p),
                        SettingsSection::Appearance => self.render_appearance_settings(ui, ctx, p),
                    }
                });
        });

        if !self.settings_draft.error.is_empty() {
            ui.label(
                RichText::new(&self.settings_draft.error)
                    .font(FontId::proportional(FONT_SM))
                    .color(p.danger_text),
            );
        }

        aligned_row(ui, 22.0, |ui| {
            ui.label(
                RichText::new("配置保存在 %LOCALAPPDATA%\\RDM\\settings.json")
                    .font(font_mono(FONT_XS))
                    .color(p.text_muted),
            );
        });
    }

    fn render_downloads_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: ThemePalette,
    ) {
        let mut instant_save = false;

        setting_row(
            ui,
            "默认下载目录",
            "新任务默认保存的位置（修改后自动保存）",
            p,
            |ui| {
                if soft_btn(ui, "浏览…", p).clicked() {
                    if let Some(path) = shell::pick_folder(&self.settings_draft.download_dir) {
                        self.settings_draft.download_dir = path;
                        instant_save = true;
                    }
                }
                let input_w = (ui.available_width() - 8.0).clamp(180.0, 380.0);
                let resp = text_input(
                    ui,
                    &mut self.settings_draft.download_dir,
                    "选择默认下载目录",
                    input_w,
                    false,
                    p,
                );
                if resp.lost_focus()
                    && self.settings_draft.download_dir.trim() != self.settings.download_dir.trim()
                {
                    instant_save = true;
                }
            },
        );

        hairline_divider(ui, p);

        let active_opts: Vec<(i64, String)> = ACTIVE_LIMITS
            .iter()
            .map(|&v| (v, active_label(v)))
            .collect();
        setting_row(
            ui,
            "同时下载数量",
            "并发执行的最大任务数",
            p,
            |ui| {
                if select_dropdown(
                    ui,
                    "set_active",
                    &mut self.settings_draft.max_active,
                    &active_opts,
                    196.0,
                    p,
                ) {
                    instant_save = true;
                }
            },
        );

        let conn_opts: Vec<(i64, String)> = CONNECTIONS
            .iter()
            .map(|&v| (v as i64, connection_label(v)))
            .collect();
        setting_row(
            ui,
            "默认并发连接",
            "单个任务的默认分段连接数",
            p,
            |ui| {
                if select_dropdown(
                    ui,
                    "set_conn",
                    &mut self.settings_draft.connections,
                    &conn_opts,
                    196.0,
                    p,
                ) {
                    instant_save = true;
                }
            },
        );

        let retry_opts: Vec<(i64, String)> = RETRIES.iter().map(|&v| (v, retry_label(v))).collect();
        setting_row(
            ui,
            "失败自动重试",
            "分段或连接中断后的最大重试次数",
            p,
            |ui| {
                if select_dropdown(
                    ui,
                    "set_retry",
                    &mut self.settings_draft.retry,
                    &retry_opts,
                    196.0,
                    p,
                ) {
                    instant_save = true;
                }
            },
        );

        let speed_opts: Vec<(i64, String)> =
            SPEEDS_KB.iter().map(|&v| (v, speed_label(v))).collect();
        setting_row(
            ui,
            "全局下载限速",
            "所有活动任务共享的速率上限",
            p,
            |ui| {
                if select_dropdown(
                    ui,
                    "set_speed",
                    &mut self.settings_draft.speed_kb,
                    &speed_opts,
                    196.0,
                    p,
                ) {
                    instant_save = true;
                }
            },
        );

        hairline_divider(ui, p);

        setting_row(
            ui,
            "剪贴板监控",
            "识别复制的 HTTP / HTTPS 链接并在顶部弹出建议条（不会覆盖输入）",
            p,
            |ui| {
                if toggle_switch(ui, &mut self.settings_draft.clipboard, p).changed() {
                    instant_save = true;
                }
            },
        );

        setting_row(
            ui,
            "最小化到系统托盘",
            "关闭主窗口后继续在后台运行下载任务",
            p,
            |ui| {
                if toggle_switch(ui, &mut self.settings_draft.tray, p).changed() {
                    instant_save = true;
                }
            },
        );

        // UX-07：暴露 ffmpeg 与 GPU 编码器真实探测状态，避免用户盲目开启无效开关
        let media_status = self.manager.media_tools_status();
        setting_row(
            ui,
            "流媒体下载后转码（GPU）",
            "默认仅无损封装为 mp4；开启后使用 ffmpeg 硬件重编码",
            p,
            |ui| {
                if toggle_switch(ui, &mut self.settings_draft.hls_transcode, p).changed() {
                    instant_save = true;
                }
                ui.add_space(6.0);
                match &media_status {
                    MediaToolsStatus::Probing => {
                        pill(ui, "探测 ffmpeg 中…", p.info_soft, p.info_ink);
                    }
                    MediaToolsStatus::MissingFfmpeg => {
                        let resp = ui
                            .scope(|ui| {
                                pill(ui, "未检测到 ffmpeg（保留原流）", p.warn_soft, p.warn_text);
                            })
                            .response;
                        resp.on_hover_text(
                            "将 ffmpeg.exe 放到程序同目录或系统 PATH 后，重启即可启用 HLS 封装与硬件转码",
                        );
                    }
                    MediaToolsStatus::RemuxOnly => {
                        pill(
                            ui,
                            "仅无损封装（无可用 GPU 编码器）",
                            p.bg_card_alt,
                            p.text_secondary,
                        );
                    }
                    MediaToolsStatus::GpuReady(encoder) => {
                        pill(
                            ui,
                            &format!("GPU 就绪 · {encoder}"),
                            p.success_soft,
                            p.success_text,
                        );
                    }
                }
            },
        );

        if instant_save {
            self.save_instant_settings(ctx);
        }
    }

    fn render_network_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: ThemePalette) {
        let mut toggle_proxy = false;
        let mut apply_proxy = false;
        let mut reset_proxy = false;
        let mut field_changed = false;

        setting_row(
            ui,
            "启用代理",
            "文件下载与社交媒体解析共用同一个代理配置",
            p,
            |ui| {
                if toggle_switch(ui, &mut self.settings_draft.proxy_enabled, p).changed() {
                    toggle_proxy = true;
                }
            },
        );

        hairline_divider(ui, p);

        setting_row(
            ui,
            "代理地址",
            "支持 http://、https:// 或 socks5://",
            p,
            |ui| {
                let w = ui.available_width().clamp(200.0, 340.0);
                let resp = text_input(
                    ui,
                    &mut self.settings_draft.proxy_url,
                    "http://127.0.0.1:7890",
                    w,
                    false,
                    p,
                );
                if resp.changed() {
                    field_changed = true;
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    apply_proxy = true;
                }
            },
        );

        setting_row(
            ui,
            "用户名（可选）",
            "代理需要认证时填写",
            p,
            |ui| {
                let w = ui.available_width().clamp(200.0, 340.0);
                let resp = text_input(
                    ui,
                    &mut self.settings_draft.proxy_username,
                    "用户名",
                    w,
                    false,
                    p,
                );
                if resp.changed() {
                    field_changed = true;
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    apply_proxy = true;
                }
            },
        );

        setting_row(ui, "密码（可选）", "代理认证密码", p, |ui| {
            let hidden = !self.settings_draft.show_proxy_pass;
            let label = if hidden { "显示" } else { "隐藏" };
            if soft_btn(ui, label, p).clicked() {
                self.settings_draft.show_proxy_pass = !self.settings_draft.show_proxy_pass;
            }
            let w = (ui.available_width() - 8.0).clamp(160.0, 270.0);
            let resp = text_input(
                ui,
                &mut self.settings_draft.proxy_password,
                "密码",
                w,
                hidden,
                p,
            );
            if resp.changed() {
                field_changed = true;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                apply_proxy = true;
            }
        });

        ui.add_space(6.0);
        hairline_divider(ui, p);
        ui.add_space(4.0);

        aligned_row(ui, 32.0, |ui| {
            let hint = if self.proxy_dirty {
                "代理配置有未应用的修改（切换标签页不会丢失草稿）"
            } else {
                "修改代理文本字段后点击右侧「应用代理配置」生效"
            };
            ui.label(
                RichText::new(hint)
                    .font(FontId::proportional(FONT_XS))
                    .color(if self.proxy_dirty {
                        p.warn_text
                    } else {
                        p.text_muted
                    }),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_btn(ui, "应用代理配置", p).clicked() {
                    apply_proxy = true;
                }
                if ui
                    .add_enabled_ui(self.proxy_dirty, |ui| soft_btn(ui, "还原草稿", p))
                    .inner
                    .clicked()
                {
                    reset_proxy = true;
                }
            });
        });

        if field_changed {
            self.refresh_proxy_dirty();
        }
        if toggle_proxy {
            self.toggle_proxy_enabled(ctx);
        } else if apply_proxy {
            self.apply_proxy_settings(ctx);
        } else if reset_proxy {
            self.reset_proxy_draft();
        }
    }

    fn render_appearance_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: ThemePalette,
    ) {
        setting_row(
            ui,
            "界面主题",
            "暖米白（亮色）与暖炭黑（暗色）双主题，切换后立即生效并保存",
            p,
            |ui| {
                let opts = [
                    (ThemeMode::Light, "暖米白 · 亮色".to_string()),
                    (ThemeMode::Dark, "暖炭黑 · 暗色".to_string()),
                ];
                if let Some(next) = segmented_control(
                    ui,
                    "settings_theme",
                    self.settings_draft.theme,
                    &opts,
                    Vec2::new(240.0, 32.0),
                    FONT_SM,
                    p,
                ) {
                    self.settings_draft.theme = next;
                    self.save_instant_settings(ctx);
                }
            },
        );

        hairline_divider(ui, p);

        // 版本与在线更新卡片（复用代理设置，支持 SHA-256 校验与静默覆盖升级）
        let update_status = self.updater.status();
        let mut check_now = false;
        let mut download_info = None;
        let mut install_path = None;
        let mut auto_toggle_changed = false;

        Frame::new()
            .fill(p.bg_card_alt)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                aligned_row(ui, 32.0, |ui| {
                    ui.label(
                        RichText::new(format!("当前版本 v{CURRENT_VERSION}"))
                            .font(font_bold(FONT_BODY))
                            .color(p.text_primary),
                    );

                    let (status_line, status_col) = match &update_status {
                        UpdateStatus::Idle => (String::new(), p.text_muted),
                        UpdateStatus::Checking => ("正在检查更新…".to_string(), p.info_ink),
                        UpdateStatus::UpToDate { checked_at } => {
                            (format!("已是最新 ({checked_at})"), p.text_muted)
                        }
                        UpdateStatus::Available(info) => {
                            (format!("发现新版本 v{}", info.version), p.success_text)
                        }
                        UpdateStatus::Downloading {
                            info,
                            downloaded,
                            total,
                        } => {
                            let mb = |b: u64| b as f64 / 1024.0 / 1024.0;
                            let text = match total {
                                Some(t) if *t > 0 => format!(
                                    "下载 v{} · {:.0}% ({:.1}/{:.1} MB)",
                                    info.version,
                                    *downloaded as f64 * 100.0 / *t as f64,
                                    mb(*downloaded),
                                    mb(*t)
                                ),
                                _ => format!("下载 v{} · {:.1} MB", info.version, mb(*downloaded)),
                            };
                            (text, p.info_ink)
                        }
                        UpdateStatus::Ready { info, .. } => (
                            format!("v{} 已下载并校验就绪", info.version),
                            p.success_text,
                        ),
                        UpdateStatus::Failed(msg) => (msg.clone(), p.danger_text),
                    };

                    if !status_line.is_empty() {
                        let max_w = (ui.available_width() - 210.0).max(80.0);
                        let shown =
                            elide_text(ui, &status_line, FontId::proportional(FONT_SM), max_w);
                        let lbl = ui.label(
                            RichText::new(shown)
                                .font(FontId::proportional(FONT_SM))
                                .color(status_col),
                        );
                        if matches!(update_status, UpdateStatus::Failed(_)) {
                            lbl.on_hover_text(&status_line);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        match &update_status {
                            UpdateStatus::Available(info) => {
                                if primary_btn(ui, "下载更新", p).clicked() {
                                    download_info = Some(info.clone());
                                }
                                if !info.html_url.is_empty()
                                    && soft_btn(ui, "更新说明", p).clicked()
                                {
                                    updater::open_url(&info.html_url);
                                }
                            }
                            UpdateStatus::Ready { info, installer } => {
                                if primary_btn(ui, "安装并重启", p).clicked() {
                                    install_path = Some(installer.clone());
                                }
                                if !info.html_url.is_empty()
                                    && soft_btn(ui, "更新说明", p).clicked()
                                {
                                    updater::open_url(&info.html_url);
                                }
                            }
                            UpdateStatus::Checking | UpdateStatus::Downloading { .. } => {
                                ui.add_enabled_ui(false, |ui| soft_btn(ui, "请稍候…", p));
                            }
                            UpdateStatus::Idle
                            | UpdateStatus::UpToDate { .. }
                            | UpdateStatus::Failed(_) => {
                                if soft_btn(ui, "检查更新", p).clicked() {
                                    check_now = true;
                                }
                            }
                        }
                    });
                });

                hairline_divider(ui, p);

                aligned_row(ui, 26.0, |ui| {
                    ui.label(
                        RichText::new("启动时自动检查更新")
                            .font(FontId::proportional(FONT_SM))
                            .color(p.text_primary),
                    );
                    if !updater::is_installed_copy() {
                        ui.label(
                            RichText::new("便携版在线升级将安装到本机程序目录")
                                .font(FontId::proportional(FONT_XS))
                                .color(p.text_muted),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if toggle_switch(ui, &mut self.settings_draft.auto_check_update, p)
                            .changed()
                        {
                            auto_toggle_changed = true;
                        }
                    });
                });
            });

        if auto_toggle_changed {
            self.save_instant_settings(ctx);
        }
        if check_now {
            self.updater
                .check(session::proxy_from(&self.settings), ctx, false);
        } else if let Some(info) = download_info {
            self.updater
                .download(session::proxy_from(&self.settings), ctx, info);
        } else if let Some(installer) = install_path {
            self.install_update(&installer);
        }

        // 浏览器扩展（MV3）联动卡片
        let bridge_url = format!("http://127.0.0.1:{}", rdm_bridge::BRIDGE_PORT);
        Frame::new()
            .fill(p.bg_card_alt)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                aligned_row(ui, 26.0, |ui| {
                    ui.label(
                        RichText::new("浏览器扩展联动（Chrome / Edge MV3）")
                            .font(font_bold(FONT_BODY))
                            .color(p.text_primary),
                    );
                    pill(ui, "本地桥运行中", p.success_soft, p.success_text);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft_btn(ui, "复制桥地址", p).clicked() {
                            ctx.copy_text(bridge_url.clone());
                            self.show_toast("已复制本地桥地址");
                        }
                    });
                });
                ui.label(
                    RichText::new(format!("本地 HTTP 桥监听地址：{bridge_url}"))
                        .font(font_mono(FONT_XS))
                        .color(p.text_secondary),
                );
                ui.label(
                    RichText::new(
                        "安装方式：在浏览器打开 chrome://extensions（或 edge://extensions）→ 开启「开发者模式」→ 点击「加载已解压的扩展程序」→ 选择仓库中的 apps/rdm-extension 目录。",
                    )
                    .font(FontId::proportional(FONT_XS))
                    .color(p.text_muted),
                );
            });
    }
}

fn setting_row(
    ui: &mut egui::Ui,
    title: &str,
    desc: &str,
    p: ThemePalette,
    control: impl FnOnce(&mut egui::Ui),
) {
    aligned_row(ui, 38.0, |ui| {
        let label_w = (ui.available_width() * 0.42).clamp(200.0, 340.0);
        ui.allocate_ui_with_layout(
            Vec2::new(label_w, 38.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.label(
                    RichText::new(title)
                        .font(font_bold(FONT_BODY))
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(desc)
                        .font(FontId::proportional(FONT_XS))
                        .color(p.text_muted),
                );
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            control(ui);
        });
    });
}

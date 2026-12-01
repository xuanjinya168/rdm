//! 模态确认对话框：新建下载、浏览器媒体嗅探批量确认、任务详情、删除确认与退出中遮罩。

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, RichText, Sense,
    Stroke, Vec2,
};
use rdm_bridge::SniffedCandidate;
use rdm_domain::TaskStatus;

use crate::app::{connection_label, display_name, downloadable, ActiveModal, RdmApp, CONNECTIONS};
use crate::format::{format_bytes, status_label};
use crate::icons;
use crate::shell;
use crate::theme::{font_bold, font_mono, ThemePalette, FONT_BODY, FONT_SM, FONT_XS};
use crate::widgets::{
    aligned_row, chip_btn, danger_btn, elide_text, hairline_divider, pill, primary_btn,
    select_dropdown, soft_btn, text_input,
};

impl RdmApp {
    pub fn render_modals(&mut self, ctx: &egui::Context, p: ThemePalette) {
        match self.modal {
            Some(ActiveModal::Add(_)) => self.render_add_modal(ctx, p),
            Some(ActiveModal::Sniffed(_)) => self.render_sniffed_modal(ctx, p),
            Some(ActiveModal::Detail(_)) => self.render_detail_modal(ctx, p),
            Some(ActiveModal::Delete(_)) => self.render_delete_modal(ctx, p),
            None => {}
        }
        if self.quitting {
            self.render_quitting_overlay(ctx, p);
        }
    }

    fn render_add_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let mut close = false;
        let mut submit = false;
        let duplicate_url = matches!(
            &self.modal,
            Some(ActiveModal::Add(dialog)) if self.has_url(&dialog.url)
        );

        let backdrop_clicked = show_modal_backdrop(ctx, "add_modal_backdrop", p, 520.0, |ui| {
            let Some(ActiveModal::Add(dialog)) = self.modal.as_mut() else {
                return;
            };
            if modal_header(
                ui,
                "新建下载",
                "添加 HTTP / HTTPS 下载地址并自定义保存目录、文件名与校验值。",
                p,
            ) {
                close = true;
            }
            ui.add_space(6.0);

            field_label(ui, "下载地址", p);
            let w = ui.available_width();
            let url_resp = text_input(
                ui,
                &mut dialog.url,
                "https://example.com/file.zip",
                w,
                false,
                p,
            );
            if dialog.focus_url {
                url_resp.request_focus();
                dialog.focus_url = false;
            }
            if url_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }

            if duplicate_url {
                Frame::new()
                    .fill(p.warn_soft)
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("下载列表中已存在相同链接，继续添加将创建新任务。")
                                .font(FontId::proportional(FONT_XS))
                                .color(p.warn_text),
                        );
                    });
            }

            ui.add_space(4.0);
            field_label(ui, "保存位置", p);
            aligned_row(ui, 32.0, |ui| {
                let dest_w = (ui.available_width() - 80.0).max(160.0);
                let dest_resp =
                    text_input(ui, &mut dialog.destination, "保存目录", dest_w, false, p);
                if dest_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if soft_btn(ui, "浏览…", p).clicked() {
                        if let Some(path) = shell::pick_folder(&dialog.destination) {
                            dialog.destination = path;
                        }
                    }
                });
            });

            ui.add_space(4.0);
            field_label(ui, "文件名称（可选）", p);
            let name_resp = text_input(
                ui,
                &mut dialog.filename,
                "留空则从服务器自动识别",
                w,
                false,
                p,
            );
            if name_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }

            ui.add_space(4.0);
            let conn_opts: Vec<(u32, String)> = CONNECTIONS
                .iter()
                .map(|&v| (v, connection_label(v)))
                .collect();
            aligned_row(ui, 32.0, |ui| {
                ui.label(
                    RichText::new("并发连接")
                        .font(FontId::proportional(FONT_SM))
                        .color(p.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    select_dropdown(
                        ui,
                        "add_conn_combo",
                        &mut dialog.connections,
                        &conn_opts,
                        204.0,
                        p,
                    );
                });
            });

            ui.add_space(4.0);
            field_label(ui, "SHA-256 校验值（可选）", p);
            let sha_resp = text_input(ui, &mut dialog.sha256, "64 位十六进制摘要", w, false, p);
            if sha_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }

            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "服务器不支持分段时会自动降级为单连接；按 Enter 可在任意输入框直接提交。",
                )
                .font(FontId::proportional(FONT_XS))
                .color(p.text_muted),
            );

            if !dialog.error.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&dialog.error)
                        .font(FontId::proportional(FONT_SM))
                        .color(p.danger_text),
                );
            }

            ui.add_space(10.0);
            hairline_divider(ui, p);
            ui.add_space(8.0);

            aligned_row(ui, 32.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_btn(ui, "开始下载", p).clicked() {
                        submit = true;
                    }
                    if soft_btn(ui, "取消", p).clicked() {
                        close = true;
                    }
                });
            });
        });

        if close || backdrop_clicked {
            self.close_modal();
        } else if submit {
            self.submit_add();
        }
    }

    fn render_sniffed_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let mut close = false;
        let mut download_now = false;

        let backdrop_clicked = show_modal_backdrop(ctx, "sniffed_modal_backdrop", p, 640.0, |ui| {
            let Some(ActiveModal::Sniffed(state)) = self.modal.as_mut() else {
                return;
            };
            let title = state
                .title
                .clone()
                .unwrap_or_else(|| "浏览器检测到媒体资源".to_string());
            if modal_header(
                ui,
                &title,
                "勾选需要下载的媒体项，可自定义本次保存目录。",
                p,
            ) {
                close = true;
            }

            // UX-12：嗅探弹窗内可直接修改本次保存目录 + 全选/清空
            ui.add_space(4.0);
            aligned_row(ui, 30.0, |ui| {
                ui.label(
                    RichText::new("保存到")
                        .font(FontId::proportional(FONT_SM))
                        .color(p.text_secondary),
                );
                let dir_w = (ui.available_width() - 90.0).max(160.0);
                text_input(ui, &mut state.save_dir, "保存目录", dir_w, false, p);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if soft_btn(ui, "浏览…", p).clicked() {
                        if let Some(path) = shell::pick_folder(&state.save_dir) {
                            state.save_dir = path;
                        }
                    }
                });
            });

            ui.add_space(4.0);
            aligned_row(ui, 26.0, |ui| {
                let downloadable_count = state
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(idx, item)| downloadable(item) && !state.queued.contains(idx))
                    .count();
                ui.label(
                    RichText::new(format!(
                        "共识别 {} 项，可下载 {} 项",
                        state.items.len(),
                        downloadable_count
                    ))
                    .font(FontId::proportional(FONT_XS))
                    .color(p.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if chip_btn(ui, "清空", p, false).clicked() {
                        state.selected.clear();
                    }
                    if chip_btn(ui, "全选", p, false).clicked() {
                        for (idx, item) in state.items.iter().enumerate() {
                            if downloadable(item) && !state.queued.contains(&idx) {
                                state.selected.insert(idx);
                            }
                        }
                    }
                });
            });

            ui.add_space(4.0);
            hairline_divider(ui, p);
            ui.add_space(6.0);

            egui::ScrollArea::vertical()
                .id_salt("rdm_sniffed_scroll")
                .max_height(320.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (index, item) in state.items.iter().enumerate() {
                        let allowed = downloadable(item);
                        let queued = state.queued.contains(&index);
                        let mut checked = queued || state.selected.contains(&index);
                        let name = item.filename.clone().unwrap_or_else(|| item.url.clone());
                        let meta = candidate_meta(item);

                        Frame::new()
                            .fill(p.bg_card_alt)
                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                aligned_row(ui, 34.0, |ui| {
                                    ui.add_enabled_ui(allowed && !queued, |ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            if checked {
                                                state.selected.insert(index);
                                            } else {
                                                state.selected.remove(&index);
                                            }
                                        }
                                    });
                                    let text_w = (ui.available_width() - 90.0).max(160.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(text_w, 34.0),
                                        Layout::top_down(Align::LEFT),
                                        |ui| {
                                            let shown =
                                                elide_text(ui, &name, font_bold(FONT_BODY), text_w);
                                            ui.label(
                                                RichText::new(shown)
                                                    .font(font_bold(FONT_BODY))
                                                    .color(p.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(meta)
                                                    .font(font_mono(FONT_XS))
                                                    .color(p.text_muted),
                                            );
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if queued {
                                            pill(ui, "已加入", p.success_soft, p.success_text);
                                        } else if allowed {
                                            pill(ui, "可下载", p.info_soft, p.info_ink);
                                        } else {
                                            pill(ui, "仅识别", p.bg_card, p.text_muted);
                                        }
                                    });
                                });
                            });
                    }
                });

            if !state.message.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(&state.message)
                        .font(FontId::proportional(FONT_SM))
                        .color(p.success_text),
                );
            }

            ui.add_space(10.0);
            hairline_divider(ui, p);
            ui.add_space(8.0);

            let selected_n = state.selected.len();
            aligned_row(ui, 32.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn_label = if selected_n > 0 {
                        format!("下载所选 ({selected_n})")
                    } else {
                        "下载所选".to_string()
                    };
                    if ui
                        .add_enabled_ui(selected_n > 0, |ui| primary_btn(ui, &btn_label, p))
                        .inner
                        .clicked()
                    {
                        download_now = true;
                    }
                    if soft_btn(ui, "关闭", p).clicked() {
                        close = true;
                    }
                });
            });
        });

        if close || backdrop_clicked {
            self.close_modal();
        } else if download_now {
            self.download_sniffed();
        }
    }

    fn render_detail_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let Some(ActiveModal::Detail(task_id)) = self.modal.as_ref() else {
            return;
        };
        let task_id = task_id.clone();
        let Some(task) = self.tasks.iter().find(|t| t.id == task_id).cloned() else {
            self.close_modal();
            return;
        };

        let mut close = false;
        let mut open_proxy_settings = false;
        let mut copied: Option<(&'static str, String)> = None;
        let mut reveal = false;

        let backdrop_clicked = show_modal_backdrop(ctx, "detail_modal_backdrop", p, 560.0, |ui| {
            let name = display_name(&task);
            if modal_header(ui, "任务详情", &name, p) {
                close = true;
            }
            ui.add_space(4.0);
            hairline_divider(ui, p);
            ui.add_space(6.0);

            let (st_bg, st_fg) = match task.status {
                TaskStatus::Completed => (p.success_soft, p.success_text),
                TaskStatus::Failed => (p.danger_soft, p.danger_text),
                TaskStatus::Paused | TaskStatus::Canceled => (p.warn_soft, p.warn_text),
                TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying => {
                    (p.info_soft, p.info_ink)
                }
                TaskStatus::Queued => (p.bg_card_alt, p.text_muted),
            };
            aligned_row(ui, 26.0, |ui| {
                pill(ui, status_label(task.status), st_bg, st_fg);
                let size_desc = match task.total_size {
                    Some(total) => format!(
                        "{} / {}",
                        format_bytes(task.downloaded),
                        format_bytes(total)
                    ),
                    None => format!("已下载 {}（未知总大小）", format_bytes(task.downloaded)),
                };
                ui.label(
                    RichText::new(size_desc)
                        .font(font_mono(FONT_XS))
                        .color(p.text_secondary),
                );
                let range_desc = if task.supports_ranges {
                    format!("{} 连接 · 支持分段续传", task.connections)
                } else {
                    format!("{} 连接 · 单连接流", task.connections)
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(range_desc)
                            .font(FontId::proportional(FONT_XS))
                            .color(p.text_muted),
                    );
                });
            });

            ui.add_space(4.0);
            if detail_copy_box(ui, "下载地址", &task.url, p, false) {
                copied = Some(("已复制下载链接", task.url.clone()));
            }
            if let Some(ref referrer) = task.referrer {
                if !referrer.is_empty()
                    && detail_copy_box(ui, "来源页面 (Referer)", referrer, p, false)
                {
                    copied = Some(("已复制来源地址", referrer.clone()));
                }
            }
            detail_static_box(ui, "保存目录", &task.destination, p);

            if let Some(ref sha) = task.expected_sha256 {
                if !sha.is_empty() {
                    detail_static_box(ui, "预期 SHA-256", sha, p);
                }
            }
            if let Some(ref sha) = task.actual_sha256 {
                if !sha.is_empty() {
                    detail_static_box(ui, "实际 SHA-256", sha, p);
                }
            }
            if let Some(ref err) = task.error {
                if !err.is_empty() && detail_copy_box(ui, "错误详情", err, p, true) {
                    copied = Some(("已复制错误信息", err.clone()));
                }
            }

            ui.add_space(10.0);
            hairline_divider(ui, p);
            ui.add_space(8.0);
            aligned_row(ui, 32.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_btn(ui, "关闭", p).clicked() {
                        close = true;
                    }
                    if task
                        .error
                        .as_deref()
                        .is_some_and(|e| e.starts_with("代理初始化失败"))
                        && soft_btn(ui, "打开代理设置", p).clicked()
                    {
                        open_proxy_settings = true;
                    }
                    if soft_btn(ui, "打开目录", p).clicked() {
                        reveal = true;
                    }
                });
            });
        });

        if let Some((msg, text)) = copied {
            ctx.copy_text(text);
            self.toast_success(msg);
        }
        if reveal {
            shell::reveal_task(&task);
        }
        if open_proxy_settings {
            self.settings_draft.section = crate::app::SettingsSection::Network;
            self.open_settings_page();
            // 显式跳转到代理设置时直接收起弹窗，避免 pop_next_bridge_prompt 把用户拉回下载页。
            self.modal = None;
        } else if close || backdrop_clicked {
            self.close_modal();
        }
    }

    fn render_delete_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let Some(ActiveModal::Delete(delete_state)) = self.modal.as_ref() else {
            return;
        };
        let targets = delete_state.targets.clone();
        let count = targets.len();
        let title = if count == 1 {
            "删除任务".to_string()
        } else {
            format!("删除 {count} 个任务")
        };
        let mut decision: Option<Option<bool>> = None;

        let backdrop_clicked = show_modal_backdrop(ctx, "delete_modal_backdrop", p, 450.0, |ui| {
            let Some(ActiveModal::Delete(delete_state)) = self.modal.as_mut() else {
                return;
            };
            if modal_header(ui, &title, "默认仅删除任务记录。", p) {
                decision = Some(None);
            }

            // UX-03：明确列出将要删除的目标任务，防止误删不可见或错选任务
            ui.add_space(6.0);
            Frame::new()
                .fill(p.bg_card_alt)
                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let max_w = (ui.available_width() - 12.0).max(120.0);
                    for task in targets.iter().take(4) {
                        let shown = elide_text(
                            ui,
                            &format!("• {}", display_name(task)),
                            FontId::proportional(FONT_SM),
                            max_w,
                        );
                        ui.label(
                            RichText::new(shown)
                                .font(FontId::proportional(FONT_SM))
                                .color(p.text_primary),
                        );
                    }
                    if count > 4 {
                        ui.label(
                            RichText::new(format!("… 等共 {count} 个任务"))
                                .font(FontId::proportional(FONT_XS))
                                .color(p.text_muted),
                        );
                    }
                });

            ui.add_space(12.0);
            hairline_divider(ui, p);
            ui.add_space(8.0);
            ui.checkbox(&mut delete_state.with_files, "同时删除此任务创建的本地文件");
            aligned_row(ui, 32.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let confirm = if delete_state.with_files {
                        danger_btn(ui, "删除记录及文件", p)
                    } else {
                        primary_btn(ui, "仅删记录", p)
                    };
                    if confirm.clicked() {
                        decision = Some(Some(delete_state.with_files));
                    }
                    if soft_btn(ui, "取消", p).clicked() {
                        decision = Some(None);
                    }
                });
            });
        });

        if backdrop_clicked && decision.is_none() {
            self.close_modal();
        } else if let Some(choice) = decision {
            match choice {
                None => self.close_modal(),
                Some(with_file) => self.confirm_delete(with_file),
            }
        }
    }

    /// UX-13：退出停机阶段展示明确反馈遮罩，消除“点击退出后假死”疑虑。
    fn render_quitting_overlay(&self, ctx: &egui::Context, p: ThemePalette) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("rdm_quitting_overlay"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                let scrim = if p.is_dark {
                    Color32::from_black_alpha(175)
                } else {
                    Color32::from_black_alpha(120)
                };
                ui.painter().rect_filled(rect, CornerRadius::ZERO, scrim);
            });

        egui::Window::new("rdm_quitting_card")
            .id(egui::Id::new("rdm_quitting_card"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.add(egui::Spinner::new().size(16.0).color(p.info_text));
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("正在保存下载进度并退出…")
                                .font(font_bold(FONT_BODY))
                                .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new("安全中止活跃分段连接后将自动关闭窗口")
                                .font(FontId::proportional(FONT_XS))
                                .color(p.text_muted),
                        );
                    });
                });
            });
    }
}

fn modal_header(ui: &mut egui::Ui, title: &str, subtitle: &str, p: ThemePalette) -> bool {
    let mut closed = false;
    aligned_row(ui, 26.0, |ui| {
        let max_w = (ui.available_width() - 34.0).max(120.0);
        let shown = elide_text(ui, title, font_bold(17.0), max_w);
        ui.label(
            RichText::new(shown)
                .font(font_bold(17.0))
                .color(p.text_primary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
            if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(7), p.bg_card_alt);
            }
            icons::draw_win_close_icon(
                ui.painter(),
                rect.center(),
                if resp.hovered() {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
            if resp.on_hover_text("关闭 (Esc)").clicked() {
                closed = true;
            }
        });
    });
    if !subtitle.is_empty() {
        let shown_sub = elide_text(
            ui,
            subtitle,
            FontId::proportional(FONT_SM),
            ui.available_width().max(120.0),
        );
        ui.label(
            RichText::new(shown_sub)
                .font(FontId::proportional(FONT_SM))
                .color(p.text_muted),
        );
    }
    closed
}

fn detail_copy_box(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    p: ThemePalette,
    is_error: bool,
) -> bool {
    let mut copy_clicked = false;
    aligned_row(ui, 22.0, |ui| {
        ui.label(
            RichText::new(label)
                .font(FontId::proportional(FONT_XS))
                .color(if is_error {
                    p.danger_text
                } else {
                    p.text_secondary
                }),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if chip_btn(ui, "复制", p, false).clicked() {
                copy_clicked = true;
            }
        });
    });
    Frame::new()
        .fill(if is_error {
            p.danger_soft
        } else {
            p.bg_card_alt
        })
        .stroke(Stroke::new(
            1.0_f32,
            if is_error {
                p.danger_text.linear_multiply(0.4)
            } else {
                p.border_subtle
            },
        ))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(RichText::new(value).font(font_mono(FONT_XS)).color(
                    if is_error {
                        p.danger_text
                    } else {
                        p.text_primary
                    },
                ))
                .wrap(),
            );
        });
    copy_clicked
}

fn detail_static_box(ui: &mut egui::Ui, label: &str, value: &str, p: ThemePalette) {
    ui.label(
        RichText::new(label)
            .font(FontId::proportional(FONT_XS))
            .color(p.text_secondary),
    );
    Frame::new()
        .fill(p.bg_card_alt)
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(value)
                        .font(font_mono(FONT_XS))
                        .color(p.text_primary),
                )
                .wrap(),
            );
        });
}

fn show_modal_backdrop(
    ctx: &egui::Context,
    id: &str,
    p: ThemePalette,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let screen = ctx.screen_rect();
    let mut backdrop_clicked = false;
    egui::Area::new(egui::Id::new((id, "backdrop")))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            let scrim = if p.is_dark {
                Color32::from_black_alpha(150)
            } else {
                Color32::from_black_alpha(95)
            };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, scrim);
            if resp.clicked() {
                backdrop_clicked = true;
            }
        });

    let modal_frame = Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(20, 18))
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if p.is_dark { 110 } else { 36 }),
        });

    egui::Window::new(id)
        .id(egui::Id::new((id, "card")))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(modal_frame)
        .show(ctx, |ui| {
            ui.set_width(width.min(screen.width() - 48.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            content(ui);
        });

    backdrop_clicked
}

fn field_label(ui: &mut egui::Ui, text: &str, p: ThemePalette) {
    ui.label(
        RichText::new(text)
            .font(FontId::proportional(FONT_SM))
            .color(p.text_secondary),
    );
}

fn candidate_meta(item: &SniffedCandidate) -> String {
    let mut parts = Vec::new();
    if let Some(kind) = item.kind.as_deref() {
        parts.push(
            match kind {
                "image" => "图片",
                "video" => "视频",
                "audio" => "音频",
                "manifest" => "流媒体",
                _ => "媒体",
            }
            .to_string(),
        );
    }
    if let Some(ext) = &item.ext {
        parts.push(ext.to_uppercase());
    }
    if let (Some(width), Some(height)) = (item.width, item.height) {
        if width > 0 && height > 0 {
            parts.push(format!("{width}×{height}"));
        }
    }
    if let Some(bytes) = item.bytes {
        if bytes > 0 {
            parts.push(format_bytes(bytes));
        }
    }
    if parts.is_empty() {
        item.url.clone()
    } else {
        parts.join(" · ")
    }
}

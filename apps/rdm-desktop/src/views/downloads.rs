//! 下载中心页：快速添加栏、礼貌剪贴板提示、搜索与筛选分段、滚动任务表、行内动作与右键菜单。

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, Vec2,
};
use rdm_domain::{DownloadTask, TaskStatus};

use crate::app::{display_name, RdmApp};
use crate::format::{format_bytes, format_eta, format_speed, status_label};
use crate::shell;
use crate::tasks::{can_delete, can_pause, can_start, matches_filter, TaskFilter};
use crate::theme::{font_bold, font_mono, ThemePalette, FONT_BODY, FONT_SM, FONT_XS};
use crate::widgets::{
    aligned_row, card_frame, chip_btn, elide_text, hairline_divider, indeterminate_progress_bar,
    pill, primary_btn, progress_bar, row_action_btn, search_input, segmented_control, soft_btn,
    text_input,
};

enum RowAction {
    Start(String),
    Pause(String),
    Cancel(String),
    Reveal(DownloadTask),
    Inspect(String),
    CopyUrl(String),
    CopyError(String),
    Delete(DownloadTask),
}

struct ColWidths {
    check: f32,
    name: f32,
    size: f32,
    status: f32,
    prog: f32,
    speed: f32,
    eta: f32,
    action: f32,
}

impl RdmApp {
    pub fn render_downloads_page(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: ThemePalette,
    ) {
        // 顶部快速添加卡片（UX-08 一步直下 + UX-02 礼貌剪贴板建议条）
        card_frame(p).show(ui, |ui| {
            aligned_row(ui, 32.0, |ui| {
                let btn_space = 186.0;
                let input_w = (ui.available_width() - btn_space).max(200.0);
                let resp = text_input(
                    ui,
                    &mut self.quick_url,
                    "粘贴 HTTP / HTTPS 链接，按 Enter 直接开始下载…",
                    input_w,
                    false,
                    p,
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.quick_add();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if soft_btn(ui, "新建…", p)
                        .on_hover_text("打开完整新建对话框，自定义保存目录/文件名/校验 (Ctrl+N)")
                        .clicked()
                    {
                        self.open_add("", "", "");
                    }
                    if primary_btn(ui, "开始下载", p)
                        .on_hover_text("按默认目录和连接数直接开始下载 (Enter)")
                        .clicked()
                    {
                        self.quick_add();
                    }
                });
            });

            // UX-02：礼貌的剪贴板链接建议条（不抢占输入框）
            if let Some(clip_url) = self.pending_clipboard.clone() {
                ui.add_space(6.0);
                let mut clear_clip = false;
                let mut fill_clip = false;
                let mut download_clip = false;

                Frame::new()
                    .fill(p.info_soft)
                    .stroke(Stroke::new(1.0_f32, p.info_text.linear_multiply(0.42)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        aligned_row(ui, 26.0, |ui| {
                            ui.label(
                                RichText::new("剪贴板检测到链接")
                                    .font(font_bold(FONT_XS))
                                    .color(p.info_ink),
                            );
                            let url_w = (ui.available_width() - 208.0).max(100.0);
                            let shown = elide_text(ui, &clip_url, font_mono(FONT_XS), url_w);
                            ui.label(
                                RichText::new(shown)
                                    .font(font_mono(FONT_XS))
                                    .color(p.text_secondary),
                            )
                            .on_hover_text(&clip_url);

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if row_action_btn(ui, "忽略", p, false).clicked() {
                                    clear_clip = true;
                                }
                                if row_action_btn(ui, "填入", p, false).clicked() {
                                    fill_clip = true;
                                }
                                if row_action_btn(ui, "直接下载", p, true).clicked() {
                                    download_clip = true;
                                }
                            });
                        });
                    });

                if download_clip {
                    let dest = self.settings.download_dir.clone();
                    match self.enqueue_to(&clip_url, "", "", &dest) {
                        Ok(()) => {
                            self.pending_clipboard = None;
                            if matches!(self.filter, TaskFilter::Completed | TaskFilter::Other) {
                                self.filter = TaskFilter::All;
                            }
                            self.toast_success("已直接开始下载剪贴板链接");
                        }
                        Err(error) => self.toast_error(format!("添加失败：{error}")),
                    }
                } else if fill_clip {
                    self.quick_url = clip_url;
                    self.pending_clipboard = None;
                } else if clear_clip {
                    self.pending_clipboard = None;
                }
            }
        });

        // 主任务表 Bento 卡片
        let mut visible = self.visible_indices();
        let counts = count_tasks(&self.tasks);
        let selected_count = self.selected.len();
        let mut start_enabled = false;
        let mut pause_enabled = false;
        let mut delete_enabled = false;
        for &index in &visible {
            let task = &self.tasks[index];
            let targeted = if self.selected.is_empty() {
                self.focused.as_ref() == Some(&task.id)
            } else {
                self.selected.contains(&task.id)
            };
            if targeted {
                start_enabled |= can_start(task);
                pause_enabled |= can_pause(task);
                delete_enabled |= can_delete(task);
            }
        }
        let reveal_enabled = self.focused.is_some() && selected_count == 0;
        let completed_count = counts[2];

        let card_height = ui.available_height().max(260.0);
        let mut pending_action: Option<RowAction> = None;

        card_frame(p).show(ui, |ui| {
            ui.set_min_height((card_height - 28.0).max(220.0));

            // 工具栏行
            aligned_row(ui, 30.0, |ui| {
                ui.label(
                    RichText::new("下载任务")
                        .font(font_bold(14.5))
                        .color(p.text_primary),
                );
                let sub = if selected_count > 0 {
                    format!("已选 {selected_count} 项")
                } else {
                    format!("{} 个项目", visible.len())
                };
                ui.label(
                    RichText::new(sub)
                        .font(FontId::proportional(FONT_SM))
                        .color(p.text_muted),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add_enabled_ui(delete_enabled, |ui| chip_btn(ui, "删除", p, true))
                        .inner
                        .clicked()
                    {
                        let targets = if self.selected.is_empty() {
                            self.focused_task().into_iter().collect()
                        } else {
                            self.selected_tasks()
                        };
                        self.request_delete(targets);
                    }
                    if ui
                        .add_enabled_ui(completed_count > 0, |ui| {
                            chip_btn(ui, "清理已完成", p, false)
                        })
                        .inner
                        .on_hover_text("仅清理已完成任务记录，保留本地文件")
                        .clicked()
                    {
                        self.clear_completed();
                        visible = self.visible_indices();
                    }
                    if ui
                        .add_enabled_ui(reveal_enabled, |ui| chip_btn(ui, "打开目录", p, false))
                        .inner
                        .clicked()
                    {
                        if let Some(task) = self.focused_task() {
                            shell::reveal_task(&task);
                        }
                    }
                    if ui
                        .add_enabled_ui(pause_enabled, |ui| chip_btn(ui, "暂停", p, false))
                        .inner
                        .clicked()
                    {
                        self.run_targets(can_pause, |manager, id| {
                            manager.pause(id).map_err(|error| error.to_string())
                        });
                    }
                    if ui
                        .add_enabled_ui(start_enabled, |ui| chip_btn(ui, "开始", p, false))
                        .inner
                        .clicked()
                    {
                        self.run_targets(can_start, |manager, id| {
                            manager.start(id).map_err(|error| error.to_string())
                        });
                    }
                });
            });

            ui.add_space(4.0);

            // 分段筛选条 + 搜索框（UX-03：切换筛选或搜索时清理隐藏选中态）
            let filter_opts = [
                (TaskFilter::All, format!("全部 {}", counts[0])),
                (TaskFilter::Active, format!("进行中 {}", counts[1])),
                (TaskFilter::Completed, format!("已完成 {}", counts[2])),
                (TaskFilter::Other, format!("其他 {}", counts[3])),
            ];
            aligned_row(ui, 30.0, |ui| {
                let seg_w = (ui.available_width() - 220.0).clamp(280.0, 410.0);
                if let Some(next_filter) = segmented_control(
                    ui,
                    "task_filter",
                    self.filter,
                    &filter_opts,
                    Vec2::new(seg_w, 30.0),
                    FONT_SM,
                    p,
                ) {
                    self.filter = next_filter;
                    self.selected.clear();
                    self.prune_hidden_selection();
                    visible = self.visible_indices();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if !self.task_search.is_empty() && chip_btn(ui, "清空", p, false).clicked() {
                        self.task_search.clear();
                        self.prune_hidden_selection();
                    visible = self.visible_indices();
                    }
                    let search_w = ui.available_width().clamp(140.0, 220.0);
                    let search_resp = search_input(
                        ui,
                        &mut self.task_search,
                        "搜索文件名或链接…",
                        search_w,
                        p,
                    );
                    if search_resp.changed() {
                        self.prune_hidden_selection();
                    visible = self.visible_indices();
                    }
                });
            });

            ui.add_space(4.0);
            hairline_divider(ui, p);

            // 表头
            let mut all_selected = !visible.is_empty() && visible.iter().all(|&i| self.selected.contains(&self.tasks[i].id));

            let col_check = 28.0;
            let col_size = 90.0;
            let col_status = 74.0;
            let col_prog = 136.0;
            let col_speed = 88.0;
            let col_eta = 74.0;
            let col_action = 64.0;
            let fixed_sum = col_check
                + col_size
                + col_status
                + col_prog
                + col_speed
                + col_eta
                + col_action
                + 48.0;
            let cols = ColWidths {
                check: col_check,
                name: (ui.available_width() - fixed_sum).max(160.0),
                size: col_size,
                status: col_status,
                prog: col_prog,
                speed: col_speed,
                eta: col_eta,
                action: col_action,
            };

            aligned_row(ui, 28.0, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                fixed_cell(
                    ui,
                    cols.check,
                    24.0,
                    Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        if ui.checkbox(&mut all_selected, "").changed() {
                            for &index in &visible {
                                let id = &self.tasks[index].id;
                                if all_selected {
                                    self.selected.insert(id.clone());
                                } else {
                                    self.selected.remove(id);
                                }
                            }
                        }
                    },
                );
                header_cell(ui, cols.name, "文件", p);
                header_cell(ui, cols.size, "大小", p);
                header_cell(ui, cols.status, "状态", p);
                header_cell(ui, cols.prog, "进度", p);
                header_cell(ui, cols.speed, "速度", p);
                header_cell(ui, cols.eta, "剩余", p);
                header_cell(ui, cols.action, "操作", p);
            });

            hairline_divider(ui, p);

            // 可滚动任务行
            let list_h = ui.available_height().max(120.0);
            egui::ScrollArea::vertical()
                .id_salt("rdm_task_scroll")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    if visible.is_empty() {
                        ui.add_space(48.0);
                        ui.vertical_centered(|ui| {
                            if !self.task_search.trim().is_empty() {
                                ui.label(
                                    RichText::new("没有匹配的任务")
                                        .font(font_bold(15.0))
                                        .color(p.text_secondary),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("尝试调整搜索关键词，或切换到「全部」筛选查看")
                                        .font(FontId::proportional(FONT_SM))
                                        .color(p.text_muted),
                                );
                                ui.add_space(12.0);
                                if soft_btn(ui, "清空搜索", p).clicked() {
                                    self.task_search.clear();
                                    self.prune_hidden_selection();
                    visible = self.visible_indices();
                                }
                            } else {
                                ui.label(
                                    RichText::new("还没有下载任务")
                                        .font(font_bold(15.0))
                                        .color(p.text_secondary),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("粘贴直链按 Enter 直接下载，或通过浏览器扩展与媒体解析创建任务")
                                        .font(FontId::proportional(FONT_SM))
                                        .color(p.text_muted),
                                );
                                ui.add_space(12.0);
                                if primary_btn(ui, "新建下载", p).clicked() {
                                    self.open_add("", "", "");
                                }
                            }
                        });
                    } else {
                        let spacing = ui.spacing().item_spacing.y;
                        let mut offset = 0.0;
                        let mut first = true;
                        for &index in &visible {
                            let task = &self.tasks[index];
                            let height = task_row_height(task);
                            if offset + height >= viewport.top() && offset <= viewport.bottom() {
                                if first {
                                    ui.add_space(offset);
                                    first = false;
                                }
                                let task = task.clone();
                                let action = ui.push_id(&task.id, |ui| self.render_task_row(ui, &task, p, &cols)).inner;
                                if action.is_some() { pending_action = action; }
                            }
                            offset += height + spacing;
                        }
                        ui.set_min_height(offset - spacing);
                    }
                });
        });

        if let Some(action) = pending_action {
            match action {
                RowAction::Start(id) => {
                    if let Err(error) = self.manager.start(&id) {
                        self.toast_error(format!("启动失败：{error}"));
                    }
                }
                RowAction::Pause(id) => {
                    if let Err(error) = self.manager.pause(&id) {
                        self.toast_error(format!("暂停失败：{error}"));
                    }
                }
                RowAction::Cancel(id) => {
                    if let Err(error) = self.manager.cancel(&id) {
                        self.toast_error(format!("取消失败：{error}"));
                    }
                }
                RowAction::Reveal(task) => shell::reveal_task(&task),
                RowAction::Inspect(id) => self.open_detail(id),
                RowAction::CopyUrl(url) => {
                    ctx.copy_text(url);
                    self.toast_success("已复制下载链接");
                }
                RowAction::CopyError(err) => {
                    ctx.copy_text(err);
                    self.toast_success("已复制错误信息");
                }
                RowAction::Delete(task) => self.request_delete(vec![task]),
            }
        }
    }

    fn render_task_row(
        &mut self,
        ui: &mut egui::Ui,
        task: &DownloadTask,
        p: ThemePalette,
        cols: &ColWidths,
    ) -> Option<RowAction> {
        let has_error = task.error.as_deref().is_some_and(|e| !e.is_empty());
        let row_h = task_row_height(task);
        let full_w = ui.available_width().max(1.0);
        let focused = self.focused.as_deref() == Some(task.id.as_str());
        let mut is_selected = self.selected.contains(&task.id);

        let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::click());
        // UX-06：选中/聚焦行采用中性浅灰底 + 石板蓝左侧指示条，与陶土橙主操作色彻底区分
        let bg = if focused {
            p.bg_selected
        } else if row_resp.hovered() {
            p.bg_nav_hover.linear_multiply(0.65)
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::same(8), bg);
        }
        if focused {
            let stripe = Rect::from_min_max(
                Pos2::new(row_rect.left() + 1.5, row_rect.top() + 6.0),
                Pos2::new(row_rect.left() + 4.0, row_rect.bottom() - 6.0),
            );
            ui.painter()
                .rect_filled(stripe, CornerRadius::same(2), p.info_text);
        }
        ui.painter().line_segment(
            [
                Pos2::new(row_rect.left() + 4.0, row_rect.bottom()),
                Pos2::new(row_rect.right() - 4.0, row_rect.bottom()),
            ],
            Stroke::new(1.0_f32, p.border_subtle),
        );

        let mut action = None;
        let mut inner_clicked = false;

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 6.0;

        // 复选框
        fixed_cell(
            &mut child,
            cols.check,
            row_h,
            Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                if ui.checkbox(&mut is_selected, "").changed() {
                    inner_clicked = true;
                    if is_selected {
                        self.selected.insert(task.id.clone());
                    } else {
                        self.selected.remove(&task.id);
                    }
                    self.focused = Some(task.id.clone());
                }
            },
        );

        // 文件名 + 失败原因（悬停可查看完整错误信息，UX-11）
        let name = display_name(task);
        fixed_cell(
            &mut child,
            cols.name,
            row_h,
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.add_space(if has_error { 7.0 } else { 13.0 });
                let shown_name =
                    elide_text(ui, &name, font_bold(FONT_BODY), (cols.name - 8.0).max(40.0));
                let name_lbl = ui.label(
                    RichText::new(shown_name)
                        .font(font_bold(FONT_BODY))
                        .color(p.text_primary),
                );
                if name != task.url {
                    name_lbl.on_hover_text(&name);
                }
                if let Some(err) = task.error.as_deref() {
                    if !err.is_empty() {
                        let shown_err = elide_text(
                            ui,
                            err,
                            FontId::proportional(FONT_XS),
                            (cols.name - 8.0).max(40.0),
                        );
                        ui.label(
                            RichText::new(shown_err)
                                .font(FontId::proportional(FONT_XS))
                                .color(p.danger_text),
                        )
                        .on_hover_text(err);
                    }
                }
            },
        );

        // UX-01：未知总大小（如 HLS / 分块传输）明确展示「已下 xx MB」，不再显示误导性的 "— / 0%"
        let unknown_active = task.total_size.is_none() && task.status.is_active();
        let size_text = if task.status == TaskStatus::Completed {
            task.total_size
                .or((task.downloaded > 0).then_some(task.downloaded))
                .map(format_bytes)
                .unwrap_or_else(|| "0 B".to_string())
        } else if let Some(total) = task.total_size {
            format_bytes(total)
        } else if task.downloaded > 0 {
            format!("已下 {}", format_bytes(task.downloaded))
        } else {
            "—".to_string()
        };
        mono_cell(&mut child, cols.size, row_h, &size_text, p.text_secondary);

        // 状态徽章（UX-06：进行中采用石板蓝）
        let (st_bg, st_fg) = status_colors(task.status, p);
        fixed_cell(
            &mut child,
            cols.status,
            row_h,
            Layout::left_to_right(Align::Center),
            |ui| {
                pill(ui, status_label(task.status), st_bg, st_fg);
            },
        );

        // 进度条 + 百分比（UX-01 + UX-06）
        let bar_w = (cols.prog - 44.0).max(56.0);
        let bar_color = match task.status {
            TaskStatus::Completed => p.success_text,
            TaskStatus::Failed => p.danger_text,
            TaskStatus::Paused | TaskStatus::Canceled => p.warn_text,
            _ => p.info_text,
        };
        fixed_cell(
            &mut child,
            cols.prog,
            row_h,
            Layout::left_to_right(Align::Center),
            |ui| {
                if task.status == TaskStatus::Completed {
                    progress_bar(ui, bar_w, 1.0, p.success_text, p);
                    ui.label(
                        RichText::new("100%")
                            .font(font_mono(FONT_XS))
                            .color(p.success_text),
                    );
                } else if unknown_active {
                    indeterminate_progress_bar(ui, bar_w, p.info_text, p);
                    ui.label(
                        RichText::new("—")
                            .font(font_mono(FONT_XS))
                            .color(p.text_muted),
                    );
                } else if task.total_size.is_none() {
                    progress_bar(ui, bar_w, 0.0, bar_color, p);
                    ui.label(
                        RichText::new("—")
                            .font(font_mono(FONT_XS))
                            .color(p.text_muted),
                    );
                } else {
                    let progress = task.progress() as f32;
                    progress_bar(ui, bar_w, progress, bar_color, p);
                    ui.label(
                        RichText::new(format!("{:.0}%", (progress * 100.0).clamp(0.0, 100.0)))
                            .font(font_mono(FONT_XS))
                            .color(p.text_muted),
                    );
                }
            },
        );

        // 速度
        let speed = self.speeds.get(&task.id).copied().unwrap_or(0.0);
        let speed_text = if task.status.is_active() {
            format_speed(speed)
        } else {
            "—".to_string()
        };
        mono_cell(&mut child, cols.speed, row_h, &speed_text, p.text_secondary);

        // 剩余时间
        let eta = if task.status.is_active() {
            format_eta(task.total_size, task.downloaded, speed)
        } else {
            "—".to_string()
        };
        mono_cell(&mut child, cols.eta, row_h, &eta, p.text_muted);

        // UX-10：行内主操作按钮（就近操作，无需先选行再回顶部工具栏）
        fixed_cell(
            &mut child,
            cols.action,
            row_h,
            Layout::left_to_right(Align::Center),
            |ui| {
                if can_pause(task) {
                    if row_action_btn(ui, "暂停", p, false).clicked() {
                        inner_clicked = true;
                        action = Some(RowAction::Pause(task.id.clone()));
                    }
                } else if task.status == TaskStatus::Failed {
                    if row_action_btn(ui, "重试", p, true).clicked() {
                        inner_clicked = true;
                        action = Some(RowAction::Start(task.id.clone()));
                    }
                } else if can_start(task) {
                    if row_action_btn(ui, "继续", p, false).clicked() {
                        inner_clicked = true;
                        action = Some(RowAction::Start(task.id.clone()));
                    }
                } else if task.status == TaskStatus::Completed
                    && row_action_btn(ui, "目录", p, false).clicked()
                {
                    inner_clicked = true;
                    action = Some(RowAction::Reveal(task.clone()));
                }
            },
        );

        if !inner_clicked && row_resp.clicked() {
            self.focused = Some(task.id.clone());
        }
        if !inner_clicked && row_resp.double_clicked() {
            action = Some(RowAction::Reveal(task.clone()));
        }
        if row_resp.secondary_clicked() {
            self.focused = Some(task.id.clone());
        }

        // 右键菜单（UX-11：补充任务详情、复制链接与复制完整错误）
        row_resp.context_menu(|ui| {
            ui.set_min_width(164.0);
            if can_start(task) && ui.button("开始 / 继续").clicked() {
                action = Some(RowAction::Start(task.id.clone()));
                ui.close_menu();
            }
            if can_pause(task) && ui.button("暂停").clicked() {
                action = Some(RowAction::Pause(task.id.clone()));
                ui.close_menu();
            }
            if task.status != TaskStatus::Completed && ui.button("取消").clicked() {
                action = Some(RowAction::Cancel(task.id.clone()));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("在文件夹中显示").clicked() {
                action = Some(RowAction::Reveal(task.clone()));
                ui.close_menu();
            }
            if ui.button("查看任务详情…").clicked() {
                action = Some(RowAction::Inspect(task.id.clone()));
                ui.close_menu();
            }
            if ui.button("复制下载链接").clicked() {
                action = Some(RowAction::CopyUrl(task.url.clone()));
                ui.close_menu();
            }
            if let Some(err) = task.error.as_deref() {
                if !err.is_empty() && ui.button("复制错误信息").clicked() {
                    action = Some(RowAction::CopyError(err.to_string()));
                    ui.close_menu();
                }
            }
            if can_delete(task) {
                ui.separator();
                if ui.button("删除任务…").clicked() {
                    action = Some(RowAction::Delete(task.clone()));
                    ui.close_menu();
                }
            }
        });

        action
    }
}

fn task_row_height(task: &DownloadTask) -> f32 {
    if task.error.as_deref().is_some_and(|e| !e.is_empty()) {
        56.0
    } else {
        44.0
    }
}

/// 锁定精确列宽的单元格容器：使用 `allocate_space` 强制按 `width × height` 推进游标，
/// 防止 `allocate_ui_with_layout` 因内容较短而回缩导致表头与任务行错位。
fn fixed_cell<R>(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    layout: Layout,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let (_id, rect) = ui.allocate_space(Vec2::new(width, height));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add_contents(&mut child)
}

fn header_cell(ui: &mut egui::Ui, width: f32, text: &str, p: ThemePalette) {
    fixed_cell(
        ui,
        width,
        24.0,
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                RichText::new(text)
                    .font(font_bold(FONT_XS))
                    .color(p.text_muted),
            );
        },
    );
}

fn mono_cell(ui: &mut egui::Ui, width: f32, height: f32, text: &str, color: Color32) {
    fixed_cell(
        ui,
        width,
        height,
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(text).font(font_mono(FONT_SM)).color(color));
        },
    );
}

fn count_tasks(tasks: &[DownloadTask]) -> [usize; 4] {
    [
        tasks.len(),
        tasks
            .iter()
            .filter(|task| matches_filter(task, TaskFilter::Active))
            .count(),
        tasks
            .iter()
            .filter(|task| matches_filter(task, TaskFilter::Completed))
            .count(),
        tasks
            .iter()
            .filter(|task| matches_filter(task, TaskFilter::Other))
            .count(),
    ]
}

fn status_colors(status: TaskStatus, p: ThemePalette) -> (Color32, Color32) {
    match status {
        TaskStatus::Completed => (p.success_soft, p.success_text),
        TaskStatus::Failed => (p.danger_soft, p.danger_text),
        TaskStatus::Paused | TaskStatus::Canceled => (p.warn_soft, p.warn_text),
        TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying => {
            (p.info_soft, p.info_ink)
        }
        TaskStatus::Queued => (p.bg_card_alt, p.text_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_cell_preserves_exact_column_width_for_short_labels() {
        let ctx = egui::Context::default();
        let mut x_positions = Vec::new();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    aligned_row(ui, 28.0, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let widths = [28.0_f32, 300.0, 90.0, 74.0];
                        for w in widths {
                            let x = ui.cursor().left();
                            x_positions.push(x);
                            fixed_cell(ui, w, 24.0, Layout::left_to_right(Align::Center), |ui| {
                                ui.label("短");
                            });
                        }
                    });
                });
            },
        );
        assert_eq!(x_positions.len(), 4);
        assert!((x_positions[1] - x_positions[0] - 34.0).abs() < 0.5);
        assert!((x_positions[2] - x_positions[1] - 306.0).abs() < 0.5);
        assert!((x_positions[3] - x_positions[2] - 96.0).abs() < 0.5);
    }
}

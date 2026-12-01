//! 页面布局与无边框壳顶栏/侧边栏。

mod dialogs;
mod downloads;
mod media;
mod settings;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, PointerButton, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2,
};

use crate::app::{MessageKind, Page, RdmApp, SettingsSection, APP_VERSION};
use crate::format::format_speed;
use crate::icons;
use crate::theme::{font_bold, font_mono, ThemePalette, FONT_SM, FONT_XS};
use crate::widgets::{
    aligned_row, clickable_status_pill, draw_status_pill, elide_text, galley_center_y,
};

impl RdmApp {
    /// 68px 极简垂直图标导航栏（与 `game-accel-rs` 保持一致）。
    pub fn render_sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: ThemePalette) {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);

        let (active_count, _) = self.active_summary();
        let (brand_slot, brand_resp) =
            ui.allocate_exact_size(Vec2::new(52.0, 40.0), Sense::click_and_drag());
        if brand_resp.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let hover_t = ctx.animate_bool_responsive(brand_resp.id, brand_resp.hovered());
        let logo_rect = Rect::from_center_size(brand_slot.center(), Vec2::splat(36.0));
        icons::draw_brand_logo(ui.painter(), logo_rect, p, active_count > 0, hover_t);
        let status_hint = if active_count > 0 {
            format!("下载中（{active_count} 个任务）")
        } else {
            "本地服务运行中".to_string()
        };
        brand_resp.on_hover_text(format!("RDM {APP_VERSION} · {status_hint}"));

        ui.add_space(12.0);

        let items = [
            (Page::Downloads, 0u8, "下载"),
            (Page::Media, 1u8, "解析"),
            (Page::Settings, 2u8, "设置"),
        ];
        for (page, icon_kind, label) in items {
            self.draw_rail_item(ui, page, icon_kind, label, p);
        }

        // 底部版本号与引擎在线指示点
        let remaining = ui.available_height();
        if remaining > 44.0 {
            ui.add_space(remaining - 42.0);
        }
        let (div_rect, _) = ui.allocate_exact_size(Vec2::new(52.0, 6.0), Sense::hover());
        ui.painter().line_segment(
            [
                Pos2::new(div_rect.center().x - 14.0, div_rect.center().y),
                Pos2::new(div_rect.center().x + 14.0, div_rect.center().y),
            ],
            Stroke::new(1.0_f32, p.border_subtle),
        );

        let (foot_rect, foot_resp) = ui.allocate_exact_size(Vec2::new(52.0, 30.0), Sense::click());
        if foot_resp.hovered() {
            ui.painter()
                .rect_filled(foot_rect, CornerRadius::same(7), p.bg_nav_hover);
        }
        let dot_col = if active_count > 0 {
            p.info_text
        } else {
            p.success_text
        };
        ui.painter().circle_filled(
            Pos2::new(foot_rect.center().x, foot_rect.top() + 7.0),
            3.2,
            dot_col,
        );
        let ver_galley =
            ui.fonts(|f| f.layout_no_wrap(APP_VERSION.to_string(), font_mono(10.0), p.text_muted));
        ui.painter().galley(
            Pos2::new(
                foot_rect.center().x - ver_galley.size().x * 0.5,
                foot_rect.bottom() - ver_galley.size().y - 1.0,
            ),
            ver_galley,
            p.text_muted,
        );
        if foot_resp
            .on_hover_text(format!(
                "下载引擎在线 · 本地桥 127.0.0.1:{}（点击检查更新）",
                rdm_bridge::BRIDGE_PORT
            ))
            .clicked()
        {
            self.settings_draft.section = SettingsSection::Appearance;
            self.page = Page::Settings;
        }
    }

    fn draw_rail_item(
        &mut self,
        ui: &mut egui::Ui,
        page: Page,
        icon_kind: u8,
        label: &str,
        p: ThemePalette,
    ) {
        let active = self.page == page;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(52.0, 46.0), Sense::click());
        let painter = ui.painter();

        if active {
            if p.card_shadow != egui::Shadow::NONE {
                painter.add(p.card_shadow.as_shape(rect, CornerRadius::same(10)));
            }
            painter.rect_filled(rect, CornerRadius::same(10), p.bg_nav_active);
            if p.is_dark {
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    Stroke::new(1.0_f32, p.border_subtle),
                    StrokeKind::Inside,
                );
            }
        } else if resp.hovered() {
            painter.rect_filled(rect, CornerRadius::same(10), p.bg_nav_hover);
        }

        let fg = if active {
            p.text_primary
        } else if resp.hovered() {
            p.text_secondary
        } else {
            p.text_muted
        };
        icons::draw_nav_icon(
            painter,
            Pos2::new(rect.center().x, rect.top() + 15.5),
            icon_kind,
            fg,
        );

        let font = if active {
            font_bold(FONT_XS)
        } else {
            FontId::proportional(FONT_XS)
        };
        let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, fg));
        let label_cy = rect.bottom() - 10.5;
        let label_y = if galley.mesh_bounds.is_positive() {
            label_cy - galley.mesh_bounds.center().y
        } else {
            label_cy - galley.size().y * 0.5
        };
        painter.galley(
            Pos2::new(rect.center().x - galley.size().x * 0.5, label_y),
            galley,
            fg,
        );
        let has_update = page == Page::Settings && self.updater.has_new_version();
        if has_update {
            painter.circle_filled(
                Pos2::new(rect.right() - 8.5, rect.top() + 8.5),
                3.4,
                p.success_text,
            );
        } else if page == Page::Settings && self.proxy_dirty {
            painter.circle_filled(
                Pos2::new(rect.right() - 8.5, rect.top() + 8.5),
                3.2,
                p.warn_text,
            );
        }
        let resp = if has_update {
            resp.on_hover_text("发现新版本，点击前往设置检查更新")
        } else if page == Page::Settings && self.proxy_dirty {
            resp.on_hover_text("网络代理有未应用的草稿")
        } else {
            resp
        };
        if resp.clicked() {
            if page == Page::Settings {
                if has_update {
                    self.settings_draft.section = SettingsSection::Appearance;
                }
                self.open_settings_page();
            } else {
                self.page = page;
            }
        }
    }

    /// 右侧无边框工作台：28px 顶栏（标题 + 桥地址 + 状态胶囊 + 主题切换 + 窗口按钮）与主内容区。
    pub fn render_right_workspace(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: ThemePalette,
    ) {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);

        aligned_row(ui, 28.0, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let page_title = match self.page {
                Page::Downloads => "下载中心",
                Page::Media => "媒体解析",
                Page::Settings => "偏好设置",
            };
            let title_resp = ui.add(
                egui::Label::new(
                    RichText::new(page_title)
                        .font(font_bold(16.0))
                        .color(p.text_primary),
                )
                .sense(Sense::click_and_drag()),
            );
            let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            if title_resp.drag_started_by(PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if title_resp.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
            }

            // 浏览器扩展本地桥地址徽章（含在线绿点，点击复制）
            let bridge_addr = format!("127.0.0.1:{}", rdm_bridge::BRIDGE_PORT);
            let port_galley =
                ui.fonts(|f| f.layout_no_wrap(bridge_addr.clone(), font_mono(11.5), p.text_muted));
            let (p_rect, p_resp) = ui
                .allocate_exact_size(Vec2::new(port_galley.size().x + 26.0, 22.0), Sense::click());
            ui.painter().rect_filled(
                p_rect,
                CornerRadius::same(6),
                if p_resp.hovered() {
                    p.bg_nav_hover
                } else {
                    p.bg_card_alt
                },
            );
            ui.painter().circle_filled(
                Pos2::new(p_rect.left() + 9.0, p_rect.center().y),
                2.7,
                p.success_text,
            );
            let port_y = galley_center_y(p_rect, &port_galley);
            ui.painter().galley(
                Pos2::new(p_rect.left() + 17.0, port_y),
                port_galley,
                p.text_muted,
            );
            if p_resp
                .on_hover_text("浏览器扩展本地 HTTP 桥在线，点击复制地址")
                .clicked()
            {
                ctx.copy_text(format!("http://{bridge_addr}"));
                self.toast_success("已复制本地桥地址");
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;

                // 关闭按钮
                let (c_rect, c_resp) =
                    ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                if c_resp.hovered() {
                    ui.painter()
                        .rect_filled(c_rect, CornerRadius::same(7), p.danger_soft);
                }
                icons::draw_win_close_icon(
                    ui.painter(),
                    c_rect.center(),
                    if c_resp.hovered() {
                        p.danger_text
                    } else {
                        p.text_secondary
                    },
                );
                let close_tip = if self.settings.minimize_to_tray && self.tray_installed {
                    "最小化到系统托盘"
                } else {
                    "退出 RDM"
                };
                if c_resp.on_hover_text(close_tip).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }

                // 最大化 / 还原
                let (x_rect, x_resp) =
                    ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                if x_resp.hovered() {
                    ui.painter()
                        .rect_filled(x_rect, CornerRadius::same(7), p.bg_card_alt);
                }
                icons::draw_win_max_icon(
                    ui.painter(),
                    x_rect.center(),
                    is_maximized,
                    p.text_secondary,
                );
                if x_resp
                    .on_hover_text(if is_maximized {
                        "还原窗口"
                    } else {
                        "最大化"
                    })
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                }

                // 最小化
                let (m_rect, m_resp) =
                    ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                if m_resp.hovered() {
                    ui.painter()
                        .rect_filled(m_rect, CornerRadius::same(7), p.bg_card_alt);
                }
                icons::draw_win_min_icon(ui.painter(), m_rect.center(), p.text_secondary);
                if m_resp.on_hover_text("最小化").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }

                // 亮暗主题一键切换
                let (t_rect, t_resp) =
                    ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                if t_resp.hovered() {
                    ui.painter()
                        .rect_filled(t_rect, CornerRadius::same(7), p.bg_card_alt);
                }
                icons::draw_theme_icon(ui.painter(), t_rect.center(), p.is_dark, p.text_secondary);
                if t_resp
                    .on_hover_text(if p.is_dark {
                        "切换浅色主题"
                    } else {
                        "切换深色主题"
                    })
                    .clicked()
                {
                    self.toggle_theme_now(ctx);
                }

                // 全局下载状态胶囊（UX-06：传输活跃态使用石板蓝，与陶土橙主按钮解耦）
                let (active_count, total_speed) = self.active_summary();
                if active_count > 0 {
                    let text = if total_speed > 0.0 {
                        format!("下载中 {active_count} · {}", format_speed(total_speed))
                    } else {
                        format!("进行中 {active_count}")
                    };
                    draw_status_pill(ui, &text, p.info_text, p.info_soft, p.info_ink, p.info_text);
                } else {
                    draw_status_pill(
                        ui,
                        "引擎就绪",
                        p.success_text,
                        p.bg_card,
                        p.text_secondary,
                        p.border_subtle,
                    );
                }

                // UX-09：浏览器扩展待确认队列提醒胶囊
                if !self.pending_bridge.is_empty() {
                    let q_text = format!("待确认 {} 条", self.pending_bridge.len());
                    if clickable_status_pill(
                        ui,
                        &q_text,
                        p.warn_text,
                        p.warn_soft,
                        p.warn_text,
                        p.warn_text,
                    )
                    .on_hover_text("点击打开下一条来自浏览器扩展的待确认请求")
                    .clicked()
                    {
                        self.pop_next_bridge_prompt();
                    }
                }

                // 剩余顶栏空白作为拖动条
                let gap_w = ui.available_width();
                if gap_w > 6.0 {
                    let (_, gap_resp) =
                        ui.allocate_exact_size(Vec2::new(gap_w, 28.0), Sense::click_and_drag());
                    if gap_resp.drag_started_by(PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if gap_resp.double_clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                    }
                }
            });
        });

        ui.add_space(8.0);

        let avail_w = ui.available_width();
        let avail_h = ui.available_height();
        let content_w = avail_w.min(1180.0);
        let side_pad = ((avail_w - content_w) * 0.5).max(0.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if side_pad > 0.0 {
                ui.add_space(side_pad);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(content_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);
                    ui.set_width(content_w);
                    match self.page {
                        Page::Downloads => self.render_downloads_page(ui, ctx, p),
                        Page::Media => self.render_media_page(ui, p),
                        Page::Settings => self.render_settings_page(ui, ctx, p),
                    }
                },
            );
        });
    }

    /// 底部居中轻提示浮层（按 [`MessageKind`] 渲染语义点色与边框）。
    pub fn render_toast_overlay(&mut self, ctx: &egui::Context, right_rect: Rect, p: ThemePalette) {
        let Some(toast) = self.toast.clone() else {
            return;
        };
        let elapsed_ms = toast.created_at.elapsed().as_secs_f32() * 1000.0;
        const TOTAL_MS: f32 = 2700.0;
        const IN_MS: f32 = 160.0;
        const OUT_MS: f32 = 340.0;
        if elapsed_ms >= TOTAL_MS {
            self.toast = None;
            return;
        }

        let (alpha, y_offset) = if elapsed_ms < IN_MS {
            let t = (elapsed_ms / IN_MS).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t) * (1.0 - t);
            ctx.request_repaint();
            (ease, (1.0 - ease) * 8.0)
        } else if elapsed_ms > TOTAL_MS - OUT_MS {
            let t = ((TOTAL_MS - elapsed_ms) / OUT_MS).clamp(0.0, 1.0);
            ctx.request_repaint();
            (t * t, (1.0 - t) * 4.0)
        } else {
            (1.0, 0.0)
        };

        let (dot_col, border_col) = match toast.kind {
            MessageKind::Error => (p.danger_text, p.danger_text),
            MessageKind::Success => (p.success_text, p.border_strong),
            MessageKind::Info => (p.accent, p.border_strong),
        };

        let bg = p.bg_card.gamma_multiply(alpha);
        let border = border_col.gamma_multiply(alpha);
        let dot = dot_col.gamma_multiply(alpha);
        let text_col = p.text_primary.gamma_multiply(alpha);
        let shadow_alpha = ((if p.is_dark { 96.0 } else { 32.0 }) * alpha) as u8;

        let anchor_pos = Pos2::new(right_rect.center().x, right_rect.max.y - 24.0 + y_offset);
        let mut dismissed = false;
        egui::Area::new(egui::Id::new("rdm_toast_overlay"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(anchor_pos)
            .show(ctx, |ui| {
                let max_txt_w = (right_rect.width() - 80.0).max(120.0);
                let shown =
                    elide_text(ui, &toast.message, FontId::proportional(FONT_SM), max_txt_w);
                let galley =
                    ui.fonts(|f| f.layout_no_wrap(shown, FontId::proportional(FONT_SM), text_col));
                let pill_w =
                    (14.0 + 7.0 + 8.0 + galley.size().x + 16.0).min(right_rect.width() - 32.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 34.0), Sense::click());
                let painter = ui.painter();
                painter.add(
                    egui::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: Color32::from_black_alpha(shadow_alpha),
                    }
                    .as_shape(rect, CornerRadius::same(17)),
                );
                painter.rect(
                    rect,
                    CornerRadius::same(17),
                    bg,
                    Stroke::new(1.0_f32, border),
                    StrokeKind::Inside,
                );
                painter.circle_filled(Pos2::new(rect.left() + 17.5, rect.center().y), 3.5, dot);
                let ty = galley_center_y(rect, &galley);
                painter.galley(Pos2::new(rect.left() + 29.0, ty), galley, text_col);
                if resp.clicked() {
                    dismissed = true;
                }
            });
        if dismissed {
            self.toast = None;
        }
    }
}

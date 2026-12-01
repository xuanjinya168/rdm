//! 媒体解析页：支持 X / Twitter、Instagram 与 Threads 帖子媒体提取，可自定义本次保存目录并批量入队。

use eframe::egui::{self, Align, CornerRadius, FontId, Key, Layout, RichText, Stroke, Vec2};

use crate::app::{MessageKind, Page, RdmApp, SettingsSection};
use crate::shell;
use crate::theme::{font_bold, font_mono, ThemePalette, FONT_BODY, FONT_SM, FONT_XS};
use crate::widgets::{
    aligned_row, card_frame, chip_btn, elide_text, hairline_divider, pill, primary_btn, soft_btn,
    text_input,
};

impl RdmApp {
    pub fn render_media_page(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        // 输入卡片
        card_frame(p).show(ui, |ui| {
            aligned_row(ui, 32.0, |ui| {
                let input_w = (ui.available_width() - 96.0).max(200.0);
                let resp = text_input(
                    ui,
                    &mut self.media.url,
                    "粘贴 X / Twitter、Instagram 或 Threads 帖子地址…",
                    input_w,
                    false,
                    p,
                );
                if resp.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && !self.media.loading
                {
                    self.resolve_media();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if self.media.loading {
                        "解析中…"
                    } else {
                        "解析"
                    };
                    if ui
                        .add_enabled_ui(!self.media.loading, |ui| primary_btn(ui, label, p))
                        .inner
                        .clicked()
                    {
                        self.resolve_media();
                    }
                });
            });

            if !self.media.message.is_empty() {
                ui.add_space(6.0);
                let color = match self.media.kind {
                    MessageKind::Error => p.danger_text,
                    MessageKind::Success => p.success_text,
                    MessageKind::Info => p.info_ink,
                };
                if self.media.kind == MessageKind::Error {
                    aligned_row(ui, 26.0, |ui| {
                        let msg_w = (ui.available_width() - 140.0).max(160.0);
                        let shown = elide_text(
                            ui,
                            &self.media.message,
                            FontId::proportional(FONT_SM),
                            msg_w,
                        );
                        ui.label(
                            RichText::new(shown)
                                .font(FontId::proportional(FONT_SM))
                                .color(color),
                        )
                        .on_hover_text(&self.media.message);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if chip_btn(ui, "前往网络代理设置 →", p, false).clicked() {
                                self.settings_draft.section = SettingsSection::Network;
                                self.page = Page::Settings;
                            }
                        });
                    });
                } else {
                    ui.label(
                        RichText::new(&self.media.message)
                            .font(FontId::proportional(FONT_SM))
                            .color(color),
                    );
                }
            }
        });

        let card_height = ui.available_height().max(260.0);
        let post = self.media.post.clone();

        card_frame(p).show(ui, |ui| {
            ui.set_min_height((card_height - 28.0).max(220.0));

            if let Some(post) = post {
                aligned_row(ui, 32.0, |ui| {
                    ui.label(
                        RichText::new("解析结果")
                            .font(font_bold(14.5))
                            .color(p.text_primary),
                    );
                    pill(
                        ui,
                        &format!("{} 个媒体", post.media.len()),
                        p.info_soft,
                        p.info_ink,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled_ui(!post.media.is_empty(), |ui| {
                                primary_btn(ui, "全部下载", p)
                            })
                            .inner
                            .clicked()
                        {
                            let referrer = post.source_url.clone();
                            let save_dir = self.media.save_dir.clone();
                            let mut ok = 0usize;
                            for (index, item) in post.media.iter().enumerate() {
                                if self.media.queued.contains(&index) {
                                    continue;
                                }
                                if self
                                    .enqueue_to(&item.url, &item.filename, &referrer, &save_dir)
                                    .is_ok()
                                {
                                    self.media.queued.insert(index);
                                    ok += 1;
                                }
                            }
                            self.media.message = format!("已将 {ok} 个媒体加入下载中心。");
                            self.media.kind = MessageKind::Success;
                            self.toast_success("已加入下载中心");
                        }
                    });
                });

                if !post.title.is_empty() {
                    ui.label(
                        RichText::new(&post.title)
                            .font(font_bold(FONT_BODY))
                            .color(p.text_primary),
                    );
                }
                if !post.text.is_empty() {
                    ui.label(
                        RichText::new(&post.text)
                            .font(FontId::proportional(FONT_SM))
                            .color(p.text_muted),
                    );
                }

                // UX-12：解析结果可直接指定本次保存目录，不必先去修改全局默认目录
                ui.add_space(4.0);
                aligned_row(ui, 30.0, |ui| {
                    ui.label(
                        RichText::new("本次保存目录")
                            .font(FontId::proportional(FONT_SM))
                            .color(p.text_secondary),
                    );
                    let dir_w = (ui.available_width() - 90.0).max(160.0);
                    text_input(ui, &mut self.media.save_dir, "保存目录", dir_w, false, p);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft_btn(ui, "浏览…", p).clicked() {
                            if let Some(path) = shell::pick_folder(&self.media.save_dir) {
                                self.media.save_dir = path;
                            }
                        }
                    });
                });

                ui.add_space(4.0);
                hairline_divider(ui, p);
                ui.add_space(4.0);

                let list_h = ui.available_height().max(120.0);
                let mut single_queue: Option<usize> = None;

                egui::ScrollArea::vertical()
                    .id_salt("rdm_media_scroll")
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for (index, item) in post.media.iter().enumerate() {
                            let done = self.media.queued.contains(&index);
                            let meta = format!(
                                "{}{}",
                                item.ext.to_uppercase(),
                                if item.width > 0 && item.height > 0 {
                                    format!(" · {}×{}", item.width, item.height)
                                } else {
                                    String::new()
                                }
                            );
                            egui::Frame::new()
                                .fill(p.bg_card_alt)
                                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    aligned_row(ui, 34.0, |ui| {
                                        let text_w = (ui.available_width() - 96.0).max(160.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(text_w, 34.0),
                                            Layout::top_down(Align::LEFT),
                                            |ui| {
                                                let shown = elide_text(
                                                    ui,
                                                    &item.filename,
                                                    font_bold(FONT_BODY),
                                                    text_w,
                                                );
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
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if done {
                                                    ui.add_enabled_ui(false, |ui| {
                                                        soft_btn(ui, "已加入", p)
                                                    });
                                                } else if primary_btn(ui, "下载", p).clicked() {
                                                    single_queue = Some(index);
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });

                if let Some(index) = single_queue {
                    if let Some(item) = post.media.get(index) {
                        let save_dir = self.media.save_dir.clone();
                        match self.enqueue_to(
                            &item.url,
                            &item.filename,
                            &post.source_url,
                            &save_dir,
                        ) {
                            Ok(()) => {
                                self.media.queued.insert(index);
                                self.toast_success("已加入下载中心");
                            }
                            Err(error) => {
                                self.media.message =
                                    format!("「{}」加入下载失败：{error}", item.filename);
                                self.media.kind = MessageKind::Error;
                            }
                        }
                    }
                }
            } else if !self.media.loading {
                ui.add_space(64.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("解析结果会显示在这里")
                            .font(font_bold(15.0))
                            .color(p.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("支持公开的 X / Twitter、Instagram 和 Threads 帖子链接")
                            .font(FontId::proportional(FONT_SM))
                            .color(p.text_muted),
                    );
                });
            }
        });
    }
}

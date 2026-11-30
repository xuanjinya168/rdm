//! 通用 Studio 风格控件：Bento 卡片、分段切换、按钮、开关、进度条、文本截断。

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Modifiers, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};

use crate::icons;
use crate::theme::{font_bold, ThemePalette, FONT_BODY, FONT_SM, FONT_XS};

pub fn card_frame(p: ThemePalette) -> Frame {
    Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(18, 14))
        .shadow(p.card_shadow)
}

pub fn hairline_divider(ui: &mut egui::Ui, p: ThemePalette) {
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0_f32, p.border_subtle),
    );
}

pub fn aligned_row<R>(
    ui: &mut egui::Ui,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let w = ui.available_width().max(1.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(w);
            ui.set_min_height(height);
            add_contents(ui)
        },
    )
}

/// 按实际字形墨水边界垂直居中，防止中文在按钮和徽章里偏高。
#[inline]
pub fn galley_center_y(rect: Rect, galley: &egui::Galley) -> f32 {
    if galley.mesh_bounds.is_positive() {
        rect.center().y - galley.mesh_bounds.center().y
    } else {
        rect.center().y - galley.size().y * 0.5
    }
}

pub fn elide_text(ui: &egui::Ui, text: &str, font: FontId, max_width: f32) -> String {
    if max_width <= 8.0 || text.is_empty() {
        return String::new();
    }
    let full_w = ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    if full_w <= max_width {
        return text.to_string();
    }
    let ellipsis = "…";
    let ell_w = ui.fonts(|f| {
        f.layout_no_wrap(ellipsis.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    let target_w = (max_width - ell_w).max(0.0);
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect();
        let w = ui.fonts(|f| {
            f.layout_no_wrap(candidate, font.clone(), Color32::WHITE)
                .size()
                .x
        });
        if w <= target_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix: String = chars[..lo].iter().collect();
    format!("{prefix}{ellipsis}")
}

/// 凹槽分段选择器，用于任务筛选、设置分组和主题切换。
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    selected: T,
    options: &[(T, String)],
    size: Vec2,
    font_size: f32,
    p: ThemePalette,
) -> Option<T> {
    let (pill_rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(8), p.bg_card_alt);

    let n = options.len().max(1) as f32;
    let pad = 2.5_f32;
    let gap = 2.0_f32;
    let seg_w = ((size.x - pad * 2.0 - gap * (n - 1.0)) / n).max(20.0);
    let seg_h = (size.y - pad * 2.0).max(16.0);

    let mut picked = None;
    for (idx, (val, lbl)) in options.iter().enumerate() {
        let x = pill_rect.left() + pad + idx as f32 * (seg_w + gap);
        let seg_rect =
            Rect::from_min_size(Pos2::new(x, pill_rect.top() + pad), Vec2::new(seg_w, seg_h));
        let resp = ui.interact(seg_rect, ui.id().with((id_salt, idx)), Sense::click());
        let active = selected == *val;
        let painter = ui.painter();
        if active {
            if !p.is_dark {
                let sh = egui::Shadow {
                    offset: [0, 1],
                    blur: 2,
                    spread: 0,
                    color: Color32::from_black_alpha(15),
                };
                painter.add(sh.as_shape(seg_rect, CornerRadius::same(6)));
                painter.rect_filled(seg_rect, CornerRadius::same(6), p.bg_card);
            } else {
                painter.rect(
                    seg_rect,
                    CornerRadius::same(6),
                    p.bg_card,
                    Stroke::new(1.0_f32, p.border_subtle),
                    StrokeKind::Inside,
                );
            }
        } else if resp.hovered() {
            painter.rect_filled(seg_rect, CornerRadius::same(6), p.bg_nav_hover);
        }

        let fg = if active { p.text_primary } else { p.text_muted };
        let font = if active {
            font_bold(font_size)
        } else {
            FontId::proportional(font_size)
        };
        let galley = ui.fonts(|f| f.layout_no_wrap(lbl.clone(), font, fg));
        let ty = galley_center_y(seg_rect, &galley);
        painter.galley(
            Pos2::new(seg_rect.center().x - galley.size().x * 0.5, ty),
            galley,
            fg,
        );
        if resp.clicked() && !active {
            picked = Some(*val);
        }
    }
    picked
}

pub fn primary_btn(ui: &mut egui::Ui, text: &str, p: ThemePalette) -> egui::Response {
    let font = font_bold(FONT_SM);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE));
    let w = (galley.size().x + 26.0).max(74.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let enabled = ui.is_enabled();

    let base = p.accent;
    let fill = if !enabled {
        base.linear_multiply(0.55)
    } else if resp.is_pointer_button_down_on() {
        base.linear_multiply(0.88)
    } else if resp.hovered() {
        base.linear_multiply(1.06)
    } else {
        base
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        Color32::WHITE,
    );
    resp
}

pub fn danger_btn(ui: &mut egui::Ui, text: &str, p: ThemePalette) -> egui::Response {
    let font = font_bold(FONT_SM);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE));
    let w = (galley.size().x + 26.0).max(74.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let enabled = ui.is_enabled();

    let base = p.danger;
    let fill = if !enabled {
        base.linear_multiply(0.55)
    } else if resp.is_pointer_button_down_on() {
        base.linear_multiply(0.88)
    } else if resp.hovered() {
        base.linear_multiply(1.06)
    } else {
        base
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        Color32::WHITE,
    );
    resp
}

pub fn soft_btn(ui: &mut egui::Ui, text: &str, p: ThemePalette) -> egui::Response {
    let font = FontId::proportional(FONT_SM);
    let enabled = ui.is_enabled();
    let fg = if enabled {
        p.text_primary
    } else {
        p.text_muted
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let w = (galley.size().x + 24.0).max(58.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());

    let (fill, border) = if !enabled {
        (p.bg_card_alt, p.border_subtle)
    } else if resp.is_pointer_button_down_on() {
        (p.bg_nav_active, p.border_strong)
    } else if resp.hovered() {
        (p.bg_nav_hover, p.border_strong)
    } else {
        (p.bg_card, p.border_subtle)
    };

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        fg,
    );
    resp
}

pub fn chip_btn(ui: &mut egui::Ui, text: &str, p: ThemePalette, is_danger: bool) -> egui::Response {
    let font = FontId::proportional(FONT_SM);
    let enabled = ui.is_enabled();
    let fg = if !enabled {
        p.text_muted
    } else if is_danger {
        p.danger_text
    } else {
        p.text_secondary
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let w = (galley.size().x + 18.0).max(46.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());

    let (fill, border) = if !enabled {
        (p.bg_card_alt, p.border_subtle)
    } else if is_danger && resp.hovered() {
        (p.danger_soft, p.danger_text)
    } else if resp.is_pointer_button_down_on() {
        (p.bg_nav_active, p.border_strong)
    } else if resp.hovered() {
        (p.bg_nav_hover, p.border_strong)
    } else {
        (p.bg_card, p.border_subtle)
    };

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(7),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        fg,
    );
    resp
}

pub fn pill(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    let font = FontId::proportional(FONT_XS);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 14.0, 20.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), bg);
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        fg,
    );
}

pub fn draw_status_pill(
    ui: &mut egui::Ui,
    text: &str,
    dot_col: Color32,
    bg: Color32,
    fg: Color32,
    stroke_col: Color32,
) {
    let font_id = font_bold(FONT_XS);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font_id, fg));
    let w = galley.size().x + 26.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        bg,
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    painter.circle_filled(Pos2::new(rect.left() + 10.5, rect.center().y), 3.1, dot_col);
    let ty = galley_center_y(rect, &galley);
    painter.galley(Pos2::new(rect.left() + 18.0, ty), galley, fg);
}

pub fn clickable_status_pill(
    ui: &mut egui::Ui,
    text: &str,
    dot_col: Color32,
    bg: Color32,
    fg: Color32,
    stroke_col: Color32,
) -> egui::Response {
    let font_id = font_bold(FONT_XS);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font_id, fg));
    let w = galley.size().x + 26.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    let fill = if resp.hovered() {
        bg.linear_multiply(0.95)
    } else {
        bg
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    painter.circle_filled(Pos2::new(rect.left() + 10.5, rect.center().y), 3.1, dot_col);
    let ty = galley_center_y(rect, &galley);
    painter.galley(Pos2::new(rect.left() + 18.0, ty), galley, fg);
    resp
}

pub fn row_action_btn(
    ui: &mut egui::Ui,
    text: &str,
    p: ThemePalette,
    accent_style: bool,
) -> egui::Response {
    let font = if accent_style {
        font_bold(FONT_XS)
    } else {
        FontId::proportional(FONT_XS)
    };
    let measure = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE));
    let w = (measure.size().x + 16.0).max(48.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    let (fill, border, fg) = if accent_style {
        if resp.hovered() {
            (p.accent, p.accent, Color32::WHITE)
        } else {
            (p.accent_soft, p.accent, p.accent_text)
        }
    } else if resp.is_pointer_button_down_on() {
        (p.bg_nav_active, p.border_strong, p.text_primary)
    } else if resp.hovered() {
        (p.bg_nav_hover, p.border_strong, p.text_primary)
    } else {
        (p.bg_card, p.border_subtle, p.text_secondary)
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let ty = galley_center_y(rect, &galley);
    painter.galley(
        Pos2::new(rect.center().x - galley.size().x * 0.5, ty),
        galley,
        fg,
    );
    resp
}

pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool, p: ThemePalette) -> egui::Response {
    let desired = Vec2::new(38.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = if *on { p.accent } else { p.bg_card_alt };
    let border = if *on {
        p.accent
    } else if resp.hovered() {
        p.border_strong
    } else {
        p.border_subtle
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let knob_r = 7.0;
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    let knob_col = if *on {
        Color32::WHITE
    } else if p.is_dark {
        p.text_secondary
    } else {
        p.bg_card
    };
    painter.circle_filled(Pos2::new(x, rect.center().y), knob_r, knob_col);
    resp
}

pub fn progress_bar(ui: &mut egui::Ui, width: f32, ratio: f32, fill: Color32, p: ThemePalette) {
    let ratio = ratio.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), p.bg_card_alt);
    if ratio > 0.0 {
        let fill_w = (rect.width() * ratio).max(4.0).min(rect.width());
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(3), fill);
    }
}

/// 未知总大小（如 HLS / 分块传输）时的不确定滑块进度条（UX-01）。
pub fn indeterminate_progress_bar(ui: &mut egui::Ui, width: f32, fill: Color32, p: ThemePalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), p.bg_card_alt);

    let t = ((ui.input(|i| i.time) * 0.72) % 1.0) as f32;
    let seg_w = (rect.width() * 0.36).max(16.0);
    let raw_left = rect.left() - seg_w + t * (rect.width() + seg_w);
    let bar_left = raw_left.max(rect.left());
    let bar_right = (raw_left + seg_w).min(rect.right());
    if bar_right > bar_left + 1.0 {
        let bar_rect = Rect::from_min_max(
            Pos2::new(bar_left, rect.top()),
            Pos2::new(bar_right, rect.bottom()),
        );
        painter.rect_filled(bar_rect, CornerRadius::same(3), fill);
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

/// Studio 风格单行输入框：显式绘制圆角边框与焦点态，避免浅色卡片上白底无边框融化。
pub fn text_input(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    password: bool,
    p: ThemePalette,
) -> egui::Response {
    let id = ui.id().with(("rdm_input", hint));
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    let (outer_rect, outer_resp) =
        ui.allocate_exact_size(Vec2::new(width.max(80.0), 30.0), Sense::click());
    let hovered = outer_resp.hovered();
    let border = if focused {
        p.info_text
    } else if hovered {
        p.text_muted
    } else {
        p.border_strong
    };
    ui.painter().rect(
        outer_rect,
        CornerRadius::same(8),
        p.bg_input,
        Stroke::new(if focused { 1.5_f32 } else { 1.0_f32 }, border),
        StrokeKind::Inside,
    );
    if outer_resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    let inner_rect = Rect::from_min_max(
        Pos2::new(outer_rect.left() + 10.0, outer_rect.top()),
        Pos2::new(outer_rect.right() - 10.0, outer_rect.bottom()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(outer_rect.shrink(1.5));
    child.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .frame(false)
            .margin(Vec2::ZERO)
            .vertical_align(Align::Center)
            .font(FontId::proportional(FONT_BODY))
            .password(password)
            .hint_text(hint)
            .desired_width(inner_rect.width().max(40.0)),
    )
}

/// Studio 风格紧凑搜索框（28px 高，带左侧放大镜图标与清晰边框）。
pub fn search_input(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    p: ThemePalette,
) -> egui::Response {
    let id = ui.id().with(("rdm_search", hint));
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    let (outer_rect, outer_resp) =
        ui.allocate_exact_size(Vec2::new(width.max(100.0), 28.0), Sense::click());
    let border = if focused {
        p.info_text
    } else if outer_resp.hovered() {
        p.text_muted
    } else {
        p.border_strong
    };
    ui.painter().rect(
        outer_rect,
        CornerRadius::same(8),
        p.bg_input,
        Stroke::new(if focused { 1.5_f32 } else { 1.0_f32 }, border),
        StrokeKind::Inside,
    );
    icons::draw_search_icon(
        ui.painter(),
        Pos2::new(outer_rect.left() + 14.0, outer_rect.center().y),
        p.text_muted,
    );
    if outer_resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    let inner_rect = Rect::from_min_max(
        Pos2::new(outer_rect.left() + 26.0, outer_rect.top()),
        Pos2::new(outer_rect.right() - 8.0, outer_rect.bottom()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(outer_rect.shrink(1.5));
    child.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .frame(false)
            .margin(Vec2::ZERO)
            .vertical_align(Align::Center)
            .font(FontId::proportional(FONT_SM))
            .hint_text(hint)
            .desired_width(inner_rect.width().max(48.0)),
    )
}

/// Studio 风格自定义下拉选择器：统一 30px 高度、8px 圆角边框、矢量 chevron 与浮动圆角卡片菜单。
pub fn select_dropdown<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    current: &mut T,
    options: &[(T, String)],
    width: f32,
    p: ThemePalette,
) -> bool {
    let popup_id = ui.make_persistent_id(("rdm_select_popup", id_salt));
    let was_open = ui.memory(|m| m.is_popup_open(popup_id));

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(120.0), 30.0), Sense::click());
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    let is_open = ui.memory(|m| m.is_popup_open(popup_id));

    let (fill, border, stroke_w) = if is_open {
        (p.bg_input, p.info_text, 1.5_f32)
    } else if resp.hovered() {
        (
            if p.is_dark { p.bg_nav_hover } else { p.bg_root },
            p.text_muted,
            1.0_f32,
        )
    } else {
        (p.bg_input, p.border_strong, 1.0_f32)
    };

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(stroke_w, border),
        StrokeKind::Inside,
    );

    let selected_text = options
        .iter()
        .find(|(val, _)| val == current)
        .map(|(_, lbl)| lbl.as_str())
        .unwrap_or("");
    let shown = elide_text(
        ui,
        selected_text,
        FontId::proportional(FONT_SM),
        (rect.width() - 34.0).max(40.0),
    );
    let galley =
        ui.fonts(|f| f.layout_no_wrap(shown, FontId::proportional(FONT_SM), p.text_primary));
    let ty = galley_center_y(rect, &galley);
    painter.galley(Pos2::new(rect.left() + 11.0, ty), galley, p.text_primary);
    icons::draw_chevron(
        painter,
        Pos2::new(rect.right() - 13.0, rect.center().y),
        is_open,
        if is_open { p.info_text } else { p.text_muted },
    );

    let mut changed = false;
    if is_open {
        let row_h = 28.0_f32;
        let est_h = (options.len() as f32 * (row_h + 2.0) + 10.0).min(248.0);
        let screen = ui.ctx().screen_rect();
        let pos_y = if rect.bottom() + 4.0 + est_h <= screen.bottom() - 8.0 {
            rect.bottom() + 4.0
        } else {
            (rect.top() - 4.0 - est_h).max(screen.top() + 8.0)
        };
        let popup_pos = Pos2::new(rect.left(), pos_y);
        let menu_w = rect.width();
        let mut close_now = false;

        if was_open
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            close_now = true;
        }

        let area_resp = egui::Area::new(popup_id.with("area"))
            .order(egui::Order::Tooltip)
            .fixed_pos(popup_pos)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if p.is_dark { 120 } else { 32 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width((menu_w - 8.0).max(112.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        egui::ScrollArea::vertical()
                            .id_salt(("rdm_select_scroll", id_salt))
                            .max_height(240.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let item_w = ui.available_width().max(100.0);
                                for (val, lbl) in options {
                                    let selected = val == current;
                                    let (item_rect, item_resp) = ui.allocate_exact_size(
                                        Vec2::new(item_w, row_h),
                                        Sense::click(),
                                    );
                                    let item_bg = if selected {
                                        p.info_soft
                                    } else if item_resp.hovered() {
                                        p.bg_nav_hover
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    if item_bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(
                                            item_rect,
                                            CornerRadius::same(6),
                                            item_bg,
                                        );
                                    }
                                    let fg = if selected { p.info_ink } else { p.text_primary };
                                    let font = if selected {
                                        font_bold(FONT_SM)
                                    } else {
                                        FontId::proportional(FONT_SM)
                                    };
                                    let lbl_shown = elide_text(
                                        ui,
                                        lbl,
                                        font.clone(),
                                        (item_rect.width() - 28.0).max(40.0),
                                    );
                                    let ig = ui.fonts(|f| f.layout_no_wrap(lbl_shown, font, fg));
                                    let ity = galley_center_y(item_rect, &ig);
                                    ui.painter().galley(
                                        Pos2::new(item_rect.left() + 8.0, ity),
                                        ig,
                                        fg,
                                    );
                                    if selected {
                                        icons::draw_check_icon(
                                            ui.painter(),
                                            Pos2::new(
                                                item_rect.right() - 12.0,
                                                item_rect.center().y,
                                            ),
                                            p.info_text,
                                        );
                                    }
                                    if item_resp.clicked() {
                                        if *current != *val {
                                            *current = *val;
                                            changed = true;
                                        }
                                        close_now = true;
                                    }
                                }
                            });
                    });
            });

        let clicked_outside = was_open
            && !resp.clicked()
            && ui.ctx().input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos) && !rect.contains(pos)
                    })
            });
        if close_now || clicked_outside {
            ui.memory_mut(|m| m.close_popup());
        }
    }

    changed
}

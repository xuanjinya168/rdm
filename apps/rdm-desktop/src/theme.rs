//! 配色体系、中文字体加载、eframe 主题同步与矢量品牌图标生成。
//!
//! 视觉配色参考 `game-accel-rs` 的暖米白（Warm Studio Linen）/ 暖炭黑（Studio Obsidian）
//! 双主题与陶土橙主强调色体系。

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    TextStyle, Vec2,
};

pub const FONT_XS: f32 = 11.0;
pub const FONT_SM: f32 = 12.0;
pub const FONT_BODY: f32 = 13.0;

const MEDIUM_FAMILY: &str = "medium";

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM_FAMILY.into()))
}

pub fn font_mono(size: f32) -> FontId {
    FontId::monospace(size)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn from_setting(value: &str) -> Self {
        if value.eq_ignore_ascii_case("light") {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg_root: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_card_alt: Color32,
    pub bg_input: Color32,
    pub bg_nav_active: Color32,
    pub bg_nav_hover: Color32,
    pub bg_selected: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub card_shadow: Shadow,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub success_soft: Color32,
    pub success_text: Color32,
    pub warn_soft: Color32,
    pub warn_text: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub danger_text: Color32,
    pub info_soft: Color32,
    pub info_text: Color32,
    pub info_ink: Color32,
}

impl ThemePalette {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            // Warm Studio Linen（暖米白）
            ThemeMode::Light => Self {
                is_dark: false,
                bg_root: Color32::from_rgb(246, 244, 238),
                bg_sidebar: Color32::from_rgb(237, 234, 225),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_alt: Color32::from_rgb(239, 236, 228),
                bg_input: Color32::from_rgb(255, 255, 255),
                bg_nav_active: Color32::from_rgb(255, 255, 255),
                bg_nav_hover: Color32::from_rgb(231, 227, 216),
                bg_selected: Color32::from_rgb(236, 232, 221),
                border_subtle: Color32::from_rgb(231, 228, 219),
                border_strong: Color32::from_rgb(211, 207, 196),
                card_shadow: Shadow {
                    offset: [0, 1],
                    blur: 4,
                    spread: 0,
                    color: Color32::from_black_alpha(8),
                },
                text_primary: Color32::from_rgb(27, 26, 24),
                text_secondary: Color32::from_rgb(81, 78, 72),
                text_muted: Color32::from_rgb(111, 106, 96),
                accent: Color32::from_rgb(217, 119, 87),
                accent_soft: Color32::from_rgb(249, 235, 228),
                accent_text: Color32::from_rgb(173, 72, 40),
                success_soft: Color32::from_rgb(226, 243, 236),
                success_text: Color32::from_rgb(21, 122, 80),
                warn_soft: Color32::from_rgb(253, 241, 220),
                warn_text: Color32::from_rgb(180, 105, 14),
                danger: Color32::from_rgb(196, 59, 55),
                danger_soft: Color32::from_rgb(252, 234, 233),
                danger_text: Color32::from_rgb(196, 59, 55),
                info_soft: Color32::from_rgb(229, 237, 244),
                info_text: Color32::from_rgb(73, 99, 122),
                info_ink: Color32::from_rgb(54, 80, 102),
            },
            // Studio Obsidian（暖炭黑）
            ThemeMode::Dark => Self {
                is_dark: true,
                bg_root: Color32::from_rgb(29, 29, 27),
                bg_sidebar: Color32::from_rgb(22, 22, 21),
                bg_card: Color32::from_rgb(38, 37, 35),
                bg_card_alt: Color32::from_rgb(24, 24, 22),
                bg_input: Color32::from_rgb(24, 24, 22),
                bg_nav_active: Color32::from_rgb(38, 37, 35),
                bg_nav_hover: Color32::from_rgb(49, 48, 44),
                bg_selected: Color32::from_rgb(46, 45, 41),
                border_subtle: Color32::from_rgb(53, 52, 48),
                border_strong: Color32::from_rgb(74, 72, 66),
                card_shadow: Shadow::NONE,
                text_primary: Color32::from_rgb(243, 241, 235),
                text_secondary: Color32::from_rgb(196, 192, 183),
                text_muted: Color32::from_rgb(139, 135, 126),
                accent: Color32::from_rgb(217, 119, 87),
                accent_soft: Color32::from_rgb(66, 43, 35),
                accent_text: Color32::from_rgb(243, 166, 140),
                success_soft: Color32::from_rgb(27, 54, 43),
                success_text: Color32::from_rgb(71, 209, 149),
                warn_soft: Color32::from_rgb(59, 46, 24),
                warn_text: Color32::from_rgb(244, 183, 82),
                danger: Color32::from_rgb(240, 121, 117),
                danger_soft: Color32::from_rgb(64, 32, 32),
                danger_text: Color32::from_rgb(240, 121, 117),
                info_soft: Color32::from_rgb(34, 48, 61),
                info_text: Color32::from_rgb(136, 166, 194),
                info_ink: Color32::from_rgb(154, 183, 209),
            },
        }
    }
}

fn dist_to_segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-8 {
        return (px - a.0).hypot(py - a.1);
    }
    let t = (((px - a.0) * abx + (py - a.1) * aby) / len_sq).clamp(0.0, 1.0);
    (px - (a.0 + abx * t)).hypot(py - (a.1 + aby * t))
}

/// 生成抗锯齿陶土橙圆角品牌图标（与侧边栏矢量标志及 app.ico 保持完全一致），供窗口和托盘共用。
pub fn build_brand_icon_rgba(size: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; size * size * 4];
    let bg_top = [227.0_f32, 134.0, 103.0];
    let bg_bot = [204.0_f32, 104.0, 72.0];
    let fg = [255.0_f32, 255.0, 255.0];

    let half = size as f32 * 0.5;
    let corner_r = size as f32 * 0.25;
    let inner_box = half - corner_r;
    let stroke_r = if size <= 20 { 0.105_f32 } else { 0.088_f32 };

    for y in 0..size {
        for x in 0..size {
            let mut r_acc = 0.0_f32;
            let mut g_acc = 0.0_f32;
            let mut b_acc = 0.0_f32;
            let mut a_acc = 0.0_f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let fy = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let dx = (fx - half).abs() - inner_box;
                    let dy = (fy - half).abs() - inner_box;
                    let dist = dx.max(0.0).hypot(dy.max(0.0));
                    if dist <= corner_r {
                        let nx = (fx - half) / half;
                        let ny = (fy - half) / half;

                        let d_stem = dist_to_segment(nx, ny, (0.0, -0.44), (0.0, 0.24));
                        let d_left = dist_to_segment(nx, ny, (-0.30, -0.04), (0.0, 0.24));
                        let d_right = dist_to_segment(nx, ny, (0.30, -0.04), (0.0, 0.24));
                        let d_tray = dist_to_segment(nx, ny, (-0.40, 0.48), (0.40, 0.48));
                        let min_d = d_stem.min(d_left).min(d_right).min(d_tray);

                        let col = if min_d <= stroke_r {
                            fg
                        } else {
                            let ty = (fy / size as f32).clamp(0.0, 1.0);
                            let mut c = [
                                bg_top[0] + (bg_bot[0] - bg_top[0]) * ty,
                                bg_top[1] + (bg_bot[1] - bg_top[1]) * ty,
                                bg_top[2] + (bg_bot[2] - bg_top[2]) * ty,
                            ];
                            let edge_dist = if dx > 0.0 && dy > 0.0 {
                                corner_r - dist
                            } else {
                                (half - (fx - half).abs()).min(half - (fy - half).abs())
                            };
                            if edge_dist <= (size as f32 * 0.025).max(0.9) {
                                c[0] *= 0.93;
                                c[1] *= 0.93;
                                c[2] *= 0.93;
                            }
                            c
                        };
                        r_acc += col[0];
                        g_acc += col[1];
                        b_acc += col[2];
                        a_acc += 255.0;
                    }
                }
            }

            let idx = (y * size + x) * 4;
            if a_acc > 0.0 {
                let samples = a_acc / 255.0;
                rgba[idx] = (r_acc / samples).round() as u8;
                rgba[idx + 1] = (g_acc / samples).round() as u8;
                rgba[idx + 2] = (b_acc / samples).round() as u8;
                rgba[idx + 3] = (a_acc / 16.0).round() as u8;
            }
        }
    }
    rgba
}

pub fn build_app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    egui::IconData {
        rgba: build_brand_icon_rgba(SIZE),
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

struct FontCandidate {
    path: &'static str,
    index: u32,
    y_offset: f32,
}

fn load_first_font(candidates: &[FontCandidate]) -> Option<(Vec<u8>, u32, f32)> {
    for c in candidates {
        if let Ok(bytes) = std::fs::read(c.path) {
            return Some((bytes, c.index, c.y_offset));
        }
    }
    None
}

/// 加载三族字体（西文 Segoe UI + 思源黑体 / 微软雅黑 UI + 等宽 Cascadia Mono / Consolas），
/// 并注册独立的中粗（Medium / Semibold）字族，避免仅靠字号区分标题和正文。
pub fn configure_fonts(ctx: &egui::Context) {
    let (fonts, _, _) = build_font_definitions();
    ctx.set_fonts(fonts);
}

fn build_font_definitions() -> (FontDefinitions, bool, bool) {
    let mut fonts = FontDefinitions::default();
    let default_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    // 1. 等宽数字/路径字族：优先 Cascadia Mono，再回退 Consolas / Lucida Console
    let mono_candidates = [
        FontCandidate {
            path: r"C:\Windows\Fonts\CascadiaMono.ttf",
            index: 0,
            y_offset: 0.02,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\consola.ttf",
            index: 0,
            y_offset: 0.08,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\lucon.ttf",
            index: 0,
            y_offset: 0.04,
        },
        FontCandidate {
            path: "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            index: 0,
            y_offset: 0.0,
        },
    ];
    if let Some((bytes, index, y_offset)) = load_first_font(&mono_candidates) {
        let mut mono_data = FontData::from_owned(bytes);
        mono_data.index = index;
        mono_data.tweak.y_offset_factor = y_offset;
        fonts
            .font_data
            .insert("sys_mono".to_owned(), Arc::new(mono_data));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "sys_mono".to_owned());
    }

    // 2. 西文 Regular UI：Segoe UI
    let latin_regular_candidates = [FontCandidate {
        path: r"C:\Windows\Fonts\segoeui.ttf",
        index: 0,
        y_offset: 0.0,
    }];
    let has_latin_reg =
        if let Some((bytes, index, y_offset)) = load_first_font(&latin_regular_candidates) {
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            data.tweak.y_offset_factor = y_offset;
            fonts
                .font_data
                .insert("latin_regular".to_owned(), Arc::new(data));
            true
        } else {
            false
        };

    // 3. 中文 Regular UI：优先思源黑体（Noto Sans SC），回退 Microsoft YaHei UI（msyh.ttc face 1）
    let cjk_regular_candidates = [
        FontCandidate {
            path: r"C:\Windows\Fonts\Noto Sans SC (TrueType).otf",
            index: 0,
            y_offset: -0.02,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\NotoSansCJKsc-Regular.otf",
            index: 0,
            y_offset: -0.02,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\msyh.ttc",
            index: 1,
            y_offset: -0.04,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\msyh.ttf",
            index: 0,
            y_offset: -0.04,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\simhei.ttf",
            index: 0,
            y_offset: -0.04,
        },
        FontCandidate {
            path: "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            index: 0,
            y_offset: 0.0,
        },
        FontCandidate {
            path: "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            index: 0,
            y_offset: 0.0,
        },
        FontCandidate {
            path: "/System/Library/Fonts/PingFang.ttc",
            index: 0,
            y_offset: 0.0,
        },
    ];
    let has_cjk_reg =
        if let Some((bytes, index, y_offset)) = load_first_font(&cjk_regular_candidates) {
            let mut prop_data = FontData::from_owned(bytes.clone());
            prop_data.index = index;
            prop_data.tweak.y_offset_factor = y_offset;
            fonts
                .font_data
                .insert("cn_regular".to_owned(), Arc::new(prop_data));

            let mut mono_cn = FontData::from_owned(bytes);
            mono_cn.index = index;
            mono_cn.tweak.y_offset_factor = (y_offset - 0.03).max(-0.09);
            fonts
                .font_data
                .insert("cn_mono".to_owned(), Arc::new(mono_cn));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cn_mono".to_owned());
            true
        } else {
            false
        };

    // 组装 Proportional 字族：Segoe UI -> Noto Sans SC / YaHei UI -> egui 默认符号兜底
    let mut prop_chain = Vec::new();
    if has_latin_reg {
        prop_chain.push("latin_regular".to_owned());
    }
    if has_cjk_reg {
        prop_chain.push("cn_regular".to_owned());
    }
    prop_chain.extend(default_prop.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, prop_chain);

    // 4. 独立中粗（Semibold / Medium）字族：标题、按钮、表头与关键状态使用真实字重
    let latin_medium_candidates = [
        FontCandidate {
            path: r"C:\Windows\Fonts\seguisb.ttf",
            index: 0,
            y_offset: 0.0,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\segoeuib.ttf",
            index: 0,
            y_offset: 0.0,
        },
    ];
    let has_latin_med =
        if let Some((bytes, index, y_offset)) = load_first_font(&latin_medium_candidates) {
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            data.tweak.y_offset_factor = y_offset;
            fonts
                .font_data
                .insert("latin_medium".to_owned(), Arc::new(data));
            true
        } else {
            false
        };

    let cjk_medium_candidates = [
        FontCandidate {
            path: r"C:\Windows\Fonts\Noto Sans SC Medium (TrueType).otf",
            index: 0,
            y_offset: -0.02,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\Noto Sans SC Bold (TrueType).otf",
            index: 0,
            y_offset: -0.02,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\msyhbd.ttc",
            index: 1,
            y_offset: -0.04,
        },
        FontCandidate {
            path: r"C:\Windows\Fonts\msyhbd.ttf",
            index: 0,
            y_offset: -0.04,
        },
    ];
    let has_cjk_med =
        if let Some((bytes, index, y_offset)) = load_first_font(&cjk_medium_candidates) {
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            data.tweak.y_offset_factor = y_offset;
            fonts
                .font_data
                .insert("cn_medium".to_owned(), Arc::new(data));
            true
        } else {
            false
        };

    let mut med_chain = Vec::new();
    if has_latin_med {
        med_chain.push("latin_medium".to_owned());
    } else if has_latin_reg {
        med_chain.push("latin_regular".to_owned());
    }
    if has_cjk_med {
        med_chain.push("cn_medium".to_owned());
    } else if has_cjk_reg {
        med_chain.push("cn_regular".to_owned());
    }
    med_chain.extend(default_prop);
    fonts
        .families
        .insert(FontFamily::Name(MEDIUM_FAMILY.into()), med_chain);

    (fonts, has_cjk_reg, has_cjk_med)
}

pub fn apply_theme(ctx: &egui::Context, p: ThemePalette) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);

    style
        .text_styles
        .insert(TextStyle::Heading, font_bold(16.5));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(FONT_BODY));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(FONT_SM));
    style
        .text_styles
        .insert(TextStyle::Monospace, font_mono(FONT_SM));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(FONT_XS));

    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 5.0;
    scroll.floating_width = 2.5;
    scroll.floating_allocated_width = 0.0;
    scroll.dormant_handle_opacity = 0.12;
    scroll.active_handle_opacity = 0.28;
    scroll.interact_handle_opacity = 0.48;
    style.spacing.scroll = scroll;

    let mut visuals = if p.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = p.bg_root;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_input;
    visuals.selection.bg_fill = p.info_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.info_text);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.inactive.bg_fill = p.bg_card_alt;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card_alt;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.bg_nav_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_nav_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.bg_nav_active;
    visuals.widgets.active.weak_bg_fill = p.bg_nav_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = p.bg_nav_active;
    visuals.widgets.open.weak_bg_fill = p.bg_nav_active;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    style.visuals = visuals;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_fonts_renders_cjk_regular_medium_and_mono() {
        let ctx = egui::Context::default();
        let (fonts, has_cjk_reg, has_cjk_med) = build_font_definitions();
        ctx.set_fonts(fonts);
        apply_theme(&ctx, ThemePalette::from_mode(ThemeMode::Light));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let g_reg = fonts.layout_no_wrap(
                    "RDM 0.3.0".to_owned(),
                    FontId::proportional(FONT_BODY),
                    Color32::BLACK,
                );
                let g_med =
                    fonts.layout_no_wrap("RDM 0.3.0".to_owned(), font_bold(16.0), Color32::BLACK);
                let g_mono = fonts.layout_no_wrap(
                    "48.2 MB · 18.4 MB/s".to_owned(),
                    font_mono(FONT_SM),
                    Color32::BLACK,
                );
                assert!(g_reg.size().x > 20.0);
                assert!(g_med.size().x > 20.0);
                assert!(g_mono.size().x > 40.0);

                // 当本机存在中文字体时，验证正字重与中粗字重均真实栅格化而非缺字方块。
                if has_cjk_reg {
                    let g_cjk = fonts.layout_no_wrap(
                        "下载".to_owned(),
                        FontId::proportional(FONT_BODY),
                        Color32::BLACK,
                    );
                    assert!(g_cjk.mesh_bounds.is_positive());
                    let uv0 = g_cjk.rows[0].glyphs[0].uv_rect;
                    let uv1 = g_cjk.rows[0].glyphs[1].uv_rect;
                    assert_ne!(
                        uv0, uv1,
                        "CJK regular glyphs must not collapse to replacement box"
                    );
                }

                if has_cjk_med {
                    let g_cjk_med = fonts.layout_no_wrap(
                        "下载".to_owned(),
                        font_bold(FONT_BODY),
                        Color32::BLACK,
                    );
                    assert!(g_cjk_med.mesh_bounds.is_positive());
                    let muv0 = g_cjk_med.rows[0].glyphs[0].uv_rect;
                    let muv1 = g_cjk_med.rows[0].glyphs[1].uv_rect;
                    assert_ne!(
                        muv0, muv1,
                        "CJK medium glyphs must not collapse to replacement box"
                    );
                }
            });
        });
    }
}

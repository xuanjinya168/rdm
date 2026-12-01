//! 矢量图标绘制（不依赖系统符号字体，高 DPI 下保持锐利）。

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};

use eframe::egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

use crate::theme::ThemePalette;

/// 绘制陶土橙圆角品牌标志（带下载箭头与活跃脉冲边）。
pub fn draw_brand_logo(painter: &Painter, rect: Rect, p: ThemePalette, active: bool, hover: f32) {
    let sz = rect.width();
    let radius = sz * 0.25;
    let r_u8 = radius.round() as u8;

    painter.rect_filled(rect, CornerRadius::same(r_u8), p.accent);

    let inner = rect.shrink(0.5);
    let r_in = (radius - 0.5).max(1.0).min(inner.width() * 0.5);
    let lift = hover.clamp(0.0, 1.0) * 14.0 + if active { 6.0 } else { 0.0 };
    let clamp_u8 = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let top_col = Color32::from_rgb(
        clamp_u8(227.0 + lift),
        clamp_u8(134.0 + lift * 0.85),
        clamp_u8(103.0 + lift * 0.75),
    );
    let bot_col = Color32::from_rgb(
        clamp_u8(204.0 + lift * 0.85),
        clamp_u8(104.0 + lift * 0.75),
        clamp_u8(72.0 + lift * 0.65),
    );
    let lerp_col = |y: f32| -> Color32 {
        let t = ((y - inner.top()) / inner.height().max(1.0)).clamp(0.0, 1.0);
        Color32::from_rgb(
            (top_col.r() as f32 + (bot_col.r() as f32 - top_col.r() as f32) * t).round() as u8,
            (top_col.g() as f32 + (bot_col.g() as f32 - top_col.g() as f32) * t).round() as u8,
            (top_col.b() as f32 + (bot_col.b() as f32 - top_col.b() as f32) * t).round() as u8,
        )
    };

    const SEG: usize = 6;
    let corners = [
        (
            Pos2::new(inner.right() - r_in, inner.top() + r_in),
            -FRAC_PI_2,
            0.0,
        ),
        (
            Pos2::new(inner.right() - r_in, inner.bottom() - r_in),
            0.0,
            FRAC_PI_2,
        ),
        (
            Pos2::new(inner.left() + r_in, inner.bottom() - r_in),
            FRAC_PI_2,
            PI,
        ),
        (
            Pos2::new(inner.left() + r_in, inner.top() + r_in),
            PI,
            1.5 * PI,
        ),
    ];
    let mut perimeter = Vec::with_capacity(corners.len() * (SEG + 1));
    for (cc, a0, a1) in corners {
        for i in 0..=SEG {
            let a = a0 + (a1 - a0) * (i as f32 / SEG as f32);
            perimeter.push(Pos2::new(cc.x + a.cos() * r_in, cc.y + a.sin() * r_in));
        }
    }
    let mut mesh = Mesh::default();
    let c = inner.center();
    mesh.colored_vertex(c, lerp_col(c.y));
    for &pt in &perimeter {
        mesh.colored_vertex(pt, lerp_col(pt.y));
    }
    let n = perimeter.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));

    let edge_col = if p.is_dark {
        Color32::from_rgba_premultiplied(28, 28, 28, 28)
    } else {
        Color32::from_rgba_premultiplied(0, 0, 0, 18)
    };
    painter.rect_stroke(
        rect,
        CornerRadius::same(r_u8),
        Stroke::new(1.0_f32, edge_col),
        StrokeKind::Inside,
    );

    // 居中白色下载箭头 + 托盘底座
    let s = sz * 0.5;
    let stroke = Stroke::new((sz * 0.068).clamp(2.0, 2.6), Color32::WHITE);
    let top_y = c.y - s * 0.44;
    let tip_y = c.y + s * 0.24;
    painter.line_segment([Pos2::new(c.x, top_y), Pos2::new(c.x, tip_y)], stroke);
    painter.line_segment(
        [
            Pos2::new(c.x - s * 0.30, tip_y - s * 0.28),
            Pos2::new(c.x, tip_y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(c.x + s * 0.30, tip_y - s * 0.28),
            Pos2::new(c.x, tip_y),
        ],
        stroke,
    );
    let tray_y = c.y + s * 0.48;
    painter.line_segment(
        [
            Pos2::new(c.x - s * 0.40, tray_y),
            Pos2::new(c.x + s * 0.40, tray_y),
        ],
        stroke,
    );
}

/// 侧边栏导航图标：0 = 下载中心，1 = 媒体解析，2 = 设置。
pub fn draw_nav_icon(painter: &Painter, center: Pos2, kind: u8, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    match kind {
        // 下载：箭头 + 底座
        0 => {
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y - 6.0),
                    Pos2::new(center.x, center.y + 2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - 3.6, center.y - 1.0),
                    Pos2::new(center.x, center.y + 2.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + 3.6, center.y - 1.0),
                    Pos2::new(center.x, center.y + 2.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - 5.5, center.y + 5.8),
                    Pos2::new(center.x + 5.5, center.y + 5.8),
                ],
                stroke,
            );
        }
        // 媒体解析：视频播放框
        1 => {
            let box_rect = Rect::from_center_size(center, eframe::egui::Vec2::new(13.0, 10.5));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let tri = vec![
                Pos2::new(center.x - 2.0, center.y - 2.6),
                Pos2::new(center.x + 3.0, center.y),
                Pos2::new(center.x - 2.0, center.y + 2.6),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        // 设置：三道滑块线
        _ => {
            let rows = [(-4.2_f32, -2.5_f32), (0.0, 2.5), (4.2, -1.0)];
            for (dy, knob_x) in rows {
                let y = center.y + dy;
                painter.line_segment(
                    [Pos2::new(center.x - 6.0, y), Pos2::new(center.x + 6.0, y)],
                    Stroke::new(1.3_f32, color),
                );
                painter.circle_filled(Pos2::new(center.x + knob_x, y), 2.0, color);
            }
        }
    }
}

pub fn draw_win_min_icon(painter: &Painter, c: Pos2, color: Color32) {
    painter.line_segment(
        [Pos2::new(c.x - 4.5, c.y), Pos2::new(c.x + 4.5, c.y)],
        Stroke::new(1.35_f32, color),
    );
}

pub fn draw_win_max_icon(painter: &Painter, c: Pos2, maximized: bool, color: Color32) {
    let stroke = Stroke::new(1.25_f32, color);
    if maximized {
        let front = Rect::from_min_max(
            Pos2::new(c.x - 4.2, c.y - 2.2),
            Pos2::new(c.x + 2.2, c.y + 4.2),
        );
        painter.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Middle);
        painter.line_segment(
            [
                Pos2::new(c.x - 2.0, c.y - 4.2),
                Pos2::new(c.x + 4.2, c.y - 4.2),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(c.x + 4.2, c.y - 4.2),
                Pos2::new(c.x + 4.2, c.y + 2.0),
            ],
            stroke,
        );
    } else {
        let rect = Rect::from_center_size(c, eframe::egui::Vec2::splat(8.4));
        painter.rect_stroke(rect, CornerRadius::same(1), stroke, StrokeKind::Middle);
    }
}

pub fn draw_win_close_icon(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.35_f32, color);
    let r = 4.2;
    painter.line_segment(
        [Pos2::new(c.x - r, c.y - r), Pos2::new(c.x + r, c.y + r)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x + r, c.y - r), Pos2::new(c.x - r, c.y + r)],
        stroke,
    );
}

/// 生成闭合弯月轮廓点（开口朝右上方，两端做微倒角避免闭合描边产生尖刺）。
fn moon_outline(c: Pos2, radius: f32) -> Vec<Pos2> {
    const OUTER_SEG: usize = 20;
    const INNER_SEG: usize = 14;
    // 端点向内微退一小段，使原本 135° 的尖角拆分为两次约 67° 的平滑转折，
    // 规避 epaint::add_line_loop 未截断锐角 miter 导致的尖刺。
    const OUTER_TRIM: f32 = 0.06;
    const INNER_TRIM: f32 = 0.085;

    let mut pts = Vec::with_capacity(OUTER_SEG + INNER_SEG + 2);

    // 外弧：从 3 点钟方向顺时针经底部、左侧到 12 点钟方向（270°）
    let outer_start = OUTER_TRIM;
    let outer_end = 1.5 * PI - OUTER_TRIM;
    for i in 0..=OUTER_SEG {
        let a = outer_start + (outer_end - outer_start) * (i as f32 / OUTER_SEG as f32);
        pts.push(Pos2::new(c.x + a.cos() * radius, c.y + a.sin() * radius));
    }

    // 内凹弧：圆心位于右上方 (+0.5R, -0.5R)，半径 R / sqrt(2)，从 12 点钟方向逆时针回 3 点钟方向
    let inner_c = Pos2::new(c.x + radius * 0.5, c.y - radius * 0.5);
    let inner_r = radius * FRAC_1_SQRT_2;
    let inner_start = 1.25 * PI - INNER_TRIM;
    let inner_end = 0.25 * PI + INNER_TRIM;
    for i in 0..=INNER_SEG {
        let a = inner_start + (inner_end - inner_start) * (i as f32 / INNER_SEG as f32);
        pts.push(Pos2::new(
            inner_c.x + a.cos() * inner_r,
            inner_c.y + a.sin() * inner_r,
        ));
    }

    pts
}

pub fn draw_theme_icon(painter: &Painter, c: Pos2, is_dark: bool, color: Color32) {
    let stroke = Stroke::new(1.3_f32, color);
    if is_dark {
        // 太阳图标：切换为亮色
        painter.circle_stroke(c, 3.0, stroke);
        for i in 0..8 {
            let a = i as f32 * (TAU / 8.0);
            let p0 = Pos2::new(c.x + a.cos() * 4.7, c.y + a.sin() * 4.7);
            let p1 = Pos2::new(c.x + a.cos() * 6.3, c.y + a.sin() * 6.3);
            painter.line_segment([p0, p1], stroke);
        }
    } else {
        // 闭合弯月图标：切换为暗色
        painter.add(Shape::closed_line(moon_outline(c, 5.4), stroke));
    }
}

/// 矢量下拉箭头（闭合向下、展开向上），不依赖系统符号字体。
pub fn draw_chevron(painter: &Painter, c: Pos2, up: bool, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    let dy = if up { 1.6_f32 } else { -1.6_f32 };
    let tip = Pos2::new(c.x, c.y - dy);
    let left = Pos2::new(c.x - 3.6, c.y + dy);
    let right = Pos2::new(c.x + 3.6, c.y + dy);
    painter.line_segment([left, tip], stroke);
    painter.line_segment([tip, right], stroke);
}

/// 下拉菜单当前选中项的对勾图标。
pub fn draw_check_icon(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    let p0 = Pos2::new(c.x - 3.8, c.y + 0.2);
    let p1 = Pos2::new(c.x - 1.1, c.y + 3.0);
    let p2 = Pos2::new(c.x + 4.0, c.y - 2.8);
    painter.line_segment([p0, p1], stroke);
    painter.line_segment([p1, p2], stroke);
}

/// 搜索框左侧放大镜图标。
pub fn draw_search_icon(painter: &Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.3_f32, color);
    let center = Pos2::new(c.x - 1.0, c.y - 1.0);
    painter.circle_stroke(center, 3.8, stroke);
    painter.line_segment(
        [
            Pos2::new(center.x + 2.7, center.y + 2.7),
            Pos2::new(center.x + 5.4, center.y + 5.4),
        ],
        stroke,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moon_outline_forms_closed_crescent_within_bounds() {
        let center = Pos2::new(20.0, 20.0);
        let radius = 5.4_f32;
        let pts = moon_outline(center, radius);

        assert!(pts.len() >= 30);
        // 所有顶点都在外圆范围内，且相邻点无重复
        for pair in pts.windows(2) {
            assert!(pair[0].distance(pair[1]) > 0.1);
        }
        assert!(pts.first().unwrap().distance(*pts.last().unwrap()) > 0.1);
        for &pt in &pts {
            assert!(pt.distance(center) <= radius + 1e-4);
        }

        // 外弧贴近半径，内凹弧穿过中心附近，形成真正的弯月而不是整圆
        let min_dist = pts
            .iter()
            .map(|pt| pt.distance(center))
            .fold(f32::INFINITY, f32::min);
        let max_dist = pts
            .iter()
            .map(|pt| pt.distance(center))
            .fold(0.0_f32, f32::max);
        assert!(
            min_dist < 0.5,
            "内弧应凹入圆心附近，实际最小距离 {min_dist}"
        );
        assert!((max_dist - radius).abs() < 1e-3);
    }
}

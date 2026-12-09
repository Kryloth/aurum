//! Drawing helpers the overlays share: styled horizontal lines, fat arrows, and text on a
//! dark backing so it reads over candles.

use super::order_lines::Style;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// A horizontal line across the plot at `y`.
pub fn hline(f: &ChartFrame, y: f32, style: Style, width: f32, color: Color32) {
    let y = y.round() + if width < 1.5 { 0.5 } else { 0.0 };
    let stroke = Stroke::new(width, color);
    let (dash, gap) = match style {
        Style::Solid => {
            f.painter.hline(f.plot.x_range(), y, stroke);
            return;
        }
        Style::Dashed => (6.0, 4.0),
        Style::Dotted => (2.0, 3.0),
    };
    let mut x = f.plot.left();
    while x < f.plot.right() {
        f.painter.hline(x..=(x + dash).min(f.plot.right()), y, stroke);
        x += dash + gap;
    }
}

/// The size of `label`'s backing for `text`.
pub fn label_size(painter: &Painter, text: &str) -> Vec2 {
    painter.layout_no_wrap(text.to_string(), theme::font_numbers(theme::FONT_SMALL), theme::TEXT).size() + Vec2::new(8.0, 2.0)
}

/// Text on a rounded dark backing, anchored at `pos` by `align`; returns the backing's rect.
pub fn label(painter: &Painter, pos: Pos2, align: Align2, text: &str, color: Color32) -> Rect {
    let galley = painter.layout_no_wrap(text.to_string(), theme::font_numbers(theme::FONT_SMALL), color);
    let size = galley.size() + Vec2::new(8.0, 2.0);
    let rect = align.anchor_size(pos, size);
    painter.rect_filled(rect, CornerRadius::same(3), theme::BG_BASE.gamma_multiply(0.85));
    painter.galley(rect.min + Vec2::new(4.0, 1.0), galley, color);
    rect
}

/// A filled arrow with a wide shaft from `a` to `b` (wave legs, the order zone, as the old
/// app's `drawWaveArrow`), outlined in `border`.
pub fn fat_arrow(painter: &Painter, a: Pos2, b: Pos2, fill: Color32, border: Color32) {
    let len = (b - a).length();
    if len < 4.0 {
        return;
    }
    let dir = (b - a) / len;
    let normal = Vec2::new(-dir.y, dir.x);
    let (shaft, head_w) = (4.5, 9.0);
    let head_len = (16.0_f32).min(len * 0.45);
    let base = b - dir * head_len;
    let shaft_pts = vec![a + normal * shaft, base + normal * shaft, base - normal * shaft, a - normal * shaft];
    let head_pts = vec![base + normal * head_w, b, base - normal * head_w];
    painter.add(Shape::convex_polygon(shaft_pts, fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(head_pts, fill, Stroke::NONE));
    let outline = vec![
        a + normal * shaft,
        base + normal * shaft,
        base + normal * head_w,
        b,
        base - normal * head_w,
        base - normal * shaft,
        a - normal * shaft,
    ];
    painter.add(Shape::closed_line(outline, Stroke::new(1.25_f32, border)));
}

/// A thin line from `a` to `b` with an open arrow head (the AVG arrow).
pub fn thin_arrow(painter: &Painter, a: Pos2, b: Pos2, width: f32, color: Color32) {
    let len = (b - a).length();
    if len < 8.0 {
        return;
    }
    // A dark halo first, so the line reads over candles.
    painter.line_segment([a, b], Stroke::new(width + 2.0, theme::BG_BASE.gamma_multiply(0.9)));
    painter.line_segment([a, b], Stroke::new(width, color));
    let dir = (b - a) / len;
    let head = 8.0;
    for turn in [0.45_f32, -0.45] {
        let (s, c) = turn.sin_cos();
        let back = Vec2::new(dir.x * c - dir.y * s, dir.x * s + dir.y * c) * head;
        painter.line_segment([b, b - back], Stroke::new(width, color));
    }
}

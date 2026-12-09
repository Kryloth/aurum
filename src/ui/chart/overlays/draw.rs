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
    hdash(&f.painter, y, f.plot.left(), f.plot.right(), dash, gap, stroke);
}

/// The shortest dash that reaches the screen. epaint shrinks every axis-aligned line segment by a
/// quarter pixel at each end and snaps both ends to pixel centres, so a 1 px dash collapses to
/// nothing (the news stems vanished that way). Every dashed line goes through `dashes`.
pub const MIN_DASH_PX: f32 = 2.0;

/// The dashes of a dashed line from `from` to `to`: `dash` long (at least `MIN_DASH_PX`), `gap`
/// apart, the last one cut at `to` (a last stub shorter than `MIN_DASH_PX` is left out).
pub fn dashes(from: f32, to: f32, dash: f32, gap: f32) -> Vec<(f32, f32)> {
    let dash = dash.max(MIN_DASH_PX);
    let mut out = Vec::new();
    let mut a = from;
    while a < to {
        let b = (a + dash).min(to);
        if b - a >= MIN_DASH_PX {
            out.push((a, b));
        }
        a += dash + gap;
    }
    out
}

/// A dashed horizontal line at `y` from `from` to `to`.
pub fn hdash(painter: &Painter, y: f32, from: f32, to: f32, dash: f32, gap: f32, stroke: Stroke) {
    for (a, b) in dashes(from, to, dash, gap) {
        painter.hline(a..=b, y, stroke);
    }
}

/// A dashed vertical line at `x` from `top` to `bottom`.
pub fn vdash(painter: &Painter, x: f32, top: f32, bottom: f32, dash: f32, gap: f32, stroke: Stroke) {
    for (a, b) in dashes(top, bottom, dash, gap) {
        painter.vline(x, a..=b, stroke);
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{Mesh, TessellationOptions, Tessellator};

    /// The covered area (px², weighted by the vertices' alpha) of a 1 px line segment as epaint
    /// tessellates it on a 1:1 screen.
    fn painted_area(a: Pos2, b: Pos2) -> f32 {
        let mut mesh = Mesh::default();
        let mut t = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], Vec::new());
        t.tessellate_shape(Shape::line_segment([a, b], Stroke::new(1.0_f32, Color32::WHITE)), &mut mesh);
        mesh.indices
            .chunks(3)
            .map(|tri| {
                let [p, q, r] = [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]);
                let area = ((q.pos - p.pos).x * (r.pos - p.pos).y - (q.pos - p.pos).y * (r.pos - p.pos).x).abs() * 0.5;
                area * (p.color.a() as f32 + q.color.a() as f32 + r.color.a() as f32) / (3.0 * 255.0)
            })
            .sum()
    }

    #[test]
    fn every_dash_reaches_the_screen_wherever_it_starts() {
        // epaint shrinks a segment by a quarter pixel at each end and snaps both ends to pixel
        // centres, so a 1 px dash can collapse to nothing. Every dash any caller asks for, at
        // any sub-pixel start, must still paint at least a pixel.
        for k in 0..20 {
            let top = 100.0 + k as f32 * 0.05;
            for (dash, gap) in [(1.0, 3.0), (2.0, 2.0), (2.0, 3.0), (4.0, 4.0)] {
                for (a, b) in dashes(top, top + 40.0, dash, gap) {
                    let area = painted_area(Pos2::new(10.5, a), Pos2::new(10.5, b));
                    assert!(area >= 1.0, "a {dash} px dash from {a} painted {area} px²");
                    let area = painted_area(Pos2::new(a, 10.5), Pos2::new(b, 10.5));
                    assert!(area >= 1.0, "a {dash} px horizontal dash from {a} painted {area} px²");
                }
            }
        }
    }
}

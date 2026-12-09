//! Yesterday's high and low (C2.7) and Aurum's today's high and low, as tagged lines: a dashed
//! (yesterday) or dotted (today) line, its name on the line near the plot's left edge (moved
//! right past whatever is there, or left out), and its price on the axis. The levels come from
//! the setup radar (the previous and current local day's H1 bars).

use super::draw;
use super::order_lines::Style;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Align2, Color32};

/// The levels inside the visible price range: name, price, colour, style.
fn visible(f: &ChartFrame) -> Vec<(&'static str, f64, Color32, Style)> {
    if !f.overlays.show_levels {
        return Vec::new();
    }
    let Some(radar) = &f.snap.radar else { return Vec::new() };
    [
        ("Yday high", radar.yesterday_high, theme::LEVEL_HIGH, Style::Dashed),
        ("Yday low", radar.yesterday_low, theme::LEVEL_LOW, Style::Dashed),
        ("Today high", radar.today_high, theme::LEVEL_HIGH, Style::Dotted),
        ("Today low", radar.today_low, theme::LEVEL_LOW, Style::Dotted),
    ]
    .into_iter()
    .filter_map(|(name, price, color, style)| price.filter(|p| *p >= f.price.lo && *p <= f.price.hi).map(|p| (name, p, color, style)))
    .collect()
}

/// The lines (the lines pass).
pub fn paint_lines(f: &ChartFrame) {
    for (_, price, color, style) in visible(f) {
        draw::hline(f, f.y(price), style, 1.0, color.gamma_multiply(0.75));
    }
}

/// The names just above their lines and the prices on the axis (the labels pass).
pub fn paint_labels(f: &ChartFrame) {
    for (name, price, color, _) in visible(f) {
        let y = f.y(price);
        let size = draw::label_size(&f.painter, name);
        if let Some(rect) = f.labels.place_along(size, y - 1.0 - size.y, f.plot.left() + theme::SPACE_S, f.plot.right() - theme::SPACE_S) {
            draw::label(&f.painter, rect.min, Align2::LEFT_TOP, name, color);
        }
        f.axis_tag(y, &theme::fmt_price(price), color, theme::TEXT_ON_ACCENT);
    }
}

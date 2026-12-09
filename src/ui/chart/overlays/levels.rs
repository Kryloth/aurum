//! Yesterday's high and low (C2.7) and Aurum's today's high and low, as tagged lines: a dashed
//! (yesterday) or dotted (today) line, its name at the plot's left edge, and its price on the
//! axis. The levels come from the setup radar (the previous and current local day's H1 bars).

use super::draw;
use super::order_lines::Style;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Align2, Pos2};

pub fn paint(f: &ChartFrame) {
    if !f.overlays.show_levels {
        return;
    }
    let Some(radar) = &f.snap.radar else { return };
    let levels = [
        ("Yday high", radar.yesterday_high, theme::LEVEL_HIGH, Style::Dashed),
        ("Yday low", radar.yesterday_low, theme::LEVEL_LOW, Style::Dashed),
        ("Today high", radar.today_high, theme::LEVEL_HIGH, Style::Dotted),
        ("Today low", radar.today_low, theme::LEVEL_LOW, Style::Dotted),
    ];
    for (name, price, color, style) in levels {
        let Some(price) = price.filter(|p| *p >= f.price.lo && *p <= f.price.hi) else { continue };
        let y = f.y(price);
        draw::hline(f, y, style, 1.0, color.gamma_multiply(0.75));
        draw::label(&f.painter, Pos2::new(f.plot.left() + theme::SPACE_S, y - 1.0), Align2::LEFT_BOTTOM, name, color);
        f.axis_tag(y, &theme::fmt_price(price), color, theme::TEXT_ON_ACCENT);
    }
}

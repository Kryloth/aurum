//! The news markers and the high-impact banner, carried over from the single-file chart with
//! their behaviour unchanged. Phase 4 replaces them (C2.10-C2.14, C2.25).

use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Align2, Pos2, Rect, Stroke, Vec2};

/// Upcoming-news markers on their candles and the high-impact warning banner.
pub fn paint(f: &ChartFrame) {
    if !f.overlays.show_news {
        return;
    }
    let (plot, painter) = (f.plot, &f.painter);
    let step = f.bar_secs;
    let t_min = f.bars.get(f.first_bar).time;
    let t_max = f.bars.get(f.last_bar).time + step;
    let mut last_marker_x = f32::NEG_INFINITY;
    for u in &f.snap.upcoming {
        let ev = &u.event;
        if ev.importance < 2 || ev.time_utc < t_min || ev.time_utc > t_max {
            continue;
        }
        let Some(idx) = f.bars.index_containing(ev.time_utc, step) else { continue };
        if idx < f.first_bar || idx > f.last_bar {
            continue;
        }
        let x = f.x(idx as f32);
        if (x - last_marker_x).abs() < 36.0 {
            continue;
        }
        last_marker_x = x;
        let col = if ev.importance >= 3 { theme::DOWN } else { theme::WARNING };
        painter.line_segment(
            [Pos2::new(x, plot.min.y + 30.0), Pos2::new(x, plot.max.y - 16.0)],
            Stroke::new(1.0_f32, col.gamma_multiply(0.45)),
        );
        let badge = Rect::from_center_size(Pos2::new(x, plot.max.y - 9.0), Vec2::new(34.0, 14.0));
        painter.rect_filled(badge, 3.0, if ev.importance >= 3 { theme::DOWN_BG } else { theme::WARNING_BG });
        painter.text(badge.center(), Align2::CENTER_CENTER, &ev.currency, theme::font_numbers(theme::FONT_SMALL), col);
    }
    let now = f.now;
    let Some(soon) = f
        .snap
        .upcoming
        .iter()
        .find(|u| u.event.importance >= 3 && u.event.time_utc > now && (u.event.time_utc - now) <= 1800)
    else {
        return;
    };
    let left = soon.event.time_utc - now;
    let warn = format!(
        "HIGH-IMPACT NEWS IN {}m {:02}s · {} ({})",
        left / 60,
        left % 60,
        soon.event.name,
        soon.event.currency
    );
    let pill_rect = Rect::from_center_size(
        Pos2::new(plot.center().x, plot.min.y + 18.0),
        Vec2::new(430.0_f32.min(plot.width() - 24.0), 24.0),
    );
    painter.rect_filled(pill_rect, 6.0, theme::WARNING_BG);
    painter.rect_stroke(pill_rect, 6.0, Stroke::new(1.0_f32, theme::WARNING), egui::StrokeKind::Inside);
    painter.text(pill_rect.center(), Align2::CENTER_CENTER, warn, theme::font(theme::FONT_SMALL), theme::GOLD);
}

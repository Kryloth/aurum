//! Today's overlays, carried over from the single-file chart with their behaviour unchanged
//! (only the drawing now reads a `ChartFrame`). Phase 3 replaces sessions, levels, EMAs,
//! VWAP, order lines and the preview; Phase 4 replaces the news markers and banner.

use crate::indicators::ema_series;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use chrono::{Datelike, TimeZone, Timelike, Utc};
use egui::{Align2, Color32, Pos2, Rect, Stroke, Vec2};

/// The armed ticket's preview lines (bug B11.1 lives here until Phase 3: the line sits at
/// price + the dollar amount).
#[derive(Debug, Clone)]
pub struct OrderPreview {
    pub side_buy: bool,
    pub lots: f64,
    pub tp_pts: Option<f64>,
    pub sl_pts: Option<f64>,
}

fn draw_dashed_hline(painter: &egui::Painter, x0: f32, x1: f32, y: f32, dash: f32, gap: f32, stroke: Stroke) {
    let mut x = x0;
    while x < x1 {
        let end = (x + dash).min(x1);
        painter.line_segment([Pos2::new(x, y), Pos2::new(end, y)], stroke);
        x += dash + gap;
    }
}

fn draw_dashed_polyline(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke) {
    for pair in pts.chunks(2) {
        if pair.len() == 2 {
            painter.line_segment([pair[0], pair[1]], stroke);
        }
    }
}

fn in_range(f: &ChartFrame, p: f64) -> bool {
    p >= f.price.lo && p <= f.price.hi
}

/// London / NY / Asia tints by UTC hour (Phase 3 replaces this with the city-hours sessions).
pub fn sessions(f: &ChartFrame) {
    if !f.overlays.show_sessions || f.bar_secs > 3600 {
        return;
    }
    let s = f.time.bar_spacing;
    for i in f.first_bar..=f.last_bar {
        let Some(dt) = Utc.timestamp_opt(f.bars.get(i).time, 0).single() else { continue };
        if matches!(dt.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
            continue;
        }
        let h = dt.hour();
        let tint = if (12..16).contains(&h) {
            Some(Color32::from_rgba_unmultiplied(245, 196, 81, 8))
        } else if (7..12).contains(&h) {
            Some(Color32::from_rgba_unmultiplied(200, 30, 60, 7))
        } else if (16..21).contains(&h) {
            Some(Color32::from_rgba_unmultiplied(59, 130, 246, 8))
        } else if h < 7 {
            Some(Color32::from_rgba_unmultiplied(45, 212, 191, 5))
        } else {
            None
        };
        if let Some(col) = tint {
            let x = f.x(i as f32);
            let r = Rect::from_min_max(Pos2::new(x - s * 0.5, f.plot.min.y), Pos2::new(x + s * 0.5, f.plot.max.y));
            f.painter.rect_filled(r, 0.0, col);
        }
    }
}

/// Yesterday's and today's high and low.
pub fn levels(f: &ChartFrame) {
    if !f.overlays.show_levels {
        return;
    }
    let Some(ref radar) = f.snap.radar else { return };
    let levels: [(&str, Option<f64>, Color32); 4] = [
        ("YH", radar.yesterday_high, Color32::from_rgba_unmultiplied(251, 113, 133, 150)),
        ("YL", radar.yesterday_low, Color32::from_rgba_unmultiplied(74, 222, 128, 150)),
        ("TH", radar.today_high, Color32::from_rgba_unmultiplied(245, 196, 81, 130)),
        ("TL", radar.today_low, Color32::from_rgba_unmultiplied(56, 189, 248, 130)),
    ];
    for (tag, lvl, col) in levels {
        let Some(p) = lvl.filter(|p| in_range(f, *p)) else { continue };
        let y = f.y(p);
        draw_dashed_hline(&f.painter, f.plot.min.x, f.plot.max.x, y, 5.0, 5.0, Stroke::new(1.0_f32, col));
        f.painter.text(
            Pos2::new(f.plot.min.x + 6.0, y - 2.0),
            Align2::LEFT_BOTTOM,
            format!("{tag} {p:.2}"),
            theme::font_numbers(theme::FONT_SMALL),
            col,
        );
    }
}

/// EMA 20 / 50 of the chart timeframe (solid) and, on 1m / 5m, the 15m EMA 20 / 50 (dashed).
pub fn emas(f: &ChartFrame) {
    let range = f.first_bar..=f.last_bar;
    if f.overlays.show_ema && f.ema20.len() == f.bars.len() {
        for (series, color) in [(f.ema20, theme::EMA20), (f.ema50, theme::EMA50)] {
            let pts: Vec<Pos2> = range.clone().map(|i| Pos2::new(f.x(i as f32), f.y(series[i]))).collect();
            if pts.len() >= 2 {
                f.painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
            }
        }
    }
    if !(f.overlays.show_m15_ema && (f.tf == "M1" || f.tf == "M5")) {
        return;
    }
    let m15 = &f.snap.chart.m15;
    if m15.len() < 20 {
        return;
    }
    let mut m15_closes: Vec<f64> = m15.iter().map(|c| c.close).collect();
    if let (Some(tick), Some(last)) = (&f.snap.tick, m15_closes.last_mut()) {
        *last = tick.bid;
    }
    let me20 = ema_series(&m15_closes, 20);
    let me50 = ema_series(&m15_closes, 50);
    let (mut p20, mut p50) = (Vec::new(), Vec::new());
    let mut j = 0usize;
    for i in range {
        let bucket = (f.bars.get(i).time / 900) * 900;
        while j + 1 < m15.len() && m15[j + 1].time <= bucket {
            j += 1;
        }
        if m15[j].time <= bucket {
            let x = f.x(i as f32);
            p20.push(Pos2::new(x, f.y(me20[j])));
            p50.push(Pos2::new(x, f.y(me50[j])));
        }
    }
    draw_dashed_polyline(&f.painter, &p20, Stroke::new(1.3_f32, theme::EMA20.gamma_multiply(0.7)));
    draw_dashed_polyline(&f.painter, &p50, Stroke::new(1.3_f32, theme::EMA50.gamma_multiply(0.7)));
}

/// Intraday VWAP from the local day start.
pub fn vwap(f: &ChartFrame) {
    if !f.overlays.show_vwap || f.bar_secs > 3600 {
        return;
    }
    let now = Utc::now().timestamp();
    let (_, day_start) = crate::discipline::local_day_bounds(now, f.snap.config.timezone_offset_mins);
    let (mut pv, mut vol) = (0.0, 0.0);
    let mut pts = Vec::new();
    let from = f.bars.index_at_or_before(day_start).unwrap_or(0);
    for i in from..=f.last_bar {
        let b = f.bars.get(i);
        if b.time < day_start {
            continue;
        }
        let v = b.tick_volume.max(1) as f64;
        pv += (b.high + b.low + b.close) / 3.0 * v;
        vol += v;
        if i >= f.first_bar {
            pts.push(Pos2::new(f.x(i as f32), f.y(pv / vol)));
        }
    }
    if pts.len() >= 2 {
        f.painter.add(egui::Shape::line(pts, Stroke::new(1.4_f32, theme::VWAP)));
    }
}

/// Open positions: entry, TP, SL, and the combined breakeven of same-side positions.
pub fn positions(f: &ChartFrame) {
    let Some(ref desk) = f.snap.desk else { return };
    let (plot, painter) = (f.plot, &f.painter);
    let sym_pos: Vec<_> = desk.positions.iter().filter(|p| p.symbol == desk.symbol).collect();
    for p in &sym_pos {
        let sell = p.side.starts_with("sell");
        let col = if sell { theme::DOWN } else { theme::UP };
        if in_range(f, p.price) {
            let y = f.y(p.price);
            painter.line_segment([Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)], Stroke::new(1.5_f32, col));
            let lbl = format!(
                "{} {:.2} {}",
                if sell { "SELL" } else { "BUY" },
                p.volume,
                theme::fmt_signed_money(p.profit.unwrap_or(0.0))
            );
            let badge = Rect::from_min_size(Pos2::new(plot.max.x - 134.0, y - 9.0), Vec2::new(130.0, 17.0));
            painter.rect_filled(badge, 3.0, if sell { theme::DOWN_BG } else { theme::UP_BG });
            painter.text(badge.center(), Align2::CENTER_CENTER, lbl, theme::font_numbers(theme::FONT_SMALL), col);
        }
        for (level, name, color) in [(p.tp, "TP", theme::EMA20), (p.sl, "SL", theme::WARNING)] {
            if level > 0.0 && in_range(f, level) {
                let y = f.y(level);
                draw_dashed_hline(painter, plot.min.x, plot.max.x, y, 4.0, 4.0, Stroke::new(1.2_f32, color));
                painter.text(
                    Pos2::new(plot.max.x - 6.0, y - 2.0),
                    Align2::RIGHT_BOTTOM,
                    format!("{name} {level:.2}"),
                    theme::font_numbers(theme::FONT_SMALL),
                    color,
                );
            }
        }
    }
    if sym_pos.len() >= 2 {
        let total_vol: f64 = sym_pos.iter().map(|p| p.volume).sum();
        let same_side = sym_pos.iter().all(|p| p.side == sym_pos[0].side);
        if same_side && total_vol > 0.0 {
            let avg_entry: f64 = sym_pos.iter().map(|p| p.price * p.volume).sum::<f64>() / total_vol;
            if in_range(f, avg_entry) {
                let y = f.y(avg_entry);
                draw_dashed_hline(painter, plot.min.x, plot.max.x, y, 7.0, 4.0, Stroke::new(1.5_f32, theme::GOLD));
                painter.text(
                    Pos2::new(plot.min.x + 8.0, y - 3.0),
                    Align2::LEFT_BOTTOM,
                    format!("COMBINED BE {:.2} ({:.2}L)", avg_entry, total_vol),
                    theme::font_numbers(theme::FONT_SMALL),
                    theme::GOLD,
                );
            }
        }
    }
}

/// The armed ticket's TP and SL preview lines.
pub fn preview(f: &ChartFrame, preview: Option<&OrderPreview>) {
    let (Some(prev), Some(last)) = (preview, f.bars.last()) else { return };
    let ref_px = match (&f.snap.tick, prev.side_buy) {
        (Some(t), true) => t.ask,
        (Some(t), false) => t.bid,
        (None, _) => last.close,
    };
    let sides = [
        (prev.tp_pts, true, "TP", Color32::from_rgba_unmultiplied(56, 189, 248, 170), theme::EMA20, '+'),
        (prev.sl_pts, false, "SL", Color32::from_rgba_unmultiplied(245, 158, 11, 170), theme::WARNING, '-'),
    ];
    for (pts, profit_side, name, line, text, sign) in sides {
        let Some(pts) = pts.filter(|&v| v > 0.0) else { continue };
        let px = if prev.side_buy == profit_side { ref_px + pts } else { ref_px - pts };
        if !in_range(f, px) {
            continue;
        }
        let y = f.y(px);
        draw_dashed_hline(&f.painter, f.plot.min.x, f.plot.max.x, y, 6.0, 4.0, Stroke::new(1.2_f32, line));
        f.painter.text(
            Pos2::new(f.plot.min.x + 8.0, y - 2.0),
            Align2::LEFT_BOTTOM,
            format!("PREVIEW {name} {px:.2} ({sign}${:.0})", pts * 100.0 * prev.lots),
            theme::font_numbers(theme::FONT_SMALL),
            text,
        );
    }
}

/// Upcoming-news markers on their candles and the high-impact warning banner.
pub fn news(f: &ChartFrame) {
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
    let now = Utc::now().timestamp();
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

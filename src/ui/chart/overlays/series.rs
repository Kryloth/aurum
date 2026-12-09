//! Lines that follow the candles (C2.8 and Aurum's VWAP): EMA 20 and 50 of the chart's
//! timeframe (solid, 2 px), the 15m EMA 20 and 50 on 1m and 5m (dashed, 1 px, 70%), and the
//! day's VWAP.

use crate::discipline::local_day_bounds;
use crate::indicators::ema_series;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Pos2, Shape, Stroke};

pub fn paint(f: &ChartFrame) {
    emas(f);
    m15_emas(f);
    vwap(f);
}

fn emas(f: &ChartFrame) {
    if !f.overlays.show_ema || f.ema20.len() != f.bars.len() {
        return;
    }
    for (series, color) in [(f.ema20, theme::EMA20), (f.ema50, theme::EMA50)] {
        let pts: Vec<Pos2> = (f.first_bar..=f.last_bar).map(|i| Pos2::new(f.x(i as f32), f.y(series[i]))).collect();
        if pts.len() >= 2 {
            f.painter.add(Shape::line(pts, Stroke::new(2.0_f32, color)));
        }
    }
}

/// The 15m EMA of the 15m bar covering each chart bar (no look-ahead), live bid in the newest.
fn m15_emas(f: &ChartFrame) {
    if !(f.overlays.show_m15_ema && (f.tf == "M1" || f.tf == "M5")) {
        return;
    }
    let m15 = &f.snap.chart.m15;
    if m15.len() < 20 {
        return;
    }
    let mut closes: Vec<f64> = m15.iter().map(|c| c.close).collect();
    if let (Some(tick), Some(last)) = (&f.snap.tick, closes.last_mut()) {
        *last = tick.bid;
    }
    let (e20, e50) = (ema_series(&closes, 20), ema_series(&closes, 50));
    let (mut p20, mut p50) = (Vec::new(), Vec::new());
    let mut j = 0usize;
    for i in f.first_bar..=f.last_bar {
        let bucket = f.bars.get(i).time.div_euclid(900) * 900;
        while j + 1 < m15.len() && m15[j + 1].time <= bucket {
            j += 1;
        }
        if m15[j].time <= bucket {
            let x = f.x(i as f32);
            p20.push(Pos2::new(x, f.y(e20[j])));
            p50.push(Pos2::new(x, f.y(e50[j])));
        }
    }
    for (pts, color) in [(p20, theme::EMA20), (p50, theme::EMA50)] {
        if pts.len() >= 2 {
            f.painter.extend(Shape::dashed_line(&pts, Stroke::new(1.0_f32, color.gamma_multiply(0.7)), 5.0, 4.0));
        }
    }
}

/// The volume-weighted average price since the local day began (up to 1h candles).
fn vwap(f: &ChartFrame) {
    if !f.overlays.show_vwap || f.bar_secs > 3600 {
        return;
    }
    let (_, day_start) = local_day_bounds(f.now, f.snap.config.timezone_offset_mins);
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
        f.painter.add(Shape::line(pts, Stroke::new(1.5_f32, theme::VWAP)));
    }
}

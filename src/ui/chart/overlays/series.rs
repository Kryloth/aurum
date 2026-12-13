//! Lines that follow the candles (C2.8 and Aurum's VWAP): EMA 20 and 50 of the chart's
//! timeframe (solid, 2 px), the 15m EMA 20 and 50 on 1m and 5m (dashed, 1 px, 70%), and the
//! day's VWAP.

use crate::candles::{live_bar, LiveBar};
use crate::model::Candle;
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
    let tick = f.snap.chart.m15_synced.then_some(f.snap.tick.as_ref()).flatten().map(|t| (t.time_utc, t.bid));
    let m15 = m15_with_live(m15, tick);
    let closes: Vec<f64> = m15.iter().map(|c| c.close).collect();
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
            super::draw::dashed_polyline(&f.painter, &pts, 5.0, 4.0, Stroke::new(1.0_f32, color.gamma_multiply(0.7)));
        }
    }
}

/// The 15m bars with the live bid applied as the chart applies it to its own bars
/// (`candles::live_bar`): inside the newest bar it is that bar's close; once that bar has
/// closed it forms the next one, so a closed bar's close is never overwritten.
fn m15_with_live(m15: &[Candle], tick: Option<(i64, f64)>) -> Vec<Candle> {
    let mut bars = m15.to_vec();
    match tick.and_then(|(time, bid)| live_bar(m15, 900, time, bid)) {
        Some(LiveBar::Update(c)) => *bars.last_mut().expect("live_bar needs a bar") = c,
        Some(LiveBar::Append(c)) => bars.push(c),
        None => {}
    }
    bars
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

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, close: f64) -> Candle {
        Candle { time, open: close, high: close, low: close, close, tick_volume: 1, spread: 1 }
    }

    #[test]
    fn the_live_bid_steps_a_new_15m_bar_once_the_last_one_closed() {
        let m15 = vec![bar(0, 10.0), bar(900, 11.0)];
        // Inside the newest bar (900..1800): the bid is its close.
        let inside = m15_with_live(&m15, Some((1_000, 12.0)));
        assert_eq!(inside.iter().map(|b| (b.time, b.close)).collect::<Vec<_>>(), vec![(0, 10.0), (900, 12.0)]);
        // After it closed: its close stays 11 and the bid forms the next bar (old app's
        // liveEmaRead stepped the EMA from the last close).
        let after = m15_with_live(&m15, Some((1_850, 12.0)));
        assert_eq!(after.iter().map(|b| (b.time, b.close)).collect::<Vec<_>>(), vec![(0, 10.0), (900, 11.0), (1_800, 12.0)]);
        // A tick older than the newest bar changes nothing; no tick, nothing.
        assert_eq!(m15_with_live(&m15, Some((850, 12.0))), m15);
        assert_eq!(m15_with_live(&m15, None), m15);
    }
}

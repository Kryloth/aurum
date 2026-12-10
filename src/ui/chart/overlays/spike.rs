//! The spike note (C2.16, the old app's `explainMove`): when the newest candle (forming, or
//! ended at most 5 minutes ago, looking back 8 bars) spans at least twice the median of the up
//! to 42 bars before it and at least $2, it is outlined in gold and a pill names the report
//! that explains it: "US Jobs report +1 · +$4.20" (the net move when it is at least 40% of the
//! range, else "$3.10 range"), or "No report was due · ...". A pill naming a report opens it.

use super::news::Hits;
use crate::calendar::{NewsBook, NewsEvent, SHOWN_IMPORTANCE};
use crate::explain::short_name;
use crate::ui::chart::frame::{BarView, ChartFrame};
use crate::ui::theme;
use egui::{Pos2, Rect, Stroke, Vec2};

/// Bars needed, how much larger than the median a spike is, its floor in dollars, how long
/// after its close it stays noted, and how far before its close a report may have come.
const MIN_BARS: usize = 12;
const SPIKE_MULT: f64 = 2.0;
const SPIKE_FLOOR: f64 = 2.0;
const HOLD_SECS: i64 = 5 * 60;
const NEWS_WINDOW_SECS: i64 = 45 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct SpikeMark {
    /// The spike's bar index.
    pub bar: usize,
    pub text: String,
    /// The open time of the bar holding the report that explains it, if one was due.
    pub event_bar: Option<i64>,
}

/// The spike note for `bars` (time order, the live bar applied) at `now`, if any.
pub fn explain_move(bars: &BarView, step: i64, book: &NewsBook, now: i64) -> Option<SpikeMark> {
    let n = bars.len();
    if n < MIN_BARS {
        return None;
    }
    let range = |i: usize| bars.get(i).high - bars.get(i).low;
    let mut base: Vec<f64> = (n.saturating_sub(43)..n - 1).map(range).collect();
    base.sort_by(f64::total_cmp);
    let m = base.len() / 2;
    let median = if base.len() % 2 == 1 { base[m] } else { (base[m - 1] + base[m]) / 2.0 };
    if median <= 0.0 {
        return None;
    }
    // The newest wide bar within the last eight; noted while forming or just closed.
    let bar = (n.saturating_sub(8)..n).rev().find(|&i| range(i) >= median * SPIKE_MULT && range(i) >= SPIKE_FLOOR)?;
    let c = bars.get(bar);
    let end = c.time + step;
    if bar != n - 1 && now - end > HOLD_SECS {
        return None;
    }
    let mut hits: Vec<&NewsEvent> = book
        .between(end - NEWS_WINDOW_SECS, end + 1)
        .iter()
        .filter(|e| e.event.importance >= SHOWN_IMPORTANCE)
        .collect();
    hits.sort_by_key(|e| ((e.event.time_utc - end).abs(), std::cmp::Reverse(e.event.importance)));
    let mut names: Vec<&NewsEvent> = Vec::new();
    for e in hits {
        if !names.iter().any(|x| x.plain_name == e.plain_name) {
            names.push(e);
        }
    }
    let (net, span) = (c.close - c.open, c.high - c.low);
    let movement = if net.abs() >= span * 0.4 { theme::fmt_signed_money(net) } else { format!("{} range", theme::fmt_money(span)) };
    let title = match names.as_slice() {
        [] => "No report was due".to_string(),
        [lead] => short_name(&lead.plain_name),
        [lead, rest @ ..] => format!("{} +{}", short_name(&lead.plain_name), rest.len()),
    };
    let event_bar = names.first().map(|lead| {
        let t = lead.event.time_utc;
        bars.index_containing(t, step).map_or(t.div_euclid(step) * step, |i| bars.get(i).time)
    });
    Some(SpikeMark { bar, text: format!("{title} · {movement}"), event_bar })
}

/// The note on screen; it shows with the News toggle off too (as the old app).
fn mark(f: &ChartFrame) -> Option<SpikeMark> {
    explain_move(f.bars, f.bar_secs, &f.snap.news, f.now).filter(|m| m.bar >= f.first_bar && m.bar <= f.last_bar)
}

/// The lines pass: the gold outline on the spike candle.
pub fn paint_mark(f: &ChartFrame) {
    let Some(m) = mark(f) else { return };
    let c = f.bars.get(m.bar);
    let cx = f.x(m.bar as f32).round() + 0.5;
    let half = (f.time.bar_spacing * 0.42).max(2.0);
    let stroke = Stroke::new(1.5_f32, theme::GOLD);
    f.painter.vline(cx, f.y(c.high)..=f.y(c.low), stroke);
    let (top, bottom) = (f.y(c.open).min(f.y(c.close)), f.y(c.open).max(f.y(c.close)));
    let body = Rect::from_min_max(Pos2::new(cx - half, top), Pos2::new(cx + half, bottom.max(top + 1.0)));
    f.painter.rect_stroke(body, 0.0, stroke, egui::StrokeKind::Middle);
}

/// The labels pass: the pill above the candle, else below it (each also nudged left, clear of
/// the right edge's tags); records it for clicks when it names a report.
pub fn paint_pill(f: &ChartFrame, hits: &mut Hits) {
    let Some(m) = mark(f) else { return };
    let c = f.bars.get(m.bar);
    let galley = f.painter.layout_no_wrap(m.text.clone(), theme::font_semibold(theme::FONT_SMALL), theme::TEXT);
    let size = galley.size() + Vec2::new(12.0, 6.0);
    let x = f.x(m.bar as f32);
    let (above, below) = (f.y(c.high) - 8.0 - size.y, f.y(c.low) + 8.0);
    let candidates = [(0.5, above), (0.5, below), (0.85, above), (0.85, below)].map(|(share, top)| {
        let left = (x - size.x * share).clamp(f.plot.left() + 4.0, f.plot.right() - 4.0 - size.x);
        Rect::from_min_size(Pos2::new(left, top), size)
    });
    let Some(rect) = f.labels.place(candidates.into_iter().filter(|r| f.plot.contains_rect(*r))) else { return };
    f.painter.rect(rect, egui::CornerRadius::same(4), theme::BG_BASE.gamma_multiply(0.92), Stroke::new(1.0_f32, theme::GOLD), egui::StrokeKind::Inside);
    f.painter.galley(rect.min + Vec2::new(6.0, 3.0), galley, theme::TEXT);
    if let Some(bar) = m.event_bar {
        hits.pill = Some((rect, bar));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CalendarEvent, Candle};

    fn bar(time: i64, low: f64, high: f64, open: f64, close: f64) -> Candle {
        Candle { time, open, high, low, close, tick_volume: 1, spread: 0 }
    }

    /// 30 one-minute bars of range $1 from 0, then the given last bar.
    fn series(last: Candle) -> Vec<Candle> {
        let mut bars: Vec<Candle> = (0..30).map(|i| bar(i * 60, 3700.0, 3701.0, 3700.2, 3700.8)).collect();
        bars.push(last);
        bars
    }

    fn release(value_id: i64, time_utc: i64, name: &str, importance: i32) -> CalendarEvent {
        CalendarEvent {
            value_id,
            event_id: value_id,
            time_utc,
            country: "US".into(),
            currency: "USD".into(),
            name: name.into(),
            importance,
            unit: "percent".into(),
            multiplier: 0,
            actual: Some(1.0),
            forecast: None,
            previous: None,
        }
    }

    const LAST: i64 = 30 * 60;

    #[test]
    fn a_forming_spike_names_the_nearest_report_before_its_close() {
        // $3 range, net +$2.40 (80%): the net move. The bar closes at 1,860; payrolls at 1,800
        // (60 s before) and an earlier unemployment rate (360 s) name it, nearest first; a small
        // release and one after the close do not count.
        let bars = series(bar(LAST, 3700.0, 3703.0, 3700.3, 3702.7));
        let book = NewsBook::build(
            vec![
                release(1, LAST - 300, "Unemployment Rate", 3),
                release(2, LAST, "Nonfarm Payrolls", 3),
                release(3, LAST - 60, "Crude Oil Inventories", 1),
                release(4, LAST + 120, "GDP q/q", 3),
            ],
            &[],
            0,
            i64::MAX,
        );
        let m = explain_move(&BarView::new(&bars, None), 60, &book, LAST + 30).unwrap();
        assert_eq!(m, SpikeMark { bar: 30, text: "US Jobs report +1 · +$2.40".into(), event_bar: Some(LAST) });
    }

    #[test]
    fn a_wide_bar_with_little_net_move_reads_as_its_range_and_no_report() {
        // Range $2.50, net $0.50 (20%): the range. Nothing due within 45 minutes before it.
        let bars = series(bar(LAST, 3699.0, 3701.5, 3700.0, 3700.5));
        let book = NewsBook::build(vec![release(1, LAST + 60 - 46 * 60, "Nonfarm Payrolls", 3)], &[], 0, i64::MAX);
        let m = explain_move(&BarView::new(&bars, None), 60, &book, LAST + 30).unwrap();
        assert_eq!(m, SpikeMark { bar: 30, text: "No report was due · $2.50 range".into(), event_bar: None });
    }

    #[test]
    fn small_old_or_too_few_bars_get_no_note() {
        let book = NewsBook::default();
        // $1.90: under the $2 floor even though it is twice the median.
        let small = series(bar(LAST, 3700.0, 3701.9, 3700.0, 3701.9));
        assert_eq!(explain_move(&BarView::new(&small, None), 60, &book, LAST + 30), None);
        // A spike three bars back that closed 4 minutes ago is noted; 6 minutes ago it is not.
        let mut older: Vec<Candle> = (0..28).map(|i| bar(i * 60, 3700.0, 3701.0, 3700.2, 3700.8)).collect();
        older.push(bar(LAST - 120, 3700.0, 3704.0, 3700.0, 3704.0));
        older.extend([bar(LAST - 60, 3700.0, 3701.0, 3700.2, 3700.8), bar(LAST, 3700.0, 3701.0, 3700.2, 3700.8)]);
        let view = BarView::new(&older, None);
        // It closes at LAST - 60.
        assert_eq!(explain_move(&view, 60, &book, LAST - 60 + 240).map(|m| m.bar), Some(28));
        assert_eq!(explain_move(&view, 60, &book, LAST - 60 + 360), None);
        // Eleven bars: too few to judge.
        let few = series(bar(LAST, 3700.0, 3705.0, 3700.0, 3705.0));
        assert_eq!(explain_move(&BarView::new(&few[20..], None), 60, &book, LAST + 30), None);
    }

    #[test]
    fn the_demo_spike_is_explained_by_the_report_at_the_quarter_hour() {
        let now = 1_796_800_000;
        let snap = crate::demo::snapshot(crate::demo::DemoState::Normal, now);
        let m = explain_move(&BarView::new(&snap.chart.bars, None), 60, &snap.news, now).unwrap();
        assert_eq!(m.text, "US Private jobs esti.. · +$2.80");
        assert_eq!(m.event_bar, Some(now / 900 * 900));
    }
}

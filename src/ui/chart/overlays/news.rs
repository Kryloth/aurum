//! News on the chart (C2.10-C2.14, C2.25), from the snapshot's calendar window
//! (`calendar::NewsBook`):
//!
//! - Dots: the medium and big releases of each candle (or future slot) as a column of up to four
//!   dots, biggest on top, one per plain name, on a floor 12 px above the highest visible candle,
//!   22 px apart. Purple for big, yellow for medium.
//! - Names: the top dot of a column, when big, carries its short name ("+N" for more; a
//!   scheduled one adds its weekday and time) just above it. When names crowd, the nearest
//!   release ahead wins, then the most recent one behind.
//! - Stems: dotted grey from the dots down to the candle's high; dashed gold to the bottom for
//!   a scheduled release.
//! - The selected release (the release desk's first): its candle outlined and filled gold, its
//!   dots ringed, and the one-hour move as an arrow from the candle's open to the price an
//!   hour on, "+$4.20 · 1h" (or "· so far" while the hour runs).
//! - The banner: a big release due within 15 minutes, with a live countdown; it opens it.
//! - A click (a press that moved under 4 px) on the banner, the spike pill, a dot or a candle
//!   opens its releases in the release desk, in that order of priority.
//!
//! Every dot, name, the arrow's label and the banner take their places from the label board.

use super::ChartAction;
use crate::calendar::{BigSoon, NewsEvent};
use crate::explain::short_name;
use crate::ui::chart::frame::{BarView, ChartFrame};
use crate::ui::theme;
use egui::{Color32, Pos2, Rect, Stroke, Vec2};

/// Where the clickable news items were painted, so the next frame's clicks find what the user
/// saw (overlays take input before they paint).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hits {
    /// The banner and the release it opens.
    pub banner: Option<(Rect, i64)>,
    /// The spike pill and the bar whose releases it opens.
    pub pill: Option<(Rect, i64)>,
    /// Each column's dots and the bar (or future slot) they stand on.
    pub dots: Vec<(Rect, i64)>,
}

/// Releases sharing a plain name in one column are one dot (CPI m/m and y/y); the biggest
/// first, at most four shown. Returns the shown ones and how many names there were.
pub fn stack_of<'a>(events: &[&'a NewsEvent]) -> (Vec<&'a NewsEvent>, usize) {
    let mut sorted = events.to_vec();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.event.importance));
    let mut unique: Vec<&NewsEvent> = Vec::new();
    for e in sorted {
        if !unique.iter().any(|u| u.plain_name == e.plain_name) {
            unique.push(e);
        }
    }
    let total = unique.len();
    unique.truncate(MAX_STACK);
    (unique, total)
}

/// The one-hour move after a release in the bar opening at `news_bar` (C2.14): from that bar's
/// open to the close of the last bar finished by an hour later (or the newest bar, while the
/// hour runs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HourMove {
    /// The news bar and the bar the move ends on.
    pub from: usize,
    pub to: usize,
    pub open: f64,
    pub close: f64,
    /// The hour is over.
    pub done: bool,
}

/// `None` when the bar is not loaded or no later bar exists yet.
pub fn hour_move(bars: &BarView, news_bar: i64, step: i64) -> Option<HourMove> {
    let from = bars.index_at_or_before(news_bar).filter(|&i| bars.get(i).time == news_bar)?;
    let n = bars.len();
    // The last bar finished by an hour after the bar opened; the newest while the hour runs.
    let to = match bars.index_at_or_before(news_bar + 3600 - step) {
        Some(j) if j >= from => j,
        _ => n - 1,
    };
    if to <= from {
        return None;
    }
    let end = bars.get(to).time + step;
    Some(HourMove { from, to, open: bars.get(from).open, close: bars.get(to).close, done: end >= news_bar + 3600 - 1 })
}

/// The arrow's label: "+$4.20 · 1h", "−$1.05 · so far".
pub fn hour_move_text(m: &HourMove) -> String {
    format!("{} · {}", theme::fmt_signed_money(m.close - m.open), if m.done { "1h" } else { "so far" })
}

/// A column's name: "US Jobs report +2", and for a scheduled one " · Wed 14:30" in the
/// configured offset.
pub fn name_text(top: &NewsEvent, total: usize, future: bool, tz_offset_secs: i64) -> String {
    let mut text = short_name(&top.plain_name);
    if total > 1 {
        text.push_str(&format!(" +{}", total - 1));
    }
    if future {
        if let Some(local) = chrono::DateTime::from_timestamp(top.event.time_utc + tz_offset_secs, 0) {
            text.push_str(&format!(" · {}", local.format("%a %H:%M")));
        }
    }
    text
}

/// The banner's countdown and text: ("in 12m 05s", "US Inflation (consumer prices) and 1 more
/// · usually about $14 in the hour after").
pub fn banner_text(soon: &BigSoon, now: i64) -> (String, String) {
    let wait = (soon.time_utc - now).max(0);
    let (mins, secs) = (wait / 60, wait % 60);
    let when = if mins > 0 { format!("in {mins}m {secs:02}s") } else { format!("in {secs:02}s") };
    let mut text = soon.plain_name.clone();
    if soon.more > 0 {
        text.push_str(&format!(" and {} more", soon.more));
    }
    if let Some(t) = soon.typical_move {
        text.push_str(&format!(" · usually about ${:.0} in the hour after", t.round()));
    }
    (when, text)
}

/// Dots stand this far above the highest visible candle, one floor apart; a name sits just
/// over its top dot's ring (the old app's half floor, with room for the 12 px type).
const GROUND_PX: f32 = 12.0;
const FLOOR_PX: f32 = 22.0;
const MAX_STACK: usize = 4;
/// The top dot keeps this far below the plot's top (a manual price range can push dots up).
const TOP_MARGIN_PX: f32 = 10.0;
const RING_R: f32 = 7.0;
/// The old app's name colours: lilac behind, pink ahead.
const NAME_PAST: Color32 = Color32::from_rgb(0xe9, 0xd5, 0xff);
const NAME_AHEAD: Color32 = Color32::from_rgb(0xf5, 0xd0, 0xfe);

fn dot_r(importance: i32) -> f32 {
    if importance >= 3 {
        5.0
    } else {
        4.0
    }
}

/// One column of dots: a loaded bar (`bar` its index) or a future slot.
struct Column<'a> {
    /// Logical position (bar index; past the last bar, future slots).
    pos: f32,
    /// Open time of the bar or slot.
    time: i64,
    bar: Option<usize>,
    shown: Vec<&'a NewsEvent>,
    total: usize,
    /// y of the lowest dot.
    ground: f32,
}

impl Column<'_> {
    fn future(&self) -> bool {
        self.bar.is_none()
    }

    fn dot_y(&self, i: usize) -> f32 {
        self.ground - (self.shown.len() - 1 - i) as f32 * FLOOR_PX
    }

    fn top_y(&self) -> f32 {
        self.dot_y(0)
    }
}

/// The columns on screen. A release maps to the bar containing it (or the next bar, after a
/// gap), or to its future slot; releases before the first loaded bar or past the future slots
/// are left out.
fn columns<'a>(f: &'a ChartFrame) -> Vec<Column<'a>> {
    if !f.overlays.show_news || f.bars.is_empty() {
        return Vec::new();
    }
    let (n, step) = (f.bars.len(), f.bar_secs);
    let last_t = f.bars.get(n - 1).time;
    let first_slot = f.index_at(f.plot.left()).floor() as isize - 1;
    let last_slot = f.index_at(f.plot.right()).ceil() as isize + 1;
    let from = f.time_of_index(first_slot - 1).max(f.bars.get(0).time);
    let horizon = last_t + super::super::scale::future_slots(step) as i64 * step;
    let to = (f.time_of_index(last_slot) + step).min(horizon + step);
    let mut groups: Vec<(f32, i64, Option<usize>, Vec<&NewsEvent>)> = Vec::new();
    for e in f.snap.news.between(from, to).iter().filter(|e| e.event.importance >= crate::calendar::SHOWN_IMPORTANCE) {
        let t = e.event.time_utc;
        let (pos, time, bar) = if t >= last_t + step {
            let k = (t - last_t) / step;
            ((n - 1) as f32 + k as f32, last_t + k * step, None)
        } else {
            let Some(i) = f.bars.index_containing(t, step).or_else(|| f.bars.index_at_or_before(t).map(|i| i + 1)) else { continue };
            (i as f32, f.bars.get(i).time, Some(i))
        };
        match groups.last_mut() {
            Some(g) if g.1 == time => g.3.push(e),
            _ => groups.push((pos, time, bar, vec![e])),
        }
    }
    // The floor: above the highest visible candle (the newest 100 when the view is all future).
    let (a, b) = if f.index_at(f.plot.left()) > (n - 1) as f32 { (n.saturating_sub(100), n - 1) } else { (f.first_bar, f.last_bar) };
    let hi = (a..=b).map(|i| f.bars.get(i).high).fold(f64::NEG_INFINITY, f64::max);
    let ground = (f.y(hi) - GROUND_PX).min(f.plot.bottom() - TOP_MARGIN_PX);
    groups
        .into_iter()
        .filter(|g| (f.x(g.0) - f.x(f.index_at(f.plot.center().x))).abs() <= f.plot.width())
        .map(|(pos, time, bar, evs)| {
            let (shown, total) = stack_of(&evs);
            let ground = ground.max(f.plot.top() + TOP_MARGIN_PX + (shown.len() - 1) as f32 * FLOOR_PX);
            Column { pos, time, bar, shown, total, ground }
        })
        .collect()
}

/// The selected release (the desk's first) and the bar or slot it stands on.
fn picked<'a>(f: &'a ChartFrame) -> Option<(&'a NewsEvent, i64)> {
    let e = f.releases.first().and_then(|id| f.snap.news.get(*id))?;
    let t = e.event.time_utc;
    let n = f.bars.len();
    let last = f.bars.last()?.time;
    let time = if t >= last + f.bar_secs {
        last + (t - last) / f.bar_secs * f.bar_secs
    } else {
        let i = f.bars.index_containing(t, f.bar_secs).or_else(|| f.bars.index_at_or_before(t).map(|i| (i + 1).min(n - 1)))?;
        f.bars.get(i).time
    };
    Some((e, time))
}

/// Screen x of a bar time's centre (future slots included), as the old `logicalOf`.
fn x_of_open(f: &ChartFrame, t: i64) -> f32 {
    f.x(f.bars.position_of_time(t, f.bar_secs) + 0.5)
}

/// The selected release's one-hour arrow, from the news bar's open to the move's end.
fn arrow(f: &ChartFrame) -> Option<(Pos2, Pos2, HourMove)> {
    let (_, time) = picked(f)?;
    let m = hour_move(f.bars, time, f.bar_secs)?;
    let a = Pos2::new(x_of_open(f, f.bars.get(m.from).time), f.y(m.open));
    let b = Pos2::new(x_of_open(f, f.bars.get(m.to).time + f.bar_secs), f.y(m.close));
    Some((a, b, m))
}

/// A dashed vertical line at `x` from `top` to `bottom`.
fn vdash(f: &ChartFrame, x: f32, top: f32, bottom: f32, dash: f32, gap: f32, stroke: Stroke) {
    let mut y = top;
    while y < bottom {
        f.painter.vline(x, y..=(y + dash).min(bottom), stroke);
        y += dash + gap;
    }
}

/// The lines pass: stems, the selected candle, the one-hour arrow.
pub fn paint_lines(f: &ChartFrame) {
    let cols = columns(f);
    for c in &cols {
        let x = f.x(c.pos).round() + 0.5;
        let start = c.ground + 4.0;
        match c.bar {
            Some(i) if i >= f.first_bar && i <= f.last_bar => {
                let end = f.y(f.bars.get(i).high);
                if end - start >= 3.0 {
                    vdash(f, x, start, end, 1.0, 3.0, Stroke::new(1.0_f32, Color32::from_rgb(156, 163, 175).gamma_multiply(0.7)));
                }
            }
            Some(_) => {}
            None => vdash(f, x, start, f.plot.bottom(), 4.0, 4.0, Stroke::new(1.0_f32, theme::GOLD.gamma_multiply(0.35))),
        }
    }
    let Some((_, time)) = picked(f) else { return };
    if let Some(i) = f.bars.index_at_or_before(time).filter(|&i| f.bars.get(i).time == time) {
        let b = f.bars.get(i);
        let cx = f.x(i as f32).round() + 0.5;
        let half = (f.time.bar_spacing * 0.42).max(2.0);
        let stroke = Stroke::new(1.5_f32, theme::GOLD);
        f.painter.vline(cx, f.y(b.high)..=f.y(b.low), stroke);
        let (top, bottom) = (f.y(b.open).min(f.y(b.close)), f.y(b.open).max(f.y(b.close)));
        let body = Rect::from_min_max(Pos2::new(cx - half, top), Pos2::new(cx + half, bottom.max(top + 1.0)));
        f.painter.rect_filled(body, 0.0, theme::GOLD.gamma_multiply(0.28));
        f.painter.rect_stroke(body, 0.0, stroke, egui::StrokeKind::Middle);
    }
    if let Some((a, b, m)) = arrow(f) {
        let c = if m.close >= m.open { theme::UP } else { theme::DOWN };
        super::draw::fat_arrow(&f.painter, a, b, c.gamma_multiply(0.62), theme::mix(c, theme::TEXT, 0.35));
    }
}

/// Furniture: every dot (their places reserved, so no label covers one), the selected column
/// ringed; records each column for clicks.
pub fn paint_dots(f: &ChartFrame, hits: &mut Hits) {
    let ringed = picked(f).map(|(_, t)| t);
    for c in columns(f) {
        let x = f.x(c.pos);
        if x < f.plot.left() - 8.0 || x > f.plot.right() + 8.0 {
            continue;
        }
        let mut stack = Rect::NOTHING;
        for (i, e) in c.shown.iter().enumerate() {
            let p = Pos2::new(x, c.dot_y(i));
            let r = dot_r(e.event.importance);
            f.painter.circle_filled(p, r, dot_color(e.event.importance));
            if ringed == Some(c.time) {
                f.painter.circle_stroke(p, RING_R, Stroke::new(1.5_f32, theme::GOLD));
            }
            let rect = Rect::from_center_size(p, Vec2::splat(2.0 * RING_R + 2.0));
            f.labels.reserve(rect);
            stack = stack.union(rect);
        }
        hits.dots.push((stack, c.time));
    }
}

/// Furniture: the big-news banner, in the first free place along the plot's top or bottom.
pub fn paint_banner(f: &ChartFrame, hits: &mut Hits) {
    if !f.overlays.show_news {
        return;
    }
    let Some(soon) = f.snap.news.big_soon(f.now) else { return };
    let (when, text) = banner_text(&soon, f.now);
    let mut job = egui::text::LayoutJob::default();
    let style = |font: egui::FontId, color: Color32| egui::TextFormat { font_id: font, color, ..Default::default() };
    job.append(&when, 0.0, style(theme::font_semibold(theme::FONT_SMALL), theme::GOLD));
    let (name, rest) = text.split_at(soon.plain_name.len());
    job.append(name, 8.0, style(theme::font_semibold(theme::FONT_SMALL), theme::TEXT));
    job.append(rest, 0.0, style(theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY));
    let galley = f.painter.layout_job(job);
    let size = galley.size() + Vec2::new(2.0 * theme::SPACE_M, 10.0);
    let (p, s) = (f.plot, theme::SPACE_S);
    let at = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, p.top() + y), size);
    let (centre, right) = (p.center().x - size.x * 0.5, p.right() - s - size.x);
    // Along the top under the HUD and the "Now" chip, else along the bottom (over the volume,
    // where no dot or label goes).
    let bottom = p.height() - s - size.y;
    let candidates = [at(centre, s), at(right, s), at(right, 36.0), at(centre, 36.0), at(centre, bottom), at(right, bottom)];
    let Some(rect) = f.labels.place(candidates.into_iter().filter(|r| r.left() >= p.left())) else { return };
    f.painter.rect(rect, egui::CornerRadius::same(6), theme::mix(theme::BG_CARD, theme::NEWS_BIG, 0.32), Stroke::new(1.0_f32, theme::NEWS_BIG), egui::StrokeKind::Inside);
    f.painter.galley(rect.min + Vec2::new(theme::SPACE_M, 5.0), galley, theme::TEXT);
    hits.banner = Some((rect, soon.lead));
}

/// Text on a dark backing in a placed rect.
fn text_in(f: &ChartFrame, rect: Rect, galley: std::sync::Arc<egui::Galley>, color: Color32) {
    f.painter.rect_filled(rect, egui::CornerRadius::same(3), theme::BG_BASE.gamma_multiply(0.85));
    f.painter.galley(rect.min + Vec2::new(4.0, 1.0), galley, color);
}

/// The labels pass: column names (nearest ahead first, then the most recent behind) and the
/// one-hour move's label.
pub fn paint_labels(f: &ChartFrame) {
    let cols = columns(f);
    let Some(latest) = f.bars.last().map(|b| b.time) else { return };
    let rank = |t: i64| if t > latest { t - latest } else { latest - t + crate::calendar::AHEAD_SECS * 10 };
    let mut named: Vec<&Column> = cols.iter().filter(|c| c.shown[0].event.importance >= 3).collect();
    named.sort_by_key(|c| rank(c.time));
    for c in named {
        let x = f.x(c.pos);
        if x < f.plot.left() || x > f.plot.right() {
            continue;
        }
        let color = if c.future() { NAME_AHEAD } else { NAME_PAST };
        let text = name_text(c.shown[0], c.total, c.future(), f.tz_offset_secs);
        let galley = f.painter.layout_no_wrap(text, theme::font(theme::FONT_SMALL), color);
        let size = galley.size() + Vec2::new(8.0, 2.0);
        // Centred just over the top dot's ring, else to either side, else a floor higher.
        let lefts = [x - size.x * 0.5, x - size.x + 6.0, x - 6.0];
        let first = c.top_y() - RING_R - 2.0 - size.y * 0.5;
        let candidates = [first, first - FLOOR_PX]
            .into_iter()
            .flat_map(|y| lefts.map(|left| Rect::from_min_size(Pos2::new(left, y - size.y * 0.5), size)))
            .filter(|r| f.plot.contains_rect(*r));
        if let Some(rect) = f.labels.place(candidates) {
            text_in(f, rect, galley, color);
        }
    }
    if let Some((a, b, m)) = arrow(f) {
        let color = if m.close >= m.open { theme::LEVEL_LOW } else { theme::LEVEL_HIGH };
        let galley = f.painter.layout_no_wrap(hour_move_text(&m), theme::font_semibold(theme::FONT_SMALL), color);
        let size = galley.size() + Vec2::new(8.0, 2.0);
        let mid = a + (b - a) * 0.5;
        let candidates = [-14.0, 14.0, -30.0, 30.0].map(|dy| Rect::from_center_size(mid + Vec2::new(0.0, dy), size));
        if let Some(rect) = f.labels.place(candidates.into_iter().filter(|r| f.plot.contains_rect(*r))) {
            text_in(f, rect, galley, color);
        }
    }
}

/// A click at `f.click` on what `hits` says was painted last frame (the banner, then the spike
/// pill, then a dot), or else on a candle or future slot: opens its releases.
pub fn click(f: &ChartFrame, hits: &Hits) -> Option<ChartAction> {
    let p = f.click?;
    let book = &f.snap.news;
    let step = f.bar_secs;
    let ids = if let Some((_, lead)) = hits.banner.filter(|(r, _)| r.contains(p)) {
        book.bundle(lead)
    } else if let Some((_, bar)) = hits.pill.filter(|(r, _)| r.contains(p)) {
        book.in_bar(bar, step)
    } else if let Some((_, bar)) = hits.dots.iter().find(|(r, _)| r.contains(p)) {
        book.in_bar(*bar, step)
    } else {
        let slot = f.index_at(p.x).round() as isize;
        if slot < 0 || f.bars.is_empty() {
            return None;
        }
        book.in_bar(f.time_of_index(slot), step)
    };
    (!ids.is_empty()).then_some(ChartAction::OpenReleases(ids))
}

/// The colour of a release's dot.
pub fn dot_color(importance: i32) -> Color32 {
    if importance >= 3 {
        theme::NEWS_BIG
    } else {
        theme::NEWS_MEDIUM
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::NewsBook;
    use crate::db::{CalendarEvent, Candle};

    fn ev(value_id: i64, time_utc: i64, name: &str, importance: i32) -> CalendarEvent {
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
            actual: None,
            forecast: None,
            previous: None,
        }
    }

    #[test]
    fn a_column_shows_one_dot_per_name_biggest_first_and_at_most_four() {
        let book = NewsBook::build(
            vec![
                ev(1, 0, "Retail Sales m/m", 2),
                ev(2, 0, "CPI m/m", 3),
                ev(3, 0, "CPI y/y", 3),
                ev(4, 0, "Jobless Claims", 2),
                ev(5, 0, "GDP q/q", 2),
                ev(6, 0, "PPI m/m", 2),
            ],
            &[],
            0,
            1,
        );
        let all: Vec<&NewsEvent> = book.events().iter().collect();
        let (shown, total) = stack_of(&all);
        // CPI m/m and y/y share "US Inflation (consumer prices)": five names, four shown.
        assert_eq!(total, 5);
        let ids: Vec<i64> = shown.iter().map(|e| e.event.value_id).collect();
        assert_eq!(ids, vec![2, 1, 4, 5]);
    }

    fn bar(time: i64, open: f64, close: f64) -> Candle {
        Candle { time, open, high: open.max(close) + 1.0, low: open.min(close) - 1.0, close, tick_volume: 1, spread: 0 }
    }

    #[test]
    fn the_hour_move_runs_from_the_news_candles_open_to_an_hour_later() {
        // 15-minute bars from 0, opens 3,700 + i, closes 3,700.5 + i (bar 4: + 5 more). News in
        // the bar at 900; the hour ends at 4,500, and the last bar finished by then opens at
        // 3,600 (bar 4, close 3,709.5).
        let bars: Vec<Candle> = (0..8).map(|i| bar(i * 900, 3700.0 + i as f64, 3700.5 + i as f64 + if i == 4 { 5.0 } else { 0.0 })).collect();
        let view = BarView::new(&bars, None);
        let m = hour_move(&view, 900, 900).unwrap();
        assert_eq!((m.from, m.to, m.open, m.close, m.done), (1, 4, 3701.0, 3709.5, true));
        assert_eq!(hour_move_text(&m), "+$8.50 · 1h");
        // While the hour runs: to the newest bar, "so far".
        let short = BarView::new(&bars[..3], None);
        let m = hour_move(&short, 900, 900).unwrap();
        assert_eq!((m.to, m.done), (2, false));
        assert_eq!(hour_move_text(&m), "+$1.50 · so far");
        // Not a bar's open, or no bar after it yet: no arrow. On 1h bars the hour is the bar
        // itself, so there is none either (as the old app).
        assert_eq!(hour_move(&view, 950, 900), None);
        assert_eq!(hour_move(&BarView::new(&bars[..2], None), 900, 900), None);
        let hours: Vec<Candle> = (0..4).map(|i| bar(i * 3600, 3700.0, 3699.0)).collect();
        assert_eq!(hour_move(&BarView::new(&hours, None), 3600, 3600), None);
        // A fall reads with the minus sign.
        let down = HourMove { from: 0, to: 1, open: 3710.0, close: 3708.95, done: true };
        assert_eq!(hour_move_text(&down), "\u{2212}$1.05 · 1h");
    }

    #[test]
    fn names_are_short_with_a_count_and_a_due_time_when_scheduled() {
        // Wednesday 9 December 2026 13:30 UTC; seven hours east it is 20:30.
        let t = 1_796_823_000;
        let book = NewsBook::build(vec![ev(1, t, "Nonfarm Payrolls", 3), ev(2, t, "Initial Jobless Claims", 3)], &[], 0, i64::MAX);
        let (jobs, claims) = (book.get(1).unwrap(), book.get(2).unwrap());
        assert_eq!(name_text(jobs, 1, false, 0), "US Jobs report");
        assert_eq!(name_text(jobs, 3, false, 0), "US Jobs report +2");
        assert_eq!(name_text(jobs, 1, true, 7 * 3600), "US Jobs report · Wed 20:30");
        assert_eq!(name_text(claims, 2, true, 0), "US Weekly unemployme.. +1 · Wed 13:30");
    }

    #[test]
    fn the_banner_counts_down_and_names_the_rest() {
        let soon = BigSoon { lead: 1, time_utc: 10_000, plain_name: "US Inflation (consumer prices)".into(), more: 2, typical_move: Some(13.6) };
        assert_eq!(
            banner_text(&soon, 10_000 - 725),
            ("in 12m 05s".to_string(), "US Inflation (consumer prices) and 2 more · usually about $14 in the hour after".to_string())
        );
        let alone = BigSoon { more: 0, typical_move: None, ..soon };
        assert_eq!(banner_text(&alone, 10_000 - 45), ("in 45s".to_string(), "US Inflation (consumer prices)".to_string()));
        assert_eq!(banner_text(&alone, 10_000 - 5).0, "in 05s");
    }
}

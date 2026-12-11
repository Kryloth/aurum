//! News on the chart (C2.10-C2.14, C2.25), from the snapshot's calendar window
//! (`calendar::NewsBook`):
//!
//! - Dots: the medium and big releases of each candle (or future slot) as a column of up to four
//!   dots, biggest on top, one per plain name, on a floor 12 px or more above the highest visible
//!   candle, 22 px apart, on a grid that keeps them off the session caption rules. Purple for
//!   big, yellow for medium.
//! - Names: the top dot of a column, when big, carries its short name ("+N" for more; a
//!   scheduled one adds its weekday and time) just above it. When names crowd, the nearest
//!   release ahead wins, then the most recent one behind.
//! - Stems: dotted grey from the dots down to the candle's high; dashed gold to the bottom for
//!   a scheduled release.
//! - The selected release (the release desk's first): its candle outlined and filled gold, its
//!   dots ringed, and on candles shorter than an hour the one-hour move as an arrow from the
//!   base price at the release to the price an hour on, labelled with the release's measured
//!   `ret_1h` (the release desk's number), "+$4.20 · 1h" (or "· so far" while the hour runs).
//! - The banner: a big release due within 15 minutes, with a live countdown; it opens it.
//! - A click (a press that moved under 4 px) on the banner, the spike pill, a dot or a candle
//!   opens its releases in the release desk, in that order of priority.
//!
//! Every dot, name, the arrow's label and the banner take their places from the label board.

use super::draw::vdash;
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

/// The one-hour move after a release (C2.14): from the base price (the close of the last bar
/// finished before it) to the price an hour on, or to now while the hour runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HourMove {
    /// The release time and the time the move ends at.
    pub start: i64,
    pub end: i64,
    pub base: f64,
    /// Price at `end` minus `base`.
    pub change: f64,
    /// The hour is over.
    pub done: bool,
}

/// The selected release's one-hour move at `now`, on bars of `step` seconds. The release's
/// measured reaction gives it (base and `ret_1h`, the number the release desk shows); until the
/// hour is measured, the reaction's base (else the close of the chart's last bar finished before
/// the release) to the close of the bar finished an hour on, or to the newest price while the
/// hour runs. `None` on 1h and longer candles (the hour is one candle or less, and the desk
/// carries the number), and when the chart has no bar before or after the release.
pub fn hour_move(bars: &BarView, release: &NewsEvent, step: i64, now: i64) -> Option<HourMove> {
    if step >= 3600 {
        return None;
    }
    let t = release.event.time_utc;
    let reaction = release.reaction.as_ref();
    if let Some((r, change)) = reaction.and_then(|r| Some((r, r.ret_1h?))) {
        return Some(HourMove { start: t, end: t + 3600, base: r.base_price, change, done: true });
    }
    // The close of the last chart bar finished by `ts`.
    let close_by = |ts: i64| bars.index_at_or_before(ts - step).map(|i| bars.get(i).close);
    let base = reaction.map(|r| r.base_price).or_else(|| close_by(t))?;
    let newest = bars.last()?;
    if newest.time + step <= t || now <= t {
        return None;
    }
    // Over once the chart has the bar closing the hour; until then (or while bars lag, say with
    // MetaTrader 5 away) to the newest price, where the newest bar ends or now.
    let hour_end = t + 3600;
    let (end, price, done) = if now >= hour_end && newest.time + step >= hour_end {
        (hour_end, close_by(hour_end)?, true)
    } else {
        (now.min(newest.time + step).min(hour_end), newest.close, false)
    };
    Some(HourMove { start: t, end, base, change: price - base, done })
}

/// The arrow's label: "+$4.20 · 1h", "−$1.05 · so far".
pub fn hour_move_text(m: &HourMove) -> String {
    format!("{} · {}", theme::fmt_signed_money(m.change), if m.done { "1h" } else { "so far" })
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

/// The room before the banner's countdown for its painted clock.
const BANNER_CLOCK_W: f32 = 16.0;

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
            let ground = dot_floor(ground, f.plot.top(), shown.len());
            Column { pos, time, bar, shown, total, ground }
        })
        .collect()
}

/// Where the lowest of a stack of `n` dots stands when the candles leave room down to `ground`:
/// on a grid of floors `FLOOR_PX` apart with one floor halfway between the two session caption
/// rules (16 px apart), so no caption rule runs through a dot. Moved up onto the grid (at most one
/// floor, staying above the candles), or down onto it when the top dot would pass the plot's top
/// margin.
fn dot_floor(ground: f32, plot_top: f32, n: usize) -> f32 {
    let [a, b] = super::sessions::CAPTION_RULES;
    let anchor = (plot_top + (a + b) * 0.5).round() + 0.5;
    let lowest = plot_top + TOP_MARGIN_PX + (n - 1) as f32 * FLOOR_PX;
    let up = anchor + ((ground - anchor) / FLOOR_PX).floor() * FLOOR_PX;
    if up >= lowest {
        up
    } else {
        anchor + ((lowest - anchor) / FLOOR_PX).ceil() * FLOOR_PX
    }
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

/// The selected release's one-hour arrow, from the base price at the release to the price at
/// the move's end.
fn arrow(f: &ChartFrame) -> Option<(Pos2, Pos2, HourMove)> {
    let (e, _) = picked(f)?;
    let m = hour_move(f.bars, e, f.bar_secs, f.now)?;
    let a = Pos2::new(f.x_of_time(m.start), f.y(m.base));
    let b = Pos2::new(f.x_of_time(m.end), f.y(m.base + m.change));
    Some((a, b, m))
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
                    vdash(&f.painter, x, start, end, 2.0, 2.0, Stroke::new(1.0_f32, Color32::from_rgb(156, 163, 175).gamma_multiply(0.7)));
                }
            }
            Some(_) => {}
            None => vdash(&f.painter, x, start, f.plot.bottom(), 4.0, 4.0, Stroke::new(1.0_f32, theme::GOLD.gamma_multiply(0.35))),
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
        let c = if m.change >= 0.0 { theme::UP } else { theme::DOWN };
        super::draw::fat_arrow(&f.painter, a, b, c.gamma_multiply(0.62), theme::mix(c, theme::TEXT, 0.35));
    }
}

/// Furniture: every dot, the selected column ringed; records each column for clicks. Each
/// column's whole stack is reserved, so no label covers a dot and no session caption rule runs
/// between its floors.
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
            stack = stack.union(Rect::from_center_size(p, Vec2::splat(2.0 * RING_R + 2.0)));
        }
        f.labels.reserve(stack);
        hits.dots.push((stack, c.time));
    }
}

/// The labels pass, after the order tags and the column names (so it covers neither, nor the
/// name of the release it announces): the big-news banner, in the first free place along the
/// plot's top or bottom; with none free, at the top centre anyway (a warning outranks a label).
/// It shows with the News toggle off too (as the old app: the toggle hides dots, names and
/// stems).
pub fn paint_banner(f: &ChartFrame, hits: &mut Hits) {
    let Some(soon) = f.snap.news.big_soon(f.now) else { return };
    let (when, text) = banner_text(&soon, f.now);
    let mut job = egui::text::LayoutJob::default();
    let style = |font: egui::FontId, color: Color32| egui::TextFormat { font_id: font, color, ..Default::default() };
    // Room at the left for the clock; the countdown in the news colour (the top strip's pill).
    job.append(&when, BANNER_CLOCK_W, style(theme::font_semibold(theme::FONT_SMALL), theme::NEWS_BIG));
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
    // The top first, anywhere along it, and only then the bottom.
    let top = [at(centre, s), at(right, s), at(right, 36.0), at(centre, 36.0)];
    let low = [at(centre, bottom), at(right, bottom)];
    let along = |y: f32| f.labels.place_along(size, p.top() + y, p.left() + s, p.right() - s);
    let rect = f
        .labels
        .place(top.into_iter().filter(|r| r.left() >= p.left()))
        .or_else(|| [s, 36.0].into_iter().find_map(along))
        .or_else(|| f.labels.place(low.into_iter().filter(|r| r.left() >= p.left())))
        .or_else(|| along(bottom))
        .unwrap_or_else(|| {
            let forced = at(centre.max(p.left()), s);
            f.labels.reserve(forced);
            forced
        });
    f.painter.rect_filled(rect, egui::CornerRadius::same(6), theme::mix(theme::BG_BASE, theme::NEWS_BIG, 0.24));
    let c = Pos2::new(rect.left() + theme::SPACE_M + 5.0, rect.center().y);
    let s = Stroke::new(1.2_f32, theme::NEWS_BIG);
    f.painter.circle_stroke(c, 5.0, s);
    f.painter.line_segment([c, c + Vec2::new(0.0, -3.0)], s);
    f.painter.line_segment([c, c + Vec2::new(2.5, 0.0)], s);
    f.painter.galley(rect.min + Vec2::new(theme::SPACE_M, 5.0), galley, theme::TEXT);
    hits.banner = Some((rect, soon.lead));
}

/// Text on a dark backing in a placed rect.
fn text_in(f: &ChartFrame, rect: Rect, galley: std::sync::Arc<egui::Galley>, color: Color32) {
    f.painter.rect_filled(rect, egui::CornerRadius::same(3), theme::BG_BASE.gamma_multiply(0.85));
    f.painter.galley(rect.min + Vec2::new(4.0, 1.0), galley, color);
}

/// The labels pass: column names, nearest ahead first, then the most recent behind.
pub fn paint_names(f: &ChartFrame) {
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
}

/// The labels pass: the one-hour move's label beside the arrow's middle.
pub fn paint_hour_label(f: &ChartFrame) {
    if let Some((a, b, m)) = arrow(f) {
        let color = if m.change >= 0.0 { theme::LEVEL_LOW } else { theme::LEVEL_HIGH };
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
    use crate::model::{CalendarEvent, Candle};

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

    /// A release at `t` with a measured reaction (`None`: not measured yet).
    fn released(t: i64, reaction: Option<(f64, Option<f64>)>) -> NewsEvent {
        let book = NewsBook::build(vec![ev(1, t, "Nonfarm Payrolls", 3)], &[], 0, i64::MAX);
        let mut e = book.get(1).unwrap().clone();
        e.reaction = reaction.map(|(base, ret_1h)| crate::reactions::Reaction { value_id: 1, event_id: 1, time_utc: t, base_price: base, ret_1h, ..Default::default() });
        e
    }

    #[test]
    fn the_hour_move_is_the_reactions_from_its_base_price() {
        // 15-minute bars from 0 whose own closes say otherwise; the release at 900 was measured
        // on M1 from a base of 3,700.20 to +$4.256 an hour on: the arrow says what the desk says.
        let bars: Vec<Candle> = (0..12).map(|i| bar(i * 900, 3700.0 + i as f64, 3700.5 + i as f64)).collect();
        let view = BarView::new(&bars, None);
        let m = hour_move(&view, &released(900, Some((3700.2, Some(4.256)))), 900, 11 * 900).unwrap();
        assert_eq!(m, HourMove { start: 900, end: 4500, base: 3700.2, change: 4.256, done: true });
        assert_eq!(hour_move_text(&m), "+$4.26 · 1h");
        // Measured, the hour still running: from the reaction's base to the newest price (bar 2
        // closes at 3,702.50).
        let m = hour_move(&BarView::new(&bars[..3], None), &released(900, Some((3700.2, None))), 900, 2000).unwrap();
        assert_eq!((m.start, m.end, m.base, m.done), (900, 2000, 3700.2, false));
        assert!((m.change - 2.3).abs() < 1e-9, "{m:?}");
        assert_eq!(hour_move_text(&m), "+$2.30 · so far");
    }

    #[test]
    fn without_a_reaction_the_hour_move_reads_the_chart() {
        // Base: the close of the bar before the release's (bar 0, 3,700.5); an hour on: the close
        // of the bar finished by 4,500 (bar 4 opening at 3,600: 3,704.5 + 5 = 3,709.5).
        let bars: Vec<Candle> = (0..8).map(|i| bar(i * 900, 3700.0 + i as f64, 3700.5 + i as f64 + if i == 4 { 5.0 } else { 0.0 })).collect();
        let view = BarView::new(&bars, None);
        let m = hour_move(&view, &released(900, None), 900, 7200).unwrap();
        assert_eq!((m.start, m.end, m.base, m.done), (900, 4500, 3700.5, true));
        assert_eq!(hour_move_text(&m), "+$9.00 · 1h");
        // The hour is over but the bars stop at bar 2 (MetaTrader 5 away): "so far", to where
        // they end.
        let m = hour_move(&BarView::new(&bars[..3], None), &released(900, None), 900, 7200).unwrap();
        assert_eq!((m.end, m.change, m.done), (2700, 2.0, false));
        // No bar finished before the release, or none after it yet: no arrow.
        assert_eq!(hour_move(&view, &released(0, None), 900, 7200), None);
        assert_eq!(hour_move(&BarView::new(&bars[..2], None), &released(1800, None), 900, 1800), None);
        // A fall reads with the minus sign.
        let down = HourMove { start: 0, end: 3600, base: 3710.0, change: -1.05, done: true };
        assert_eq!(hour_move_text(&down), "\u{2212}$1.05 · 1h");
    }

    #[test]
    fn on_1h_and_longer_candles_there_is_no_hour_arrow() {
        // The hour is one candle or less: the desk carries the number.
        for step in [3600, 4 * 3600, 86_400] {
            let bars: Vec<Candle> = (0..6).map(|i| bar(i * step, 3700.0, 3699.0 + i as f64)).collect();
            let view = BarView::new(&bars, None);
            assert_eq!(hour_move(&view, &released(step, Some((3700.0, Some(4.0)))), step, 5 * step), None, "{step}");
            assert_eq!(hour_move(&view, &released(step, None), step, 5 * step), None, "{step}");
        }
    }

    #[test]
    fn no_session_caption_rule_runs_through_a_dot() {
        // For every height the candles could put the lowest dot at, and every stack of one to
        // four dots: each dot keeps clear of both caption rules (a big dot is 5 px round, plus 3 px
        // of air), stays under the plot's top margin, and the stack moves up at most one floor.
        let top = 100.25;
        let rules = super::super::sessions::CAPTION_RULES.map(|r| (top + r).round() + 0.5);
        for k in 0..600 {
            let ground = top + 20.0 + k as f32 * 0.5;
            for n in 1..=4 {
                let g = dot_floor(ground, top, n);
                let lowest_allowed = top + TOP_MARGIN_PX + (n - 1) as f32 * FLOOR_PX;
                assert!(g <= ground.max(lowest_allowed + FLOOR_PX) && g >= ground - FLOOR_PX, "{ground} -> {g}");
                for i in 0..n {
                    let y = g - i as f32 * FLOOR_PX;
                    assert!(y >= top + TOP_MARGIN_PX, "dot at {y} above the margin");
                    for r in rules {
                        assert!((y - r).abs() >= 8.0, "a dot at {y} on the rule at {r} (ground {ground}, {n} dots)");
                    }
                }
            }
        }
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

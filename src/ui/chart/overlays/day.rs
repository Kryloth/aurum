//! Day and week shading (C2.18) and the day readout card (C2.19): the chosen span tinted green
//! or red with solid edges, the AVG fit arrow, its channel, the wave legs with their dollar
//! moves, Start / Now (or End) labels, and a card with the span's figures. The top strip's
//! Today and Week chips (Phase 5) and the Daily summary (Phase 7) set the span; the card's
//! close button clears it.

use super::dayfit::{fit_day, DayFit};
use super::draw;
use super::sessions::BELOW_CAPTIONS;
use super::ChartAction;
use crate::model::Candle;
use crate::ui::chart::frame::ChartFrame;
use crate::ui::chart::tf_label;
use crate::ui::theme;
use chrono::{Datelike, FixedOffset, TimeZone};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

/// A stretch of time to shade, in UTC seconds `[start, end)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpan {
    pub start: i64,
    pub end: i64,
    /// "Today", "This week", "Yesterday", ...
    pub label: String,
    /// Still running (today, this week): the card says "Price now" and the colour follows the
    /// live bid against the span's open.
    pub live: bool,
}

impl ChartSpan {
    /// The local day of `now` in the configured offset.
    pub fn today(now: i64, tz_offset_mins: i32) -> Self {
        let start = local_midnight(now, tz_offset_mins);
        ChartSpan { start, end: start + 86_400, label: "Today".into(), live: true }
    }

    /// The local day before `now`'s.
    pub fn yesterday(now: i64, tz_offset_mins: i32) -> Self {
        let end = local_midnight(now, tz_offset_mins);
        ChartSpan { start: end - 86_400, end, label: "Yesterday".into(), live: false }
    }

    /// Monday 00:00 local to the next Monday.
    pub fn this_week(now: i64, tz_offset_mins: i32) -> Self {
        let midnight = local_midnight(now, tz_offset_mins);
        let offset = FixedOffset::east_opt(tz_offset_mins * 60).unwrap_or(FixedOffset::east_opt(0).unwrap());
        let weekday = offset.timestamp_opt(now, 0).single().map_or(0, |d| d.weekday().num_days_from_monday());
        let start = midnight - weekday as i64 * 86_400;
        ChartSpan { start, end: start + 7 * 86_400, label: "This week".into(), live: true }
    }

    /// Identifies the span for the once-per-span zoom.
    pub fn key(&self) -> String {
        format!("{}-{}", self.start, self.end)
    }
}

fn local_midnight(now: i64, tz_offset_mins: i32) -> i64 {
    crate::discipline::local_day_bounds(now, tz_offset_mins).1
}

/// The span's candles (the live bar applied), up to now. Empty until they are loaded.
fn span_bars(f: &ChartFrame, span: &ChartSpan) -> Vec<Candle> {
    if f.bars.is_empty() || (f.bars.get(0).time > span.start && !f.snap.chart.older_exhausted) {
        return Vec::new();
    }
    let until = span.end.min(f.now + 1);
    let from = f.bars.index_at_or_before(span.start).unwrap_or(0);
    (from..f.bars.len())
        .map(|i| f.bars.get(i))
        .filter(|b| b.time < until && b.time + f.bar_secs > span.start)
        .cloned()
        .collect()
}

struct Shaded<'a> {
    span: &'a ChartSpan,
    fit: Option<DayFit>,
    up: bool,
}

fn shaded<'a>(f: &'a ChartFrame) -> Option<Shaded<'a>> {
    let span = f.span?;
    let fit = fit_day(&span_bars(f, span));
    let up = match (&fit, span.live, &f.snap.tick) {
        (Some(fit), true, Some(t)) => t.bid >= fit.start_price,
        (Some(fit), _, _) => fit.end_price >= fit.start_price,
        (None, _, _) => true,
    };
    Some(Shaded { span, fit, up })
}

/// Centre x of the bar opening at `t`.
fn bar_x(f: &ChartFrame, t: i64) -> f32 {
    f.x_of_time(t + f.bar_secs / 2)
}

/// Behind the candles: the span's tint.
pub fn paint_shade(f: &ChartFrame) {
    let Some(s) = shaded(f) else { return };
    let (x0, x1) = (f.x_of_time(s.span.start).max(f.plot.left()), f.x_of_time(s.span.end).min(f.plot.right()));
    if x1 <= x0 {
        return;
    }
    let tint = if s.up { theme::UP } else { theme::DOWN };
    f.painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, f.plot.y_range()), 0.0, tint.gamma_multiply(0.13));
}

/// Where the fit is drawn: the AVG line from `a` to `b` and the wave legs with their moves.
struct Geometry {
    fit: DayFit,
    a: Pos2,
    b: Pos2,
    legs: Vec<(Pos2, Pos2, f64)>,
}

fn geometry(f: &ChartFrame, s: &Shaded) -> Option<Geometry> {
    let fit = s.fit.clone()?;
    let at = |t: i64, p: f64| Pos2::new(bar_x(f, t), f.y(p));
    let (a, b) = (at(fit.t0, fit.p0), at(fit.t1, fit.p1));
    if (b - a).length() < 8.0 {
        return None;
    }
    let legs = fit
        .waves
        .iter()
        .map(|w| (at(w.t0, w.p0), at(w.t1, w.p1), w.change()))
        .filter(|(p, q, _)| (*q - *p).length() >= 10.0)
        .collect();
    Some(Geometry { fit, a, b, legs })
}

/// The lines pass: the span's edges, the channel, the waves and the AVG arrow.
pub fn paint_fit(f: &ChartFrame) {
    let Some(s) = shaded(f) else { return };
    let edge = Stroke::new(1.0_f32, if s.up { theme::UP } else { theme::DOWN }.gamma_multiply(0.9));
    for t in [s.span.start, s.span.end] {
        let x = f.x_of_time(t);
        if f.plot.x_range().contains(x) {
            f.painter.vline(x.round() + 0.5, f.plot.y_range(), edge);
        }
    }
    let Some(g) = geometry(f, &s) else { return };
    let fit = &g.fit;
    let at = |t: i64, p: f64| Pos2::new(bar_x(f, t), f.y(p));
    let channel = Stroke::new(1.25_f32, theme::GOLD.gamma_multiply(0.8));
    for off in [fit.upper, fit.lower] {
        f.painter.line_segment([at(fit.t0, fit.p0 + off), at(fit.t1, fit.p1 + off)], channel);
    }
    for (p, q, change) in &g.legs {
        let c = if *change >= 0.0 { theme::UP } else { theme::DOWN };
        draw::fat_arrow(&f.painter, *p, *q, c.gamma_multiply(0.62), theme::mix(c, theme::TEXT, 0.35));
    }
    draw::thin_arrow(&f.painter, g.a, g.b, 1.5, theme::GOLD);
}

/// The labels pass: Start, Now (or End), AVG and each wave's move, biggest first. Each takes
/// its place, or the nearest free one above or below it, or is left out.
pub fn paint_fit_labels(f: &ChartFrame) {
    let Some(s) = shaded(f) else { return };
    let Some(g) = geometry(f, &s) else { return };
    let place = |pos: Pos2, align: Align2, text: &str, color: Color32| {
        let rect = align.anchor_size(pos, draw::label_size(&f.painter, text));
        // Kept whole inside the plot.
        let inner = f.plot.shrink(4.0);
        let inside = |r: Rect| {
            r.translate(Vec2::new(
                (inner.left() - r.left()).max(0.0) + (inner.right() - r.right()).min(0.0),
                (inner.top() - r.top()).max(0.0) + (inner.bottom() - r.bottom()).min(0.0),
            ))
        };
        let step = rect.height() + 2.0;
        let candidates = [0.0, -1.0, 1.0, -2.0, 2.0].map(|k| inside(rect.translate(Vec2::new(0.0, k * step))));
        if let Some(rect) = f.labels.place(candidates) {
            draw::label(&f.painter, rect.min, Align2::LEFT_TOP, text, color);
        }
    };
    let (a, b, fit) = (g.a, g.b, &g.fit);
    // Perpendicular to the AVG line, on its upper side.
    let dir = (b - a).normalized();
    let mut normal = Vec2::new(-dir.y, dir.x);
    if normal.y > 0.0 {
        normal = -normal;
    }
    let rose = fit.end_price >= fit.start_price;
    let (start_c, end_c) = if rose { (theme::DOWN, theme::UP) } else { (theme::UP, theme::DOWN) };
    place(a - dir * 10.0 + normal * 14.0, Align2::RIGHT_CENTER, &format!("Start {}", theme::fmt_money(fit.start_price)), start_c);
    let end_word = if s.span.live { "Now" } else { "End" };
    place(b + dir * 16.0 + normal * 14.0, Align2::LEFT_CENTER, &format!("{end_word} {}", theme::fmt_money(fit.end_price)), end_c);
    place(a + (b - a) * 0.5 + normal * 14.0, Align2::CENTER_CENTER, "AVG", theme::GOLD);
    let mut by_size = g.legs.clone();
    by_size.sort_by(|x, y| y.2.abs().total_cmp(&x.2.abs()));
    for (p, q, change) in by_size {
        let d = (q - p).normalized();
        let mut n = Vec2::new(-d.y, d.x);
        if n.y > 0.0 {
            n = -n;
        }
        let c = if change >= 0.0 { theme::UP } else { theme::DOWN };
        place(p + (q - p) * 0.5 + n * 12.0, Align2::CENTER_CENTER, &theme::fmt_signed_money(change), c);
    }
}

const CARD_W: f32 = 240.0;
const CARD_PAD: f32 = 12.0;
const ROW_H: f32 = 20.0;

/// Where the card and its parts sit.
struct CardLayout {
    rect: Rect,
    close: Rect,
    /// The "Avg ... candle move" row (it carries a tooltip).
    avg_row: Rect,
}

fn card_layout(f: &ChartFrame, loaded: bool) -> CardLayout {
    let h = if loaded { CARD_PAD * 2.0 + 22.0 + 28.0 + ROW_H * 5.0 + 22.0 } else { CARD_PAD * 2.0 + 22.0 + ROW_H };
    let rect = Rect::from_min_size(f.plot.left_top() + Vec2::new(theme::SPACE_S, BELOW_CAPTIONS), Vec2::new(CARD_W, h));
    let close = Rect::from_min_size(Pos2::new(rect.right() - CARD_PAD - 20.0, rect.top() + CARD_PAD), Vec2::splat(20.0));
    let rows_top = rect.top() + CARD_PAD + 22.0 + 28.0;
    let avg_row = Rect::from_min_size(Pos2::new(rect.left() + CARD_PAD, rows_top + ROW_H * 2.0), Vec2::new(CARD_W - 2.0 * CARD_PAD, ROW_H));
    CardLayout { rect, close, avg_row }
}

/// Furniture, before any label: the readout card at the top left, under the session captions
/// (its place is reserved).
pub fn paint_readout(f: &ChartFrame) {
    let Some(s) = shaded(f) else { return };
    let l = card_layout(f, s.fit.is_some());
    f.labels.reserve(l.rect);
    let p = &f.painter;
    p.rect(l.rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD.gamma_multiply(0.96), Stroke::new(1.0_f32, theme::BORDER), egui::StrokeKind::Inside);
    let left = l.rect.left() + CARD_PAD;
    let right = l.rect.right() - CARD_PAD;
    let mut y = l.rect.top() + CARD_PAD;
    p.text(Pos2::new(left, y + 10.0), Align2::LEFT_CENTER, &s.span.label, theme::font_semibold(theme::FONT_BODY), theme::TEXT);
    // The close button: a painted ×.
    if f.hover.is_some_and(|h| l.close.contains(h)) {
        p.rect_filled(l.close, CornerRadius::same(4), theme::BG_HOVER);
    }
    let c = l.close.center();
    let cross = Stroke::new(1.5_f32, theme::TEXT_SECONDARY);
    p.line_segment([c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)], cross);
    p.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], cross);
    y += 22.0;
    let Some(fit) = s.fit else {
        p.text(Pos2::new(left, y + ROW_H * 0.5), Align2::LEFT_CENTER, "Loading candles…", theme::font(theme::FONT_BODY), theme::TEXT_MUTED);
        return;
    };
    let moved = fit.end_price - fit.start_price;
    let pct = if fit.start_price != 0.0 { moved / fit.start_price * 100.0 } else { 0.0 };
    let color = if moved >= 0.0 { theme::UP } else { theme::DOWN };
    p.text(
        Pos2::new(left, y + 12.0),
        Align2::LEFT_CENTER,
        format!("{} ({}%)", theme::fmt_signed_money(moved), theme::fmt_signed(pct)),
        theme::font_semibold(theme::FONT_TITLE),
        color,
    );
    y += 28.0;
    let avg_name = format!("Avg {} candle move", tf_label(f.tf));
    // The candle count has a row of its own, so a 4- or 5-digit count never crowds the footer.
    let rows = [
        ("Start price", theme::fmt_money(fit.start_price)),
        (if s.span.live { "Price now" } else { "End price" }, theme::fmt_money(fit.end_price)),
        (avg_name.as_str(), theme::fmt_money(fit.avg_range)),
        ("High to low", theme::fmt_money(fit.high - fit.low)),
        ("Candles", theme::fmt_count(fit.candles as i64)),
    ];
    for (name, value) in rows {
        p.text(Pos2::new(left, y + ROW_H * 0.5), Align2::LEFT_CENTER, name, theme::font(theme::FONT_BODY), theme::TEXT_SECONDARY);
        p.text(Pos2::new(right, y + ROW_H * 0.5), Align2::RIGHT_CENTER, value, theme::font_numbers(theme::FONT_BODY), theme::TEXT);
        y += ROW_H;
    }
    p.text(
        Pos2::new(left, y + 11.0),
        Align2::LEFT_CENTER,
        format!("High {} · low {}", theme::fmt_money(fit.high), theme::fmt_money(fit.low)),
        theme::font(theme::FONT_SMALL),
        theme::TEXT_MUTED,
    );
}

/// The card takes the pointer (no panning through it); its × clears the shading.
pub fn interact(ui: &mut egui::Ui, f: &ChartFrame) -> Option<ChartAction> {
    let s = shaded(f)?;
    let l = card_layout(f, s.fit.is_some());
    let id = ui.id().with("day_readout");
    ui.interact(l.rect, id, Sense::click_and_drag());
    if s.fit.is_some() {
        ui.interact(l.avg_row, id.with("avg"), Sense::hover()).on_hover_text("Average distance from each candle's low to its high");
    }
    let close = ui.interact(l.close, id.with("close"), Sense::click()).on_hover_text("Clear the shading");
    close.clicked().then_some(ChartAction::ClearSpan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_follow_the_configured_day_and_week() {
        // Wednesday 9 December 2026 07:06 UTC is 14:06 at UTC+7.
        let now = 1_796_800_000;
        let today = ChartSpan::today(now, 7 * 60);
        assert_eq!(today.start, 1_796_749_200, "midnight UTC+7 = 17:00 UTC the day before");
        assert_eq!((today.end - today.start, today.live), (86_400, true));
        let y = ChartSpan::yesterday(now, 7 * 60);
        assert_eq!((y.start, y.end, y.live), (today.start - 86_400, today.start, false));
        let w = ChartSpan::this_week(now, 7 * 60);
        assert_eq!(w.start, today.start - 2 * 86_400, "Monday 7 December");
        assert_eq!(w.end - w.start, 7 * 86_400);
    }
}

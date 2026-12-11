//! The release desk (J9.1-J9.9), the Orders dock's second tab: the releases a chart click, the
//! spike pill, the banner (and, from Phase 7, Coming up, All news and the daily summary) opened,
//! one collapsible row each, ported from the old app's `EventDetail.tsx`. Rows expand inside the
//! dock's own scroll; the dock never grows.

use crate::calendar::{NewsBook, NewsEvent};
use crate::reactions::{Dist, DistBlock, EventStats};
use crate::ui::{theme, widgets};
use egui::{Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::collections::HashSet;

/// Which rows are open, and which show their full table.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DeskState {
    pub expanded: HashSet<i64>,
    pub tables: HashSet<i64>,
}

/// Which way gold tended to go after this report came in on one side of its forecast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lean {
    Up,
    Down,
    Either,
}

/// The side of its forecast a published report came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Higher,
    Lower,
}

/// The row's gold-lean summary: arrow, label and the cases behind it (J9.4-J9.5).
#[derive(Debug, Clone, PartialEq)]
pub struct RowLean {
    pub lean: Option<Lean>,
    pub label: &'static str,
    pub cases: Option<Dist>,
}

pub fn side_of(e: &NewsEvent) -> Option<Side> {
    match crate::explain::result_vs_forecast(&e.event)?.0 {
        "higher than expected" => Some(Side::Higher),
        "lower than expected" => Some(Side::Lower),
        _ => None,
    }
}

/// The one-hour moves after past releases on `side` of the forecast.
pub fn side_dist(stats: &EventStats, side: Side) -> Option<Dist> {
    match side {
        Side::Higher => stats.beat.ret_1h,
        Side::Lower => stats.missed.ret_1h,
    }
}

/// Three cases or more: 65% up or more is up, 35% or less down, else either way.
pub fn lean_of(d: Option<&Dist>) -> Option<Lean> {
    let d = d.filter(|d| d.n >= 3)?;
    Some(if d.pct_up >= 65.0 {
        Lean::Up
    } else if d.pct_up <= 35.0 {
        Lean::Down
    } else {
        Lean::Either
    })
}

pub fn row_lean(e: &NewsEvent, stats: &EventStats, past: bool) -> RowLean {
    let none = |label| RowLean { lean: None, label, cases: None };
    if !past {
        return none(if e.event.forecast.is_some() { "Waiting for the number" } else { "Scheduled" });
    }
    let Some(side) = side_of(e) else {
        let matched = crate::explain::result_vs_forecast(&e.event).is_some_and(|r| r.0 == "as expected");
        return none(if matched { "Matched forecast" } else { "No forecast to compare" });
    };
    let d = side_dist(stats, side);
    match lean_of(d.as_ref()) {
        None => RowLean { lean: None, label: "Not enough history", cases: d.filter(|d| d.n > 0) },
        Some(lean) => RowLean {
            lean: Some(lean),
            label: match lean {
                Lean::Up => "Gold usually rises",
                Lean::Down => "Gold usually falls",
                Lean::Either => "Mixed record",
            },
            cases: d,
        },
    }
}

/// How many of `d`'s cases went up (rounded as the old desk did, halves up).
pub fn ups_of(d: &Dist) -> usize {
    (d.pct_up * d.n as f64 / 100.0 + 0.5).floor() as usize
}

/// Whole dollars as the old desk wrote them ("$12", thousands separated).
fn dollars(v: f64) -> String {
    theme::fmt_money(v.round()).trim_end_matches(".00").to_string()
}

/// "Gold fell 7 of 9 times, typically about $12 within an hour."
pub fn scenario_text(d: Option<&Dist>) -> String {
    let Some(d) = d.filter(|d| d.n > 0) else { return "No past cases yet.".into() };
    if d.n < 3 {
        return format!("Only {} past case{}, too few to call.", d.n, if d.n == 1 { "" } else { "s" });
    }
    let (up, n) = (ups_of(d), d.n);
    let typical = format!("typically about {} within an hour", dollars(d.median_abs));
    let few = if n < 6 { " Few cases, so treat it lightly." } else { "" };
    match lean_of(Some(d)) {
        Some(Lean::Down) => format!("Gold fell {} of {n} times, {typical}.{few}", n - up),
        Some(Lean::Up) => format!("Gold rose {up} of {n} times, {typical}.{few}"),
        _ => format!("Gold rose {up} and fell {} of {n} times. No clear lean.{few}", n - up),
    }
}

/// "2h 5m", "45m", "3d 4h".
pub fn countdown(secs: i64) -> String {
    let m = (secs as f64 / 60.0).round() as i64;
    if m < 60 {
        return format!("{m}m");
    }
    let h = m / 60;
    if h < 48 {
        format!("{h}h {}m", m % 60)
    } else {
        format!("{}d {}h", h / 24, h % 24)
    }
}

/// The releases shown, biggest first then by official name.
pub fn loaded<'a>(book: &'a NewsBook, ids: &[i64]) -> Vec<&'a NewsEvent> {
    let mut shown: Vec<&NewsEvent> = ids.iter().filter_map(|id| book.get(*id)).collect();
    shown.sort_by(|a, b| b.event.importance.cmp(&a.event.importance).then_with(|| a.event.name.cmp(&b.event.name)));
    shown
}

fn all_together(shown: &[&NewsEvent]) -> bool {
    shown.first().is_some_and(|lead| shown.iter().all(|e| e.event.time_utc == lead.event.time_utc))
}

fn local(t: i64, tz_offset_secs: i64, fmt: &str) -> String {
    chrono::DateTime::from_timestamp(t + tz_offset_secs, 0).map(|d| d.format(fmt).to_string()).unwrap_or_default()
}

/// "14:30 · 3 reports released together" / "Wed, Dec 09, 14:30 · 2 reports due together ·
/// in 2h 5m" (J9.1).
pub fn subtitle(shown: &[&NewsEvent], now: i64, tz_offset_secs: i64) -> String {
    let Some(lead) = shown.first() else { return "Loading reports...".into() };
    let t = lead.event.time_utc;
    let count = format!("{} report{}", shown.len(), if shown.len() == 1 { "" } else { "s" });
    let together = all_together(shown);
    if t > now {
        let how = if together { "due together" } else { "due in this candle" };
        format!("{} · {count} {how} · in {}", local(t, tz_offset_secs, "%a, %b %d, %H:%M"), countdown(t - now))
    } else {
        let how = if together { "released together" } else { "in this candle" };
        format!("{} · {count} {how}", local(t, tz_offset_secs, "%H:%M"))
    }
}

/// The one-hour move every shown report shares, when they came out together and it is known.
pub fn shared_move(shown: &[&NewsEvent]) -> Option<f64> {
    all_together(shown).then(|| shown[0].ret_1h()).flatten()
}

/// The footnote under two or more reports (J9.7).
pub fn footer_note(shown: &[&NewsEvent], now: i64) -> Option<&'static str> {
    if shown.len() < 2 {
        return None;
    }
    Some(match (all_together(shown), shown[0].event.time_utc > now) {
        (true, true) => "These reports are due at the same moment, so gold will react to all of them at once.",
        (true, false) => "These reports arrived together, so the shared gold move cannot be assigned to one report alone.",
        _ => "These reports fall inside the same chart candle but were not necessarily published at exactly the same time.",
    })
}

/// Where the gauge puts a report's numbers, as fractions of its width (design "B ·
/// Scorecards", Mulla's pick, 2026-12-11): the line spans the three values with a quarter of
/// their spread spare at each end; all equal sit in the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaugePoints {
    pub forecast: f32,
    pub published: Option<f32>,
    pub previous: Option<f32>,
}

/// None without a forecast: there is nothing to beat or miss.
pub fn gauge_points(forecast: Option<f64>, published: Option<f64>, previous: Option<f64>) -> Option<GaugePoints> {
    let f = forecast?;
    let all: Vec<f64> = [Some(f), published, previous].into_iter().flatten().collect();
    let (lo, hi) = all.iter().fold((f, f), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = hi - lo;
    let at = |v: f64| if span <= 1e-12 { 0.5 } else { ((v - lo + span * 0.25) / (span * 1.5)) as f32 };
    Some(GaugePoints { forecast: at(f), published: published.map(at), previous: previous.map(at) })
}

/// The summary strip's count: how many shown reports came in above their forecast, of those
/// that have both a forecast and a published number.
pub fn beat_tally(shown: &[&NewsEvent]) -> (usize, usize) {
    let compared: Vec<_> = shown.iter().filter(|e| e.event.forecast.is_some() && e.event.actual.is_some()).collect();
    (compared.iter().filter(|e| side_of(e) == Some(Side::Higher)).count(), compared.len())
}

/// The strip's short word for the lead report's lean.
pub fn lean_word(lean: &RowLean) -> &'static str {
    match (lean.lean, lean.label) {
        (Some(Lean::Up), _) => "Usually up",
        (Some(Lean::Down), _) => "Usually down",
        (Some(Lean::Either), _) => "Mixed",
        (None, "Not enough history") => "Too few cases",
        (None, "Waiting for the number") => "Waiting",
        (None, "Matched forecast") => "As expected",
        _ => "No forecast",
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// Column widths of a row with room to spare: (the report takes the rest), the gauge, the three
/// numbers, the gold lean, the chevron; and the narrowest each may get (the dock of the smallest
/// window, about 704 px, fits them; see `columns`).
const COL_GAUGE: f32 = 200.0;
const COL_NUMBERS: f32 = 220.0;
const COL_LEAN: f32 = 200.0;
const COL_CHEVRON: f32 = 24.0;
const MIN_REPORT: f32 = 170.0;
const MIN_GAUGE: f32 = 110.0;
const MIN_NUMBERS: f32 = 190.0;
const MIN_LEAN: f32 = 150.0;
/// The report keeps this much while the others can still give.
const KEEP_REPORT: f32 = 220.0;
const ROW_H: f32 = 48.0;
const HEADER_H: f32 = 50.0;
const SMALLER: f32 = theme::FONT_SMALL - 1.0;

/// What a click in the desk asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum DeskAction {
    /// The × : clear the selection.
    Close,
}

/// A summary tile: a dark card with its colour on a 3 px left edge, a small label over a value.
fn strip_tile(ui: &Ui, rect: Rect, edge: Color32, label: &str, value: &str, value_color: Color32, value_font: FontId) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_M, se: theme::RADIUS_M }, theme::BG_BASE);
    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, edge);
    let room = rect.width() - 22.0;
    let label = fit(ui, label, theme::font(SMALLER), room);
    let value = fit(ui, value, value_font.clone(), room);
    let p = ui.painter();
    p.text(rect.left_top() + Vec2::new(13.0, 7.0), Align2::LEFT_TOP, label, theme::font(SMALLER), theme::TEXT_MUTED);
    p.text(rect.left_top() + Vec2::new(13.0, 22.0), Align2::LEFT_TOP, value, value_font, value_color);
}

/// Draws the desk for `selection` (value ids) from `snap.news` at `now` in all of `ui`: the
/// summary strip (with its ×) stays put, the reports scroll under it.
pub fn render(ui: &mut Ui, book: &NewsBook, selection: &[i64], state: &mut DeskState, now: i64, tz_offset_secs: i64) -> Option<DeskAction> {
    if selection.is_empty() {
        ui.add_space(theme::SPACE_M);
        ui.label(RichText::new("Pick a news release on the chart or in the News tab to see it here.").color(theme::TEXT_MUTED));
        return None;
    }
    let shown = loaded(book, selection);
    let shared = shared_move(&shown);
    let mut action = None;
    // The strip: what this is, gold's shared move, how many beat, the lead report's lean.
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, HEADER_H), Sense::hover());
    let close = Rect::from_min_size(Pos2::new(rect.right() - 24.0, rect.top()), Vec2::splat(24.0));
    let gap = theme::SPACE_S;
    let unit = (rect.width() - 32.0 - 3.0 * gap) / 4.4;
    let mut x = rect.left();
    let mut next = |share: f32| {
        let r = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(unit * share, rect.height()));
        x += unit * share + gap;
        r
    };
    let (t_desk, t_move, t_beat, t_lean) = (next(1.4), next(1.0), next(1.0), next(1.0));
    let sub = if shown.is_empty() { "These releases could not be loaded.".to_string() } else { subtitle(&shown, now, tz_offset_secs) };
    strip_tile(ui, t_desk, theme::GOLD, "", "", theme::TEXT, theme::font(theme::FONT_SMALL));
    let title_room = t_desk.width() - 22.0;
    let sub = fit(ui, &sub, theme::font(theme::FONT_SMALL), title_room);
    let p = ui.painter();
    p.text(t_desk.left_top() + Vec2::new(13.0, 6.0), Align2::LEFT_TOP, "Release desk", theme::font_semibold(theme::FONT_TITLE), theme::TEXT);
    p.text(t_desk.left_top() + Vec2::new(13.0, 28.0), Align2::LEFT_TOP, sub, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
    let lead = shown.first();
    let upcoming = lead.is_some_and(|e| e.event.time_utc > now);
    let big = theme::font_numbers(theme::FONT_TITLE + 1.0);
    match (shared, lead) {
        (Some(m), _) => {
            let color = if m >= 0.0 { theme::UP } else { theme::DOWN };
            let sign = if m >= 0.0 { '+' } else { theme::MINUS };
            let label = if shown.len() > 1 { "Gold, next hour (shared)" } else { "Gold, next hour" };
            strip_tile(ui, t_move, color, label, &format!("{sign}${:.2}", m.abs()), color, big.clone());
        }
        (None, Some(e)) if upcoming => strip_tile(ui, t_move, theme::WARNING, "Due in", &countdown(e.event.time_utc - now), theme::WARNING, big.clone()),
        _ => strip_tile(ui, t_move, TILE_NEUTRAL, "Gold, next hour", theme::PLACEHOLDER, theme::TEXT_MUTED, big.clone()),
    }
    let (above, compared) = beat_tally(&shown);
    if compared == 0 {
        strip_tile(ui, t_beat, TILE_NEUTRAL, "Came in above forecast", if upcoming { "Waiting" } else { theme::PLACEHOLDER }, theme::TEXT_MUTED, big.clone());
    } else {
        let below = shown.iter().filter(|e| side_of(e) == Some(Side::Lower)).count();
        let edge = if above > below { theme::UP } else if below > above { theme::DOWN } else { TILE_NEUTRAL };
        strip_tile(ui, t_beat, edge, "Came in above forecast", &format!("{above} of {compared}"), theme::TEXT, big.clone());
    }
    if let Some(e) = lead {
        let lean = row_lean(e, &book.stats(e.event.event_id), e.event.time_utc <= now);
        let color = lean_color(lean.lean);
        let edge = if lean.lean.is_some() { color } else { TILE_NEUTRAL };
        strip_tile(ui, t_lean, edge, "Past lean", lean_word(&lean), color, theme::font_semibold(theme::FONT_TITLE + 1.0));
        ui.interact(t_lean, ui.id().with("desk_lean"), Sense::hover()).on_hover_text(format!("How gold went after past releases of {}", e.plain_name));
    }
    let resp = ui.interact(close, ui.id().with("desk_close"), Sense::click()).on_hover_text("Close");
    let p = ui.painter();
    p.text(close.center(), Align2::CENTER_CENTER, "×", theme::font(theme::FONT_TITLE), if resp.hovered() { theme::TEXT } else { theme::TEXT_SECONDARY });
    if resp.clicked() {
        action = Some(DeskAction::Close);
    }
    if shown.is_empty() {
        return action;
    }
    ui.add_space(theme::SPACE_XS);
    egui::ScrollArea::vertical().id_salt("desk_rows").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for e in &shown {
            let stats = book.stats(e.event.event_id);
            let id = e.event.value_id;
            let open = state.expanded.contains(&id);
            if release_row(ui, e, &stats, now, open).clicked() {
                if open {
                    state.expanded.remove(&id);
                } else {
                    state.expanded.insert(id);
                }
            }
            if open {
                let mut table = state.tables.contains(&id);
                detail(ui, e, &stats, now, shared.map(|m| (m, shown.len())), &mut table);
                if table {
                    state.tables.insert(id);
                } else {
                    state.tables.remove(&id);
                }
            }
        }
        legend(ui, footer_note(&shown, now));
    });
    action
}

/// The neutral edge of a summary tile.
const TILE_NEUTRAL: Color32 = theme::BORDER_POPOVER;

fn lean_color(lean: Option<Lean>) -> Color32 {
    match lean {
        Some(Lean::Up) => theme::UP,
        Some(Lean::Down) => theme::DOWN,
        Some(Lean::Either) => theme::WARNING,
        None => theme::TEXT_SECONDARY,
    }
}

/// The columns' x ranges in a row of width `w` starting at `left`: report, gauge, numbers,
/// lean, chevron. With room, the fixed columns keep their widths and the report takes the rest;
/// in a narrower dock the fixed ones give way together (each down to its minimum) while the
/// report keeps `KEEP_REPORT`, then the report gives way down to `MIN_REPORT`.
fn columns(left: f32, w: f32) -> [(f32, f32); 5] {
    let pref = [COL_GAUGE, COL_NUMBERS, COL_LEAN];
    let min = [MIN_GAUGE, MIN_NUMBERS, MIN_LEAN];
    let (pref_sum, min_sum): (f32, f32) = (pref.iter().sum(), min.iter().sum());
    let room = w - COL_CHEVRON;
    let give = ((pref_sum + KEEP_REPORT - room) / (pref_sum - min_sum)).clamp(0.0, 1.0);
    let fixed: Vec<f32> = pref.iter().zip(min).map(|(p, m)| p - (p - m) * give).collect();
    let report = (room - fixed.iter().sum::<f32>()).max(MIN_REPORT);
    let widths = [report, fixed[0], fixed[1], fixed[2], COL_CHEVRON];
    let mut x = left;
    widths.map(|wd| {
        let r = (x, x + wd);
        x += wd;
        r
    })
}

fn size_name(importance: i32) -> &'static str {
    match importance {
        3.. => "Big",
        2 => "Medium",
        _ => "Small",
    }
}

/// Text cut with "…" to fit `width` (nothing when not even "…" fits).
fn fit(ui: &Ui, text: &str, font: FontId, width: f32) -> String {
    let fits = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), theme::TEXT).size().x <= width;
    if fits(text) {
        return text.to_string();
    }
    if !fits("…") {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 && !fits(&format!("{}…", chars[..n].iter().collect::<String>())) {
        n -= 1;
    }
    format!("{}…", chars[..n].iter().collect::<String>().trim_end())
}

/// Up to ten dots for `d`'s cases, green for up, red for down.
fn case_dots(painter: &egui::Painter, left: Pos2, d: &Dist) -> f32 {
    let shown = d.n.min(10);
    let up = ((ups_of(d) * shown) as f64 / d.n as f64 + 0.5).floor() as usize;
    for i in 0..shown {
        painter.circle_filled(left + Vec2::new(4.0 + i as f32 * 8.0, 0.0), 3.0, if i < up { theme::UP } else { theme::DOWN });
    }
    shown as f32 * 8.0
}

fn lean_mark(painter: &egui::Painter, center: Pos2, lean: Option<Lean>) {
    match lean {
        Some(Lean::Up) => widgets::triangle_up(painter, center, 10.0, theme::UP),
        Some(Lean::Down) => widgets::triangle_down(painter, center, 10.0, theme::DOWN),
        Some(Lean::Either) => widgets::diamond(painter, center, 10.0, theme::WARNING),
        None => {
            painter.circle_filled(center, 2.0, theme::TEXT_MUTED);
        }
    }
}

/// The colour a published number takes against its forecast: green above, red below.
fn printed_color(ev: &crate::model::CalendarEvent) -> Color32 {
    match (ev.actual, ev.forecast) {
        (Some(a), Some(f)) if (a - f).abs() >= 1e-9 => {
            if a > f {
                theme::UP
            } else {
                theme::DOWN
            }
        }
        _ => theme::TEXT,
    }
}

/// The gauge in `cell`: a line, the forecast as a tick, the previous number as a ring, the
/// published number as a dot in its colour, joined to the forecast by a band.
fn gauge(painter: &egui::Painter, cell: Rect, g: GaugePoints, color: Color32) {
    let (a, b) = (cell.left() + 6.0, cell.right() - 6.0);
    let y = cell.center().y;
    let at = |f: f32| a + (b - a) * f;
    painter.line_segment([Pos2::new(a, y), Pos2::new(b, y)], Stroke::new(2.0_f32, theme::BG_RAISED));
    if let Some(p) = g.published {
        let (l, r) = (at(p.min(g.forecast)), at(p.max(g.forecast)));
        painter.rect_filled(Rect::from_min_max(Pos2::new(l, y - 2.0), Pos2::new(r, y + 2.0)), CornerRadius::ZERO, color.gamma_multiply(0.55));
    }
    if let Some(p) = g.previous {
        painter.circle_stroke(Pos2::new(at(p), y), 4.0, Stroke::new(1.5_f32, theme::TEXT_MUTED));
    }
    painter.rect_filled(Rect::from_center_size(Pos2::new(at(g.forecast), y), Vec2::new(2.0, 14.0)), CornerRadius::ZERO, theme::TEXT_SECONDARY);
    if let Some(p) = g.published {
        painter.circle_filled(Pos2::new(at(p), y), 6.0, color);
    }
}

/// One report (J9.4), clickable: its dot, name and what it measures; the gauge; the three
/// numbers; the gold lean; the chevron. Its card's bottom corners stay square while it is open,
/// so the detail joins it.
fn release_row(ui: &mut Ui, e: &NewsEvent, stats: &EventStats, now: i64, open: bool) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = theme::RADIUS_M;
    let corners = if open { CornerRadius { nw: r, ne: r, sw: 0, se: 0 } } else { CornerRadius::same(r) };
    ui.painter().rect_filled(rect, corners, if resp.hovered() { theme::BG_HOVER } else { theme::BG_BASE });
    let cols = columns(rect.left(), w);
    let (top, mid, bottom) = (rect.top() + 15.0, rect.center().y, rect.top() + 33.0);
    let ev = &e.event;
    // Report: dot, plain name, size pill; what it measures under it, the official name on hover.
    let tint = crate::ui::chart::news_dot_color(ev.importance);
    ui.painter().circle_filled(Pos2::new(cols[0].0 + 14.0, top), 4.0, tint);
    let size = size_name(ev.importance);
    let pill_w = ui.painter().layout_no_wrap(size.to_string(), theme::font(SMALLER), tint).size().x + 14.0;
    let name_w = cols[0].1 - cols[0].0 - 26.0 - pill_w - 14.0;
    let name = fit(ui, &e.plain_name, theme::font_semibold(theme::FONT_BODY), name_w);
    let name_rect = ui.painter().text(Pos2::new(cols[0].0 + 24.0, top), Align2::LEFT_CENTER, name, theme::font_semibold(theme::FONT_BODY), theme::TEXT);
    let pill = Rect::from_min_size(Pos2::new(name_rect.right() + 6.0, top - 8.0), Vec2::new(pill_w, 16.0));
    ui.painter().rect_stroke(pill, CornerRadius::same(8), Stroke::new(1.0_f32, tint), StrokeKind::Inside);
    ui.painter().text(pill.center(), Align2::CENTER_CENTER, size, theme::font(SMALLER), tint);
    let what = e.what_it_is.unwrap_or("Economic report or official announcement.");
    let what = fit(ui, what, theme::font(SMALLER), cols[0].1 - cols[0].0 - 32.0);
    ui.painter().text(Pos2::new(cols[0].0 + 24.0, bottom), Align2::LEFT_CENTER, what, theme::font(SMALLER), theme::TEXT_MUTED);
    ui.interact(Rect::from_x_y_ranges(cols[0].0..=cols[0].1, rect.y_range()), ui.id().with((ev.value_id, "name")), Sense::hover()).on_hover_text(&ev.name);
    // The gauge (none without a forecast).
    let color = printed_color(ev);
    let cell = Rect::from_x_y_ranges(cols[1].0 + 4.0..=cols[1].1 - 12.0, rect.y_range());
    match gauge_points(ev.forecast, ev.actual, ev.previous) {
        Some(g) => {
            gauge(ui.painter(), cell, g, color);
            ui.interact(cell, ui.id().with((ev.value_id, "gauge")), Sense::hover()).on_hover_text("Tick: the forecast. Dot: the published number, green above the forecast, red below. Ring: the previous release.");
        }
        None => {
            ui.painter().text(Pos2::new(cell.left() + 6.0, mid), Align2::LEFT_CENTER, "no forecast", theme::font(SMALLER), theme::TEXT_MUTED);
        }
    }
    // Forecast, published (arrow above or below the forecast), previous.
    let fmt = |v: Option<f64>| crate::explain::fmt_value(v, &ev.unit, ev.multiplier).unwrap_or_else(|| theme::PLACEHOLDER.into());
    let third = (cols[2].1 - cols[2].0) / 3.0;
    let cells = [
        ("forecast", fmt(ev.forecast), theme::TEXT, "What economists expected before publication"),
        ("published", fmt(ev.actual), color, "The number that was published"),
        ("previous", fmt(ev.previous), theme::TEXT, "The previous release of this same report"),
    ];
    for (i, (label, value, vcolor, tip)) in cells.into_iter().enumerate() {
        let a = cols[2].0 + i as f32 * third;
        let value = fit(ui, &value, theme::font_numbers(theme::FONT_BODY), third - 22.0);
        let p = ui.painter();
        p.text(Pos2::new(a + 6.0, top - 2.0), Align2::LEFT_CENTER, label, theme::font(SMALLER), theme::TEXT_MUTED);
        let font = if label == "published" { theme::font_semibold(theme::FONT_BODY) } else { theme::font_numbers(theme::FONT_BODY) };
        let v = p.text(Pos2::new(a + 6.0, bottom - 1.0), Align2::LEFT_CENTER, value, font, vcolor);
        if label == "published" {
            match ev.actual.zip(ev.forecast).filter(|(a, f)| (a - f).abs() >= 1e-9).map(|(a, f)| a > f) {
                Some(true) => widgets::triangle_up(p, Pos2::new(v.right() + 7.0, v.center().y), 8.0, theme::UP),
                Some(false) => widgets::triangle_down(p, Pos2::new(v.right() + 7.0, v.center().y), 8.0, theme::DOWN),
                None => {}
            }
        }
        let cell = Rect::from_x_y_ranges(a..=a + third, rect.y_range());
        ui.interact(cell, ui.id().with((ev.value_id, label)), Sense::hover()).on_hover_text(tip);
    }
    // Gold lean: an outlined chip with its mark, the cases under it.
    let lean = row_lean(e, stats, ev.time_utc <= now);
    let lcolor = lean_color(lean.lean);
    let x = cols[3].0 + 6.0;
    let label = fit(ui, lean.label, theme::font(SMALLER), cols[3].1 - x - 30.0);
    let p = ui.painter();
    let g = p.layout_no_wrap(label, theme::font(SMALLER), lcolor);
    let chip = Rect::from_min_size(Pos2::new(x, top - 9.0), Vec2::new(g.size().x + 30.0, 18.0));
    p.rect_stroke(chip, CornerRadius::same(9), Stroke::new(1.0_f32, if lean.lean.is_some() { lcolor } else { theme::BORDER_POPOVER }), StrokeKind::Inside);
    lean_mark(p, Pos2::new(chip.left() + 11.0, chip.center().y), lean.lean);
    p.galley(Pos2::new(chip.left() + 21.0, chip.center().y - g.size().y / 2.0), g, lcolor);
    if let Some(d) = &lean.cases {
        let dots_w = case_dots(p, Pos2::new(x + 2.0, bottom + 1.0), d);
        let cases = fit(ui, &format!("{} cases", d.n), theme::font(SMALLER), cols[3].1 - (x + 12.0 + dots_w));
        ui.painter().text(Pos2::new(x + 12.0 + dots_w, bottom + 1.0), Align2::LEFT_CENTER, cases, theme::font(SMALLER), theme::TEXT_MUTED);
    }
    // Chevron.
    let p = ui.painter();
    let c = Pos2::new((cols[4].0 + cols[4].1) * 0.5 - 4.0, mid);
    let stroke = Stroke::new(1.5_f32, theme::TEXT_SECONDARY);
    let pts = if open { [c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)] } else { [c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 4.0)] };
    p.line_segment([pts[0], pts[1]], stroke);
    p.line_segment([pts[1], pts[2]], stroke);
    resp
}

fn para(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).color(color).size(theme::FONT_SMALL)).wrap());
}

/// A detail tile: a panel-coloured card with its colour on a 3 px left edge, outlined in gold
/// when it is what happened this time. Tiles in a row share the tallest one's height: each
/// adds its own height under `id.with("next")`, and `detail` turns that into the next frame's
/// minimum under `id`.
fn detail_tile(ui: &mut Ui, id: egui::Id, edge: Color32, outlined: bool, add: impl FnOnce(&mut Ui)) -> (f32, f32) {
    let min_h: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    let r = theme::RADIUS_M;
    let shown = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .inner_margin(Margin { left: 13, right: 10, top: 8, bottom: 8 })
        .corner_radius(CornerRadius { nw: 0, sw: 0, ne: r, se: r })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            let top = ui.min_rect().top();
            add(ui);
            let natural = ui.min_rect().bottom() - top;
            // Only the difference: `set_min_height` here would count from the cursor, under
            // the content, and add the whole height again.
            if min_h > natural {
                ui.allocate_space(Vec2::new(0.0, (min_h - natural - ui.spacing().item_spacing.y).max(0.0)));
            }
            natural
        });
    let rect = shown.response.rect;
    ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, edge);
    if outlined {
        ui.painter().rect_stroke(rect, CornerRadius { nw: 0, sw: 0, ne: r, se: r }, Stroke::new(1.0_f32, theme::GOLD), StrokeKind::Inside);
    }
    let natural = shown.inner;
    ui.ctx().data_mut(|d| {
        let key = id.with("next");
        let seen: f32 = d.get_temp(key).unwrap_or(0.0);
        d.insert_temp(key, seen.max(natural));
    });
    (rect.height(), natural)
}

/// The open report (J9.6), joined under its row: the two scenarios as tiles, the one that
/// happened outlined in gold and the other dimmed, the track record beside them, and the news
/// in a line under them.
/// Returns each tile's height and its content's own height.
fn detail(ui: &mut Ui, e: &NewsEvent, stats: &EventStats, now: i64, shared: Option<(f64, usize)>, table: &mut bool) -> Vec<(f32, f32)> {
    let mut tiles = Vec::new();
    let ev = &e.event;
    let past = ev.time_utc <= now;
    let r = theme::RADIUS_M;
    let id = ui.id().with(("desk_detail", ev.value_id));
    // Tiles of one row share the tallest one's height, measured the frame before.
    ui.ctx().data_mut(|d| {
        if let Some(h) = d.get_temp::<f32>(id.with("next")) {
            d.insert_temp(id, h);
        }
        d.remove::<f32>(id.with("next"));
    });
    ui.add_space(-6.0);
    egui::Frame::new().fill(theme::BG_BASE).inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 10 }).corner_radius(CornerRadius { nw: 0, ne: 0, sw: r, se: r }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        let side = side_of(e);
        // Two scenario tiles and the track record; one "no forecast" tile and the track record
        // when there is nothing to beat or miss.
        let scenarios = ev.forecast.is_some();
        ui.columns(if scenarios { 3 } else { 2 }, |cols| {
            if scenarios {
                for (i, s) in [Side::Higher, Side::Lower].into_iter().enumerate() {
                    let d = side_dist(stats, s);
                    let this_time = past && side == Some(s);
                    let dim = past && side.is_some() && !this_time;
                    let alpha = if dim { 0.45 } else { 1.0 };
                    let edge = if this_time { theme::GOLD } else { TILE_NEUTRAL };
                    tiles.push(detail_tile(&mut cols[i], id, edge, this_time, |ui| {
                        let word = if s == Side::Higher { "higher" } else { "lower" };
                        let title = format!("If {word} than forecast");
                        // "This time" sits at the right of the heading, or under it when the
                        // tile is too narrow for both.
                        let title_w = ui.painter().layout_no_wrap(title.clone(), theme::font_semibold(theme::FONT_SMALL), theme::TEXT).size().x;
                        let pill_w = ui.painter().layout_no_wrap("This time".into(), theme::font_semibold(theme::FONT_SMALL), theme::GOLD).size().x + 16.0;
                        let beside = 14.0 + title_w + pill_w + 3.0 * ui.spacing().item_spacing.x <= ui.available_width();
                        ui.horizontal(|ui| {
                            let (m, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            if s == Side::Higher {
                                widgets::triangle_up(ui.painter(), m.center(), 9.0, theme::UP.gamma_multiply(alpha));
                            } else {
                                widgets::triangle_down(ui.painter(), m.center(), 9.0, theme::DOWN.gamma_multiply(alpha));
                            }
                            ui.label(RichText::new(&title).font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT.gamma_multiply(alpha)));
                            if this_time && beside {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    widgets::pill(ui, "This time", theme::GOLD, theme::GOLD_BG);
                                });
                            }
                        });
                        if this_time && !beside {
                            widgets::pill(ui, "This time", theme::GOLD, theme::GOLD_BG);
                        }
                        para(ui, scenario_text(d.as_ref()), theme::TEXT_SECONDARY.gamma_multiply(alpha));
                        if let Some(d) = d.filter(|d| d.n > 0) {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(90.0, 8.0), Sense::hover());
                            case_dots(ui.painter(), r.left_center(), &d);
                        }
                        if this_time {
                            this_time_line(ui, shared);
                        }
                    }));
                }
            } else {
                let usual = stats.all.ret_1h.map(|d| format!(" Gold usually moves about {} in the hour after.", dollars(d.median_abs))).unwrap_or_default();
                tiles.push(detail_tile(&mut cols[0], id, TILE_NEUTRAL, false, |ui| {
                    ui.label(RichText::new("No forecast").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
                    para(ui, format!("There is no number to beat or miss, so there is no directional call.{usual}"), theme::TEXT_SECONDARY);
                    this_time_line(ui, shared);
                }));
            }
            // Track record.
            let last = cols.len() - 1;
            tiles.push(detail_tile(&mut cols[last], id, TILE_NEUTRAL, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Track record").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
                    if let Some(h) = stats.all.ret_1h {
                        ui.label(RichText::new(format!("last {} releases", h.n)).size(SMALLER).color(theme::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let link = if *table { "Hide table" } else { "Full table" };
                            if ui.link(RichText::new(link).size(SMALLER).color(theme::GOLD)).clicked() {
                                *table = !*table;
                            }
                        });
                    }
                });
                match stats.all.ret_1h {
                    Some(hour) => {
                        split_bar(ui, &hour);
                        move_bars(ui, &stats.all);
                    }
                    None => para(ui, "No track record yet for this report.", theme::TEXT_SECONDARY),
                }
            }));
        });
        // The news under the tiles.
        let mut news = e.what_it_is.map_or(format!("The report officially called {}.", ev.name), str::to_string);
        if let Some(why) = e.why_it_matters {
            news.push(' ');
            news.push_str(why);
        }
        if let Some(text) = crate::explain::result_text(&e.plain_name, ev) {
            news.push(' ');
            news.push_str(&text);
        }
        news.push_str(" A historical tendency, not a promise.");
        para(ui, news, theme::TEXT_MUTED);
        if *table {
            ui.columns(3, |cols| {
                for (ui, (title, block)) in cols.iter_mut().zip([("All past releases", &stats.all), ("Higher than forecast", &stats.beat), ("Lower than forecast", &stats.missed)]) {
                    stats_table(ui, title, block);
                }
            });
        }
    });
    tiles
}

/// "This time: gold −$0.38 in the hour (shared by 3 reports)", when gold's move is known.
fn this_time_line(ui: &mut Ui, shared: Option<(f64, usize)>) {
    if let Some((m, count)) = shared {
        let sign = if m >= 0.0 { '+' } else { theme::MINUS };
        let tail = if count > 1 { format!(" (shared by {count} reports)") } else { String::new() };
        para(ui, format!("This time: gold {sign}${:.2} in the hour{tail}", m.abs()), if m >= 0.0 { theme::UP } else { theme::DOWN });
    }
}

/// The key to the gauge, then the note under two or more reports (J9.7).
fn legend(ui: &mut Ui, note: Option<&str>) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    let mut x = rect.left() + 4.0;
    let font = theme::font(SMALLER);
    p.rect_filled(Rect::from_center_size(Pos2::new(x, y), Vec2::new(2.0, 12.0)), CornerRadius::ZERO, theme::TEXT_SECONDARY);
    x = p.text(Pos2::new(x + 6.0, y), Align2::LEFT_CENTER, "forecast", font.clone(), theme::TEXT_MUTED).right() + 14.0;
    p.circle_filled(Pos2::new(x, y), 5.0, theme::UP);
    x = p.text(Pos2::new(x + 9.0, y), Align2::LEFT_CENTER, "published", font.clone(), theme::TEXT_MUTED).right() + 14.0;
    p.circle_stroke(Pos2::new(x, y), 4.0, Stroke::new(1.5_f32, theme::TEXT_MUTED));
    x = p.text(Pos2::new(x + 8.0, y), Align2::LEFT_CENTER, "previous", font.clone(), theme::TEXT_MUTED).right() + 24.0;
    if let Some(note) = note {
        let shown = fit(ui, note, font.clone(), (rect.right() - x).max(0.0));
        ui.painter().text(Pos2::new(rect.right(), y), Align2::RIGHT_CENTER, &shown, font, theme::TEXT_MUTED);
        if shown != note {
            ui.interact(rect, ui.id().with("desk_note"), Sense::hover()).on_hover_text(note);
        }
    }
}

fn split_bar(ui: &mut Ui, d: &Dist) {
    let up = d.pct_up.round();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    let split = rect.left() + rect.width() * (up / 100.0) as f32;
    ui.painter().rect_filled(Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom())), CornerRadius::same(2), theme::UP);
    ui.painter().rect_filled(Rect::from_min_max(Pos2::new(split, rect.top()), rect.max), CornerRadius::same(2), theme::DOWN);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Up {up}%")).color(theme::UP).size(theme::FONT_SMALL));
        ui.add_space(theme::SPACE_M);
        ui.label(RichText::new(format!("Down {}%", 100.0 - up)).color(theme::DOWN).size(theme::FONT_SMALL));
    });
}

const HORIZONS: [&str; 4] = ["after 5 min", "after 15 min", "after 1 hour", "after 4 hours"];

fn horizons(b: &DistBlock) -> [Option<Dist>; 4] {
    [b.ret_5m, b.ret_15m, b.ret_1h, b.ret_4h]
}

fn move_bars(ui: &mut Ui, b: &DistBlock) {
    let values = horizons(b).map(|d| d.map(|d| d.median_abs));
    let max = values.iter().flatten().fold(1.0_f64, |a, v| a.max(*v));
    for (label, v) in HORIZONS.iter().zip(values) {
        ui.horizontal(|ui| {
            ui.add_sized(Vec2::new(84.0, 16.0), egui::Label::new(RichText::new(*label).size(theme::FONT_SMALL).color(theme::TEXT_MUTED)));
            // The bar takes what the label and the figure leave, so the row fits its tile.
            let (rect, _) = ui.allocate_exact_size(Vec2::new((ui.available_width() - 40.0).max(24.0), 6.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(2), theme::BG_BASE);
            let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * (v.unwrap_or(0.0) / max) as f32, rect.height()));
            ui.painter().rect_filled(fill, CornerRadius::same(2), theme::GOLD);
            ui.label(RichText::new(v.map_or("—".to_string(), dollars)).font(theme::font_numbers(theme::FONT_SMALL)));
        });
    }
}

/// Whole dollars with a sign for the "usual range" column.
fn signed_dollars(v: f64) -> String {
    let r = v.round();
    if r < 0.0 {
        format!("{}{}", theme::MINUS, -r)
    } else {
        format!("{r}")
    }
}

fn stats_table(ui: &mut Ui, title: &str, b: &DistBlock) {
    ui.label(RichText::new(title).font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
    egui::Grid::new(("desk_table", title, ui.id())).num_columns(4).spacing([theme::SPACE_S, 2.0]).show(ui, |ui| {
        for h in ["", "typical move", "went up", "usual range"] {
            ui.label(RichText::new(h).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        }
        ui.end_row();
        for (label, d) in HORIZONS.iter().zip(horizons(b)) {
            ui.label(RichText::new(*label).size(theme::FONT_SMALL));
            match d {
                Some(d) => {
                    ui.label(RichText::new(dollars(d.median_abs)).font(theme::font_numbers(theme::FONT_SMALL)));
                    ui.label(RichText::new(format!("{}%", d.pct_up)).font(theme::font_numbers(theme::FONT_SMALL)));
                    ui.label(RichText::new(format!("{} to {}", signed_dollars(d.p10), signed_dollars(d.p90))).font(theme::font_numbers(theme::FONT_SMALL)));
                }
                None => {
                    ui.label(RichText::new("no data").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                    ui.label("");
                    ui.label("");
                }
            }
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CalendarEvent;
    use crate::reactions::Reaction;

    fn d(n: usize, pct_up: f64, median_abs: f64) -> Dist {
        Dist { n, mean: 0.0, median: 0.0, p10: 0.0, p90: 0.0, median_abs, pct_up }
    }

    fn ev(value_id: i64, time_utc: i64, name: &str, importance: i32, actual: Option<f64>, forecast: Option<f64>) -> CalendarEvent {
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
            actual,
            forecast,
            previous: Some(3.0),
        }
    }

    fn stats(beat: Option<Dist>, missed: Option<Dist>) -> EventStats {
        EventStats {
            samples: 9,
            beat: DistBlock { ret_1h: beat, ..DistBlock::default() },
            missed: DistBlock { ret_1h: missed, ..DistBlock::default() },
            ..EventStats::default()
        }
    }

    #[test]
    fn the_lean_needs_three_cases_and_a_clear_majority() {
        assert_eq!(lean_of(Some(&d(3, 66.7, 5.0))), Some(Lean::Up));
        assert_eq!(lean_of(Some(&d(9, 65.0, 5.0))), Some(Lean::Up));
        assert_eq!(lean_of(Some(&d(9, 35.0, 5.0))), Some(Lean::Down));
        assert_eq!(lean_of(Some(&d(9, 50.0, 5.0))), Some(Lean::Either));
        assert_eq!(lean_of(Some(&d(2, 100.0, 5.0))), None);
        assert_eq!(lean_of(None), None);
    }

    #[test]
    fn scenarios_read_as_the_old_desk() {
        assert_eq!(scenario_text(Some(&d(9, 22.2, 11.6))), "Gold fell 7 of 9 times, typically about $12 within an hour.");
        assert_eq!(scenario_text(Some(&d(5, 80.0, 4.0))), "Gold rose 4 of 5 times, typically about $4 within an hour. Few cases, so treat it lightly.");
        // 3.5 of 7 up rounds to 4 (Math.round, halves up; Python would say 4 too, by evenness).
        assert_eq!(scenario_text(Some(&d(7, 50.0, 2.0))), "Gold rose 4 and fell 3 of 7 times. No clear lean.");
        assert_eq!(scenario_text(Some(&d(2, 50.0, 2.0))), "Only 2 past cases, too few to call.");
        assert_eq!(scenario_text(Some(&d(1, 0.0, 2.0))), "Only 1 past case, too few to call.");
        assert_eq!(scenario_text(None), "No past cases yet.");
    }

    #[test]
    fn a_rows_lean_follows_where_the_number_came_in() {
        let book = NewsBook::build(
            vec![
                ev(1, 100, "CPI y/y", 3, Some(3.7), Some(3.5)),
                ev(2, 100, "Core CPI m/m", 3, Some(0.3), Some(0.3)),
                ev(3, 100, "FOMC Statement", 3, None, None),
                ev(4, 900, "PPI m/m", 2, None, Some(0.2)),
                ev(5, 900, "Fed Chair Powell Speech", 3, None, None),
            ],
            &[],
            0,
            1000,
        );
        let g = |id| book.get(id).unwrap();
        let falls = stats(Some(d(9, 22.2, 11.0)), Some(d(8, 75.0, 6.0)));
        assert_eq!(row_lean(g(1), &falls, true), RowLean { lean: Some(Lean::Down), label: "Gold usually falls", cases: Some(d(9, 22.2, 11.0)) });
        let few = stats(Some(d(2, 50.0, 3.0)), None);
        assert_eq!(row_lean(g(1), &few, true), RowLean { lean: None, label: "Not enough history", cases: Some(d(2, 50.0, 3.0)) });
        assert_eq!(row_lean(g(1), &EventStats::default(), true).label, "Not enough history");
        assert_eq!(row_lean(g(2), &falls, true).label, "Matched forecast");
        assert_eq!(row_lean(g(3), &falls, true).label, "No forecast to compare");
        assert_eq!(row_lean(g(4), &falls, false).label, "Waiting for the number");
        assert_eq!(row_lean(g(5), &falls, false).label, "Scheduled");
        assert_eq!(side_of(g(1)), Some(Side::Higher));
        assert_eq!(side_dist(&falls, Side::Lower), Some(d(8, 75.0, 6.0)));
    }

    #[test]
    fn the_header_says_when_and_how_many() {
        // 13:30 UTC on Wednesday 9 December 2026; the configured offset is +7 h.
        let t = 1_796_823_000;
        let r = |vid, ret| (None, Reaction { value_id: vid, event_id: vid, ret_1h: ret, ..Reaction::default() });
        let together = NewsBook::build(
            vec![ev(2, t, "Unemployment Rate", 3, Some(4.1), Some(4.2)), ev(1, t, "Nonfarm Payrolls", 3, Some(190.0), Some(180.0)), ev(3, t, "Average Hourly Earnings m/m", 2, Some(0.3), Some(0.3))],
            &[r(1, Some(-4.256)), r(2, Some(-4.256)), r(3, Some(-4.256))],
            0,
            i64::MAX,
        );
        let shown = loaded(&together, &[3, 2, 1]);
        // Biggest first, then by official name.
        assert_eq!(shown.iter().map(|e| e.event.value_id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(subtitle(&shown, t + 600, 7 * 3600), "20:30 · 3 reports released together");
        assert_eq!(subtitle(&shown, t - 7_500, 7 * 3600), "Wed, Dec 09, 20:30 · 3 reports due together · in 2h 5m");
        assert_eq!(subtitle(&shown[..1], t - 600, 0), "Wed, Dec 09, 13:30 · 1 report due together · in 10m");
        assert_eq!(shared_move(&shown), Some(-4.256));
        assert_eq!(footer_note(&shown, t + 600), Some("These reports arrived together, so the shared gold move cannot be assigned to one report alone."));
        assert_eq!(footer_note(&shown, t - 600), Some("These reports are due at the same moment, so gold will react to all of them at once."));
        assert_eq!(footer_note(&shown[..1], t + 600), None);
        // A candle's releases at different minutes: "in this candle", no shared move.
        let candle = NewsBook::build(vec![ev(1, t, "Nonfarm Payrolls", 3, None, None), ev(2, t + 300, "Unemployment Rate", 3, None, None)], &[r(1, Some(2.0))], 0, i64::MAX);
        let both = loaded(&candle, &[1, 2]);
        assert_eq!(subtitle(&both, t + 900, 0), "13:30 · 2 reports in this candle");
        assert_eq!(subtitle(&both, t - 60, 0), "Wed, Dec 09, 13:30 · 2 reports due in this candle · in 1m");
        assert_eq!(shared_move(&both), None);
        assert_eq!(footer_note(&both, t + 900), Some("These reports fall inside the same chart candle but were not necessarily published at exactly the same time."));
        assert_eq!(loaded(&candle, &[99]), Vec::<&NewsEvent>::new());
    }

    #[test]
    fn the_columns_fit_every_dock_down_to_the_smallest_window() {
        // The dock in a 1,100 px window is about 704 px wide inside its margins.
        for w in [704.0, 760.0, 885.0, 886.0, 1200.0] {
            let cols = columns(10.0, w);
            assert_eq!(cols[0].0, 10.0, "{w}");
            for pair in cols.windows(2) {
                assert_eq!(pair[0].1, pair[1].0, "{w}: columns follow each other");
            }
            assert!(cols[4].1 <= 10.0 + w + 0.01, "{w}: the chevron ends at {} past {}", cols[4].1, 10.0 + w);
            let width = |i: usize| cols[i].1 - cols[i].0;
            assert_eq!(width(4), COL_CHEVRON, "{w}");
            assert!(width(0) >= MIN_REPORT && width(1) >= MIN_GAUGE && width(2) >= MIN_NUMBERS && width(3) >= MIN_LEAN, "{w}: {cols:?}");
        }
        // With room, the fixed columns keep their widths and the report takes the rest.
        let cols = columns(0.0, 1200.0);
        let widths: Vec<f32> = cols.iter().map(|(a, b)| b - a).collect();
        assert_eq!(widths, vec![1200.0 - COL_GAUGE - COL_NUMBERS - COL_LEAN - COL_CHEVRON, COL_GAUGE, COL_NUMBERS, COL_LEAN, COL_CHEVRON]);
    }

    #[test]
    fn the_gauge_places_forecast_published_and_previous_on_one_line() {
        let g = gauge_points(Some(171.0), Some(180.0), Some(180.0)).unwrap();
        // The three values span 171..180 with a quarter of that span spare at each end.
        assert!((g.forecast - 2.25 / 13.5).abs() < 1e-4 && (g.published.unwrap() - 11.25 / 13.5).abs() < 1e-4);
        assert_eq!(g.previous, g.published);
        // A lower number sits left of the forecast.
        let low = gauge_points(Some(0.4), Some(0.2), None).unwrap();
        assert!(low.published.unwrap() < low.forecast && low.previous.is_none());
        // All equal: everything in the middle. Not out yet: no published dot.
        let same = gauge_points(Some(3.0), Some(3.0), Some(3.0)).unwrap();
        assert_eq!((same.forecast, same.published, same.previous), (0.5, Some(0.5), Some(0.5)));
        assert_eq!(gauge_points(Some(0.2), None, Some(0.1)).unwrap().published, None);
        // No forecast, no gauge.
        assert!(gauge_points(None, Some(1.0), Some(2.0)).is_none());
    }

    #[test]
    fn the_strip_counts_beats_and_names_the_lead_lean() {
        let t = 1_796_823_000;
        let book = NewsBook::build(
            vec![
                ev(1, t, "Nonfarm Payrolls", 3, Some(190.0), Some(180.0)),
                ev(2, t, "Unemployment Rate", 3, Some(4.1), Some(4.2)),
                ev(3, t, "Average Hourly Earnings m/m", 2, Some(0.3), Some(0.3)),
                ev(4, t, "FOMC Statement", 3, None, None),
            ],
            &[],
            0,
            i64::MAX,
        );
        let shown = loaded(&book, &[1, 2, 3, 4]);
        // Above, below and matched all count as compared; a report with no forecast does not.
        assert_eq!(beat_tally(&shown), (1, 3));
        assert_eq!(beat_tally(&[]), (0, 0));
        let word = |lean, label| lean_word(&RowLean { lean, label, cases: None });
        assert_eq!(word(Some(Lean::Up), "Gold usually rises"), "Usually up");
        assert_eq!(word(Some(Lean::Down), "Gold usually falls"), "Usually down");
        assert_eq!(word(Some(Lean::Either), "Mixed record"), "Mixed");
        assert_eq!(word(None, "Not enough history"), "Too few cases");
        assert_eq!(word(None, "Waiting for the number"), "Waiting");
        assert_eq!(word(None, "Scheduled"), "No forecast");
        assert_eq!(word(None, "Matched forecast"), "As expected");
        assert_eq!(word(None, "No forecast to compare"), "No forecast");
    }

    #[test]
    fn the_open_tiles_share_the_tallest_ones_height_and_no_more() {
        let now = 1_796_817_600;
        let snap = crate::demo::snapshot(crate::demo::DemoState::Normal, now);
        let book = &snap.news;
        let lead = book.events().iter().filter(|e| e.event.importance >= 3 && e.event.actual.is_some()).max_by_key(|e| (book.bundle(e.event.value_id).len(), e.event.time_utc)).unwrap();
        let stats = book.stats(lead.event.event_id);
        let mut h = crate::ui::test_support::Harness::new(Vec2::new(1100.0, 800.0));
        let mut tiles = Vec::new();
        for _ in 0..6 {
            h.frame(|ui| tiles = detail(ui, lead, &stats, now, Some((0.94, 3)), &mut false));
        }
        let tallest = tiles.iter().map(|t| t.1).fold(0.0_f32, f32::max);
        assert_eq!(tiles.len(), 3);
        for (height, natural) in &tiles {
            assert!(*natural > 20.0, "every tile has content: {tiles:?}");
            assert!((height - (tallest + 16.0)).abs() <= 1.0, "a tile is {height} px for content of at most {tallest} px: {tiles:?}");
        }
    }

    #[test]
    fn countdowns_round_to_minutes_then_hours_then_days() {
        assert_eq!(countdown(45 * 60 + 20), "45m");
        assert_eq!(countdown(2 * 3600 + 5 * 60), "2h 5m");
        assert_eq!(countdown(47 * 3600 + 59 * 60), "47h 59m");
        assert_eq!(countdown(3 * 86_400 + 4 * 3600), "3d 4h");
        assert_eq!(ups_of(&d(7, 50.0, 0.0)), 4);
    }
}

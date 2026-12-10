//! The release desk (J9.1-J9.9), the Orders dock's second tab: the releases a chart click, the
//! spike pill, the banner (and, from Phase 7, Coming up, All news and the daily summary) opened,
//! one collapsible row each, ported from the old app's `EventDetail.tsx`. Rows expand inside the
//! dock's own scroll; the dock never grows.

use crate::calendar::{NewsBook, NewsEvent};
use crate::reactions::{Dist, DistBlock, EventStats};
use crate::ui::{theme, widgets};
use egui::{Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};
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

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// Column widths of a row with room to spare: report, (what it measures takes the rest),
/// forecast, published, previous, gold lean, chevron; and the narrowest each may get (the dock
/// of the smallest window, about 704 px, fits them; see `columns`).
const COL_REPORT: f32 = 270.0;
const COL_NUMBER: f32 = 92.0;
const COL_LEAN: f32 = 236.0;
const COL_CHEVRON: f32 = 24.0;
const MIN_REPORT: f32 = 170.0;
const MIN_NUMBER: f32 = 74.0;
const MIN_LEAN: f32 = 150.0;
/// What it measures keeps this much while the others can still give, and is left out below
/// `MIN_WHAT`.
const KEEP_WHAT: f32 = 120.0;
const MIN_WHAT: f32 = 60.0;
const ROW_H: f32 = 48.0;
const HEADER_H: f32 = 44.0;

/// What a click in the desk asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum DeskAction {
    /// The × : clear the selection.
    Close,
}

/// Draws the desk for `selection` (value ids) from `snap.news` at `now` in all of `ui`: the
/// header (with its ×) and the column names stay put, the rows scroll under them.
pub fn render(ui: &mut Ui, book: &NewsBook, selection: &[i64], state: &mut DeskState, now: i64, tz_offset_secs: i64) -> Option<DeskAction> {
    if selection.is_empty() {
        ui.add_space(theme::SPACE_M);
        ui.label(RichText::new("Pick a news release on the chart or in the News tab to see it here.").color(theme::TEXT_MUTED));
        return None;
    }
    let shown = loaded(book, selection);
    let shared = shared_move(&shown);
    let mut action = None;
    // Header: title and subtitle, the shared reaction, the close button.
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, HEADER_H), Sense::hover());
    let p = ui.painter();
    p.text(rect.left_top() + Vec2::new(0.0, 4.0), Align2::LEFT_TOP, "Release desk", theme::font_semibold(theme::FONT_TITLE), theme::TEXT);
    let sub = if shown.is_empty() { "These releases could not be loaded.".to_string() } else { subtitle(&shown, now, tz_offset_secs) };
    p.text(rect.left_top() + Vec2::new(0.0, 25.0), Align2::LEFT_TOP, sub, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
    let close = Rect::from_min_size(Pos2::new(rect.right() - 28.0, rect.top() + 4.0), Vec2::splat(24.0));
    let resp = ui.interact(close, ui.id().with("desk_close"), Sense::click()).on_hover_text("Close");
    let p = ui.painter();
    p.text(close.center(), Align2::CENTER_CENTER, "×", theme::font(theme::FONT_TITLE), if resp.hovered() { theme::TEXT } else { theme::TEXT_SECONDARY });
    if resp.clicked() {
        action = Some(DeskAction::Close);
    }
    if let Some(m) = shared {
        let color = if m >= 0.0 { theme::UP } else { theme::DOWN };
        let x = close.left() - theme::SPACE_M;
        let sign = if m >= 0.0 { '+' } else { theme::MINUS };
        p.text(Pos2::new(x, rect.top() + 4.0), Align2::RIGHT_TOP, format!("Gold {sign}${:.2}", m.abs()), theme::font_semibold(theme::FONT_BODY), color);
        p.text(Pos2::new(x, rect.top() + 25.0), Align2::RIGHT_TOP, "in the next hour · shared reaction", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    }
    if shown.is_empty() {
        return action;
    }
    column_header(ui);
    egui::ScrollArea::vertical().id_salt("desk_rows").auto_shrink([false, false]).show(ui, |ui| {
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
        if let Some(note) = footer_note(&shown, now) {
            ui.add_space(theme::SPACE_S);
            ui.label(RichText::new(note).color(theme::TEXT_MUTED).size(theme::FONT_SMALL));
        }
    });
    action
}

/// The columns' x ranges in a row of width `w` starting at `left`: report, what, forecast,
/// published, previous, lean, chevron. With room, the fixed columns keep their widths and what
/// it measures takes the rest; in a narrower dock the fixed ones give way together (each down
/// to its minimum) while what it measures keeps `KEEP_WHAT`, then it gives way too, and below
/// `MIN_WHAT` it is left out (width 0). The chevron always keeps its place at the right.
fn columns(left: f32, w: f32) -> [(f32, f32); 7] {
    let pref = [COL_REPORT, COL_NUMBER, COL_NUMBER, COL_NUMBER, COL_LEAN];
    let min = [MIN_REPORT, MIN_NUMBER, MIN_NUMBER, MIN_NUMBER, MIN_LEAN];
    let (pref_sum, min_sum): (f32, f32) = (pref.iter().sum(), min.iter().sum());
    let room = w - COL_CHEVRON;
    // How far the fixed columns go from their widths toward their minimums (0 .. 1).
    let give = ((pref_sum + KEEP_WHAT - room) / (pref_sum - min_sum)).clamp(0.0, 1.0);
    let fixed: Vec<f32> = pref.iter().zip(min).map(|(p, m)| p - (p - m) * give).collect();
    let rest = room - fixed.iter().sum::<f32>();
    // Below `MIN_WHAT`, what it measures is left out and its room goes to the report.
    let (report, what) = if rest < MIN_WHAT { (fixed[0] + rest.max(0.0), 0.0) } else { (fixed[0], rest) };
    let widths = [report, what, fixed[1], fixed[2], fixed[3], fixed[4], COL_CHEVRON];
    let mut x = left;
    widths.map(|wd| {
        let r = (x, x + wd);
        x += wd;
        r
    })
}

fn column_header(ui: &mut Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
    let cols = columns(rect.left(), w);
    let labels = ["Report", "What it measures", "Forecast", "Published", "Previous", "Gold lean", ""];
    for ((a, b), label) in cols.iter().zip(labels) {
        let label = fit(ui, label, theme::font(theme::FONT_SMALL), b - a - 12.0);
        ui.painter().text(Pos2::new(*a + 8.0, rect.center().y), Align2::LEFT_CENTER, label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    }
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, theme::BORDER));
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

/// One collapsed row (J9.4), clickable.
fn release_row(ui: &mut Ui, e: &NewsEvent, stats: &EventStats, now: i64, open: bool) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    if resp.hovered() || open {
        p.rect_filled(rect, CornerRadius::same(4), theme::BG_HOVER);
    }
    let cols = columns(rect.left(), w);
    let (top, mid, bottom) = (rect.top() + 15.0, rect.center().y, rect.top() + 34.0);
    let ev = &e.event;
    // Report: dot, plain name, size pill; the official name under it.
    p.circle_filled(Pos2::new(cols[0].0 + 10.0, top), 4.0, crate::ui::chart::news_dot_color(ev.importance));
    let size = size_name(ev.importance);
    let pill_w = p.layout_no_wrap(size.to_string(), theme::font_semibold(theme::FONT_SMALL), theme::TEXT).size().x + 12.0;
    let name_w = cols[0].1 - cols[0].0 - 22.0 - pill_w - 12.0;
    let name = fit(ui, &e.plain_name, theme::font_semibold(theme::FONT_BODY), name_w);
    let p = ui.painter();
    let name_rect = p.text(Pos2::new(cols[0].0 + 20.0, top), Align2::LEFT_CENTER, name, theme::font_semibold(theme::FONT_BODY), theme::TEXT);
    let pill = Rect::from_min_size(Pos2::new(name_rect.right() + 6.0, top - 9.0), Vec2::new(pill_w, 18.0));
    let tint = crate::ui::chart::news_dot_color(ev.importance);
    p.rect_filled(pill, CornerRadius::same(9), tint.gamma_multiply(0.18));
    p.text(pill.center(), Align2::CENTER_CENTER, size, theme::font_semibold(theme::FONT_SMALL), tint);
    let official = fit(ui, &ev.name, theme::font(theme::FONT_SMALL), cols[0].1 - cols[0].0 - 28.0);
    let p = ui.painter();
    p.text(Pos2::new(cols[0].0 + 20.0, bottom), Align2::LEFT_CENTER, official, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    // What it measures (left out when its column is).
    if cols[1].1 > cols[1].0 {
        let what = e.what_it_is.unwrap_or("Economic report or official announcement.");
        let what = fit(ui, what, theme::font(theme::FONT_SMALL), cols[1].1 - cols[1].0 - 16.0);
        ui.painter().text(Pos2::new(cols[1].0 + 8.0, mid), Align2::LEFT_CENTER, what, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
    }
    // Forecast, published (arrow above or below the forecast), previous.
    let fmt = |v: Option<f64>| crate::explain::fmt_value(v, &ev.unit, ev.multiplier).unwrap_or_else(|| theme::PLACEHOLDER.into());
    let printed = match (ev.actual, ev.forecast) {
        (Some(a), Some(f)) if (a - f).abs() < 1e-9 => Some(0),
        (Some(a), Some(f)) => Some(if a > f { 1 } else { -1 }),
        _ => None,
    };
    let cells = [
        (cols[2], "Forecast", fmt(ev.forecast), theme::TEXT, "What economists expected before publication"),
        (cols[3], "Published", fmt(ev.actual), match printed {
            Some(1) => theme::UP,
            Some(-1) => theme::DOWN,
            _ => theme::TEXT,
        }, "The number that was published"),
        (cols[4], "Previous", fmt(ev.previous), theme::TEXT, "The previous release of this same report"),
    ];
    for ((a, b), label, value, color, tip) in cells {
        // Room for the published arrow after the value.
        let value = fit(ui, &value, theme::font_numbers(theme::FONT_BODY), b - a - 26.0);
        let p = ui.painter();
        p.text(Pos2::new(a + 8.0, top - 2.0), Align2::LEFT_CENTER, label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        let v = p.text(Pos2::new(a + 8.0, bottom - 2.0), Align2::LEFT_CENTER, value, theme::font_numbers(theme::FONT_BODY), color);
        if label == "Published" {
            match printed {
                Some(1) => widgets::triangle_up(p, Pos2::new(v.right() + 8.0, v.center().y), 8.0, theme::UP),
                Some(-1) => widgets::triangle_down(p, Pos2::new(v.right() + 8.0, v.center().y), 8.0, theme::DOWN),
                _ => {}
            }
        }
        let cell = Rect::from_x_y_ranges(a..=b, rect.y_range());
        ui.interact(cell, ui.id().with((ev.value_id, label)), Sense::hover()).on_hover_text(tip);
    }
    // Gold lean.
    let lean = row_lean(e, stats, ev.time_utc <= now);
    let x = cols[5].0 + 8.0;
    let lean_right = cols[5].1 - 4.0;
    let color = match lean.lean {
        Some(Lean::Up) => theme::UP,
        Some(Lean::Down) => theme::DOWN,
        Some(Lean::Either) => theme::WARNING,
        None => theme::TEXT_SECONDARY,
    };
    let label = fit(ui, lean.label, theme::font(theme::FONT_BODY), lean_right - x - 16.0);
    let p = ui.painter();
    lean_mark(p, Pos2::new(x + 5.0, top), lean.lean);
    p.text(Pos2::new(x + 16.0, top), Align2::LEFT_CENTER, label, theme::font(theme::FONT_BODY), color);
    if let Some(d) = &lean.cases {
        let dots_w = case_dots(p, Pos2::new(x + 16.0, bottom), d);
        let cases = fit(ui, &format!("{} cases", d.n), theme::font(theme::FONT_SMALL), lean_right - (x + 24.0 + dots_w));
        ui.painter().text(Pos2::new(x + 24.0 + dots_w, bottom), Align2::LEFT_CENTER, cases, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    }
    let p = ui.painter();
    // Chevron.
    let c = Pos2::new((cols[6].0 + cols[6].1) * 0.5, mid);
    let stroke = Stroke::new(1.5_f32, theme::TEXT_SECONDARY);
    let pts = if open { [c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)] } else { [c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 4.0)] };
    p.line_segment([pts[0], pts[1]], stroke);
    p.line_segment([pts[1], pts[2]], stroke);
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, theme::BORDER));
    resp
}

fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::font_semibold(theme::FONT_BODY)).color(theme::TEXT));
}

fn para(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).color(color)).wrap());
}

/// The expanded detail (J9.6): the news, what it may mean for gold, the track record.
fn detail(ui: &mut Ui, e: &NewsEvent, stats: &EventStats, now: i64, shared: Option<(f64, usize)>, table: &mut bool) {
    let ev = &e.event;
    let past = ev.time_utc <= now;
    egui::Frame::new().fill(theme::BG_CARD).inner_margin(Margin::same(theme::SPACE_M as i8)).corner_radius(CornerRadius::same(6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.columns(3, |cols| {
            // 1. The news.
            let ui = &mut cols[0];
            section_title(ui, "The news");
            para(ui, e.what_it_is.map_or(format!("The report officially called {}.", ev.name), str::to_string), theme::TEXT_SECONDARY);
            if let Some(why) = e.why_it_matters {
                para(ui, why, theme::TEXT_SECONDARY);
            }
            let fmt = |v: Option<f64>| crate::explain::fmt_value(v, &ev.unit, ev.multiplier);
            if fmt(ev.forecast).is_some() || fmt(ev.actual).is_some() || fmt(ev.previous).is_some() {
                ui.horizontal(|ui| {
                    for (label, v) in [("Forecast", fmt(ev.forecast)), ("Published", fmt(ev.actual)), ("Previous", fmt(ev.previous))] {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(label).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                            ui.label(RichText::new(v.unwrap_or_else(|| theme::PLACEHOLDER.into())).font(theme::font_numbers(theme::FONT_BODY)).color(theme::TEXT));
                        });
                        ui.add_space(theme::SPACE_M);
                    }
                });
            }
            if let Some(text) = crate::explain::result_text(&e.plain_name, ev) {
                para(ui, text, theme::TEXT);
            }
            // 2. What it may mean for gold.
            let ui = &mut cols[1];
            section_title(ui, "What it may mean for gold");
            let side = side_of(e);
            if ev.forecast.is_some() {
                for s in [Side::Higher, Side::Lower] {
                    let d = side_dist(stats, s);
                    let dim = past && side.is_some() && side != Some(s);
                    let this_time = past && side == Some(s);
                    let alpha = if dim { 0.45 } else { 1.0 };
                    // Wrapped, so "This time" goes under the heading in a narrow column
                    // rather than over the next one.
                    ui.horizontal_wrapped(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        lean_mark(ui.painter(), r.center(), lean_of(d.as_ref()));
                        let word = if s == Side::Higher { "higher" } else { "lower" };
                        ui.label(RichText::new(format!("If it comes in {word} than forecast")).font(theme::font_semibold(theme::FONT_BODY)).color(theme::TEXT.gamma_multiply(alpha)));
                        if this_time {
                            widgets::pill(ui, "This time", theme::GOLD, theme::GOLD_BG);
                        }
                    });
                    para(ui, scenario_text(d.as_ref()), theme::TEXT_SECONDARY.gamma_multiply(alpha));
                    if let Some(d) = d.filter(|d| d.n > 0) {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(90.0, 10.0), Sense::hover());
                        case_dots(ui.painter(), r.left_center(), &d);
                    }
                    ui.add_space(theme::SPACE_XS);
                }
            } else {
                let usual = stats.all.ret_1h.map(|d| format!(" Gold usually moves about {} in the hour after.", dollars(d.median_abs))).unwrap_or_default();
                para(ui, format!("There is no number to beat or miss, so there is no directional call.{usual}"), theme::TEXT_SECONDARY);
            }
            if let Some((m, count)) = shared {
                let verb = if m >= 0.0 { "rose" } else { "fell" };
                let tail = if count > 1 { format!(", shared by all {count} reports released together.") } else { ".".into() };
                para(ui, format!("This time gold {verb} ${:.2} in the next hour{tail}", m.abs()), if m >= 0.0 { theme::UP } else { theme::DOWN });
            }
            para(ui, "A historical tendency, not a promise.", theme::TEXT_MUTED);
            // 3. Track record.
            let ui = &mut cols[2];
            section_title(ui, "Track record");
            match stats.all.ret_1h {
                Some(hour) => {
                    para(ui, format!("Over the last {} releases, in the hour after, gold went:", hour.n), theme::TEXT_SECONDARY);
                    split_bar(ui, &hour);
                    para(ui, "Typical size of the move afterwards:", theme::TEXT_SECONDARY);
                    move_bars(ui, &stats.all);
                    let link = if *table { "Hide the full table" } else { "Show the full table" };
                    if ui.link(RichText::new(link).color(theme::GOLD)).clicked() {
                        *table = !*table;
                    }
                }
                None => para(ui, "No track record yet for this report.", theme::TEXT_SECONDARY),
            }
        });
        if *table {
            ui.add_space(theme::SPACE_S);
            ui.columns(3, |cols| {
                for (ui, (title, block)) in cols.iter_mut().zip([("All past releases", &stats.all), ("Higher than forecast", &stats.beat), ("Lower than forecast", &stats.missed)]) {
                    stats_table(ui, title, block);
                }
            });
        }
    });
    ui.add_space(theme::SPACE_XS);
}

fn split_bar(ui: &mut Ui, d: &Dist) {
    let up = d.pct_up.round();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(260.0), 8.0), Sense::hover());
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
            let (rect, _) = ui.allocate_exact_size(Vec2::new(120.0, 6.0), Sense::hover());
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
            assert!(cols[6].1 <= 10.0 + w + 0.01, "{w}: the chevron ends at {} past {}", cols[6].1, 10.0 + w);
            let width = |i: usize| cols[i].1 - cols[i].0;
            assert_eq!(width(6), COL_CHEVRON, "{w}");
            assert!(width(0) >= 170.0 && width(5) >= 150.0 && (2..5).all(|i| width(i) >= 74.0), "{w}: {cols:?}");
        }
        // With room, every fixed column keeps its width and what it measures takes the rest.
        let cols = columns(0.0, 1200.0);
        let widths: Vec<f32> = cols.iter().map(|(a, b)| b - a).collect();
        assert_eq!(widths, vec![270.0, 1200.0 - 806.0, 92.0, 92.0, 92.0, 236.0, 24.0]);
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

//! The News tab (design "Right panel tabs", News): `Coming up` (H7.1-H7.4) | `All news`
//! (I8.1-I8.6) as one segmented control, each list scrolling inside its own slot. A release row
//! opens its releases in the Release desk (which brings the chart to them).

use crate::calendar::{NewsBook, NewsEvent};
use crate::engine::LiveSnapshot;
use crate::explain::{fmt_value, result_vs_forecast};
use crate::model::Headline;
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::topbar;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

pub const SEG_H: f32 = 32.0;
pub const CONTROLS_H: f32 = 64.0;
/// Each list's fixed height; it scrolls inside.
pub const LIST_H: f32 = 620.0;
/// All news shows at most this many items (I8.2).
pub const MAX_ITEMS: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewsView {
    #[default]
    ComingUp,
    AllNews,
}

/// What All news lists (I8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Everything,
    Reports,
    Headlines,
}

/// The News tab's own controls, kept between frames.
#[derive(Debug, Clone)]
pub struct NewsState {
    pub view: NewsView,
    pub big_only: bool,
    pub kind: Kind,
    /// The smallest report importance shown: 1, 2 (the default) or 3.
    pub min_importance: i32,
    pub match_chart: bool,
    pub search: String,
}

impl Default for NewsState {
    fn default() -> Self {
        NewsState { view: NewsView::ComingUp, big_only: false, kind: Kind::Everything, min_importance: 2, match_chart: true, search: String::new() }
    }
}

// ---------------------------------------------------------------------------------------------
// Pure parts
// ---------------------------------------------------------------------------------------------

/// The live countdown (H7.2): `in 2d 3h`, `in 1h 05m`... as the old panel wrote it: `in 1h 5m`,
/// `in 12m 05s`, `any moment`.
pub fn countdown(secs: i64) -> String {
    if secs <= 0 {
        return "any moment".into();
    }
    let (d, h, m, s) = (secs / 86_400, (secs % 86_400) / 3600, (secs % 3600) / 60, secs % 60);
    if d > 0 {
        format!("in {d}d {h}h")
    } else if h > 0 {
        format!("in {h}h {m}m")
    } else {
        format!("in {m}m {s:02}s")
    }
}

/// A release's date and time in the configured zone: "Wed, Dec 09, 14:30".
pub fn when(utc: i64, tz_offset_mins: i32) -> String {
    chrono::DateTime::from_timestamp(utc + tz_offset_mins as i64 * 60, 0).map_or_else(String::new, |d| d.format("%a, %b %d, %H:%M").to_string())
}

/// The Next big release card's meta line: "Wed, Dec 09, 14:30 · expected 3.5% (last time 3.4%)".
pub fn coming_meta(e: &NewsEvent, tz_offset_mins: i32) -> String {
    let mut s = when(e.event.time_utc, tz_offset_mins);
    if let Some(x) = expected_line(e) {
        s.push_str(&format!(" \u{b7} {x}"));
    }
    s
}

/// The rows of Coming up: releases of importance 2 and up due in the next seven days, not yet
/// published; only the big ones with "big news only".
pub fn coming_up<'a>(news: &'a NewsBook, now: i64, big_only: bool) -> Vec<&'a NewsEvent> {
    news.upcoming(now).into_iter().filter(|e| e.event.importance >= 2 && (!big_only || e.event.importance >= 3)).collect()
}

/// One All news item.
#[derive(Debug, Clone, Copy)]
pub enum Item<'a> {
    Release(&'a NewsEvent),
    Headline(&'a Headline),
}

impl Item<'_> {
    pub fn time(&self) -> i64 {
        match self {
            Item::Release(e) => e.event.time_utc,
            Item::Headline(h) => h.time_utc,
        }
    }
}

/// All news (I8.1-I8.2): published releases and headlines, filtered by kind, size, the chart's
/// visible range and the search words, newest first, at most 400.
pub fn all_news<'a>(news: &'a NewsBook, headlines: &'a [Headline], st: &NewsState, visible: Option<(i64, i64)>, now: i64) -> Vec<Item<'a>> {
    let q = st.search.trim().to_lowercase();
    let mut items: Vec<Item<'a>> = Vec::new();
    if st.kind != Kind::Headlines {
        for e in news.events() {
            let names = format!("{} {}", e.event.name, e.plain_name).to_lowercase();
            if e.event.importance >= st.min_importance && e.event.time_utc <= now && (q.is_empty() || names.contains(&q)) {
                items.push(Item::Release(e));
            }
        }
    }
    if st.kind != Kind::Reports {
        for h in headlines {
            if q.is_empty() || h.title.to_lowercase().contains(&q) {
                items.push(Item::Headline(h));
            }
        }
    }
    if let (true, Some((from, to))) = (st.match_chart, visible) {
        items.retain(|i| i.time() >= from && i.time() <= to);
    }
    items.sort_by(|a, b| b.time().cmp(&a.time()));
    items.truncate(MAX_ITEMS);
    items
}

/// The outcome pill's colour (I8.3): blue above the forecast, orange below, plain otherwise.
pub fn outcome_color(label: &str) -> Color32 {
    match label {
        "higher than expected" => theme::EMA20,
        "lower than expected" => theme::WARNING,
        _ => theme::TEXT_SECONDARY,
    }
}

/// The release row's meta line, its time and day being in the timeline:
/// "published 3.7% · forecast was 3.5%".
pub fn release_meta(e: &NewsEvent) -> String {
    let ev = &e.event;
    let mut parts = Vec::new();
    if let Some(a) = fmt_value(ev.actual, &ev.unit, ev.multiplier) {
        parts.push(format!("published {a}"));
    }
    if let Some(f) = fmt_value(ev.forecast, &ev.unit, ev.multiplier) {
        parts.push(format!("forecast was {f}"));
    }
    parts.join(" \u{b7} ")
}

/// "Gold rose $12.37 in the next hour" as the old list wrote it: up to two decimals, a flat
/// hour counted as risen.
pub fn reaction_line(ret_1h: f64) -> String {
    let v = format!("{:.2}", ret_1h.abs());
    let v = v.trim_end_matches('0').trim_end_matches('.');
    format!("Gold {} ${v} in the next hour", if ret_1h >= 0.0 { "rose" } else { "fell" })
}

/// The day a moment falls on in the configured zone, counted in days since 1970.
pub fn local_day(utc: i64, tz_offset_mins: i32) -> i64 {
    (utc + tz_offset_mins as i64 * 60).div_euclid(86_400)
}

/// The timeline's time column: "14:30" in the configured zone.
pub fn clock(utc: i64, tz_offset_mins: i32) -> String {
    chrono::DateTime::from_timestamp(utc + tz_offset_mins as i64 * 60, 0).map_or_else(String::new, |d| d.format("%H:%M").to_string())
}

/// A timeline day heading: "Today, Fri Dec 11", "Tomorrow, Sat Dec 12", "Yesterday, Thu Dec 10",
/// otherwise "Wed Dec 09".
pub fn day_heading(utc: i64, now: i64, tz_offset_mins: i32) -> String {
    let date = chrono::DateTime::from_timestamp(utc + tz_offset_mins as i64 * 60, 0).map_or_else(String::new, |d| d.format("%a %b %d").to_string());
    match local_day(utc, tz_offset_mins) - local_day(now, tz_offset_mins) {
        0 => format!("Today, {date}"),
        1 => format!("Tomorrow, {date}"),
        -1 => format!("Yesterday, {date}"),
        _ => date,
    }
}

/// The runs of rows that share a local day, in the order given.
pub fn day_groups(times: &[i64], tz_offset_mins: i32) -> Vec<std::ops::Range<usize>> {
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, t) in times.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if local_day(times[g.start], tz_offset_mins) == local_day(*t, tz_offset_mins) => g.end = i + 1,
            _ => groups.push(i..i + 1),
        }
    }
    groups
}

/// Coming up's lead card: the first big release due, taken out of the rows that follow it.
pub fn split_next(mut rows: Vec<&NewsEvent>) -> (Option<&NewsEvent>, Vec<&NewsEvent>) {
    match rows.iter().position(|e| e.event.importance >= 3) {
        Some(i) => (Some(rows.remove(i)), rows),
        None => (None, rows),
    }
}

/// How far gold usually moves within the hour, rounded: "~$12".
pub fn move_figure(dollars: f64) -> String {
    format!("~${}", dollars.round())
}

/// What a timeline row of Coming up says under its name: "expected 3.5% (last time 3.4%)".
pub fn expected_line(e: &NewsEvent) -> Option<String> {
    let ev = &e.event;
    match (fmt_value(ev.forecast, &ev.unit, ev.multiplier), fmt_value(ev.previous, &ev.unit, ev.multiplier)) {
        (Some(f), Some(p)) => Some(format!("expected {f} (last time {p})")),
        (Some(f), None) => Some(format!("expected {f}")),
        (None, Some(p)) => Some(format!("last time {p}")),
        (None, None) => None,
    }
}

/// The tone dot's colour (I8.4).
pub fn tone_color(tone: f64) -> Color32 {
    if tone > 0.0 {
        theme::UP
    } else if tone < 0.0 {
        theme::DOWN
    } else {
        theme::TEXT_MUTED
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

pub fn render(ui: &mut egui::Ui, snap: &LiveSnapshot, state: &mut CockpitState, visible: Option<(i64, i64)>, now: i64) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    let tz = snap.config.timezone_offset_mins;
    slot(ui, "news.view", Vec2::new(w, SEG_H), |ui| {
        widgets::segmented(ui, Vec2::new(ui.available_width(), SEG_H), &mut state.news.view, &[(NewsView::ComingUp, "Coming up"), (NewsView::AllNews, "All news")]);
    });
    let mut picked: Option<Vec<i64>> = None;
    slot(ui, "news.controls", Vec2::new(w, CONTROLS_H), |ui| match state.news.view {
        NewsView::ComingUp => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Scheduled news that can move gold.").size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    topbar::toggle_chip(ui, "Big news only", &mut state.news.big_only, theme::NEWS_BIG);
                });
            });
            ui.label(RichText::new("Click a release to open it in the Release desk.").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        }
        NewsView::AllNews => {
            let st = &mut state.news;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("news_kind")
                    .selected_text(match st.kind {
                        Kind::Everything => "Everything",
                        Kind::Reports => "Economic reports only",
                        Kind::Headlines => "Headlines only",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.kind, Kind::Everything, "Everything");
                        ui.selectable_value(&mut st.kind, Kind::Reports, "Economic reports only");
                        ui.selectable_value(&mut st.kind, Kind::Headlines, "Headlines only");
                    });
                egui::ComboBox::from_id_salt("news_size")
                    .selected_text(match st.min_importance {
                        1 => "All reports",
                        3 => "Big reports only",
                        _ => "Medium + big reports",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.min_importance, 1, "All reports");
                        ui.selectable_value(&mut st.min_importance, 2, "Medium + big reports");
                        ui.selectable_value(&mut st.min_importance, 3, "Big reports only");
                    });
            });
            // "Match chart" leads the search line, so both fit the narrowest panel.
            ui.horizontal(|ui| {
                ui.scope(|ui| topbar::toggle_chip(ui, "Match chart", &mut st.match_chart, theme::GOLD))
                    .response
                    .on_hover_text("Only show news from the part of the chart you are looking at");
                ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Search news, e.g. inflation, jobs, Fed...").desired_width(ui.available_width()));
            });
        }
    });
    slot(ui, "news.list", Vec2::new(w, LIST_H), |ui| {
        egui::ScrollArea::vertical().id_salt(("news_list", state.news.view == NewsView::AllNews)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            match state.news.view {
                NewsView::ComingUp => {
                    let (next, rows) = split_next(coming_up(&snap.news, now, state.news.big_only));
                    if next.is_none() && rows.is_empty() {
                        ui.label(RichText::new("No upcoming events. Is the GoldCalendarExport service running in MT5?").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                    }
                    if let Some(e) = next {
                        if next_card(ui, &snap.news, e, now, tz) {
                            picked = Some(snap.news.bundle(e.event.value_id));
                        }
                    }
                    let times: Vec<i64> = rows.iter().map(|e| e.event.time_utc).collect();
                    for g in day_groups(&times, tz) {
                        timeline_day(ui, &day_heading(times[g.start], now, tz), |ui| {
                            for e in &rows[g] {
                                if coming_row(ui, &snap.news, e, now, tz) {
                                    picked = Some(snap.news.bundle(e.event.value_id));
                                }
                            }
                        });
                    }
                }
                NewsView::AllNews => {
                    let items = all_news(&snap.news, &snap.headlines, &state.news, visible, now);
                    if items.is_empty() {
                        ui.label(RichText::new("No news in this part of the chart. Scroll the chart or turn off \"Match chart\".").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                    }
                    let times: Vec<i64> = items.iter().map(Item::time).collect();
                    for g in day_groups(&times, tz) {
                        timeline_day(ui, &day_heading(times[g.start], now, tz), |ui| {
                            for item in &items[g] {
                                match item {
                                    Item::Release(e) => {
                                        if release_row(ui, e, tz) {
                                            picked = Some(snap.news.bundle(e.event.value_id));
                                        }
                                    }
                                    Item::Headline(h) => headline_row(ui, h, tz),
                                }
                            }
                        });
                    }
                }
            }
        });
    });
    if let Some(ids) = picked {
        state.open_releases = Some(ids);
    }
}

fn importance_color(importance: i32) -> Color32 {
    if importance >= 3 { theme::NEWS_BIG } else { theme::GOLD }
}

/// The timeline's columns, from the row's left: the time ends at TIME_W, the rail runs at
/// RAIL_X, the row's words start at BODY_X.
const TIME_W: f32 = 40.0;
const RAIL_X: f32 = 50.0;
const BODY_X: f32 = 62.0;
/// The Next big release card's height.
pub const NEXT_H: f32 = 108.0;
const SMALLER: f32 = theme::FONT_SMALL - 1.0;

/// One day of the timeline: its heading, then its rows on one rail.
fn timeline_day(ui: &mut egui::Ui, heading: &str, rows: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(2.0);
    ui.label(RichText::new(heading).font(theme::font_semibold(SMALLER)).color(theme::TEXT_SECONDARY));
    // The rail is painted under the rows once their height is known.
    let rail = ui.painter().add(egui::Shape::Noop);
    let left = ui.max_rect().left();
    let top = ui.cursor().top();
    rows(ui);
    let bottom = ui.min_rect().bottom();
    ui.painter().set(rail, egui::Shape::line_segment([Pos2::new(left + RAIL_X, top + 4.0), Pos2::new(left + RAIL_X, bottom - 4.0)], Stroke::new(2.0_f32, theme::BG_RAISED)));
}

/// One timeline row: the time at the left, a dot on the rail, the words to the right. The
/// response senses clicks when `clickable`.
fn timeline_row(ui: &mut egui::Ui, time: &str, time_color: Color32, dot: Color32, clickable: bool, body: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let hover_bg = ui.painter().add(egui::Shape::Noop);
    let resp = ui
        .scope_builder(egui::UiBuilder::new().sense(if clickable { Sense::click() } else { Sense::hover() }), |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (gutter, _) = ui.allocate_exact_size(Vec2::new(BODY_X, 16.0), Sense::hover());
                let p = ui.painter();
                p.text(Pos2::new(gutter.left() + TIME_W, gutter.top() + 8.0), Align2::RIGHT_CENTER, time, theme::font_numbers(theme::FONT_SMALL), time_color);
                let c = Pos2::new(gutter.left() + RAIL_X, gutter.top() + 8.0);
                p.circle_filled(c, 6.5, theme::BG_PANEL);
                p.circle_filled(c, 4.0, dot);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 1.0);
                    body(ui);
                });
            });
        })
        .response;
    if clickable && resp.hovered() {
        let r = Rect::from_min_max(Pos2::new(resp.rect.left() + BODY_X - 6.0, resp.rect.top() - 2.0), Pos2::new(resp.rect.right(), resp.rect.bottom() + 2.0));
        ui.painter().set(hover_bg, egui::Shape::rect_filled(r, CornerRadius::same(theme::RADIUS_S), theme::BG_HOVER));
    }
    resp
}

/// Text cut to one line with an ellipsis, the whole of it on hover.
fn one_line(ui: &egui::Ui, at: Pos2, max_w: f32, text: &str, font: egui::FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = max_w.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('\u{2026}');
    let g = ui.painter().layout_job(job);
    let r = Rect::from_min_size(at, g.size());
    ui.painter().galley(at, g, color);
    ui.interact(r, ui.id().with(("news_line", text)), Sense::hover()).on_hover_text(text);
}

/// Coming up's lead card (design C): the next big release with a large countdown and how far
/// gold usually moves after it. True when it was clicked.
fn next_card(ui: &mut egui::Ui, news: &NewsBook, e: &NewsEvent, now: i64, tz: i32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), NEXT_H), Sense::click());
    let p = ui.painter().clone();
    let fill = if resp.hovered() { theme::BG_HOVER } else { theme::BG_BASE };
    p.rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_M, se: theme::RADIUS_M }, fill);
    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, theme::NEWS_BIG);
    let (x, right) = (rect.left() + 15.0, rect.right() - 12.0);
    let top = rect.top() + 10.0;
    p.text(Pos2::new(x, top), Align2::LEFT_TOP, "Next big release", theme::font_semibold(SMALLER), theme::NEWS_BIG);
    one_line(ui, Pos2::new(x, top + 18.0), right - x, &e.plain_name, theme::font_semibold(theme::FONT_TITLE - 1.0), theme::TEXT);
    let wait = e.event.time_utc - now;
    let cd = countdown(wait);
    let cd = cd.strip_prefix("in ").unwrap_or(&cd);
    p.text(Pos2::new(x, top + 40.0), Align2::LEFT_TOP, cd, theme::font_numbers(theme::FONT_PRICE + 2.0), if wait < 3600 { theme::WARNING } else { theme::TEXT });
    if let Some(m) = news.typical_move_1h(e.event.event_id) {
        p.text(Pos2::new(right, top + 40.0), Align2::RIGHT_TOP, "usually moves gold", egui::FontId::proportional(SMALLER), theme::TEXT_MUTED);
        p.text(Pos2::new(right, top + 55.0), Align2::RIGHT_TOP, move_figure(m), theme::font_numbers(theme::FONT_TITLE + 1.0), theme::TEXT);
    }
    one_line(ui, Pos2::new(x, top + 74.0), right - x, &coming_meta(e, tz), egui::FontId::proportional(SMALLER), theme::TEXT_MUTED);
    resp.on_hover_text("Show this release in the Release desk").clicked()
}

/// A Coming up row on the timeline; true when it was clicked.
fn coming_row(ui: &mut egui::Ui, news: &NewsBook, e: &NewsEvent, now: i64, tz: i32) -> bool {
    let wait = e.event.time_utc - now;
    let soon = wait < 3600;
    let time_color = if soon { theme::WARNING } else { theme::TEXT_SECONDARY };
    timeline_row(ui, &clock(e.event.time_utc, tz), time_color, importance_color(e.event.importance), true, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let font = if soon { theme::font_semibold(SMALLER) } else { theme::font_numbers(SMALLER) };
            ui.label(RichText::new(countdown(wait)).font(font).color(if soon { theme::WARNING } else { theme::TEXT_MUTED }));
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new(&e.plain_name).font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
                if let Some(x) = expected_line(e) {
                    ui.label(RichText::new(x).size(SMALLER).color(theme::TEXT_MUTED));
                }
                if let Some(m) = news.typical_move_1h(e.event.event_id) {
                    ui.label(RichText::new(format!("Usually moves gold about ${} within an hour", m.round())).size(SMALLER).color(theme::TEXT_MUTED));
                }
            });
        });
    })
    .on_hover_text("Show this release in the Release desk")
    .clicked()
}

/// An outlined pill sized to its words.
fn outline_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(SMALLER), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + Vec2::new(14.0, 4.0), Sense::hover());
    ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, color), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// A published release on the All news timeline; true when it was clicked.
fn release_row(ui: &mut egui::Ui, e: &NewsEvent, tz: i32) -> bool {
    timeline_row(ui, &clock(e.event.time_utc, tz), theme::TEXT_SECONDARY, importance_color(e.event.importance), true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&e.plain_name).font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
            if let Some((label, _)) = result_vs_forecast(&e.event) {
                outline_pill(ui, label, outcome_color(label));
            }
        });
        let meta = release_meta(e);
        if !meta.is_empty() {
            ui.label(RichText::new(meta).size(SMALLER).color(theme::TEXT_MUTED));
        }
        if let Some(r) = e.ret_1h() {
            ui.label(RichText::new(reaction_line(r)).size(SMALLER).color(if r >= 0.0 { theme::UP } else { theme::DOWN }));
        }
    })
    .on_hover_text("Show this release in the Release desk")
    .clicked()
}

/// A headline on the All news timeline: its tone on the rail, its title a link.
fn headline_row(ui: &mut egui::Ui, h: &Headline, tz: i32) {
    timeline_row(ui, &clock(h.time_utc, tz), theme::TEXT_SECONDARY, tone_color(h.tone), false, |ui| {
        ui.hyperlink_to(RichText::new(&h.title).size(theme::FONT_SMALL), &h.url);
        ui.label(RichText::new(h.source.replace('_', " ")).size(SMALLER).color(theme::TEXT_MUTED));
    })
    .on_hover_text("The dot: green = sounds good for gold, red = sounds bad, grey = neutral");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};

    #[test]
    fn the_countdown_follows_the_old_panel() {
        assert_eq!(countdown(0), "any moment");
        assert_eq!(countdown(12 * 60 + 5), "in 12m 05s");
        assert_eq!(countdown(3600 + 5 * 60 + 30), "in 1h 5m");
        assert_eq!(countdown(2 * 86_400 + 3 * 3600 + 59), "in 2d 3h");
    }

    #[test]
    fn reaction_lines_use_up_to_two_decimals() {
        assert_eq!(reaction_line(12.37), "Gold rose $12.37 in the next hour");
        assert_eq!(reaction_line(-8.5), "Gold fell $8.5 in the next hour");
        assert_eq!(reaction_line(0.0), "Gold rose $0 in the next hour");
    }

    #[test]
    fn all_news_filters_by_kind_size_range_and_search_newest_first() {
        let now = 1_796_817_600;
        let snap = demo::snapshot(DemoState::Normal, now);
        let mut st = NewsState { match_chart: false, ..NewsState::default() };
        let all = all_news(&snap.news, &snap.headlines, &st, None, now);
        assert!(all.windows(2).all(|w| w[0].time() >= w[1].time()), "newest first");
        assert!(all.iter().all(|i| match i {
            Item::Release(e) => e.event.importance >= 2 && e.event.time_utc <= now,
            Item::Headline(_) => true,
        }));
        let releases = all.iter().filter(|i| matches!(i, Item::Release(_))).count();
        let heads = all.len() - releases;
        assert!(releases > 0 && heads > 0, "the demo has both");
        st.kind = Kind::Reports;
        assert_eq!(all_news(&snap.news, &snap.headlines, &st, None, now).len(), releases);
        st.kind = Kind::Headlines;
        assert_eq!(all_news(&snap.news, &snap.headlines, &st, None, now).len(), heads);
        // Search matches a headline's title, any case.
        st.kind = Kind::Everything;
        let word = snap.headlines[0].title.split_whitespace().next().unwrap().to_uppercase();
        st.search = word.clone();
        assert!(all_news(&snap.news, &snap.headlines, &st, None, now).iter().all(|i| match i {
            Item::Headline(h) => h.title.to_lowercase().contains(&word.to_lowercase()),
            Item::Release(e) => format!("{} {}", e.event.name, e.plain_name).to_lowercase().contains(&word.to_lowercase()),
        }));
        // "match chart": only what the chart shows.
        st.search.clear();
        st.match_chart = true;
        let window = (now - 6 * 3600, now - 3600);
        let shown = all_news(&snap.news, &snap.headlines, &st, Some(window), now);
        assert!(shown.iter().all(|i| i.time() >= window.0 && i.time() <= window.1));
        assert!(shown.len() < all.len());
        // Big reports only.
        st.match_chart = false;
        st.min_importance = 3;
        assert!(all_news(&snap.news, &snap.headlines, &st, None, now).iter().all(|i| match i {
            Item::Release(e) => e.event.importance >= 3,
            Item::Headline(_) => true,
        }));
    }

    #[test]
    fn coming_up_lists_what_is_due_and_big_news_only_narrows_it() {
        let now = 1_796_817_600;
        let snap = demo::snapshot(DemoState::Normal, now);
        let rows = coming_up(&snap.news, now, false);
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|e| e.event.actual.is_none() && e.event.importance >= 2));
        let big = coming_up(&snap.news, now, true);
        assert!(big.iter().all(|e| e.event.importance >= 3) && big.len() <= rows.len());
    }

    #[test]
    fn the_timeline_shows_local_times_under_day_headings() {
        let now = 1_796_817_600; // Wed 2026-12-09 12:00 UTC
        assert_eq!(clock(now, 0), "12:00");
        assert_eq!(clock(now, 180), "15:00");
        assert_eq!(day_heading(now, now, 0), "Today, Wed Dec 09");
        assert_eq!(day_heading(now + 86_400, now, 0), "Tomorrow, Thu Dec 10");
        assert_eq!(day_heading(now - 86_400, now, 0), "Yesterday, Tue Dec 08");
        assert_eq!(day_heading(now + 2 * 86_400, now, 0), "Fri Dec 11");
        // 22:30 UTC is already Thursday at UTC+3.
        assert_eq!(day_heading(now + 10 * 3600 + 1800, now, 180), "Tomorrow, Thu Dec 10");
        // Rows group by their local day, in the order given.
        let times = [now, now + 3600, now + 86_400, now + 86_400 + 60, now + 3 * 86_400];
        assert_eq!(day_groups(&times, 0), vec![0..2, 2..4, 4..5]);
        assert_eq!(day_groups(&[now + 11 * 3600, now + 13 * 3600], 0), vec![0..1, 1..2]);
        assert_eq!(day_groups(&[now + 11 * 3600, now + 13 * 3600], -180), vec![0..2]);
        assert!(day_groups(&[], 0).is_empty());
    }

    #[test]
    fn the_next_big_release_leads_and_leaves_the_timeline() {
        let now = 1_796_817_600;
        let snap = demo::snapshot(DemoState::Normal, now);
        let rows = coming_up(&snap.news, now, false);
        let (next, rest) = split_next(rows.clone());
        let next = next.expect("the demo has a big release coming");
        let first_big = rows.iter().find(|e| e.event.importance >= 3).unwrap();
        assert!(std::ptr::eq(next, *first_big));
        assert_eq!(rest.len(), rows.len() - 1);
        assert!(!rest.iter().any(|e| std::ptr::eq(*e, next)));
        assert!(rest.windows(2).all(|w| w[0].event.time_utc <= w[1].event.time_utc), "the rest keeps its order");
        // With nothing big coming, everything stays in the timeline.
        let small: Vec<&NewsEvent> = rows.iter().copied().filter(|e| e.event.importance < 3).collect();
        let (none, all) = split_next(small.clone());
        assert!(none.is_none() && all.len() == small.len());
        assert_eq!(move_figure(12.4), "~$12");
    }
}

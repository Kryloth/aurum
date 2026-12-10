//! The History tab (E4.1-E4.8, design "History"): the range, the stat tiles with Aurum's profit
//! factor, the leak scorecard, and the closed trades grouped by day in the configured zone, in a
//! list that scrolls inside its own slot. A row click toggles the chart's focus on that trade.

use crate::analytics::{BucketStats, HistoryAnalytics};
use crate::engine::{Engine, HistoryStatus, LiveSnapshot};
use crate::model::ClosedTrade;
use crate::ui::chart::ChartFocus;
use crate::ui::orders::source_title;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use chrono::{TimeZone, Utc};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

pub const RANGE_H: f32 = 32.0;
pub const TILE_H: f32 = 42.0;
const TILES_PER_ROW: usize = 3;
pub const SCORECARD_H: f32 = 150.0;
/// The list's fixed height; it scrolls inside.
pub const LIST_H: f32 = 460.0;
const DAY_H: f32 = 26.0;
const ROW_H: f32 = 46.0;
/// The most rows the list shows (design "History": cap 1000).
pub const MAX_ROWS: usize = 1000;

/// The ranges (E4.1): the engine's `history_days` and the label.
pub const RANGES: [(i64, &str); 3] = [(1, "Today"), (7, "7 days"), (30, "30 days")];

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, focus: &mut Option<ChartFocus>, now: i64) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "history.range", Vec2::new(w, RANGE_H), |ui| {
        let mut days = snap.history_days;
        let options: Vec<(i64, &str)> = RANGES.to_vec();
        if widgets::segmented(ui, Vec2::new(ui.available_width(), RANGE_H), &mut days, &options) {
            if let Err(e) = engine.set_history_days(days) {
                engine.set_notice(e, true);
            }
        }
    });
    let ready = matches!(snap.history_status, HistoryStatus::Ready | HistoryStatus::Stale);
    let stats = snap.history_stats.as_ref().filter(|_| ready);
    let tiles = stat_tiles(stats.map(|s| &s.total), stats.and_then(|s| s.best), stats.and_then(|s| s.worst));
    let rows = tiles.len().div_ceil(TILES_PER_ROW);
    slot(ui, "history.tiles", Vec2::new(w, rows as f32 * TILE_H + (rows - 1) as f32 * 4.0), |ui| draw_tiles(ui, &tiles));
    slot(ui, "history.scorecard", Vec2::new(w, SCORECARD_H), |ui| scorecard(ui, stats));
    slot(ui, "history.list", Vec2::new(w, LIST_H), |ui| {
        if let Some(text) = status_text(snap.history_status, snap.history_trades.is_empty()) {
            ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, text, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
            return;
        }
        let tz = snap.config.timezone_offset_mins as i64 * 60;
        egui::ScrollArea::vertical().id_salt("history_list").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(note) = stale_note(snap.history_status) {
                ui.label(egui::RichText::new(note).size(theme::FONT_SMALL).color(theme::WARNING));
            }
            let (shown, total) = latest(&snap.history_trades);
            for group in day_groups(&shown, tz, now) {
                day_header(ui, &group);
                for t in &group.trades {
                    trade_row(ui, t, tz, focus);
                }
            }
            if shown.len() < total {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(format!("Showing the latest {} of {}.", shown.len(), total)).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Pure parts
// ---------------------------------------------------------------------------------------------

/// What the list says instead of rows (E4.2), or `None` when it shows rows.
pub fn status_text(status: HistoryStatus, empty: bool) -> Option<&'static str> {
    match status {
        HistoryStatus::Loading => Some("Loading..."),
        HistoryStatus::Failed => Some("Could not load the trade history."),
        HistoryStatus::NotConnected => Some("MetaTrader 5 is not connected."),
        HistoryStatus::Ready | HistoryStatus::Stale if empty => Some("No closed trades in this period."),
        HistoryStatus::Ready | HistoryStatus::Stale => None,
    }
}

/// The note over rows that a failed refresh left in place.
pub fn stale_note(status: HistoryStatus) -> Option<&'static str> {
    (status == HistoryStatus::Stale).then_some("Could not load the trade history. These are the last trades loaded.")
}

/// The newest trades first, at most `MAX_ROWS`, and how many there are in all.
pub fn latest(trades: &[ClosedTrade]) -> (Vec<&ClosedTrade>, usize) {
    let mut v: Vec<&ClosedTrade> = trades.iter().collect();
    v.sort_by(|a, b| b.close_utc.cmp(&a.close_utc).then(b.position.cmp(&a.position)));
    v.truncate(MAX_ROWS);
    (v, trades.len())
}

/// One close day in the configured zone.
pub struct DayGroup<'a> {
    pub label: String,
    pub net: f64,
    pub trades: Vec<&'a ClosedTrade>,
}

/// The local day number of `utc` with the zone offset `tz` (seconds).
fn local_day(utc: i64, tz: i64) -> i64 {
    (utc + tz).div_euclid(86_400)
}

/// "Today", "Yesterday", else "Wed, Dec 9" (E4.4).
pub fn day_label(day: i64, today: i64) -> String {
    match today - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => Utc.timestamp_opt(day * 86_400, 0).single().map_or_else(String::new, |d| d.format("%a, %b %-d").to_string()),
    }
}

/// The trades (newest first) grouped by their close day in the zone `tz` (seconds), with each
/// day's net.
pub fn day_groups<'a>(trades: &[&'a ClosedTrade], tz: i64, now: i64) -> Vec<DayGroup<'a>> {
    let today = local_day(now, tz);
    let mut out: Vec<(i64, DayGroup<'a>)> = Vec::new();
    for t in trades {
        let day = local_day(t.close_utc, tz);
        match out.last_mut() {
            Some((d, g)) if *d == day => {
                g.net += t.net;
                g.trades.push(t);
            }
            _ => out.push((day, DayGroup { label: day_label(day, today), net: t.net, trades: vec![t] })),
        }
    }
    out.into_iter().map(|(_, g)| g).collect()
}

/// How long a trade was held, as the old app wrote it: `45s`, `12m`, `1h 5m`, `2h`, `2d 3h`.
pub fn held_text(open_utc: i64, close_utc: i64) -> String {
    let s = (close_utc - open_utc).max(0);
    let round = |x: f64| x.round() as i64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", round(s as f64 / 60.0))
    } else if s < 86_400 {
        let (h, m) = (s / 3600, round((s % 3600) as f64 / 60.0));
        if m > 0 { format!("{h}h {m}m") } else { format!("{h}h") }
    } else {
        let (d, h) = (s / 86_400, round((s % 86_400) as f64 / 3600.0));
        if h > 0 { format!("{d}d {h}h") } else { format!("{d}d") }
    }
}

/// The reason pill's word and colour (E4.5).
pub fn reason(reason: &str) -> (&'static str, Color32) {
    match reason {
        "target" => ("Target", theme::UP),
        "stop" => ("Stop", theme::DOWN),
        "stop out" => ("Stop out", theme::DOWN),
        "closed here" => ("Closed here", theme::TEXT_SECONDARY),
        _ => ("Closed", theme::TEXT_SECONDARY),
    }
}

/// The extra facts, only those that apply: the symbol when it is not gold, "N closes", costs.
pub fn extra(t: &ClosedTrade) -> String {
    let mut parts = Vec::new();
    if !t.symbol.starts_with("XAU") {
        parts.push(t.symbol.clone());
    }
    if t.closes > 1 {
        parts.push(format!("{} closes", t.closes));
    }
    if t.costs != 0.0 {
        parts.push(format!("costs {}", theme::fmt_signed_money(t.costs)));
    }
    parts.join(" \u{b7} ")
}

/// One stat tile.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub color: Color32,
    pub tooltip: Option<&'static str>,
}

fn tile(label: &'static str, value: String, color: Color32) -> Tile {
    Tile { label, value, color, tooltip: None }
}

/// The nine tiles (E4.3 and Aurum's profit factor), "-" where there is nothing to show; always
/// nine, so the slot never changes.
pub fn stat_tiles(total: Option<&BucketStats>, best: Option<f64>, worst: Option<f64>) -> Vec<Tile> {
    let money = |v: Option<f64>| v.map_or_else(|| theme::PLACEHOLDER.to_string(), theme::fmt_signed_money);
    let (count, wins, losses) = total.map_or((0, 0, 0), |t| (t.count, t.wins, t.losses));
    let decided = wins + losses;
    let net = total.filter(|_| count > 0).map(|t| t.net);
    let mut win_rate = tile(
        "Win rate",
        if decided > 0 { format!("{}%", (100.0 * wins as f64 / decided as f64).round()) } else { theme::PLACEHOLDER.into() },
        theme::GOLD,
    );
    win_rate.tooltip = Some("Wins divided by wins and losses. Trades that finished flat are left out.");
    let pf = match total {
        _ if decided == 0 => (theme::PLACEHOLDER.to_string(), theme::TEXT_MUTED),
        Some(_) if losses == 0 => ("No losses".to_string(), theme::UP),
        Some(t) => (format!("{:.2}", t.profit_factor), if t.profit_factor >= 1.2 { theme::UP } else { theme::WARNING }),
        None => (theme::PLACEHOLDER.to_string(), theme::TEXT_MUTED),
    };
    vec![
        tile("Net", money(net), match net {
            Some(n) if n >= 0.0 => theme::UP,
            Some(_) => theme::DOWN,
            None => theme::TEXT_MUTED,
        }),
        tile("Wins", wins.to_string(), theme::UP),
        tile("Losses", losses.to_string(), theme::DOWN),
        win_rate,
        tile("Best win", money(best), theme::UP),
        tile("Worst loss", money(worst), theme::DOWN),
        tile("Avg win", money(total.filter(|t| t.wins > 0).map(|t| t.avg_win)), theme::UP),
        tile("Avg loss", money(total.filter(|t| t.losses > 0).map(|t| t.avg_loss)), theme::DOWN),
        Tile { label: "Profit factor", value: pf.0, color: pf.1, tooltip: Some("What the wins made divided by what the losses lost.") },
    ]
}

/// A scorecard row's figure: "<net> (<count> · <win%> · PF <x>)", or "-" with no trades.
pub fn bucket_text(b: &BucketStats) -> String {
    if b.count == 0 {
        return theme::PLACEHOLDER.into();
    }
    let pf = if b.losses == 0 && b.wins > 0 { "no losses".to_string() } else { format!("PF {:.2}", b.profit_factor) };
    format!("{} ({} \u{b7} {:.0}% \u{b7} {pf})", theme::fmt_signed_money(b.net), b.count, b.win_rate)
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

fn draw_tiles(ui: &mut egui::Ui, tiles: &[Tile]) {
    let rect = ui.max_rect();
    let cell = (rect.width() - 8.0) / TILES_PER_ROW as f32;
    for (i, t) in tiles.iter().enumerate() {
        let (col, row) = (i % TILES_PER_ROW, i / TILES_PER_ROW);
        let min = Pos2::new(rect.left() + col as f32 * (cell + 4.0), rect.top() + row as f32 * (TILE_H + 4.0));
        let r = Rect::from_min_size(min, Vec2::new(cell, TILE_H));
        let painter = ui.painter_at(r);
        painter.rect_filled(r, CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
        painter.text(Pos2::new(r.left() + 8.0, r.top() + 5.0), Align2::LEFT_TOP, t.label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        painter.text(Pos2::new(r.left() + 8.0, r.bottom() - 5.0), Align2::LEFT_BOTTOM, &t.value, theme::font_numbers(theme::FONT_SMALL), t.color);
        if let Some(tip) = t.tooltip {
            ui.interact(r, ui.id().with(("history_tile", t.label)), Sense::hover()).on_hover_text(tip);
        }
    }
}

fn scorecard(ui: &mut egui::Ui, stats: Option<&HistoryAnalytics>) {
    let rect = ui.max_rect();
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    let painter = ui.painter_at(rect);
    let x0 = rect.left() + 12.0;
    painter.text(Pos2::new(x0, rect.top() + 16.0), Align2::LEFT_CENTER, "Discipline and leak scorecard", theme::font_semibold(theme::FONT_SMALL), theme::GOLD);
    let Some(s) = stats else {
        painter.text(rect.center(), Align2::CENTER_CENTER, theme::PLACEHOLDER, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        return;
    };
    let rows: Vec<&BucketStats> = s.by_hold.iter().chain([&s.with_m15, &s.counter_m15]).collect();
    for (i, b) in rows.iter().enumerate() {
        // A gap between the hold buckets and the trend rows.
        let y = rect.top() + 38.0 + i as f32 * 20.0 + if i >= s.by_hold.len() { 6.0 } else { 0.0 };
        painter.text(Pos2::new(x0, y), Align2::LEFT_CENTER, &b.label, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
        let color = if b.count == 0 { theme::TEXT_MUTED } else if b.net >= 0.0 { theme::UP } else { theme::DOWN };
        painter.text(Pos2::new(rect.right() - 12.0, y), Align2::RIGHT_CENTER, &bucket_text(b), theme::font_numbers(theme::FONT_SMALL), color);
    }
}

fn day_header(ui: &mut egui::Ui, g: &DayGroup) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), DAY_H), Sense::hover());
    let painter = ui.painter_at(rect);
    let y = rect.center().y;
    painter.text(Pos2::new(rect.left() + 4.0, y), Align2::LEFT_CENTER, &format!("{} \u{b7} {}", g.label, g.trades.len()), theme::font_semibold(theme::FONT_SMALL), theme::TEXT_SECONDARY);
    painter.text(Pos2::new(rect.right() - 4.0, y), Align2::RIGHT_CENTER, &theme::fmt_signed_money(g.net), theme::font_numbers(theme::FONT_SMALL), if g.net >= 0.0 { theme::UP } else { theme::DOWN });
}

fn trade_row(ui: &mut egui::Ui, t: &ClosedTrade, tz: i64, focus: &mut Option<ChartFocus>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let selected = *focus == Some(ChartFocus::Closed(t.position));
    let sell = t.side.starts_with("sell");
    let bg = if selected { theme::BG_RAISED } else if resp.hovered() { theme::BG_CARD } else { theme::BG_BASE };
    let painter = ui.painter_at(rect);
    painter.rect(rect, CornerRadius::same(theme::RADIUS_S), bg, Stroke::new(1.0_f32, if selected { theme::GOLD } else { theme::BORDER }), StrokeKind::Inside);
    let (x0, right) = (rect.left() + 8.0, rect.right() - 8.0);
    let (y1, y2) = (rect.top() + 14.0, rect.top() + 33.0);
    let (fg, pill_bg) = if sell { (theme::DOWN, theme::DOWN_BG) } else { (theme::UP, theme::UP_BG) };
    widgets::pill_in(&painter, Rect::from_min_size(Pos2::new(x0, y1 - 8.0), Vec2::new(36.0, 16.0)), if sell { "SELL" } else { "BUY" }, fg, pill_bg);
    let small = theme::font(theme::FONT_SMALL);
    let nums = theme::font_numbers(theme::FONT_SMALL);
    painter.text(Pos2::new(x0 + 42.0, y1), Align2::LEFT_CENTER, &format!("{:.2}", t.volume.get()), nums.clone(), theme::TEXT);
    let r = painter.text(Pos2::new(x0 + 80.0, y1), Align2::LEFT_CENTER, &theme::fmt_level(t.open_price.get()), nums.clone(), theme::TEXT_SECONDARY);
    widgets::arrow_right(&painter, Pos2::new(r.right() + 10.0, y1), theme::TEXT_MUTED);
    let r = painter.text(Pos2::new(r.right() + 20.0, y1), Align2::LEFT_CENTER, &theme::fmt_level(t.close_price.get()), nums.clone(), theme::TEXT_SECONDARY);
    let (word, color) = reason(&t.reason);
    painter.text(Pos2::new(r.right() + 10.0, y1), Align2::LEFT_CENTER, word, theme::font_semibold(theme::FONT_SMALL), color);
    painter.text(Pos2::new(right, y1), Align2::RIGHT_CENTER, &theme::fmt_signed_money(t.net), theme::font_numbers(theme::FONT_BODY), if t.net >= 0.0 { theme::UP } else { theme::DOWN });

    let src = if t.source_name.is_empty() { "Manual" } else { t.source_name.as_str() };
    let src_color = match t.source.as_str() {
        "aurum" | "app" => theme::EMA20,
        "ea" => theme::GOLD,
        _ => theme::TEXT_SECONDARY,
    };
    let r = painter.text(Pos2::new(x0, y2), Align2::LEFT_CENTER, src, theme::font_semibold(theme::FONT_SMALL), src_color);
    ui.interact(r, ui.id().with(("history_src", t.position)), Sense::hover()).on_hover_text(source_title(&t.source, 0));
    let local = t.close_utc + tz;
    let mut when = format!(" \u{b7} {:02}:{:02} \u{b7} {}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60, held_text(t.open_utc, t.close_utc));
    let more = extra(t);
    if !more.is_empty() {
        when.push_str(" \u{b7} ");
        when.push_str(&more);
    }
    painter.text(Pos2::new(r.right(), y2), Align2::LEFT_CENTER, &when, small, theme::TEXT_MUTED);

    if resp.on_hover_text("Show this trade on the chart").clicked() {
        ChartFocus::toggle(focus, ChartFocus::Closed(t.position));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Lots, Price};

    fn closed(position: i64, close_utc: i64, net: f64) -> ClosedTrade {
        ClosedTrade {
            position,
            symbol: "XAUUSD".into(),
            side: "buy".into(),
            volume: Lots::new(0.05),
            open_price: Price::new(3770.0),
            close_price: Price::new(3772.0),
            open_utc: close_utc - 95,
            close_utc,
            net,
            costs: 0.0,
            reason: "closed".into(),
            closes: 1,
            source: "aurum".into(),
            source_name: "Aurum".into(),
        }
    }

    // 2026-12-10 00:00 UTC.
    const DAY0: i64 = 1_796_860_800;

    #[test]
    fn trades_group_by_their_close_day_in_the_configured_zone() {
        // UTC+7. "Now" is 2026-12-10 10:00 local (03:00 UTC).
        let tz = 7 * 3600;
        let now = DAY0 + 3 * 3600;
        // 16:30 UTC on 12-09 is 23:30 local on 12-09: yesterday. 17:30 UTC on 12-09 is 00:30
        // local on 12-10: today, though it is the 9th in UTC.
        let a = closed(1, DAY0 - 7 * 3600 - 1800, 10.0);
        let b = closed(2, DAY0 - 6 * 3600 - 1800, -4.0);
        let c = closed(3, DAY0 + 3600, 2.5);
        // Two days before: "Tue, Dec 8".
        let d = closed(4, DAY0 - 40 * 3600, 1.0);
        let trades = [c.clone(), b.clone(), a.clone(), d.clone()];
        let (shown, total) = latest(&trades);
        let groups = day_groups(&shown, tz, now);
        let summary: Vec<(String, usize, f64)> = groups.iter().map(|g| (g.label.clone(), g.trades.len(), g.net)).collect();
        assert_eq!(
            summary,
            vec![("Today".into(), 2, -1.5), ("Yesterday".into(), 1, 10.0), ("Tue, Dec 8".into(), 1, 1.0)]
        );
        assert_eq!(total, 4);
    }

    #[test]
    fn the_list_shows_the_latest_thousand_newest_first() {
        let trades: Vec<ClosedTrade> = (0..1203).map(|i| closed(i, DAY0 + i * 60, 1.0)).collect();
        let (shown, total) = latest(&trades);
        assert_eq!((shown.len(), total), (1000, 1203));
        assert_eq!(shown[0].position, 1202);
        assert_eq!(shown[999].position, 203);
    }

    #[test]
    fn row_texts_follow_the_old_app() {
        assert_eq!(held_text(0, 45), "45s");
        assert_eq!(held_text(0, 12 * 60 + 20), "12m");
        assert_eq!(held_text(0, 3600 + 5 * 60), "1h 5m");
        assert_eq!(held_text(0, 2 * 3600 + 20), "2h");
        assert_eq!(held_text(0, 2 * 86_400 + 3 * 3600), "2d 3h");
        assert_eq!(reason("target").0, "Target");
        assert_eq!(reason("stop out").0, "Stop out");
        assert_eq!(reason("closed here").0, "Closed here");
        let mut t = closed(1, DAY0, 1.0);
        assert_eq!(extra(&t), "");
        (t.symbol, t.closes, t.costs) = ("EURUSD".into(), 3, -0.42);
        assert_eq!(extra(&t), "EURUSD \u{b7} 3 closes \u{b7} costs \u{2212}$0.42");
        assert_eq!(status_text(HistoryStatus::Ready, true), Some("No closed trades in this period."));
        assert_eq!(status_text(HistoryStatus::NotConnected, false), Some("MetaTrader 5 is not connected."));
        assert_eq!(status_text(HistoryStatus::Ready, false), None);
        // Stale: the rows stay, under a note that says so.
        assert_eq!(status_text(HistoryStatus::Stale, false), None);
        assert_eq!(stale_note(HistoryStatus::Stale), Some("Could not load the trade history. These are the last trades loaded."));
        assert_eq!(stale_note(HistoryStatus::Ready), None);
    }

    #[test]
    fn the_tiles_leave_flat_trades_out_of_the_win_rate() {
        // 3 wins, 1 loss, 1 flat (+$0.004, under the +$0.005 threshold): win rate 3 / 4 = 75%.
        let trades = [closed(1, DAY0, 12.0), closed(2, DAY0, 8.0), closed(3, DAY0, 4.0), closed(4, DAY0, -6.0), closed(5, DAY0, 0.004)];
        let a = crate::analytics::analyze_history(&trades, &[]);
        let tiles = stat_tiles(Some(&a.total), a.best, a.worst);
        let get = |l: &str| tiles.iter().find(|t| t.label == l).unwrap().value.clone();
        assert_eq!(tiles.len(), 9);
        assert_eq!(get("Net"), "+$18.00");
        assert_eq!((get("Wins"), get("Losses"), get("Win rate")), ("3".into(), "1".into(), "75%".into()));
        assert_eq!((get("Best win"), get("Worst loss")), ("+$12.00".into(), "\u{2212}$6.00".into()));
        // Avg win 24 / 3 = $8.00; avg loss −$6.00; profit factor 24 / 6 = 4.00.
        assert_eq!((get("Avg win"), get("Avg loss"), get("Profit factor")), ("+$8.00".into(), "\u{2212}$6.00".into(), "4.00".into()));
        // Nothing yet: nine tiles of "-" and zeros.
        let none = stat_tiles(None, None, None);
        assert_eq!(none.len(), 9);
        assert_eq!((none[0].value.as_str(), none[3].value.as_str(), none[8].value.as_str()), ("-", "-", "-"));
        // Wins and no losses.
        let a = crate::analytics::analyze_history(&trades[..2], &[]);
        assert_eq!(stat_tiles(Some(&a.total), a.best, a.worst)[8].value, "No losses");
    }
}

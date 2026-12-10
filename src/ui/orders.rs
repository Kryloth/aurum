//! The Orders dock (D3.11-D3.23): a fixed header (counts, the floating total, the closing lock,
//! the bulk closes) over a list of fixed-height rows, positions first and then pending orders,
//! that scrolls inside its own slot. A row click toggles the chart's focus on that order.

use crate::engine::{CloseJob, Engine, LiveSnapshot};
use crate::model::{AccountTrade, Dollars, Price, SymbolSpec};
use crate::order_math::{amount_at, check_stop_distance, level_for_amount, Level};
use crate::ui::account::live_account;
use crate::ui::chart::overlays::order_lines::{is_position, live_profit};
use crate::ui::chart::ChartFocus;
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, CornerRadius, FontId, Id, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// The header on one line, when the dock is at least `HEAD_ONE_LINE_W` wide.
pub const HEAD_H: f32 = 40.0;
/// The header on two lines (the bulk closes under the rest) on a narrower dock. Its height
/// follows the window's width, never the data.
pub const HEAD_TWO_LINES_H: f32 = 72.0;
const HEAD_ONE_LINE_W: f32 = 880.0;
pub const ROW_H: f32 = 92.0;
const ROW_GAP: f32 = 4.0;
const BULK_W: f32 = 132.0;
const BUTTON_H: f32 = 22.0;
/// Stop to entry is offered once a position is this far in profit (Aurum's rule).
const STOP_TO_ENTRY_FROM: f64 = 1.5;
/// Stop to entry puts the stop this far past the entry, on the winning side (the engine's rule).
const STOP_TO_ENTRY_PAST: f64 = 0.05;

/// Where the dock's controls were drawn, for tests.
pub struct OrdersOutput {
    pub close: Vec<(i64, Rect)>,
    pub bulk: Vec<Rect>,
    pub switch: Rect,
    pub head: Rect,
    pub list: Rect,
}

impl Default for OrdersOutput {
    fn default() -> Self {
        OrdersOutput { close: Vec::new(), bulk: Vec::new(), switch: Rect::NOTHING, head: Rect::NOTHING, list: Rect::NOTHING }
    }
}

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState, focus: &mut Option<ChartFocus>, now: i64) -> OrdersOutput {
    let mut out = OrdersOutput::default();
    let book = Book::new(snap);
    let now_ms = now * 1000;
    if !snap.busy_trade && state.closing.as_ref().is_some_and(|(_, at)| now_ms - at > 1500) {
        state.closing = None;
    }
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    let head_h = if w >= HEAD_ONE_LINE_W { HEAD_H } else { HEAD_TWO_LINES_H };
    slot(ui, "orders.head", Vec2::new(w, head_h), |ui| {
        out.head = ui.max_rect();
        header(ui, engine, snap, &book, state, now_ms, &mut out)
    });
    // What is left of the dock, however little: the rows scroll inside it.
    let list_h = ui.available_height().max(0.0);
    slot(ui, "orders.list", Vec2::new(w, list_h), |ui| {
        out.list = ui.max_rect();
        let Some(empty) = book.empty_text() else {
            egui::ScrollArea::vertical().id_salt("orders_list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = ROW_GAP;
                for t in book.positions.iter().chain(&book.orders) {
                    let close = row(ui, engine, snap, &book, t, state, focus, now);
                    out.close.push((t.ticket, close));
                }
            });
            return;
        };
        ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, empty, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    });
    out
}

// ---------------------------------------------------------------------------------------------
// The book and its figures
// ---------------------------------------------------------------------------------------------

/// The desk as the dock reads it.
pub struct Book<'a> {
    pub connected: Option<bool>,
    pub symbol: &'a str,
    pub positions: Vec<&'a AccountTrade>,
    pub orders: Vec<&'a AccountTrade>,
    pub spec: Option<&'a SymbolSpec>,
    /// The chart symbol's bid and ask.
    pub quote: Option<(Price, Price)>,
    /// The live equity (D3.22), for the "% of equity" figures.
    pub equity: Option<f64>,
}

impl<'a> Book<'a> {
    pub fn new(snap: &'a LiveSnapshot) -> Self {
        let desk = snap.desk.as_ref();
        let symbol = desk.map_or("", |d| d.symbol.as_str());
        let spec = desk.and_then(|d| d.spec.as_ref());
        let quote = snap.tick.as_ref().map(|t| (Price::new(t.bid), Price::new(t.ask)));
        let equity = desk.and_then(|d| {
            let a = d.account.as_ref().filter(|a| a.connected)?;
            Some(live_account(a, &d.positions, symbol, quote, spec.map(|s| s.value_per_lot)).equity)
        });
        Book {
            connected: desk.map(|d| d.connected),
            symbol,
            positions: desk.map_or(Vec::new(), |d| d.positions.iter().filter(|p| is_position(p)).collect()),
            orders: desk.map_or(Vec::new(), |d| d.orders.iter().collect()),
            spec,
            quote,
            equity,
        }
    }

    fn empty_text(&self) -> Option<&'static str> {
        match self.connected {
            None => Some("Reading orders from MetaTrader 5\u{2026}"),
            Some(false) => Some("MetaTrader 5 is not connected, so orders cannot be read."),
            Some(true) if self.positions.is_empty() && self.orders.is_empty() => Some("No open orders on this account."),
            Some(true) => None,
        }
    }

    /// The broker's value per lot, for this symbol's rows only.
    fn value_per_lot(&self, t: &AccountTrade) -> Option<f64> {
        (t.symbol == self.symbol).then(|| self.spec.map(|s| s.value_per_lot)).flatten().filter(|v| *v > 0.0)
    }

    /// A position's P/L as the chart shows it (D3.22): at the live price for this symbol, plus
    /// swap; the broker's figure otherwise.
    pub fn profit(&self, t: &AccountTrade) -> f64 {
        let quote = self.quote.filter(|_| t.symbol == self.symbol);
        match self.value_per_lot(t) {
            Some(v) => live_profit(t, quote, v).get(),
            None => t.profit.unwrap_or(0.0) + t.swap,
        }
    }

    /// The three bulk closes (D3.13): losers and winners by P/L, and all (every position and
    /// pending order).
    pub fn bulk(&self) -> [Bulk; 3] {
        let pick = |keep: &dyn Fn(f64) -> bool| {
            let rows: Vec<(i64, f64)> = self.positions.iter().map(|t| (t.ticket, self.profit(t))).filter(|(_, p)| keep(*p)).collect();
            (rows.iter().map(|r| r.0).collect::<Vec<_>>(), rows.iter().map(|r| r.1).sum::<f64>())
        };
        let (losers, losing) = pick(&|p| p < 0.0);
        let (winners, winning) = pick(&|p| p > 0.0);
        let all: Vec<i64> = self.positions.iter().chain(&self.orders).map(|t| t.ticket).collect();
        let floating = self.positions.iter().map(|t| self.profit(t)).sum();
        [
            Bulk { job: CloseJob::Losers, tickets: losers, sum: losing },
            Bulk { job: CloseJob::Winners, tickets: winners, sum: winning },
            Bulk { job: CloseJob::All, tickets: all, sum: floating },
        ]
    }
}

/// "3 open" / "3 open · 2 waiting".
pub fn count_text(open: usize, waiting: usize) -> String {
    if waiting > 0 {
        format!("{open} open \u{b7} {waiting} waiting")
    } else {
        format!("{open} open")
    }
}

/// A figure as a share of equity: "+0.42%" / "−1.80%".
pub fn of_equity(value: f64, equity: Option<f64>) -> Option<String> {
    equity.filter(|e| *e > 0.0).map(|e| format!("{}%", theme::fmt_signed(value / e * 100.0)))
}

pub struct Bulk {
    pub job: CloseJob,
    pub tickets: Vec<i64>,
    pub sum: f64,
}

impl Bulk {
    fn word(&self) -> &'static str {
        match self.job {
            CloseJob::Losers => "losing",
            _ => "winning",
        }
    }

    /// "Close losers 2" / "Close winners 1" / "Close all 5".
    pub fn label(&self) -> String {
        let n = self.tickets.len();
        match self.job {
            CloseJob::Losers => format!("Close losers {n}"),
            CloseJob::Winners => format!("Close winners {n}"),
            _ => format!("Close all {n}"),
        }
    }

    /// The old app's tooltip: why it is off, or what it would close and at what.
    pub fn tooltip(&self, can_close: bool) -> String {
        let n = self.tickets.len();
        let noun = if n == 1 { "position" } else { "positions" };
        let all = self.job == CloseJob::All;
        if !can_close {
            "Unlock the list to close orders".into()
        } else if n == 0 {
            if all { "Nothing to close".into() } else { format!("No {} positions", self.word()) }
        } else if all {
            format!("Close all {n} at {}", theme::fmt_signed_money(self.sum))
        } else {
            format!("Close {n} {} {noun} at {}", self.word(), theme::fmt_signed_money(self.sum))
        }
    }
}

/// "Buy 0.05", "Sell Limit 0.02": the side with each word capitalised, and the lots.
pub fn side_title(side: &str, lots: f64) -> String {
    let words: Vec<String> = side
        .split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        })
        .collect();
    format!("{} {lots:.2}", words.join(" "))
}

/// A pending order's kind pill: "Limit", "Stop", "Stop Limit", or "Waiting".
pub fn kind_text(side: &str) -> String {
    let rest = side.split_once(' ').map_or("", |(_, r)| r);
    let t = side_title(rest, 0.0);
    let t = t.trim_end_matches("0.00").trim();
    if t.is_empty() { "Waiting".into() } else { t.to_string() }
}

/// Who placed an order (D3.21), from the bridge's `source`.
pub fn source_title(source: &str, magic: i64) -> String {
    match source {
        "aurum" => "Placed from this app".into(),
        "app" => "Placed from the old Gold app".into(),
        "phone" => "Placed from the MetaTrader phone app".into(),
        "web" => "Placed from the MetaTrader web terminal".into(),
        "ea" if magic != 0 => format!("Expert Advisor, magic {magic}"),
        "ea" => "Expert Advisor".into(),
        _ => "Placed by hand in MetaTrader".into(),
    }
}

/// What the stop would make (D3.18).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IfStopped {
    /// A loss (negative) if the stop triggers.
    Loss(f64),
    /// The stop is past the entry, so it locks in this profit.
    Locks(f64),
    NoStop,
    /// A stop is set but the bridge sent no figure for it.
    Unknown,
}

/// A distance to a level in gold dollars, or "reached".
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Distance {
    Away(f64),
    Reached,
}

impl Distance {
    fn new(d: f64) -> Self {
        if d <= 0.0 { Distance::Reached } else { Distance::Away(d) }
    }

    pub fn text(self) -> String {
        match self {
            Distance::Reached => "reached".into(),
            Distance::Away(d) => format!("${d:.2}"),
        }
    }
}

/// A row's figures (D3.17-D3.20).
#[derive(Debug, Clone, PartialEq)]
pub struct RowFigures {
    /// Positions: the live P/L with swap; pending orders: none.
    pub pl: Option<f64>,
    pub pl_pct: Option<String>,
    pub if_stopped: IfStopped,
    pub if_hit: Option<f64>,
    /// The way to the target, 0-1, when a target is set.
    pub reach: Option<f64>,
    /// The price it closes at now, and which side of the quote that is.
    pub closes_at: Option<(f64, &'static str)>,
    pub to_target: Option<Distance>,
    pub to_stop: Option<Distance>,
    pub per_dollar: Option<f64>,
    pub spread_cost: Option<f64>,
}

pub fn row_figures(book: &Book, t: &AccountTrade) -> RowFigures {
    let position = is_position(t);
    let sell = t.side.starts_with("sell");
    let pl = position.then(|| book.profit(t));
    let per_lot = book.value_per_lot(t);
    let quote = book.quote.filter(|_| t.symbol == book.symbol);
    let closes_at = quote.filter(|_| position).map(|(bid, ask)| if sell { (ask.get(), "ask") } else { (bid.get(), "bid") });
    let if_stopped = match (t.sl > Price::ZERO, t.risk) {
        (false, _) => IfStopped::NoStop,
        (true, None) => IfStopped::Unknown,
        (true, Some(r)) if r < 0.0 => IfStopped::Loss(r),
        (true, Some(r)) => IfStopped::Locks(r),
    };
    let reach = match (pl, t.potential) {
        (Some(pl), Some(pot)) if t.tp > Price::ZERO && pot > 0.0 => Some(((pl - t.swap) / pot).clamp(0.0, 1.0)),
        _ => None,
    };
    let dist = |level: Price, toward_profit: bool| {
        closes_at.filter(|_| level > Price::ZERO).map(|(at, _)| {
            let (l, at) = (level.get(), at);
            // Target: how far price still has to go; stop: how far it is from the stop.
            let d = match (sell, toward_profit) {
                (true, true) => at - l,
                (false, true) => l - at,
                (true, false) => l - at,
                (false, false) => at - l,
            };
            Distance::new((d * 1e6).round() / 1e6)
        })
    };
    let per_dollar = per_lot.map(|v| t.volume.get() * v);
    RowFigures {
        pl,
        pl_pct: pl.and_then(|p| of_equity(p, book.equity)),
        if_stopped,
        if_hit: t.potential.filter(|_| t.tp > Price::ZERO),
        reach,
        closes_at,
        to_target: dist(t.tp, true),
        to_stop: dist(t.sl, false),
        per_dollar,
        spread_cost: quote.zip(per_dollar).map(|((bid, ask), pd)| (ask.get() - bid.get()) * pd),
    }
}

/// What +SL's tooltip says: the level, and what that snapped level loses if it is hit.
pub fn plus_sl_tooltip(book: &Book, t: &AccountTrade, level: Price) -> String {
    let buy = !t.side.starts_with("sell");
    let lose = book.value_per_lot(t).map(|v| amount_at(buy, t.volume, t.price, level, v).round_cents().get());
    match lose {
        Some(d) => format!("Sets a stop at {}: {} if it is hit.", theme::fmt_level(level.get()), theme::fmt_signed_money(d)),
        None => format!("Sets a stop at {}.", theme::fmt_level(level.get())),
    }
}

/// Whether "Stop to entry" applies, or why not (it stays in place, disabled).
pub fn stop_to_entry(t: &AccountTrade, pl: Option<f64>) -> Result<(), &'static str> {
    if !is_position(t) {
        return Err("Only for open positions.");
    }
    let sell = t.side.starts_with("sell");
    let entry = t.price.get();
    let sl = t.sl.get();
    let at_or_past = t.sl > Price::ZERO && if sell { sl <= entry - STOP_TO_ENTRY_PAST + 1e-9 } else { sl >= entry + STOP_TO_ENTRY_PAST - 1e-9 };
    if at_or_past {
        return Err("The stop is already at or past your entry.");
    }
    if pl.unwrap_or(0.0) <= STOP_TO_ENTRY_FROM {
        return Err("Works once this position is more than $1.50 in profit.");
    }
    Ok(())
}

/// The "+SL" level: the default emergency stop's dollars from the entry, on the broker's ticks
/// (`order_math::level_for_amount`), or why it does not apply.
pub fn plus_sl(book: &Book, t: &AccountTrade, dollars: Dollars) -> Result<Price, String> {
    if !is_position(t) {
        return Err("Only for open positions.".into());
    }
    if t.sl > Price::ZERO {
        return Err("This position already has a stop.".into());
    }
    if t.symbol != book.symbol {
        return Err(format!("Only for {} positions.", book.symbol));
    }
    let Some(spec) = book.spec.filter(|s| s.value_per_lot > 0.0) else {
        return Err("Waiting for the symbol's details from MetaTrader 5.".into());
    };
    let buy = !t.side.starts_with("sell");
    let level = level_for_amount(buy, t.volume, t.price, dollars, Level::Stop, spec.value_per_lot, spec.tick_size);
    if let Some((bid, ask)) = book.quote {
        // The broker check's words, said of a stop not yet sent.
        check_stop_distance(buy, Level::Stop, level, bid, ask, spec.stops_level_usd).map_err(|e| e.replace(", so it was not moved.", ", so MetaTrader 5 would refuse it."))?;
    }
    Ok(level)
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

fn text(painter: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32) -> Rect {
    painter.text(pos, align, s, font, color)
}

fn small() -> FontId {
    theme::font(theme::FONT_SMALL)
}

fn nums() -> FontId {
    theme::font_numbers(theme::FONT_SMALL)
}

fn pill_at(painter: &Painter, rect: Rect, s: &str, fg: Color32, bg: Color32) {
    painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_S), bg);
    painter.text(rect.center(), Align2::CENTER_CENTER, s, theme::font_semibold(theme::FONT_SMALL), fg);
}

/// A right-pointing arrow painted as a shape (design: arrows are shapes, not glyphs).
fn arrow(painter: &Painter, at: Pos2, color: Color32) {
    let s = Stroke::new(1.2_f32, color);
    painter.line_segment([at - Vec2::new(6.0, 0.0), at + Vec2::new(5.0, 0.0)], s);
    painter.line_segment([at + Vec2::new(5.0, 0.0), at + Vec2::new(1.5, -3.5)], s);
    painter.line_segment([at + Vec2::new(5.0, 0.0), at + Vec2::new(1.5, 3.5)], s);
}

/// A widget in `rect`, enabled or greyed out.
fn put_enabled(ui: &mut egui::Ui, rect: Rect, enabled: bool, widget: impl egui::Widget) -> egui::Response {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| ui.add_enabled(enabled, widget)).inner
}

/// A hover tooltip over a drawn rect.
fn tip(ui: &egui::Ui, rect: Rect, id: impl std::hash::Hash, text: &str) {
    ui.interact(rect, ui.id().with(id), Sense::hover()).on_hover_text(text);
}

fn header(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, book: &Book, state: &mut CockpitState, now_ms: i64, out: &mut OrdersOutput) {
    let rect = ui.max_rect();
    // Tinted while closing is live, so an unlocked list is plain to see (D3.12).
    let bg = if state.close_unlocked { theme::DOWN_BG } else { theme::BG_CARD };
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_M), bg);
    let painter = ui.painter_at(rect);
    let one_line = rect.height() <= HEAD_H + 0.5;
    let (x0, y) = (rect.left() + 12.0, if one_line { rect.center().y } else { rect.top() + 20.0 });
    text(&painter, Pos2::new(x0, y), Align2::LEFT_CENTER, &count_text(book.positions.len(), book.orders.len()), theme::font_semibold(theme::FONT_BODY), theme::TEXT);
    if !book.positions.is_empty() {
        let floating: f64 = book.positions.iter().map(|t| book.profit(t)).sum();
        let color = if floating >= 0.0 { theme::UP } else { theme::DOWN };
        let r = text(&painter, Pos2::new(x0 + 150.0, y), Align2::LEFT_CENTER, &theme::fmt_signed_money(floating), theme::font_numbers(theme::FONT_BODY), color);
        if let Some(p) = of_equity(floating, book.equity) {
            let r = text(&painter, Pos2::new(x0 + 250.0, y), Align2::LEFT_CENTER, &p, nums(), theme::TEXT_MUTED);
            tip(ui, r.union(r), "float_pct", "Share of your equity right now");
        }
        let _ = r;
    }
    // The closing lock: locked each time the app starts, and again on Esc (D3.12).
    // On one line the lock follows the totals; on two it sits at the right of the first line.
    let sw_x = if one_line { x0 + 340.0 } else { rect.right() - 12.0 - 56.0 - 16.0 };
    let sw = Rect::from_center_size(Pos2::new(sw_x, y), Vec2::new(32.0, 18.0));
    out.switch = sw;
    let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(sw), |ui| widgets::switch(ui, &mut state.close_unlocked)).inner;
    resp.on_hover_text(if state.close_unlocked { "Lock closing" } else { "Unlock closing" });
    let label = if state.close_unlocked { "Live" } else { "Locked" };
    text(&painter, Pos2::new(sw.right() + 8.0, y), Align2::LEFT_CENTER, label, small(), if state.close_unlocked { theme::DOWN } else { theme::TEXT_MUTED });

    let can_close = state.close_unlocked && !snap.busy_trade;
    // One line: the three at the right; two lines: the three across the second line.
    let bulk_w = if one_line { BULK_W } else { ((rect.width() - 24.0 - 12.0) / 3.0).min(BULK_W) };
    let bulk_y = if one_line { y } else { rect.bottom() - 20.0 };
    for (i, bulk) in book.bulk().into_iter().rev().enumerate() {
        let right = rect.right() - 12.0 - i as f32 * (bulk_w + 6.0);
        let r = Rect::from_min_size(Pos2::new(right - bulk_w, bulk_y - 13.0), Vec2::new(bulk_w, 26.0));
        out.bulk.push(r);
        let running = snap.busy_trade && state.closing.as_ref().is_some_and(|(j, _)| *j == bulk.job);
        let enabled = can_close && !bulk.tickets.is_empty();
        let winners = bulk.job == CloseJob::Winners;
        let id = Id::new(("bulk_close", i));
        let (resp, confirmed) = widgets::two_step_button(ui, r, id, enabled, |armed| {
            let label = if running { "Closing\u{2026}".to_string() } else if armed { "Confirm?".into() } else { bulk.label() };
            let color = if winners { theme::UP } else { theme::DOWN };
            egui::Button::new(RichText::new(label).size(theme::FONT_SMALL).color(color)).fill(if armed { theme::BG_RAISED } else { theme::BG_BASE })
        });
        let tooltip = bulk.tooltip(state.close_unlocked);
        if widgets::two_step_is_armed(ui.data(|d| d.get_temp::<Option<f64>>(id).flatten()), ui.input(|i| i.time)) {
            let mut c = tooltip.chars();
            let lowered: String = c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect());
            resp.on_hover_text(format!("Click again to {lowered}"));
        } else {
            resp.on_hover_text(tooltip).on_disabled_hover_text(bulk.tooltip(state.close_unlocked));
        }
        if confirmed {
            state.closing = Some((bulk.job.clone(), now_ms));
            if let Err(e) = engine.close_tickets(bulk.tickets.clone(), bulk.job.clone()) {
                engine.set_notice(e, true);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn row(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, book: &Book, t: &AccountTrade, state: &mut CockpitState, focus: &mut Option<ChartFocus>, now: i64) -> Rect {
    let w = ui.available_width();
    let (rect, row_resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let f = row_figures(book, t);
    let position = is_position(t);
    let sell = t.side.starts_with("sell");
    let selected = *focus == Some(ChartFocus::Order(t.ticket));
    let held = (now - t.time_utc).max(0);
    let warn = snap.config.discipline.scalp_time_warn_secs;
    let overheld = position && warn > 0 && held >= warn && f.pl.unwrap_or(0.0) < 0.0;

    let bg = if selected { theme::BG_RAISED } else if row_resp.hovered() { theme::BG_CARD } else { theme::BG_BASE };
    let border = if overheld { theme::DOWN } else if selected { theme::GOLD } else { theme::BORDER };
    let painter = ui.painter_at(rect);
    painter.rect(rect, CornerRadius::same(theme::RADIUS_S), bg, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let side_color = if sell { theme::DOWN } else { theme::UP };
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, ROW_H)), CornerRadius::same(theme::RADIUS_S), side_color);

    let x0 = rect.left() + 14.0;
    let right = rect.right() - 12.0;
    let ys = [14.0, 36.0, 56.0, 76.0].map(|d| rect.top() + d);
    let lr = |x: f32, y: f32| Pos2::new(x, y);

    // Line 1: side, lots, kind, symbol, OVERHELD | P/L and its share of equity.
    let (fg, pill_bg) = if sell { (theme::DOWN, theme::DOWN_BG) } else { (theme::UP, theme::UP_BG) };
    pill_at(&painter, Rect::from_min_size(lr(x0, ys[0] - 9.0), Vec2::new(40.0, 18.0)), if sell { "SELL" } else { "BUY" }, fg, pill_bg);
    text(&painter, lr(x0 + 48.0, ys[0]), Align2::LEFT_CENTER, &format!("{:.2}", t.volume.get()), theme::font_numbers(theme::FONT_BODY), theme::TEXT);
    if !position {
        pill_at(&painter, Rect::from_min_size(lr(x0 + 96.0, ys[0] - 9.0), Vec2::new(76.0, 18.0)), &kind_text(&t.side), theme::TEXT_SECONDARY, theme::BG_RAISED);
    }
    if t.symbol != book.symbol {
        pill_at(&painter, Rect::from_min_size(lr(x0 + 176.0, ys[0] - 9.0), Vec2::new(72.0, 18.0)), &t.symbol, theme::TEXT_SECONDARY, theme::BG_RAISED);
    }
    if overheld {
        pill_at(&painter, Rect::from_min_size(lr(x0 + 252.0, ys[0] - 9.0), Vec2::new(80.0, 18.0)), "OVERHELD", theme::DOWN, theme::DOWN_BG);
    }
    match f.pl {
        Some(pl) => {
            text(&painter, lr(right - 64.0, ys[0]), Align2::RIGHT_CENTER, &theme::fmt_signed_money(pl), theme::font_numbers(theme::FONT_BODY), if pl >= 0.0 { theme::UP } else { theme::DOWN });
            if let Some(p) = &f.pl_pct {
                let r = text(&painter, lr(right, ys[0]), Align2::RIGHT_CENTER, p, nums(), theme::TEXT_MUTED);
                tip(ui, r, ("pl_pct", t.ticket), "Share of your equity right now");
            }
        }
        None => {
            text(&painter, lr(right - 64.0, ys[0]), Align2::RIGHT_CENTER, theme::PLACEHOLDER, theme::font_numbers(theme::FONT_BODY), theme::TEXT_MUTED);
        }
    }

    // Line 2: entry -> target, if stopped, if hit, the way to the target.
    text(&painter, lr(x0, ys[1]), Align2::LEFT_CENTER, if position { "Entry" } else { "Waits at" }, small(), theme::TEXT_MUTED);
    text(&painter, lr(x0 + 54.0, ys[1]), Align2::LEFT_CENTER, &theme::fmt_level(t.price.get()), nums(), theme::TEXT);
    arrow(&painter, lr(x0 + 136.0, ys[1]), theme::TEXT_MUTED);
    text(&painter, lr(x0 + 150.0, ys[1]), Align2::LEFT_CENTER, "Target", small(), theme::TEXT_MUTED);
    let target = if t.tp > Price::ZERO { theme::fmt_level(t.tp.get()) } else { "None".into() };
    text(&painter, lr(x0 + 196.0, ys[1]), Align2::LEFT_CENTER, &target, nums(), theme::TEXT);
    text(&painter, lr(x0 + 290.0, ys[1]), Align2::LEFT_CENTER, "If stopped", small(), theme::TEXT_MUTED);
    let (stopped, color, why) = match f.if_stopped {
        IfStopped::Loss(r) => (theme::fmt_signed_money(r), theme::DOWN, "Estimated loss if the stop triggers. A fast market can fill it a little worse."),
        IfStopped::Locks(r) => (theme::fmt_signed_money(r), theme::UP, "This stop is past the entry, so it locks in a profit."),
        IfStopped::NoStop => ("No stop".into(), theme::WARNING, "No stop is set, so the loss has no limit."),
        IfStopped::Unknown => (theme::PLACEHOLDER.into(), theme::TEXT_MUTED, "MetaTrader 5 sent no figure for this stop."),
    };
    let r = text(&painter, lr(x0 + 356.0, ys[1]), Align2::LEFT_CENTER, &stopped, nums(), color);
    tip(ui, r, ("stopped", t.ticket), why);
    text(&painter, lr(x0 + 450.0, ys[1]), Align2::LEFT_CENTER, "If hit", small(), theme::TEXT_MUTED);
    let hit = f.if_hit.map_or_else(|| theme::PLACEHOLDER.into(), theme::fmt_signed_money);
    text(&painter, lr(x0 + 486.0, ys[1]), Align2::LEFT_CENTER, &hit, nums(), if f.if_hit.is_some() { theme::UP } else { theme::TEXT_MUTED });
    if let Some(reach) = f.reach {
        let bar = Rect::from_min_max(lr(x0 + 580.0, ys[1] - 3.0), lr(right - 44.0, ys[1] + 3.0));
        if bar.width() > 20.0 {
            painter.rect_filled(bar, CornerRadius::same(3), theme::BG_RAISED);
            painter.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * reach as f32, bar.height())), CornerRadius::same(3), theme::UP);
        }
        text(&painter, lr(right, ys[1]), Align2::RIGHT_CENTER, &format!("{:.0}%", reach * 100.0), nums(), theme::TEXT_MUTED);
    }

    // Line 3: the facts (positions with a live price; "-" where a figure is not known).
    let ph = || theme::PLACEHOLDER.to_string();
    let facts: [(&str, f32, String, Color32); 5] = [
        ("Closes at", 0.0, f.closes_at.map_or_else(ph, |(p, s)| format!("{} {s}", theme::fmt_level(p))), theme::TEXT),
        ("To target", 170.0, f.to_target.map_or_else(ph, Distance::text), if f.to_target == Some(Distance::Reached) { theme::UP } else { theme::TEXT }),
        (
            "To stop",
            300.0,
            f.to_stop.map_or_else(ph, Distance::text),
            match f.to_stop {
                Some(Distance::Reached) => theme::DOWN,
                Some(Distance::Away(d)) if d <= 1.0 => theme::DOWN,
                _ => theme::TEXT,
            },
        ),
        ("Per $1", 430.0, f.per_dollar.map_or_else(ph, theme::fmt_money), theme::TEXT),
        ("Spread cost", 548.0, f.spread_cost.map_or_else(ph, theme::fmt_money), theme::TEXT),
    ];
    for (label, dx, value, color) in facts {
        let r = text(&painter, lr(x0 + dx, ys[2]), Align2::LEFT_CENTER, label, small(), theme::TEXT_MUTED);
        text(&painter, lr(r.right() + 6.0, ys[2]), Align2::LEFT_CENTER, &value, nums(), color);
    }

    // Line 4: the buttons (right), then the foot in the room left of them.
    let ticket = t.ticket;
    let close_r = Rect::from_min_size(lr(right - 72.0, ys[3] - BUTTON_H / 2.0), Vec2::new(72.0, BUTTON_H));
    let sl_r = close_r.translate(Vec2::new(-(84.0 + 6.0), 0.0)).with_min_x(close_r.left() - 90.0);
    let sl_r = Rect::from_min_size(sl_r.min, Vec2::new(84.0, BUTTON_H));
    let be_r = Rect::from_min_size(lr(sl_r.left() - 6.0 - 104.0, sl_r.top()), Vec2::new(104.0, BUTTON_H));

    let be = stop_to_entry(t, f.pl);
    // Both stay in place and look disabled when they do not apply; the tooltip says why.
    let resp = put_enabled(ui, be_r, be.is_ok(), egui::Button::new(RichText::new("Stop to entry").size(theme::FONT_SMALL)));
    let resp = match be {
        Ok(()) => resp.on_hover_text("Moves the stop just past your entry price (0.05 on the winning side)."),
        Err(why) => resp.on_disabled_hover_text(why),
    };
    if be.is_ok() && resp.clicked() {
        if let Err(e) = engine.move_to_breakeven(ticket, t.price, t.side.clone()) {
            engine.set_notice(e, true);
        }
    }

    let dollars = snap.config.discipline.default_emergency_sl;
    let plus = plus_sl(book, t, dollars);
    let label = format!("+SL \u{2212}${:.0}", dollars.get());
    let resp = put_enabled(ui, sl_r, plus.is_ok(), egui::Button::new(RichText::new(label).size(theme::FONT_SMALL)));
    let resp = match &plus {
        Ok(level) => resp.on_hover_text(plus_sl_tooltip(book, t, *level)),
        Err(why) => resp.on_disabled_hover_text(why.as_str()),
    };
    if let (Ok(level), true) = (&plus, resp.clicked()) {
        if let Err(e) = engine.set_positions_sltp(vec![ticket], Some(*level), None) {
            engine.set_notice(e, true);
        }
    }

    let job = CloseJob::One { ticket, title: side_title(&t.side, t.volume.get()), pending: !position };
    let busy_here = snap.busy_trade && state.closing.as_ref().is_some_and(|(j, _)| *j == job);
    let can_close = state.close_unlocked && !snap.busy_trade;
    let (resp, confirmed) = widgets::two_step_button(ui, close_r, Id::new(("close_row", ticket)), can_close, |armed| {
        let label = if busy_here { "\u{2026}" } else if armed { "Confirm?" } else if position { "Close" } else { "Cancel" };
        egui::Button::new(RichText::new(label).size(theme::FONT_SMALL).color(theme::DOWN))
    });
    resp.on_disabled_hover_text(if state.close_unlocked { "Busy with another order." } else { "Unlock the list to close orders" });
    if confirmed {
        state.closing = Some((job.clone(), now * 1000));
        if let Err(e) = engine.close_tickets(vec![ticket], job) {
            engine.set_notice(e, true);
        }
    }

    // The foot: who placed it, when, how long ago, the stop and the swap.
    let foot = painter.with_clip_rect(Rect::from_min_max(lr(x0, ys[3] - 10.0), lr(be_r.left() - 8.0, ys[3] + 10.0)).intersect(rect));
    let src_color = match t.source.as_str() {
        "aurum" | "app" => theme::EMA20,
        "ea" => theme::GOLD,
        _ => theme::TEXT_SECONDARY,
    };
    let mut x = x0;
    if !t.source_name.is_empty() {
        let r = text(&foot, lr(x, ys[3]), Align2::LEFT_CENTER, &t.source_name, theme::font_semibold(theme::FONT_SMALL), src_color);
        tip(ui, r, ("source", ticket), &source_title(&t.source, t.magic));
        x = r.right();
    }
    if t.time_utc > 0 {
        let local = t.time_utc + snap.config.timezone_offset_mins as i64 * 60;
        let clock = format!("{:02}:{:02}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60);
        let sep = if t.source_name.is_empty() { "" } else { " \u{b7} " };
        let r = text(&foot, lr(x, ys[3]), Align2::LEFT_CENTER, &format!("{sep}{clock} \u{b7} "), small(), theme::TEXT_MUTED);
        // Aurum's scalping cue: the age turns amber after two minutes, red when overheld.
        let age_color = if overheld { theme::DOWN } else if position && held >= 120 { theme::WARNING } else { theme::TEXT_MUTED };
        let r = text(&foot, lr(r.right(), ys[3]), Align2::LEFT_CENTER, &theme::fmt_age(held), small(), age_color);
        x = r.right();
    }
    let mut rest = format!(" \u{b7} {}", if t.sl > Price::ZERO { format!("Stop {}", theme::fmt_level(t.sl.get())) } else { "No stop".into() });
    if t.swap != 0.0 {
        rest.push_str(&format!(" \u{b7} Swap {}", theme::fmt_signed_money(t.swap)));
    }
    text(&foot, lr(x, ys[3]), Align2::LEFT_CENTER, &rest, small(), theme::TEXT_MUTED);

    if row_resp.on_hover_text("Show this order on the chart").clicked() {
        ChartFocus::toggle(focus, ChartFocus::Order(ticket));
    }
    close_r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};
    use crate::ui::chart::overlays::order_lines::tests::trade;

    const NOW: i64 = 1_796_817_600;

    fn snap_with(positions: Vec<AccountTrade>, orders: Vec<AccountTrade>) -> LiveSnapshot {
        let mut snap = demo::snapshot(DemoState::Normal, NOW);
        let desk = snap.desk.as_mut().unwrap();
        desk.positions = positions;
        desk.orders = orders;
        snap
    }

    fn pos(ticket: i64, side: &str, vol: f64, entry: f64, sl: f64, tp: f64) -> AccountTrade {
        let mut t = trade(ticket, side, if side.contains(' ') { "order" } else { "position" }, vol, entry, sl, tp);
        t.symbol = demo::snapshot(DemoState::Normal, NOW).desk.unwrap().symbol;
        t
    }

    #[test]
    fn the_header_counts_and_the_bulk_closes_use_the_old_texts() {
        assert_eq!(count_text(3, 0), "3 open");
        assert_eq!(count_text(3, 2), "3 open \u{b7} 2 waiting");
        // The demo quote is 3,773.46 / 3,773.60. A buy from 3,770 is up 3.46 x 0.05 x 100 =
        // $17.30; a sell from 3,770 is down 3.60 x 0.10 x 100 = $36.00.
        let snap = snap_with(
            vec![pos(1, "buy", 0.05, 3770.0, 0.0, 0.0), pos(2, "sell", 0.10, 3770.0, 0.0, 0.0)],
            vec![pos(3, "buy limit", 0.05, 3760.0, 0.0, 0.0)],
        );
        let book = Book::new(&snap);
        let [losers, winners, all] = book.bulk();
        assert_eq!((losers.tickets.clone(), winners.tickets.clone(), all.tickets.clone()), (vec![2], vec![1], vec![1, 2, 3]));
        assert_eq!((losers.label(), winners.label(), all.label()), ("Close losers 1".into(), "Close winners 1".into(), "Close all 3".into()));
        assert_eq!(losers.tooltip(true), "Close 1 losing position at \u{2212}$36.00");
        assert_eq!(all.tooltip(true), "Close all 3 at \u{2212}$18.70");
        assert_eq!(all.tooltip(false), "Unlock the list to close orders");
        let empty_snap = snap_with(vec![], vec![]);
        let empty = Book::new(&empty_snap);
        let [l, _, a] = empty.bulk();
        assert_eq!((l.tooltip(true), a.tooltip(true)), ("No losing positions".into(), "Nothing to close".into()));
    }

    #[test]
    fn row_figures_follow_the_old_rows() {
        // A buy 0.05 from 3,770.00, target 3,775.20 (+$26.00), stop 3,763.20 (−$34.00); bid 3,773.46.
        let mut t = pos(1, "buy", 0.05, 3770.0, 3763.2, 3775.2);
        (t.potential, t.risk) = (Some(26.0), Some(-34.0));
        let snap = snap_with(vec![t.clone()], vec![]);
        let book = Book::new(&snap);
        let f = row_figures(&book, &t);
        assert_eq!(f.pl, Some(17.3));
        assert_eq!(f.if_stopped, IfStopped::Loss(-34.0));
        assert_eq!(f.if_hit, Some(26.0));
        // 17.30 of 26.00 = 0.665.
        assert!((f.reach.unwrap() - 17.3 / 26.0).abs() < 1e-9);
        assert_eq!(f.closes_at, Some((3773.46, "bid")));
        // To target 3,775.20 − 3,773.46 = $1.74; to stop 3,773.46 − 3,763.20 = $10.26.
        assert_eq!((f.to_target, f.to_stop), (Some(Distance::Away(1.74)), Some(Distance::Away(10.26))));
        // Per $1: 0.05 x 100 = $5.00; spread cost 0.14 x 5 = $0.70.
        assert_eq!(f.per_dollar, Some(5.0));
        assert!((f.spread_cost.unwrap() - 0.7).abs() < 1e-9);

        // A sell whose stop is past the entry locks a profit; its target is behind the price.
        let mut s = pos(2, "sell", 0.10, 3780.0, 3778.0, 3775.0);
        (s.potential, s.risk) = (Some(50.0), Some(20.0));
        let f = row_figures(&Book::new(&snap_with(vec![s.clone()], vec![])), &s);
        assert_eq!(f.if_stopped, IfStopped::Locks(20.0));
        assert_eq!((f.closes_at, f.to_target), (Some((3773.6, "ask")), Some(Distance::Reached)));
        assert_eq!(f.reach, Some(1.0), "clamped at 100%");
        assert_eq!(Distance::Reached.text(), "reached");

        // No stop; a pending order has no P/L and no live facts.
        let naked = pos(3, "buy", 0.05, 3770.0, 0.0, 0.0);
        assert_eq!(row_figures(&book, &naked).if_stopped, IfStopped::NoStop);
        let order = pos(4, "buy limit", 0.05, 3760.0, 0.0, 0.0);
        let f = row_figures(&book, &order);
        assert_eq!((f.pl, f.closes_at, f.to_target, f.reach), (None, None, None, None));
        assert_eq!(kind_text("buy limit"), "Limit");
        assert_eq!(kind_text("sell stop limit"), "Stop Limit");
        assert_eq!(kind_text("buy"), "Waiting");
        assert_eq!(side_title("sell stop limit", 0.1), "Sell Stop Limit 0.10");
    }

    #[test]
    fn stop_to_entry_and_plus_sl_say_when_they_do_not_apply() {
        let buy = pos(1, "buy", 0.05, 3770.0, 0.0, 0.0);
        assert_eq!(stop_to_entry(&buy, Some(1.5)), Err("Works once this position is more than $1.50 in profit."));
        assert_eq!(stop_to_entry(&buy, Some(1.51)), Ok(()));
        // A stop that already sits at entry + 0.05 or beyond is never loosened.
        let locked = pos(2, "buy", 0.05, 3770.0, 3770.05, 0.0);
        assert_eq!(stop_to_entry(&locked, Some(20.0)), Err("The stop is already at or past your entry."));
        let sell_locked = pos(3, "sell", 0.05, 3780.0, 3779.0, 0.0);
        assert_eq!(stop_to_entry(&sell_locked, Some(20.0)), Err("The stop is already at or past your entry."));
        let order = pos(4, "buy limit", 0.05, 3760.0, 0.0, 0.0);
        assert_eq!(stop_to_entry(&order, Some(20.0)), Err("Only for open positions."));

        // +SL −$35 on a buy of 0.05 from 3,775.00: 35 / (0.05 x 100) = 7.00 -> 3,768.00, on the
        // broker's tick; the bid 3,773.46 is above it, so the broker would take it.
        let snap = snap_with(vec![], vec![]);
        let book = Book::new(&snap);
        let fresh = pos(5, "buy", 0.05, 3775.0, 0.0, 0.0);
        assert_eq!(plus_sl(&book, &fresh, Dollars::new(35.0)), Ok(Price::new(3768.0)));
        assert_eq!(plus_sl(&book, &locked, Dollars::new(35.0)), Err("This position already has a stop.".into()));
        assert_eq!(plus_sl(&book, &order, Dollars::new(35.0)), Err("Only for open positions.".into()));
        // A buy from 3,782.00 is already $42.70 down (8.54 x 5): its −$35 stop, 3,775.00, would
        // sit above the bid 3,773.46.
        let deep = pos(6, "buy", 0.05, 3782.0, 0.0, 0.0);
        assert_eq!(plus_sl(&book, &deep, Dollars::new(35.0)), Err("That stop is on the wrong side of the price, so MetaTrader 5 would refuse it.".into()));
        // The tooltip prices the snapped level, not the setting: a sell of 0.03 from 3,779.85
        // moves 35 / 3 = 11.667 to 3,791.516..., which the 0.01 tick makes 3,791.52, and that
        // stop loses 11.67 x 3 = $35.01.
        let sell = pos(7, "sell", 0.03, 3779.85, 0.0, 0.0);
        let level = plus_sl(&book, &sell, Dollars::new(35.0)).unwrap();
        assert_eq!(level, Price::new(3791.52));
        assert_eq!(plus_sl_tooltip(&book, &sell, level), "Sets a stop at 3,791.520: \u{2212}$35.01 if it is hit.");
        let mut other = fresh.clone();
        other.symbol = "EURUSD".into();
        assert!(plus_sl(&book, &other, Dollars::new(35.0)).unwrap_err().starts_with("Only for "));
    }

    #[test]
    fn close_sends_nothing_while_closing_is_locked() {
        use crate::ui::test_support::Harness;
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, NOW), demo::candle_store(NOW));
        let snap = engine.state.read().clone();
        let first = snap.desk.as_ref().unwrap().positions[0].ticket;
        for unlocked in [false, true] {
            let mut state = CockpitState { close_unlocked: unlocked, ..CockpitState::default() };
            let mut focus = None;
            let mut h = Harness::new(Vec2::new(1100.0, 420.0));
            let at = |state: &mut CockpitState, focus: &mut Option<ChartFocus>, ui: &mut egui::Ui| {
                // A new frame's slot record, as the shell starts every frame.
                widgets::SlotRegistry::begin_frame(ui.ctx());
                let out = render(ui, &engine, &snap, state, focus, NOW);
                out.close.iter().find(|(t, _)| *t == first).unwrap().1.center()
            };
            // Two clicks on Close, half a second apart (past the double-click guard).
            h.click_after(|ui| at(&mut state, &mut focus, ui));
            if unlocked {
                // One click, so a leak to the row would show (two would toggle it back off). A
                // locked (disabled) button lets clicks through, so only the enabled one is asked.
                assert_eq!(focus, None, "a click on an enabled Close never selects the row");
            }
            for _ in 0..30 {
                h.frame(|ui| {
                    at(&mut state, &mut focus, ui);
                });
            }
            h.click_after(|ui| at(&mut state, &mut focus, ui));
            let fired = state.closing.as_ref().map(|(j, _)| j.clone());
            if unlocked {
                assert!(matches!(fired, Some(CloseJob::One { ticket, .. }) if ticket == first), "unlocked: the second click closes");
            } else {
                assert_eq!(fired, None, "locked: nothing is sent");
            }
        }
    }

    /// At the smallest window the app allows (1100 px wide, the panel at its widest 480), the
    /// closing lock is never under a bulk button, everything stays in the header, and the list
    /// never reaches past what is visible, even at the dock's 160 px minimum.
    #[test]
    fn the_header_and_the_list_fit_the_smallest_dock() {
        use crate::ui::test_support::Harness;
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, NOW), demo::candle_store(NOW));
        let snap = engine.state.read().clone();
        // Dock widths: the narrowest (1100 - 480 - margins) and the default window's.
        for (w, h) in [(600.0, 108.0), (600.0, 400.0), (1120.0, 108.0), (1120.0, 400.0)] {
            let mut state = CockpitState::default();
            let mut focus = None;
            let mut out = OrdersOutput::default();
            let mut h = Harness::new(Vec2::new(w + 16.0, h + 16.0));
            h.frame(|ui| {
                widgets::SlotRegistry::begin_frame(ui.ctx());
                out = render(ui, &engine, &snap, &mut state, &mut focus, NOW);
            });
            let screen = h.ctx.screen_rect();
            for b in &out.bulk {
                assert!(!b.intersects(out.switch.expand(8.0)), "width {w}: a bulk button covers the closing lock");
                assert!(out.head.contains_rect(*b), "width {w}: a bulk button leaves the header");
            }
            assert!(out.head.contains_rect(out.switch), "width {w}: the lock leaves the header");
            assert!(out.list.bottom() <= screen.bottom() + 0.5, "width {w}: the list runs {} px past the dock", out.list.bottom() - screen.bottom());
        }
    }
}

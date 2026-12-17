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
use egui::{Align2, Color32, CornerRadius, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// The header on one line, when the dock is at least `HEAD_ONE_LINE_W` wide.
pub const HEAD_H: f32 = 48.0;
/// The header on two lines (the bulk closes under the rest) on a narrower dock. Its height
/// follows the window's width, never the data.
pub const HEAD_TWO_LINES_H: f32 = 84.0;
const HEAD_ONE_LINE_W: f32 = 880.0;
pub const ROW_H: f32 = 86.0;
const ROW_GAP: f32 = 8.0;
/// A track at least this wide keeps each label on one line.
const TRACK_ONE_LINE_W: f32 = 420.0;
const BULK_W: f32 = 132.0;
const BUTTON_H: f32 = 24.0;
/// The row's Close button: as tall as the two rows of actions beside it.
const CLOSE_H: f32 = 2.0 * BUTTON_H + 6.0;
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

    /// "Close Losers 2" / "Close Winners 1" / "Close All 5".

    pub fn label(&self) -> String {
        let n = self.tickets.len();
        match self.job {
            CloseJob::Losers => format!("Close Losers {n}"),
            CloseJob::Winners => format!("Close Winners {n}"),
            _ => format!("Close All {n}"),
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

/// The stop-to-entry button's word (Title Case on the controls).
pub const BREAKEVEN: &str = "Breakeven";

/// "Add Stop −$35": sets the default emergency stop on a position that has none.
pub fn plus_sl_label(dollars: Dollars) -> String {
    format!("Add Stop \u{2212}${:.0}", dollars.get())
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

/// Where a row's markers sit on its track (the Path dock), each 0-1 from the losing end (left)
/// to the winning end (right). The track spans every level the order has; a missing stop or
/// target leaves a quarter of the span as room at that end, where "No stop" / "No target" is
/// written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub stop: Option<f64>,
    pub entry: f64,
    /// Where it closes now; none for a pending order or without a live price.
    pub now: Option<f64>,
    pub target: Option<f64>,
    /// Now is at or past the entry on the winning side (the stretch between them is green).
    pub gain: bool,
}

pub fn track(t: &AccountTrade, f: &RowFigures) -> Track {
    // Prices as "how far toward winning": a sell wins as the price falls.
    let sell = t.side.starts_with("sell");
    let u = |p: f64| if sell { -p } else { p };
    let entry = u(t.price.get());
    let now = f.closes_at.map(|(p, _)| u(p));
    let stop = (t.sl > Price::ZERO).then(|| u(t.sl.get()));
    let target = (t.tp > Price::ZERO).then(|| u(t.tp.get()));
    let points = [Some(entry), now, stop, target];
    let lo = points.iter().flatten().copied().fold(entry, f64::min);
    let hi = points.iter().flatten().copied().fold(entry, f64::max);
    let span = hi - lo;
    let (lo, hi) = if span < 1e-9 {
        (entry - 1.0, entry + 1.0)
    } else {
        // Without a stop the losing end is the lower of now and the entry (Mulla, 2026-12-12);
        // without a target, a quarter of room at the winning end.
        (lo, if target.is_none() { hi + span / 4.0 } else { hi })
    };
    let at = |v: f64| ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    Track { stop: stop.map(at), entry: at(entry), now: now.map(at), target: target.map(at), gain: now.is_some_and(|n| n >= entry) }
}

/// The room between two labels on a track.
const LABEL_GAP: f32 = 16.0;

/// Lays out the labels on one side of a track `width` wide: each `(tick, w)` is a marker's x
/// and its label's width, sorted by x. A label is centred on its tick, kept inside the track,
/// and pushed aside from its neighbour; `None` when they cannot all fit apart.
pub fn label_lefts(labels: &[(f32, f32)], width: f32) -> Option<Vec<f32>> {
    if labels.iter().any(|(_, w)| *w > width) {
        return None;
    }
    let mut left: Vec<f32> = labels.iter().map(|(x, w)| (x - w / 2.0).clamp(0.0, width - w)).collect();
    // Neighbours that overlap part at the midpoint between their ticks.
    for i in 1..labels.len() {
        let ((xa, wa), (xb, _)) = (labels[i - 1], labels[i]);
        if left[i] < left[i - 1] + wa + LABEL_GAP {
            let mid = (xa + xb) / 2.0;
            left[i - 1] = left[i - 1].min(mid - LABEL_GAP / 2.0 - wa);
            left[i] = left[i].max(mid + LABEL_GAP / 2.0);
        }
    }
    // Then inside the track: from the left edge rightwards, and from the right edge back.
    for i in 0..labels.len() {
        let floor = if i == 0 { 0.0 } else { left[i - 1] + labels[i - 1].1 + LABEL_GAP };
        left[i] = left[i].max(floor);
    }
    for i in (0..labels.len()).rev() {
        let ceil = if i + 1 == labels.len() { width - labels[i].1 } else { left[i + 1] - LABEL_GAP - labels[i].1 };
        left[i] = left[i].min(ceil);
    }
    left.first().is_none_or(|l| *l >= -0.01).then_some(left)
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

/// A widget in `rect`, enabled or greyed out.
fn put_enabled(ui: &mut egui::Ui, rect: Rect, enabled: bool, widget: impl egui::Widget) -> egui::Response {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| ui.add_enabled(enabled, widget)).inner
}

/// A hover tooltip over a drawn rect.
fn tip(ui: &egui::Ui, rect: Rect, id: impl std::hash::Hash, text: &str) {
    ui.interact(rect, ui.id().with(id), Sense::hover()).on_hover_text(text);
}

/// A dashed outline: the mark of a control that cannot act now.
fn dashed_outline(painter: &Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(0.5);
    let points = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    crate::ui::chart::overlays::draw::dashed_polyline(painter, &points, 4.0, 3.0, Stroke::new(1.0_f32, color));
}

/// The small icons painted on the row buttons (shapes, never font glyphs).
#[derive(Clone, Copy)]
enum Icon {
    Plus,
}

/// The room left of a button's words for its icon.
const ICON_ROOM: f32 = 16.0;

/// An outlined button, Accented: its colour on the outline and the words, a light wash while
/// armed, and no outline while it cannot act (`decorate` dashes it).
fn outline_button<'a>(label: &str, color: Color32, enabled: bool, armed: bool, icon: bool) -> egui::Button<'a> {
    let mut job = egui::text::LayoutJob::default();
    job.append(label, if icon { ICON_ROOM } else { 0.0 }, egui::TextFormat::simple(theme::font(theme::FONT_SMALL), color));
    egui::Button::new(job)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .fill(if armed { faded(color, 0.16) } else { Color32::TRANSPARENT })
        .stroke(if enabled { Stroke::new(1.0_f32, color) } else { Stroke::NONE })
        .corner_radius(CornerRadius::same(theme::RADIUS_S))
}

/// After an outlined button is drawn: its icon in the room left of the (centred) words, and a
/// dashed outline while it cannot act.
fn decorate(painter: &Painter, rect: Rect, label: &str, color: Color32, enabled: bool, icon: Option<Icon>) {
    if !enabled {
        dashed_outline(painter, rect, faded(color, 0.4));
    }
    let Some(icon) = icon else { return };
    let w = painter.layout_no_wrap(label.to_string(), theme::font(theme::FONT_SMALL), color).size().x + ICON_ROOM;
    let c = Pos2::new(rect.center().x - w / 2.0 + 6.0, rect.center().y);
    let s = Stroke::new(1.5_f32, if enabled { color } else { faded(color, 0.45) });
    let v = Vec2::new;
    let lines: [[Vec2; 2]; 2] = match icon {
        Icon::Plus => [[v(-4.0, 0.0), v(4.0, 0.0)], [v(0.0, -4.0), v(0.0, 4.0)]],
    };
    for [p, q] in lines {
        painter.line_segment([c + p, c + q], s);
    }
}

/// The row's Close: a solid red button with white words (Mulla's pick "B", 2026-12-12), brighter
/// while it asks to confirm, and plain with a dashed outline while closing is locked.
fn solid_close<'a>(label: &str, enabled: bool, armed: bool) -> egui::Button<'a> {
    let mut job = egui::text::LayoutJob::default();
    let color = if enabled { Color32::WHITE } else { faded(theme::DOWN, 0.55) };
    job.append(label, ICON_ROOM, egui::TextFormat::simple(theme::font_semibold(theme::FONT_BODY), color));
    let fill = match (enabled, armed) {
        (false, _) => Color32::TRANSPARENT,
        (true, false) => Color32::from_rgb(0xc9, 0x43, 0x4f),
        (true, true) => Color32::from_rgb(0xe2, 0x52, 0x5e),
    };
    egui::Button::new(job).wrap_mode(egui::TextWrapMode::Truncate).fill(fill).stroke(Stroke::NONE).corner_radius(CornerRadius::same(theme::RADIUS_M))
}

/// The cross before the Close button's words, and its dashed outline while it cannot act.
fn close_marks(painter: &Painter, rect: Rect, label: &str, enabled: bool, cross: bool) {
    if !enabled {
        dashed_outline(painter, rect, faded(theme::DOWN, 0.4));
    }
    if !cross {
        return;
    }
    let w = painter.layout_no_wrap(label.to_string(), theme::font_semibold(theme::FONT_BODY), Color32::WHITE).size().x + ICON_ROOM;
    let c = Pos2::new(rect.center().x - w / 2.0 + 6.0, rect.center().y);
    let s = Stroke::new(1.8_f32, if enabled { Color32::WHITE } else { faded(theme::DOWN, 0.45) });
    painter.line_segment([c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)], s);
    painter.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], s);
}

/// A child of `ui` over `rect` whose widgets centre their words and never move `ui`'s cursor.
fn centred_child(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)))
}

/// A colour at a share of its strength, for tinted borders.
fn faded(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha)
}

/// One run of text in a label: its words, font and colour.
struct Seg {
    text: String,
    font: FontId,
    color: Color32,
}

fn seg(text: impl Into<String>, font: FontId, color: Color32) -> Seg {
    Seg { text: text.into(), font, color }
}

/// The runs as one galley on one line.
fn galley(painter: &Painter, segs: &[Seg]) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    for s in segs {
        job.append(&s.text, 0.0, egui::TextFormat::simple(s.font.clone(), s.color));
    }
    painter.layout_job(job)
}

/// The fixed cells of the header's chips (sized for their widest realistic value).
fn header(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, book: &Book, state: &mut CockpitState, now_ms: i64, out: &mut OrdersOutput) {
    let rect = ui.max_rect();
    // Tinted while closing is live, so an unlocked list is plain to see (D3.12).
    let bg = if state.close_unlocked { theme::DOWN_BG } else { theme::BG_CARD };
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_M), bg);
    let painter = ui.painter_at(rect);
    let one_line = rect.height() <= HEAD_H + 0.5;
    let y = if one_line { rect.center().y } else { rect.top() + 22.0 };

    // The closing lock at the far right (Mulla, 2026-12-12): locked each time the app starts,
    // and again on Esc (D3.12).
    let label_w = 44.0;
    let sw = Rect::from_center_size(Pos2::new(rect.right() - 12.0 - label_w - 8.0 - 16.0, y), Vec2::new(32.0, 18.0));
    out.switch = sw;
    let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(sw), |ui| widgets::switch(ui, &mut state.close_unlocked)).inner;
    resp.on_hover_text(if state.close_unlocked { "Lock closing" } else { "Unlock closing" });
    let label = if state.close_unlocked { "Live" } else { "Locked" };
    text(&painter, Pos2::new(sw.right() + 8.0, y), Align2::LEFT_CENTER, label, small(), if state.close_unlocked { theme::DOWN } else { theme::TEXT_MUTED });

    let can_close = state.close_unlocked && !snap.busy_trade;
    // One line: the three just left of the lock; two lines: the three across the second line.
    let bulk_w = if one_line { BULK_W } else { ((rect.width() - 24.0 - 12.0) / 3.0).min(BULK_W) };
    let bulk_y = if one_line { y } else { rect.bottom() - 22.0 };
    let bulk_right = if one_line { sw.left() - 20.0 } else { rect.right() - 12.0 };
    let mut bulk_left = bulk_right;
    for (i, bulk) in book.bulk().into_iter().rev().enumerate() {
        let right = bulk_right - i as f32 * (bulk_w + 6.0);
        let r = Rect::from_min_size(Pos2::new(right - bulk_w, bulk_y - 13.0), Vec2::new(bulk_w, 26.0));
        bulk_left = r.left();
        out.bulk.push(r);
        let running = snap.busy_trade && state.closing.as_ref().is_some_and(|(j, _)| *j == bulk.job);
        let enabled = can_close && !bulk.tickets.is_empty();
        let winners = bulk.job == CloseJob::Winners;
        let id = Id::new(("bulk_close", i));
        let color = if winners { theme::UP } else { theme::DOWN };
        let mut bulk_ui = centred_child(ui, r);
        let (resp, confirmed) = widgets::two_step_button(&mut bulk_ui, r, id, enabled, |armed| {
            let label = if running { "Closing\u{2026}".to_string() } else if armed { "Confirm?".into() } else { bulk.label() };
            outline_button(&label, color, enabled, armed, false)
        });
        decorate(&painter, r, "", color, enabled, None);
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

    // In the middle (Mulla's pick "Header 1"): "3 open · 2 waiting", a hairline, and the floating
    // total large with its share of equity. Centred on the header while it clears the buttons.
    let (open, waiting) = (book.positions.len(), book.orders.len());
    let count = |n: usize| seg(n.to_string(), theme::font_semibold(theme::FONT_BODY + 1.0), if n > 0 { theme::TEXT } else { theme::TEXT_MUTED });
    let words = |w: &str| seg(w.to_string(), theme::font(theme::FONT_BODY), theme::TEXT_SECONDARY);
    let counts = galley(&painter, &[count(open), words(" open  \u{b7}  "), count(waiting), words(" waiting")]);
    let floating: Option<f64> = (!book.positions.is_empty()).then(|| book.positions.iter().map(|t| book.profit(t)).sum());
    let fcolor = match floating {
        Some(f) if f >= 0.0 => theme::UP,
        Some(_) => theme::DOWN,
        None => theme::TEXT_MUTED,
    };
    let mut fsegs = vec![seg(floating.map_or_else(|| theme::PLACEHOLDER.to_string(), theme::fmt_signed_money), theme::font_numbers(theme::FONT_TITLE + 4.0), fcolor)];
    if let Some(p) = floating.and_then(|f| of_equity(f, book.equity)) {
        fsegs.push(seg(format!("  {p}"), nums(), fcolor));
    }
    let float_g = galley(&painter, &fsegs);
    let total = counts.size().x + 29.0 + float_g.size().x;
    let limit = if one_line { bulk_left } else { sw.left() } - 16.0;
    let cx = rect.center().x.min(limit - total / 2.0).max(rect.left() + 12.0 + total / 2.0);
    let x = cx - total / 2.0;
    let cr = Rect::from_min_size(Pos2::new(x, y - counts.size().y / 2.0), counts.size());
    painter.galley(cr.min, counts, theme::TEXT);
    tip(ui, cr, "counts", &count_text(open, waiting));
    let hx = cr.right() + 14.0;
    painter.vline(hx, y - 11.0..=y + 11.0, Stroke::new(1.0_f32, theme::BORDER_POPOVER));
    let fr = Rect::from_min_size(Pos2::new(hx + 15.0, y - float_g.size().y / 2.0), float_g.size());
    painter.galley(fr.min, float_g, fcolor);
    if floating.is_some() {
        tip(ui, fr, "float_pct", "Floating P/L, and its share of your equity right now");
    }
}

/// The facts' two columns in a right block `w` wide: the first ("To target", "To stop") and the
/// second ("Per $1 \u{b7} spread", "Swap"), 14 px apart.
pub fn fact_columns(w: f32) -> (f32, f32) {
    let room = w - 14.0;
    (room * 0.38, room * 0.62)
}

/// The details block at a row's left (the facts, who and when), the block at its right (side,
/// profit, the two actions and Close) and the gaps around the track between them (Mulla's
/// layout, 2026-12-12: what is checked sits beside Close). They grow with the dock's width,
/// each between a floor and a ceiling, never with data; below a 900 px dock the details give
/// their room to the track (their figures are on hover).
pub fn row_columns(w: f32) -> (f32, f32, f32) {
    let details = if w < 900.0 { 0.0 } else { (w * 0.2).clamp(296.0, 320.0) };
    (details, (w * 0.3).clamp(380.0, 500.0), (w * 0.03).clamp(16.0, 36.0))
}

/// The right block's parts in a block `w` wide: the side and profit, the two actions, and Close,
/// 8 px apart.
pub fn action_columns(w: f32) -> (f32, f32, f32) {
    let close = 84.0;
    let actions = ((w - close - 16.0) * 0.46).clamp(130.0, 180.0);
    (w - close - actions - 16.0, actions, close)
}

/// A marker on a row's track and its label: one line of runs, or two (the level, then what it
/// makes) when the track is narrow; `short` is the same without the key word.
struct Mark {
    at: f64,
    color: Color32,
    above: bool,
    full: Vec<Vec<Seg>>,
    short: Vec<Vec<Seg>>,
    tip: Option<String>,
}

/// Draws the labels of one side of the track; `y` is the first line's centre.
fn paint_labels(ui: &egui::Ui, painter: &Painter, bar: Rect, marks: &[&Mark], y: f32, line_h: f32, ticket: i64) {
    let width = bar.width();
    let lay = |short: bool| -> Vec<Vec<Arc<egui::Galley>>> {
        marks.iter().map(|m| (if short { &m.short } else { &m.full }).iter().map(|l| galley(painter, l)).collect()).collect()
    };
    let block_w = |gs: &Vec<Arc<egui::Galley>>| gs.iter().map(|g| g.size().x).fold(0.0_f32, f32::max);
    let ticks: Vec<f32> = marks.iter().map(|m| m.at as f32 * width).collect();
    let try_fit = |gs: &Vec<Vec<Arc<egui::Galley>>>| label_lefts(&ticks.iter().zip(gs).map(|(x, g)| (*x, block_w(g))).collect::<Vec<_>>(), width);
    let full = lay(false);
    let (galleys, lefts) = match try_fit(&full) {
        Some(l) => (full, l),
        None => {
            let short = lay(true);
            // Too narrow even without the key words: each stays at its tick, inside the track.
            let l = try_fit(&short).unwrap_or_else(|| ticks.iter().zip(&short).map(|(x, g)| (x - block_w(g) / 2.0).clamp(0.0, (width - block_w(g)).max(0.0))).collect());
            (short, l)
        }
    };
    for ((m, gs), (left, tick)) in marks.iter().zip(galleys).zip(lefts.into_iter().zip(ticks)) {
        let bw = block_w(&gs);
        let mut area = Rect::NOTHING;
        for (i, g) in gs.into_iter().enumerate() {
            // Each line keeps to the side its tick is on.
            let lx = if tick >= left + bw * 0.75 { left + bw - g.size().x } else if tick <= left + bw * 0.25 { left } else { left + (bw - g.size().x) / 2.0 };
            let pos = Pos2::new(bar.left() + lx, y + i as f32 * line_h - g.size().y / 2.0);
            area = area.union(Rect::from_min_size(pos, g.size()));
            painter.galley(pos, g, m.color);
        }
        if let Some(t) = &m.tip {
            tip(ui, area, ("mark", ticket, m.at.to_bits(), m.above), t);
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
    let ticket = t.ticket;

    // The card: the side's colour down its left edge (neutral while the order waits).
    let bg = if selected { theme::BG_RAISED } else if row_resp.hovered() { theme::BG_CARD } else { theme::BG_PANEL };
    let border = if overheld { theme::DOWN } else if selected { theme::GOLD } else { theme::BORDER };
    let painter = ui.painter_at(rect);
    painter.rect(rect, CornerRadius::same(theme::RADIUS_M), bg, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let side_color = if sell { theme::DOWN } else { theme::UP };
    let edge = if position { side_color } else { theme::BORDER_POPOVER };
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, ROW_H)), CornerRadius { nw: theme::RADIUS_M, sw: theme::RADIUS_M, ne: 0, se: 0 }, edge);

    let (details_w, right_w, gap) = row_columns(w);
    let x0 = rect.left() + 16.0;
    let right = rect.right() - 12.0;
    let lr = |x: f32, y: f32| Pos2::new(x, y);
    let cy = rect.center().y;
    // The right block's two lines (side over profit, Breakeven over Add Stop), centred.
    let (r1, r2) = (cy - (BUTTON_H + 6.0) / 2.0, cy + (BUTTON_H + 6.0) / 2.0);

    // Who placed it, when, and how long ago: under the details, or on hover when they are hidden.
    let src_color = match t.source.as_str() {
        "aurum" | "app" => theme::EMA20,
        "ea" => theme::GOLD,
        _ => theme::TEXT_SECONDARY,
    };
    let clock = (t.time_utc > 0).then(|| {
        let local = t.time_utc + snap.config.timezone_offset_mins as i64 * 60;
        format!("{:02}:{:02}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60)
    });
    // Aurum's scalping cue: the age turns amber after two minutes, red when overheld.
    let age_color = if overheld { theme::DOWN } else if position && held >= 120 { theme::WARNING } else { theme::TEXT_MUTED };

    // ---- Left: the details (Mulla, 2026-12-12: the rarely needed facts go where the profit was) ----
    let ph = || theme::PLACEHOLDER.to_string();
    let per = match (f.per_dollar, f.spread_cost) {
        (None, None) => ph(),
        (pd, sc) => format!("{} \u{b7} {}", pd.map_or_else(ph, theme::fmt_money), sc.map_or_else(ph, theme::fmt_money)),
    };
    let facts: [(&str, String, Color32); 4] = [
        ("To target", f.to_target.map_or_else(ph, Distance::text), if f.to_target == Some(Distance::Reached) { theme::UP } else { theme::TEXT }),
        (
            "To stop",
            f.to_stop.map_or_else(ph, Distance::text),
            match f.to_stop {
                Some(Distance::Reached) => theme::DOWN,
                Some(Distance::Away(d)) if d <= 1.0 => theme::DOWN,
                _ => theme::TEXT,
            },
        ),
        ("Per $1 \u{b7} spread", per, theme::TEXT),
        ("Swap", if t.swap != 0.0 { theme::fmt_signed_money(t.swap) } else { ph() }, if t.swap < 0.0 { theme::DOWN } else { theme::TEXT }),
    ];
    if details_w > 0.0 {
        let dp = painter.with_clip_rect(Rect::from_min_max(lr(x0, rect.top()), lr(x0 + details_w, rect.bottom())).intersect(rect));
        // A small ledger in two columns (to target and to stop, then per $1 and swap): each label
        // at its column's left, its figure at the column's right edge.
        let (c1, c2) = fact_columns(details_w);
        let c2x = x0 + c1 + 14.0;
        for (i, (label, value, color)) in facts.iter().enumerate() {
            let (cx, cw) = if i < 2 { (x0, c1) } else { (c2x, c2) };
            let fy = rect.top() + 20.0 + (i % 2) as f32 * 18.0;
            let lp = dp.with_clip_rect(Rect::from_min_max(lr(cx, rect.top()), lr(cx + cw, rect.bottom())).intersect(rect));
            text(&lp, lr(cx, fy), Align2::LEFT_CENTER, label, small(), theme::TEXT_MUTED);
            text(&lp, lr(cx + cw, fy), Align2::RIGHT_CENTER, value, nums(), *color);
        }
        tip(ui, Rect::from_min_max(lr(c2x, rect.top() + 10.0), lr(x0 + details_w, rect.top() + 30.0)), ("per", ticket), "What the order makes or loses for each $1 gold moves, and what the spread costs it now");
        let y3 = rect.top() + 64.0;
        let mut x = x0;
        if !t.source_name.is_empty() {
            let r = text(&dp, lr(x, y3), Align2::LEFT_CENTER, &t.source_name, theme::font_semibold(theme::FONT_SMALL), src_color);
            tip(ui, r, ("source", ticket), &source_title(&t.source, t.magic));
            x = r.right();
        }
        if let Some(clock) = &clock {
            let sep = if t.source_name.is_empty() { "" } else { " \u{b7} " };
            let r = text(&dp, lr(x, y3), Align2::LEFT_CENTER, &format!("{sep}{clock} \u{b7} "), small(), theme::TEXT_MUTED);
            text(&dp, lr(r.right(), y3), Align2::LEFT_CENTER, &theme::fmt_age(held), small(), age_color);
        }
    }

    // ---- Right: side and profit, the two actions, and Close (Mulla's pick "B") ----
    let rx = right - right_w;
    let (info_w, act_w, close_w) = action_columns(right_w);
    let ip = painter.with_clip_rect(Rect::from_min_max(lr(rx, rect.top()), lr(rx + info_w, rect.bottom())).intersect(rect));
    // Line 1: side, lots, another symbol, OVERHELD, centred in the column.
    let badge = t.side.to_uppercase();
    let (fg, pill_bg) = if sell { (theme::DOWN, theme::DOWN_BG) } else { (theme::UP, theme::UP_BG) };
    let pill_w = |s: &str| ip.layout_no_wrap(s.to_string(), theme::font_semibold(theme::FONT_SMALL), theme::TEXT).size().x + 14.0;
    let lots = format!("{:.2}", t.volume.get());
    let lots_w = ip.layout_no_wrap(lots.clone(), theme::font_numbers(theme::FONT_BODY), theme::TEXT).size().x;
    let other = (t.symbol != book.symbol).then(|| pill_w(&t.symbol));
    let over_w = if overheld { pill_w("OVERHELD") } else { 0.0 };
    let line1 = pill_w(&badge) + 8.0 + lots_w + other.map_or(0.0, |w| w + 8.0) + if overheld { over_w + 8.0 } else { 0.0 };
    let mut px = (rx + (info_w - line1) / 2.0).max(rx);
    let br = Rect::from_min_size(lr(px, r1 - 9.0), Vec2::new(pill_w(&badge), 18.0));
    widgets::pill_in(&ip, br, &badge, fg, pill_bg);
    if !position {
        tip(ui, br, ("kind", ticket), &format!("Pending: {}", kind_text(&t.side)));
    }
    let r = text(&ip, lr(br.right() + 8.0, r1), Align2::LEFT_CENTER, &lots, theme::font_numbers(theme::FONT_BODY), theme::TEXT);
    px = r.right() + 8.0;
    if let Some(w) = other {
        widgets::pill_in(&ip, Rect::from_min_size(lr(px, r1 - 9.0), Vec2::new(w, 18.0)), &t.symbol, theme::TEXT_SECONDARY, theme::BG_RAISED);
        px += w + 8.0;
    }
    if overheld {
        widgets::pill_in(&ip, Rect::from_min_size(lr(px, r1 - 9.0), Vec2::new(over_w, 18.0)), "OVERHELD", theme::DOWN, theme::DOWN_BG);
    }
    // Line 2: the profit, larger, and its share of equity, centred in the column.
    let (pl_text, pl_color) = match f.pl {
        Some(pl) => (theme::fmt_signed_money(pl), if pl >= 0.0 { theme::UP } else { theme::DOWN }),
        None => (theme::PLACEHOLDER.to_string(), theme::TEXT_MUTED),
    };
    let mut segs = vec![seg(pl_text, theme::font_numbers(theme::FONT_TITLE + 5.0), pl_color)];
    if let Some(p) = &f.pl_pct {
        segs.push(seg(format!("  {p}"), nums(), pl_color));
    }
    let g = galley(&ip, &segs);
    let pr = Rect::from_min_size(lr((rx + (info_w - g.size().x) / 2.0).max(rx), r2 - g.size().y / 2.0), g.size());
    ip.galley(pr.min, g, pl_color);
    // Who and when, on hover over the column when the details are hidden.
    let who = format!("{}{}", t.source_name, clock.as_ref().map_or_else(String::new, |c| format!(" \u{b7} {c} \u{b7} {}", theme::fmt_age(held))));
    tip(ui, pr, ("pl_pct", ticket), &if details_w > 0.0 { "Profit now, and its share of your equity".to_string() } else { format!("Profit now, and its share of your equity. {}", who.trim_start_matches(" \u{b7} ")) });

    let ax = rx + info_w + 8.0;
    let be_r = Rect::from_min_size(lr(ax, r1 - BUTTON_H / 2.0), Vec2::new(act_w, BUTTON_H));
    let sl_r = Rect::from_min_size(lr(ax, r2 - BUTTON_H / 2.0), Vec2::new(act_w, BUTTON_H));
    let close_r = Rect::from_min_size(lr(ax + act_w + 8.0, cy - CLOSE_H / 2.0), Vec2::new(close_w, CLOSE_H));

    let be = if t.symbol != book.symbol {
        Err("Only for chart symbol positions.")
    } else {
        stop_to_entry(t, f.pl)
    };
    let ab_cfg = &snap.config.auto_be;
    let ab_check = if t.symbol != book.symbol {
        Err("Only for chart symbol positions.")
    } else {
        crate::engine::auto_be_trigger_price(t, ab_cfg)
    };
    let ab_armed = ab_check.is_ok() && snap.auto_be_tickets.contains(&ticket);

    // Unified Option A split-button: [ Breakeven | Auto ] matching the exact width of Add Stop below.
    let auto_w = 42.0_f32;
    let split_x = (be_r.right() - auto_w).max(be_r.left() + 60.0);
    let left_r = Rect::from_min_max(be_r.min, Pos2::new(split_x, be_r.bottom()));
    let right_r = Rect::from_min_max(Pos2::new(split_x, be_r.top()), be_r.max);

    // Both halves stay in place inside a child of the card, so placing them never moves the list's cursor.
    let mut inner = centred_child(ui, rect);
    let mut be_resp = inner.interact(left_r, ui.id().with(("be_btn", ticket)), if be.is_ok() { Sense::click() } else { Sense::hover() });
    let mut ab_resp = inner.interact(right_r, ui.id().with(("ab_btn", ticket)), if ab_check.is_ok() { Sense::click() } else { Sense::hover() });
    if be.is_ok() {
        be_resp = be_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if ab_check.is_ok() {
        ab_resp = ab_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    // Half fills clipped to the shared pill's left/right corners.
    let r_left = CornerRadius { nw: theme::RADIUS_S, sw: theme::RADIUS_S, ne: 0, se: 0 };
    let r_right = CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_S, se: theme::RADIUS_S };
    if be.is_ok() && be_resp.hovered() {
        painter.rect_filled(left_r, r_left, faded(theme::GOLD, 0.12));
    }
    let ab_fill = if ab_armed && ab_resp.hovered() {
        faded(theme::GOLD, 0.26)
    } else if ab_armed {
        faded(theme::GOLD, 0.18)
    } else if ab_check.is_ok() && ab_resp.hovered() {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    if ab_fill != Color32::TRANSPARENT {
        painter.rect_filled(right_r, r_right, ab_fill);
    }

    // Shared outer border + vertical hairline divider.
    if be.is_ok() || ab_armed {
        painter.rect_stroke(be_r, CornerRadius::same(theme::RADIUS_S), Stroke::new(1.0_f32, theme::GOLD), StrokeKind::Inside);
    } else {
        dashed_outline(&painter, be_r, faded(theme::GOLD, 0.4));
    }
    let div_col = if ab_armed || be.is_ok() {
        faded(theme::GOLD, 0.65)
    } else if ab_check.is_ok() {
        theme::BORDER_POPOVER
    } else {
        faded(theme::GOLD, 0.28)
    };
    painter.vline(split_x, (be_r.top() + 1.0)..=(be_r.bottom() - 1.0), Stroke::new(1.0_f32, div_col));

    // Left half: shield icon (when room allows) + "Breakeven".
    let be_fg = if be.is_ok() { theme::GOLD } else { faded(theme::GOLD, 0.45) };
    let be_g = painter.layout_no_wrap(BREAKEVEN.to_string(), small(), be_fg);
    let show_shield = be_g.size().x + ICON_ROOM + 6.0 <= left_r.width();
    if show_shield {
        let total_w = ICON_ROOM + be_g.size().x;
        let x = left_r.center().x - total_w / 2.0;
        widgets::shield(&painter, Pos2::new(x + 5.5, left_r.center().y), be_fg);
        painter.galley(Pos2::new(x + ICON_ROOM, left_r.center().y - be_g.size().y / 2.0), be_g, be_fg);
    } else {
        painter.galley(left_r.center() - be_g.size() / 2.0, be_g, be_fg);
    }

    // Right half: "Auto" toggle cap.
    let ab_fg = if ab_armed {
        theme::GOLD
    } else if ab_check.is_ok() {
        if ab_resp.hovered() { theme::TEXT } else { theme::TEXT_MUTED }
    } else {
        faded(theme::TEXT_MUTED, 0.45)
    };
    let ab_font = if ab_armed { theme::font_semibold(theme::FONT_SMALL) } else { small() };
    text(&painter, right_r.center(), Align2::CENTER_CENTER, "Auto", ab_font, ab_fg);

    let be_resp = match be {
        Ok(()) => be_resp.on_hover_text("Moves the stop just past your entry price (0.05 on the winning side), so this trade can no longer lose."),
        Err(why) => be_resp.on_hover_text(why),
    };
    if be.is_ok() && be_resp.clicked() {
        if let Err(e) = engine.move_to_breakeven(ticket, t.price, t.side.clone()) {
            engine.set_notice(e, true);
        }
    }

    let ab_clean = ab_cfg.sanitized();
    let climbing = crate::engine::is_at_or_past_be(t) && ab_clean.trail_enabled;
    let trigger_basis = if t.tp > Price::ZERO {
        format!("{:.0}% of target, min ${:.2}", ab_clean.trigger_pct, ab_clean.min_move)
    } else {
        format!("+${:.2} move, no TP", ab_clean.min_move)
    };
    let ab_resp = match ab_check {
        Ok(trig_px) => ab_resp.on_hover_text(if ab_armed && climbing {
            format!(
                "Hillclimb ON \u{b7} next trail step at {} (trails ${:.2} behind price, step ${:.2}). Click to turn off.",
                theme::fmt_level(trig_px),
                ab_clean.trail_distance,
                ab_clean.trail_step
            )
        } else if ab_armed {
            let trail_note = if ab_clean.trail_enabled {
                format!(", then trails ${:.2} behind", ab_clean.trail_distance)
            } else {
                String::new()
            };
            format!(
                "Auto-BE ON \u{b7} locks stop at {} ({trigger_basis}{trail_note}). Click to turn off.",
                theme::fmt_level(trig_px)
            )
        } else if climbing {
            format!(
                "Turn Hillclimb trail on \u{b7} next step at {} (trails ${:.2} behind price, step ${:.2}).",
                theme::fmt_level(trig_px),
                ab_clean.trail_distance,
                ab_clean.trail_step
            )
        } else {
            let trail_note = if ab_clean.trail_enabled {
                format!(", then trails ${:.2} behind", ab_clean.trail_distance)
            } else {
                String::new()
            };
            format!(
                "Turn Auto-BE on for this trade \u{b7} locks stop at {} ({trigger_basis}{trail_note}).",
                theme::fmt_level(trig_px)
            )
        }),
        Err(why) => ab_resp.on_hover_text(why),
    };
    if ab_check.is_ok() && ab_resp.clicked() {
        engine.toggle_auto_be(ticket);
    }

    let dollars = snap.config.discipline.default_emergency_sl;
    let plus = plus_sl(book, t, dollars);
    let label = plus_sl_label(dollars);
    let resp = put_enabled(&mut inner, sl_r, plus.is_ok(), outline_button(&label, theme::WARNING, plus.is_ok(), false, true).min_size(sl_r.size()));
    decorate(&painter, sl_r, &label, theme::WARNING, plus.is_ok(), Some(Icon::Plus));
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
    let close_id = Id::new(("close_row", ticket));
    let close_label = |armed: bool| if busy_here { "\u{2026}" } else if armed { "Confirm?" } else if position { "Close" } else { "Cancel" };
    let (resp, confirmed) = widgets::two_step_button(&mut inner, close_r, close_id, can_close, |armed| solid_close(close_label(armed), can_close, armed));
    let armed_now = widgets::two_step_is_armed(ui.data(|d| d.get_temp::<Option<f64>>(close_id).flatten()), ui.input(|i| i.time));
    close_marks(&painter, close_r, close_label(armed_now), can_close, !busy_here);
    resp.on_disabled_hover_text(if state.close_unlocked { "Busy with another order." } else { "Unlock the list to close orders" });
    if confirmed {
        state.closing = Some((job.clone(), now * 1000));
        if let Err(e) = engine.close_tickets(vec![ticket], job) {
            engine.set_notice(e, true);
        }
    }

    // ---- Centre: the track from the stop to the target ----
    let tx0 = x0 + details_w + if details_w > 0.0 { gap } else { 0.0 };
    let tx1 = rx - gap;
    if tx1 - tx0 > 40.0 {
        let k = track(t, &f);
        // A wide track keeps each label on one line; a narrow one puts what a level makes
        // under its price.
        let wide = tx1 - tx0 >= TRACK_ONE_LINE_W;
        let bar_y = rect.top() + if wide { 43.0 } else { 35.0 };
        let bar = Rect::from_min_max(lr(tx0, bar_y - 3.0), lr(tx1, bar_y + 3.0));
        painter.rect_filled(bar, CornerRadius::same(3), theme::BG_RAISED);
        let px = |at: f64| bar.left() + at as f32 * bar.width();
        if let Some(n) = k.now {
            let (a, b) = (px(k.entry.min(n)), px(k.entry.max(n)));
            let fill = Rect::from_min_max(lr(a, bar.top()), lr(b.max(a + 2.0), bar.bottom()));
            painter.rect_filled(fill, CornerRadius::same(3), if k.gain { theme::UP } else { theme::DOWN });
        }
        if let Some(reach) = f.reach {
            tip(ui, bar.expand2(Vec2::new(0.0, 6.0)), ("reach", ticket), &format!("{:.0}% of the way to the target", reach * 100.0));
        }

        let key = |s: &str| seg(format!("{s} "), small(), theme::TEXT_MUTED);
        let level = |p: f64| seg(theme::fmt_level(p), nums(), theme::TEXT);
        let two = |wide: bool, first: Vec<Seg>, second: Vec<Seg>| -> Vec<Vec<Seg>> {
            if second.is_empty() {
                vec![first]
            } else if wide {
                let mut l = first;
                l.push(seg(" ", nums(), theme::TEXT));
                l.extend(second);
                vec![l]
            } else {
                vec![first, second]
            }
        };
        let mut marks: Vec<Mark> = Vec::new();
        // The entry (where it waits, for a pending order) and where it closes now.
        let entry_key = if position { "Entry" } else { "Waits at" };
        marks.push(Mark { at: k.entry, color: theme::TEXT_MUTED, above: true, full: vec![vec![key(entry_key), level(t.price.get())]], short: vec![vec![level(t.price.get())]], tip: None });
        if let (Some(n), Some((p, side))) = (k.now, f.closes_at) {
            let tail = seg(format!(" {side}"), small(), theme::TEXT_MUTED);
            marks.push(Mark {
                at: n,
                color: theme::GOLD,
                above: true,
                full: vec![vec![key("Now"), level(p), seg(format!(" {side}"), small(), theme::TEXT_MUTED)]],
                short: vec![vec![level(p), tail]],
                tip: Some(format!("Closes at {} now", theme::fmt_level(p))),
            });
        }
        // The stop and what it makes; "No stop" in amber at the losing end when there is none.
        let (stopped, color, why) = match f.if_stopped {
            IfStopped::Loss(r) => (theme::fmt_signed_money(r), theme::DOWN, "Estimated loss if the stop triggers. A fast market can fill it a little worse."),
            IfStopped::Locks(r) => (theme::fmt_signed_money(r), theme::UP, "This stop is past the entry, so it locks in a profit."),
            IfStopped::NoStop => ("No stop".into(), theme::WARNING, "No stop is set, so the loss has no limit."),
            IfStopped::Unknown => (theme::PLACEHOLDER.into(), theme::TEXT_MUTED, "MetaTrader 5 sent no figure for this stop."),
        };
        match k.stop {
            Some(at) => marks.push(Mark {
                at,
                color: theme::DOWN,
                above: false,
                full: two(wide, vec![key("Stop"), level(t.sl.get())], vec![seg(stopped.clone(), nums(), color)]),
                short: two(wide, vec![level(t.sl.get())], vec![seg(stopped, nums(), color)]),
                tip: Some(why.into()),
            }),
            None => marks.push(Mark { at: 0.0, color: theme::WARNING, above: false, full: vec![vec![seg(stopped.clone(), small(), color)]], short: vec![vec![seg(stopped, small(), color)]], tip: Some(why.into()) }),
        }
        // The target and what it makes if hit; "No target" at the winning end when there is none.
        match k.target {
            Some(at) => {
                let hit = f.if_hit.map_or_else(|| seg(theme::PLACEHOLDER, nums(), theme::TEXT_MUTED), |h| seg(theme::fmt_signed_money(h), nums(), theme::UP));
                let hit2 = f.if_hit.map_or_else(|| seg(theme::PLACEHOLDER, nums(), theme::TEXT_MUTED), |h| seg(theme::fmt_signed_money(h), nums(), theme::UP));
                marks.push(Mark {
                    at,
                    color: theme::UP,
                    above: false,
                    full: two(wide, vec![key("Target"), level(t.tp.get())], vec![hit]),
                    short: two(wide, vec![level(t.tp.get())], vec![hit2]),
                    tip: Some("What it makes if the target is hit".into()),
                });
            }
            None => marks.push(Mark { at: 1.0, color: theme::TEXT_MUTED, above: false, full: vec![vec![seg("No target", small(), theme::TEXT_MUTED)]], short: vec![vec![seg("No target", small(), theme::TEXT_MUTED)]], tip: None }),
        }

        // The ticks: above the bar for the entry and now, below it for the stop and target.
        for m in &marks {
            let x = px(m.at).clamp(bar.left() + 1.0, bar.right() - 1.0);
            let (top, bottom) = if m.above { (bar_y - 10.0, bar_y + 3.0) } else { (bar_y - 3.0, bar_y + 10.0) };
            let dashed = k.stop.is_none() && !m.above && m.at == 0.0 || k.target.is_none() && !m.above && m.at == 1.0;
            let c = if dashed { faded(m.color, 0.6) } else { m.color };
            painter.rect_filled(Rect::from_min_max(lr(x - 1.0, top), lr(x + 1.0, bottom)), CornerRadius::same(1), c);
        }
        let mut sorted: Vec<&Mark> = marks.iter().collect();
        sorted.sort_by(|a, b| a.at.total_cmp(&b.at));
        let above: Vec<&Mark> = sorted.iter().copied().filter(|m| m.above).collect();
        let below: Vec<&Mark> = sorted.iter().copied().filter(|m| !m.above).collect();
        let tp = painter.with_clip_rect(Rect::from_min_max(lr(tx0, rect.top()), lr(tx1, rect.bottom())).intersect(rect));
        paint_labels(ui, &tp, bar, &above, bar_y - 16.0, 0.0, ticket);
        paint_labels(ui, &tp, bar, &below, bar_y + 16.0, 14.0, ticket);
    }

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
        // Title Case on the controls (Mulla, 2026-12-11).
        assert_eq!((losers.label(), winners.label(), all.label()), ("Close Losers 1".into(), "Close Winners 1".into(), "Close All 3".into()));
        assert_eq!(plus_sl_label(Dollars::new(35.0)), "Add Stop \u{2212}$35");
        assert_eq!(BREAKEVEN, "Breakeven");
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

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9)
    }

    #[test]
    fn the_track_runs_from_the_stop_to_the_target() {
        // A buy 0.05 from 3,770.00, stop 3,763.20, target 3,775.20 (12.00 apart); bid 3,773.46.
        let t = pos(1, "buy", 0.05, 3770.0, 3763.2, 3775.2);
        let snap = snap_with(vec![t.clone()], vec![]);
        let book = Book::new(&snap);
        let k = track(&t, &row_figures(&book, &t));
        assert!(close(k.stop, 0.0) && close(k.target, 1.0));
        // Entry 6.80 of 12.00 = 0.5667; now 10.26 of 12.00 = 0.855.
        assert!(close(Some(k.entry), 6.8 / 12.0));
        assert!(close(k.now, 10.26 / 12.0));
        assert!(k.gain);

        // A losing buy: from 3,775.00, stop 3,765.00, target 3,785.00; now 8.46 of 20.00.
        let l = pos(2, "buy", 0.05, 3775.0, 3765.0, 3785.0);
        let k = track(&l, &row_figures(&book, &l));
        assert!(close(Some(k.entry), 0.5) && close(k.now, 8.46 / 20.0));
        assert!(!k.gain);
    }

    #[test]
    fn without_a_stop_the_track_starts_at_the_lower_of_now_and_the_entry() {
        // Mulla, 2026-12-12: no stop, so no empty room at the losing end. Winning, the entry is
        // the left end and now moves: a sell 0.03 from 3,779.85, target 3,769.85, closing at
        // the ask 3,773.60: entry 0, now 6.25 / 10, target 1.
        let s = pos(1, "sell", 0.03, 3779.85, 0.0, 3769.85);
        let snap = snap_with(vec![s.clone()], vec![]);
        let book = Book::new(&snap);
        let k = track(&s, &row_figures(&book, &s));
        assert_eq!(k.stop, None);
        assert!(close(Some(k.entry), 0.0) && close(k.now, 0.625) && close(k.target, 1.0));
        assert!(k.gain);
        // Losing, now is the left end and the entry sits along the bar: a buy from 3,775.00,
        // target 3,780.00, closing at the bid 3,773.46: now 0, entry 1.54 / 6.54.
        let b = pos(3, "buy", 0.05, 3775.0, 0.0, 3780.0);
        let k = track(&b, &row_figures(&book, &b));
        assert!(close(k.now, 0.0) && close(Some(k.entry), 1.54 / 6.54) && close(k.target, 1.0));
        assert!(!k.gain);

        // A sell whose stop locks a profit sits inside: entry 3,780.00 at the left, now 3,773.60
        // at the right (6.40); stop 3,778.00 at 2/6.4, target 3,775.00 at 5/6.4.
        let locked = pos(2, "sell", 0.10, 3780.0, 3778.0, 3775.0);
        let k = track(&locked, &row_figures(&book, &locked));
        assert!(close(Some(k.entry), 0.0) && close(k.now, 1.0));
        assert!(close(k.stop, 2.0 / 6.4) && close(k.target, 5.0 / 6.4));
    }

    #[test]
    fn a_pending_order_has_no_now_and_a_bare_one_sits_in_the_middle() {
        let snap = snap_with(vec![], vec![]);
        let book = Book::new(&snap);
        // A buy limit at 3,760.00, stop 3,753.00, target 3,765.00: entry 7 of 12.
        let o = pos(1, "buy limit", 0.05, 3760.0, 3753.0, 3765.0);
        let k = track(&o, &row_figures(&book, &o));
        assert_eq!(k.now, None);
        assert!(close(k.stop, 0.0) && close(Some(k.entry), 7.0 / 12.0) && close(k.target, 1.0));
        // No stop, no target, no price: the entry alone, in the middle.
        let bare = pos(2, "sell limit", 0.05, 3790.0, 0.0, 0.0);
        let k = track(&bare, &row_figures(&book, &bare));
        assert_eq!((k.stop, k.now, k.target), (None, None, None));
        assert!(close(Some(k.entry), 0.5));
        // A position without a target: room at the right. Buy from 3,770.00, stop 3,765.00,
        // bid 3,773.46: the span 8.46 gets 2.115 more, so now sits at 8.46 / 10.575 = 0.8.
        let p = pos(3, "buy", 0.05, 3770.0, 3765.0, 0.0);
        let k = track(&p, &row_figures(&book, &p));
        assert_eq!(k.target, None);
        assert!(close(k.stop, 0.0) && close(k.now, 0.8) && close(Some(k.entry), 5.0 / 10.575));
    }

    #[test]
    fn the_row_columns_grow_with_the_dock_and_leave_the_track_room() {
        // The narrowest dock (600), the 1,100 px window's (about 700), the default window's
        // (about 1,120), a wide one, and Mulla's (about 2,200): the track keeps at least 120 px
        // from the 1,100 px window up (80 at the narrowest dock). Below a 900 px dock the
        // details give their room to the track (their figures are on hover).
        let mut last = (0.0, 0.0, 0.0, 0.0);
        for w in [600.0, 700.0, 1120.0, 1600.0, 2200.0] {
            let (l, r, g) = row_columns(w);
            let track = w - 28.0 - l - r - 2.0 * g;
            assert!(track >= if w < 700.0 { 80.0 } else { 120.0 }, "width {w}: the track is only {track} px");
            assert!(l >= last.0 && r >= last.1 && g >= last.2 && track > last.3, "width {w}: a column shrank");
            last = (l, r, g, track);
        }
        let near = |a: (f32, f32, f32), b: (f32, f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01;
        assert!(near(row_columns(600.0), (0.0, 380.0, 18.0)), "{:?}", row_columns(600.0));
        assert!(near(row_columns(1600.0), (320.0, 480.0, 36.0)), "{:?}", row_columns(1600.0));
        // The right block: the side and profit, the two actions, and Close, 8 px apart.
        for r in [380.0, 440.0, 500.0] {
            let (info, actions, close) = action_columns(r);
            assert!(info >= 150.0 && actions >= 130.0 && close >= 80.0, "{r}: {info} {actions} {close}");
            assert!((info + actions + close + 16.0 - r).abs() < 0.01, "{r}: the parts fill the block");
        }
    }

    #[test]
    fn a_card_is_thirty_percent_shorter_and_holds_its_buttons() {
        use crate::ui::test_support::Harness;
        // Mulla: "reduce the height by 30%" (106 to 74), then "a bit of height" for the new
        // right block (2026-12-12).
        assert_eq!(ROW_H, 86.0);
        // The facts' two columns: "To target" / "To stop", then "Per $1 · spread" / "Swap",
        // which needs the wider one.
        let (c1, c2) = fact_columns(296.0);
        assert!(c1 >= 96.0 && c2 >= 150.0 && c1 + 14.0 + c2 <= 296.0 + 0.01, "{c1} + {c2}");
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, NOW), demo::candle_store(NOW));
        let snap = engine.state.read().clone();
        for w in [600.0, 1120.0] {
            let (mut state, mut focus, mut out) = (CockpitState::default(), None, OrdersOutput::default());
            let mut h = Harness::new(Vec2::new(w + 16.0, 560.0));
            h.frame(|ui| {
                widgets::SlotRegistry::begin_frame(ui.ctx());
                out = render(ui, &engine, &snap, &mut state, &mut focus, NOW);
            });
            // Each row's Close sits inside its own card, rows ROW_H + ROW_GAP apart.
            for (i, (_, c)) in out.close.iter().enumerate() {
                let top = out.list.top() + i as f32 * (ROW_H + ROW_GAP);
                // Close is tall, beside both rows of actions.
                assert!(c.top() >= top + 6.0 && c.bottom() <= top + ROW_H - 6.0, "width {w}: row {i}'s Close at {c:?} leaves its card");
                assert!(c.height() >= 2.0 * BUTTON_H, "width {w}: row {i}'s Close is only {} px tall", c.height());
            }
        }
    }

    #[test]
    fn track_labels_stay_inside_and_apart() {
        // Room for both: each centred on its tick, except where that would leave the track.
        assert_eq!(label_lefts(&[(100.0, 60.0), (300.0, 60.0)], 400.0), Some(vec![70.0, 270.0]));
        assert_eq!(label_lefts(&[(0.0, 80.0), (400.0, 80.0)], 400.0), Some(vec![0.0, 320.0]));
        // Close ticks push the labels apart around their midpoint, 16 px between them.
        let l = label_lefts(&[(190.0, 80.0), (210.0, 80.0)], 400.0).unwrap();
        assert_eq!(l, vec![112.0, 208.0]);
        // Close ticks at the right edge: the pair moves left so the right one stays inside.
        let l = label_lefts(&[(390.0, 80.0), (400.0, 80.0)], 400.0).unwrap();
        assert_eq!(l, vec![224.0, 320.0]);
        // Too wide for the track: none.
        assert_eq!(label_lefts(&[(50.0, 120.0), (150.0, 120.0)], 200.0), None);
        assert_eq!(label_lefts(&[(50.0, 220.0)], 200.0), None);
        assert_eq!(label_lefts(&[], 200.0), Some(vec![]));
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
            // The closing lock sits at the far right (Mulla, 2026-12-12).
            assert!(out.bulk.iter().all(|b| b.right() < out.switch.left()) || w < 880.0, "width {w}: the lock is not right of the bulk closes");
            for (_, c) in &out.close {
                assert!(c.right() <= out.list.right() + 0.5 && c.left() >= out.list.left(), "width {w}: a row's Close leaves the dock");
            }
            assert!(out.list.bottom() <= screen.bottom() + 0.5, "width {w}: the list runs {} px past the dock", out.list.bottom() - screen.bottom());
        }
    }
}

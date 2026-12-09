//! Order lines on the chart (C2.20-C2.23, design "Order lines", "Order preview", "Draggable
//! stop and target lines"): what `order_lines` lists, painted with a tag at the plot's right
//! edge and the price on the axis; the selected order's zone and arrow; a closed trade's zone
//! and arrow; and the grips. A position's target or stop tag drags its line: the tag shows the
//! new price and its "if hit" amount, release asks to move it (`ChartAction::SetPositionSltp`),
//! Esc cancels, and a drop the broker would refuse snaps back with a notice. The armed
//! ticket's preview lines drag the same way and change the ticket's amounts instead.
//! Only the chart symbol's orders show, and none while MetaTrader 5 is disconnected (C2.24).

use super::draw;
use super::order_lines::{self, is_buy, move_profit, order_lines, Book, Focused, Grip, OrderLine};
use super::{ChartAction, ChartFocus, Drag, OverlayState, DRAG_START_PX};
use crate::mt5::AccountTrade;
use crate::order_math::{check_stop_distance, snap_to_tick, Level};
use crate::ui::chart::frame::{self, ChartFrame};
use crate::ui::theme;
use egui::{Align2, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};

const TAG_H: f32 = 18.0;
/// Room for the grip's three bars at the left of a draggable tag.
const GRIP_W: f32 = 14.0;

/// Positions then pending orders on the chart's symbol (none while disconnected).
fn trades(f: &ChartFrame) -> Vec<AccountTrade> {
    let Some(desk) = f.snap.desk.as_ref().filter(|d| d.connected) else { return Vec::new() };
    desk.positions.iter().chain(&desk.orders).filter(|t| t.symbol == desk.symbol).cloned().collect()
}

fn book<'a>(f: &ChartFrame, trades: &'a [AccountTrade]) -> Book<'a> {
    let spec = f.snap.desk.as_ref().and_then(|d| d.spec.as_ref());
    Book {
        trades,
        value_per_lot: spec.map_or(100.0, |s| s.value_per_lot),
        tick_size: spec.map_or(0.01, |s| s.tick_size),
        quote: f.snap.tick.as_ref().map(|t| (t.bid, t.ask)),
    }
}

fn focused<'a>(f: &'a ChartFrame, trades: &'a [AccountTrade]) -> Focused<'a> {
    match f.focus {
        Some(ChartFocus::Order(ticket)) => trades.iter().find(|t| t.ticket == ticket).map_or(Focused::Nothing, Focused::Order),
        Some(ChartFocus::Closed(position)) => {
            f.snap.history_trades.iter().find(|c| c.position == position).map_or(Focused::Nothing, Focused::Closed)
        }
        None => Focused::Nothing,
    }
}

fn lines(f: &ChartFrame, book: &Book, state: &OverlayState) -> Vec<OrderLine> {
    let trades = book.trades;
    order_lines(book, focused(f, trades), f.preview, state.dragged(), (f.price.lo, f.price.hi))
}

fn visible(f: &ChartFrame, price: f64) -> bool {
    price >= f.price.lo && price <= f.price.hi
}

/// The line's tag: its label, right-aligned at the plot's right edge, centred on the line.
fn tag_rect(f: &ChartFrame, line: &OrderLine) -> Rect {
    let w = f.painter.layout_no_wrap(line.label.clone(), theme::font_numbers(theme::FONT_SMALL), line.color).size().x;
    let w = w + 10.0 + if line.grip.is_some() { GRIP_W } else { 0.0 };
    Rect::from_min_size(Pos2::new(f.plot.right() - 6.0 - w, f.y(line.price) - TAG_H * 0.5), Vec2::new(w, TAG_H))
}

/// The visible lines with their tags in the plot and on the axis. Tags near each other are
/// pushed apart downwards, so none hides another (both columns separately).
fn placed(f: &ChartFrame, book: &Book, state: &OverlayState) -> Vec<(OrderLine, Rect, Rect)> {
    let mut out: Vec<(OrderLine, Rect, Rect)> = lines(f, book, state)
        .into_iter()
        .filter(|l| visible(f, l.price))
        .map(|l| {
            let (tag, axis) = (tag_rect(f, &l), frame::tag_rect(f.price_axis, f.y(l.price), TAG_H));
            (l, tag, axis)
        })
        .collect();
    out.sort_by(|a, b| a.1.center().y.total_cmp(&b.1.center().y));
    let (mut tag_floor, mut axis_floor) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, tag, axis) in &mut out {
        *tag = tag.translate(Vec2::new(0.0, (tag_floor + 1.0 - tag.top()).max(0.0)));
        *axis = axis.translate(Vec2::new(0.0, (axis_floor + 1.0 - axis.top()).max(0.0)));
        (tag_floor, axis_floor) = (tag.bottom(), axis.bottom());
    }
    out
}

/// Centre x of the bar holding `t`.
fn bar_x(f: &ChartFrame, t: i64) -> f32 {
    f.x_of_time(t.div_euclid(f.bar_secs) * f.bar_secs + f.bar_secs / 2)
}

/// Where the focused order's or closed trade's arrow runs, the amount it is labelled with, and
/// whether it ends on a target (sky) or the live price (up/down).
struct Zone {
    tail: (f32, f64),
    head: (f32, f64),
    amount: f64,
    to_target: bool,
    buy: bool,
    /// The band reaches the plot's right edge (an open order) or stops at the head (closed).
    open_ended: bool,
}

fn zone(f: &ChartFrame, book: &Book) -> Option<Zone> {
    match focused(f, book.trades) {
        Focused::Order(t) => {
            let buy = is_buy(&t.side);
            let tail = (bar_x(f, t.time_utc), t.price);
            let last_x = f.x(f.bars.len().saturating_sub(1) as f32);
            if t.tp > 0.0 {
                let amount = t.potential.unwrap_or_else(|| move_profit(t, t.tp, book.value_per_lot));
                return Some(Zone { tail, head: (last_x, t.tp), amount, to_target: true, buy, open_ended: true });
            }
            let (bid, ask) = book.quote?;
            let live = if buy { bid } else { ask };
            Some(Zone { tail, head: (last_x, live), amount: move_profit(t, live, book.value_per_lot), to_target: false, buy, open_ended: true })
        }
        Focused::Closed(c) => Some(Zone {
            tail: (bar_x(f, c.open_utc), c.open_price),
            head: (bar_x(f, c.close_utc), c.close_price),
            amount: c.net,
            to_target: true,
            buy: is_buy(&c.side),
            open_ended: false,
        }),
        Focused::Nothing => None,
    }
}

/// Behind the candles: the band between entry and target (or open and close).
pub fn paint_zone(f: &ChartFrame) {
    let trades = trades(f);
    let Some(z) = zone(f, &book(f, &trades)).filter(|z| z.to_target) else { return };
    let left = z.tail.0.max(f.plot.left());
    let right = if z.open_ended { f.plot.right() } else { z.head.0.max(left + 1.0).min(f.plot.right()) };
    if right <= left {
        return;
    }
    let (y0, y1) = (f.y(z.tail.1), f.y(z.head.1));
    let rect = Rect::from_x_y_ranges(left..=right, y0.min(y1)..=y0.max(y1).max(y0.min(y1) + 1.0));
    f.painter.rect_filled(rect, 0.0, theme::TARGET.gamma_multiply(0.16));
}

/// The arrow from the order's open to its target (or the live price), with its amount.
fn paint_zone_arrow(f: &ChartFrame, book: &Book) {
    let Some(z) = zone(f, book) else { return };
    let (a, b) = (Pos2::new(z.tail.0, f.y(z.tail.1)), Pos2::new(z.head.0, f.y(z.head.1)));
    let side = if z.buy { theme::UP } else { theme::DOWN };
    let (fill, border) = if z.to_target { (theme::TARGET.gamma_multiply(0.45), theme::TARGET) } else { (side.gamma_multiply(0.45), side) };
    draw::fat_arrow(&f.painter, a, b, fill, border);
    let d = (b - a).normalized();
    let mut n = Vec2::new(-d.y, d.x) * 16.0;
    if n.y > 0.0 {
        n = -n;
    }
    let color = match (z.amount >= 0.0, z.to_target) {
        (true, true) => theme::TARGET,
        (true, false) => theme::UP,
        (false, _) => theme::WARNING,
    };
    if (b - a).length() >= 4.0 {
        draw::label(&f.painter, a + (b - a) * 0.5 + n, Align2::CENTER_CENTER, &theme::fmt_signed_money(z.amount), color);
    }
}

/// Over the candles: the zone arrow, then every line with its tag and axis price.
pub fn paint_lines(f: &ChartFrame, state: &OverlayState) {
    let trades = trades(f);
    let book = book(f, &trades);
    paint_zone_arrow(f, &book);
    let held = state.dragged().map(|(g, _)| g.clone());
    let placed = placed(f, &book, state);
    for (line, _, _) in &placed {
        draw::hline(f, f.y(line.price), line.style, line.width, line.color);
    }
    for (line, tag, axis) in placed {
        let active = line.grip.is_some() && (line.grip == held || f.hover.is_some_and(|h| tag.contains(h)));
        let bg = if active { theme::BG_RAISED } else { theme::BG_BASE.gamma_multiply(0.9) };
        f.painter.rect(tag, CornerRadius::same(3), bg, Stroke::new(1.0_f32, line.color.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        let mut text_x = tag.left() + 5.0;
        if line.grip.is_some() {
            // Three short bars: this tag can be dragged.
            for k in -1..=1 {
                let gy = tag.center().y + k as f32 * 3.0;
                f.painter.hline(tag.left() + 4.0..=tag.left() + 10.0, gy, Stroke::new(1.0_f32, line.color));
            }
            text_x += GRIP_W;
        }
        f.painter.text(Pos2::new(text_x, tag.center().y), Align2::LEFT_CENTER, &line.label, theme::font_numbers(theme::FONT_SMALL), line.color);
        f.axis_painter.rect_filled(axis, CornerRadius::same(3), line.color);
        f.axis_painter.text(axis.center(), Align2::CENTER_CENTER, theme::fmt_level(line.price), theme::font_numbers(theme::FONT_SMALL), theme::TEXT_ON_ACCENT);
    }
}

/// What dropping `grip` at `price` asks for, or why it snaps back. Only positions whose level
/// the drop changes (after snapping to the tick) are asked for; a drop that changes nothing
/// asks for nothing, since each request goes to the broker.
fn drop(f: &ChartFrame, book: &Book, grip: &Grip, price: f64) -> Option<ChartAction> {
    match grip {
        Grip::Positions { level, tickets } => {
            let price = snap_to_tick(price, book.tick_size);
            let moved: Vec<&AccountTrade> = book
                .trades
                .iter()
                .filter(|t| tickets.contains(&t.ticket) && (level_of(t, *level) - price).abs() >= book.tick_size * 0.5)
                .collect();
            if moved.is_empty() {
                return None;
            }
            let Some((bid, ask)) = book.quote else {
                return Some(ChartAction::Refused("No live price, so the line was not moved.".into()));
            };
            let stops = f.snap.desk.as_ref().and_then(|d| d.spec.as_ref()).map_or(0.0, |s| s.stops_level_usd);
            for t in &moved {
                if let Err(why) = check_stop_distance(is_buy(&t.side), *level, price, bid, ask, stops) {
                    return Some(ChartAction::Refused(why));
                }
            }
            let (sl, tp) = match level {
                Level::Stop => (Some(price), None),
                Level::Target => (None, Some(price)),
            };
            Some(ChartAction::SetPositionSltp { tickets: moved.iter().map(|t| t.ticket).collect(), sl, tp })
        }
        Grip::Preview(level) => {
            let p = f.preview?;
            let entry = order_lines::preview_entry(p, book.quote)?;
            let dollars = order_lines::preview_amount(p, entry, *level, price, book.value_per_lot);
            let now = match level {
                Level::Target => p.target_usd,
                Level::Stop => p.stop_usd,
            };
            (now != Some(dollars)).then_some(ChartAction::SetTicketAmount { level: *level, dollars })
        }
    }
}

/// A trade's target or stop price (0 when it has none).
fn level_of(t: &AccountTrade, level: Level) -> f64 {
    match level {
        Level::Target => t.tp,
        Level::Stop => t.sl,
    }
}

/// The grips: drag a tag to move its line; Esc while dragging cancels.
pub fn interact(ui: &mut egui::Ui, f: &ChartFrame, state: &mut OverlayState) -> Option<ChartAction> {
    let trades = trades(f);
    let book = book(f, &trades);
    // Esc cancels a drag (egui may also end the drag on that frame, so cancel first).
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && matches!(state.drag, Some(Drag::Line { .. } | Drag::Pressed { .. })) {
        state.drag = Some(Drag::Cancelled);
    }
    let mut still_held = false;
    let mut action = None;
    state.grips.clear();
    for (line, rect, _) in placed(f, &book, state) {
        let Some(grip) = line.grip.clone() else { continue };
        state.grips.push((grip.clone(), rect));
        let resp = ui.interact(rect, ui.id().with(("order_grip", &grip)), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let pointer = resp.interact_pointer_pos();
        // egui starts a drag-only widget's drag on the press itself, so a click would start
        // and end one: the line only moves once the pointer has left the press by
        // `DRAG_START_PX`.
        if resp.drag_started() {
            if let Some(p) = pointer {
                state.drag = Some(Drag::Pressed { grip: grip.clone(), from_y: p.y, price: line.price });
            }
        }
        if resp.dragged() {
            still_held = true;
            if let Some(p) = pointer {
                match &mut state.drag {
                    Some(Drag::Pressed { grip: held, from_y, price }) if *held == grip && (p.y - *from_y).abs() >= DRAG_START_PX => {
                        // Grabbed where the press was, so the line keeps its offset from the pointer.
                        let grab = *price - f.price_at(*from_y);
                        state.drag = Some(Drag::Line { grip: grip.clone(), price: f.price_at(p.y) + grab, grab });
                    }
                    Some(Drag::Line { grip: held, price, grab }) if *held == grip => *price = f.price_at(p.y) + *grab,
                    _ => {}
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(Drag::Line { grip: held, price, .. }) = state.drag.take() {
                if held == grip {
                    action = drop(f, &book, &held, price);
                }
            }
        } else if !resp.dragged() && resp.hovered() && state.drag.is_none() {
            let what = match &grip {
                Grip::Positions { level: Level::Target, .. } => "Drag to move the target",
                Grip::Positions { level: Level::Stop, .. } => "Drag to move the stop",
                Grip::Preview(Level::Target) => "Drag to change the ticket's target",
                Grip::Preview(Level::Stop) => "Drag to change the ticket's stop",
            };
            resp.on_hover_text(format!("{what}. Esc cancels."));
        }
    }
    // The line went away mid-drag (closed, or the ticket disarmed), or a cancelled drag ended.
    if !still_held && action.is_none() && ui.input(|i| !i.pointer.any_down()) {
        state.drag = None;
    }
    action
}

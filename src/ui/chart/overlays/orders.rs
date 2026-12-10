//! Order lines on the chart (C2.20-C2.23, design "Order lines", "Order preview", "Draggable
//! stop and target lines"): what `order_lines` lists, painted with a tag at the plot's right
//! edge and the price on the axis; the selected order's zone and arrow; a closed trade's zone
//! and arrow; and the grips. The right-edge tags (and the "Buy (ask)" label) form one column
//! stacked by `labels::stack`, so none covers another; a draggable line whose price is off the
//! plot keeps its tag, pinned to the edge, so it can be grabbed and a drag past the edge goes
//! on. A position's target or stop tag drags its line: the tag shows the
//! new price and its "if hit" amount, release asks to move it (`ChartAction::SetPositionSltp`),
//! Esc cancels, and a drop the broker would refuse snaps back with a notice. The armed
//! ticket's preview lines drag the same way and change the ticket's amounts instead.
//! Only the chart symbol's orders show, and none while MetaTrader 5 is disconnected (C2.24).

use super::draw;
use super::order_lines::{self, is_buy, level_price, move_profit, order_lines, Book, Focused, Grip, OrderLine};
use super::{ChartAction, ChartFocus, Drag, OverlayState, DRAG_START_PX};
use crate::model::{AccountTrade, Price, SymbolSpec};
use crate::order_math::{check_stop_distance, snap_to_tick, Level};
use crate::ui::chart::frame::{ChartFrame, TAG_H};
use crate::ui::chart::labels::{stack, AxisTag, Slot, WEIGHT_HELD, WEIGHT_TAG};
use crate::ui::theme;
use egui::{Align2, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};

/// The label over the ask line.
const ASK_LABEL: &str = "Buy (ask)";
/// Room for the grip's three bars at the left of a draggable tag.
const GRIP_W: f32 = 14.0;

/// Positions then pending orders on the chart's symbol (none while disconnected).
fn trades(f: &ChartFrame) -> Vec<AccountTrade> {
    let Some(desk) = f.snap.desk.as_ref().filter(|d| d.connected) else { return Vec::new() };
    desk.positions.iter().chain(&desk.orders).filter(|t| t.symbol == desk.symbol).cloned().collect()
}

/// The book the overlays price with: the broker's value per lot and tick size, or none before
/// the symbol's details arrive (no figure is drawn from a guess).
fn priced<'a>(spec: Option<&SymbolSpec>, trades: &'a [AccountTrade], quote: Option<(Price, Price)>) -> Option<Book<'a>> {
    let spec = spec?;
    Some(Book { trades, value_per_lot: spec.value_per_lot, tick_size: spec.tick_size, quote })
}

fn book<'a>(f: &ChartFrame, trades: &'a [AccountTrade]) -> Option<Book<'a>> {
    priced(f.snap.desk.as_ref().and_then(|d| d.spec.as_ref()), trades, f.snap.tick.as_ref().map(|t| (Price::new(t.bid), Price::new(t.ask))))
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

/// The width of a line's tag: its label, and the grip when it has one.
fn tag_width(f: &ChartFrame, line: &OrderLine) -> f32 {
    let w = f.painter.layout_no_wrap(line.label.clone(), theme::font_numbers(theme::FONT_SMALL), line.color).size().x;
    w + 10.0 + if line.grip.is_some() { GRIP_W } else { 0.0 }
}

/// The right-edge column this frame.
struct Column {
    /// Each line with a tag, and the tag's rect.
    tags: Vec<(OrderLine, Rect)>,
    /// The "Buy (ask)" label's rect, while the ask is on the plot.
    ask: Option<Rect>,
}

/// Every line on the plot, plus every draggable line off it (its tag pinned to the nearer
/// edge), and the ask label, stacked at the plot's right edge. The line being dragged holds
/// its place under the pointer; the others make room.
fn column(f: &ChartFrame, book: &Book, state: &OverlayState) -> Column {
    let held = state.dragged().map(|(g, _)| g.clone());
    let lines: Vec<OrderLine> = lines(f, book, state).into_iter().filter(|l| l.grip.is_some() || visible(f, l.price.get())).collect();
    let ask = f.snap.tick.as_ref().map(|t| t.ask).filter(|a| visible(f, *a));
    let ask_w = f.painter.layout_no_wrap(ASK_LABEL.into(), theme::font(theme::FONT_SMALL), theme::UP).size().x + 4.0;
    let edge = |price: f64| f.y(price).clamp(f.plot.top() + TAG_H * 0.5, f.plot.bottom() - TAG_H * 0.5);
    let mut slots: Vec<Slot> = lines
        .iter()
        .map(|l| Slot {
            top: edge(l.price.get()) - TAG_H * 0.5,
            h: TAG_H,
            weight: if l.grip.is_some() && l.grip == held { WEIGHT_HELD } else { WEIGHT_TAG },
        })
        .collect();
    if let Some(a) = ask {
        // Just above the ask line.
        slots.push(Slot { top: f.y(a) - 2.0 - TAG_H, h: TAG_H, weight: WEIGHT_TAG });
    }
    let tops = stack(&slots, f.plot.top(), f.plot.bottom(), 1.0);
    let at = |w: f32, top: f32| Rect::from_min_size(Pos2::new(f.plot.right() - 6.0 - w, top), Vec2::new(w, TAG_H));
    let ask = ask.map(|_| at(ask_w, tops[lines.len()]));
    let tags = lines.into_iter().zip(tops).map(|(l, top)| (at(tag_width(f, &l), top), l)).map(|(r, l)| (l, r)).collect();
    Column { tags, ask }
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
            let tail = (bar_x(f, t.time_utc), t.price.get());
            let last_x = f.x(f.bars.len().saturating_sub(1) as f32);
            if t.tp > Price::ZERO {
                let amount = t.potential.unwrap_or_else(|| move_profit(t, t.tp, book.value_per_lot).get());
                return Some(Zone { tail, head: (last_x, t.tp.get()), amount, to_target: true, buy, open_ended: true });
            }
            let (bid, ask) = book.quote?;
            let live = if buy { bid } else { ask };
            Some(Zone { tail, head: (last_x, live.get()), amount: move_profit(t, live, book.value_per_lot).get(), to_target: false, buy, open_ended: true })
        }
        Focused::Closed(c) => Some(Zone {
            tail: (bar_x(f, c.open_utc), c.open_price.get()),
            head: (bar_x(f, c.close_utc), c.close_price.get()),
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
    let Some(book) = book(f, &trades) else { return };
    let Some(z) = zone(f, &book).filter(|z| z.to_target) else { return };
    let left = z.tail.0.max(f.plot.left());
    let right = if z.open_ended { f.plot.right() } else { z.head.0.max(left + 1.0).min(f.plot.right()) };
    if right <= left {
        return;
    }
    let (y0, y1) = (f.y(z.tail.1), f.y(z.head.1));
    let rect = Rect::from_x_y_ranges(left..=right, y0.min(y1)..=y0.max(y1).max(y0.min(y1) + 1.0));
    f.painter.rect_filled(rect, 0.0, theme::TARGET.gamma_multiply(0.16));
}

/// The arrow from the order's open to its target (or the live price).
fn paint_zone_arrow(f: &ChartFrame, book: &Book) {
    let Some(z) = zone(f, book) else { return };
    let (a, b) = (Pos2::new(z.tail.0, f.y(z.tail.1)), Pos2::new(z.head.0, f.y(z.head.1)));
    let side = if z.buy { theme::UP } else { theme::DOWN };
    let (fill, border) = if z.to_target { (theme::TARGET.gamma_multiply(0.45), theme::TARGET) } else { (side.gamma_multiply(0.45), side) };
    draw::fat_arrow(&f.painter, a, b, fill, border);
}

/// The labels pass: the zone arrow's amount beside its middle (or the nearest free place).
pub fn paint_zone_label(f: &ChartFrame) {
    let trades = trades(f);
    let Some(book) = book(f, &trades) else { return };
    let Some(z) = zone(f, &book) else { return };
    let (a, b) = (Pos2::new(z.tail.0, f.y(z.tail.1)), Pos2::new(z.head.0, f.y(z.head.1)));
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
        let text = theme::fmt_signed_money(z.amount);
        let size = draw::label_size(&f.painter, &text);
        let candidates = [1.0, 2.0, -1.0, -2.0].map(|k| Align2::CENTER_CENTER.anchor_size(a + (b - a) * 0.5 + n * k, size));
        if let Some(rect) = f.labels.place(candidates) {
            draw::label(&f.painter, rect.min, Align2::LEFT_TOP, &text, color);
        }
    }
}

/// The lines pass: the zone arrow, then every line on the plot.
pub fn paint_lines(f: &ChartFrame, state: &OverlayState) {
    let trades = trades(f);
    let Some(book) = book(f, &trades) else { return };
    paint_zone_arrow(f, &book);
    for line in lines(f, &book, state).iter().filter(|l| visible(f, l.price.get())) {
        draw::hline(f, f.y(line.price.get()), line.style, line.width, line.color);
    }
}

/// The labels pass: the right-edge column (tags reserved on the board) and each line's price on
/// the axis.
pub fn paint_tags(f: &ChartFrame, state: &OverlayState) {
    let trades = trades(f);
    let Some(book) = book(f, &trades) else { return };
    let held = state.dragged().map(|(g, _)| g.clone());
    let col = column(f, &book, state);
    if let Some(rect) = col.ask {
        f.labels.reserve(rect);
        f.painter.text(rect.right_center(), Align2::RIGHT_CENTER, ASK_LABEL, theme::font(theme::FONT_SMALL), theme::UP);
    }
    for (line, tag) in col.tags {
        f.labels.reserve(tag);
        let is_held = line.grip.is_some() && line.grip == held;
        let active = line.grip.is_some() && (is_held || f.hover.is_some_and(|h| tag.contains(h)));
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
        let weight = if is_held { WEIGHT_HELD } else { WEIGHT_TAG };
        f.labels.axis_tag(AxisTag { weight, ..AxisTag::new(f.y(line.price.get()), theme::fmt_level(line.price.get()), line.color, theme::TEXT_ON_ACCENT) });
    }
}

/// What dropping `grip` at `price` asks for, or why it snaps back. Only positions whose level
/// the drop changes (after snapping to the tick) are asked for; a drop that changes nothing
/// asks for nothing, since each request goes to the broker.
fn drop(f: &ChartFrame, book: &Book, grip: &Grip, price: Price) -> Option<ChartAction> {
    match grip {
        Grip::Positions { level, tickets } => {
            let price = snap_to_tick(price, book.tick_size);
            let moved: Vec<&AccountTrade> = book
                .trades
                .iter()
                .filter(|t| tickets.contains(&t.ticket) && (level_price(t, *level).get() - price.get()).abs() >= book.tick_size * 0.5)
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



/// The grips: drag a tag to move its line; Esc while dragging cancels.
pub fn interact(ui: &mut egui::Ui, f: &ChartFrame, state: &mut OverlayState) -> Option<ChartAction> {
    let trades = trades(f);
    // Nothing priced (no symbol details, as while MT5 is disconnected): no grips, so a drag in
    // progress ends here, as it does when its grip goes away, and Esc works again.
    let Some(book) = book(f, &trades) else {
        state.grips.clear();
        state.drag = None;
        return None;
    };
    // Esc cancels a drag (egui may also end the drag on that frame, so cancel first).
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && matches!(state.drag, Some(Drag::Line { .. } | Drag::Pressed { .. })) {
        state.drag = Some(Drag::Cancelled);
    }
    let mut still_held = false;
    let mut action = None;
    state.grips.clear();
    for (line, rect) in column(f, &book, state).tags {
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
                state.drag = Some(Drag::Pressed { grip: grip.clone(), from_y: p.y, price: line.price.get() });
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
                    action = drop(f, &book, &held, Price::new(price));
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
    // (A line dragged off the plot is still in the column, pinned to the edge, so it is not
    // lost here.)
    if !still_held && action.is_none() && ui.input(|i| !i.pointer.any_down()) {
        state.drag = None;
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SymbolSpec;

    /// Without the broker's symbol details there is nothing to price the lines with, so no
    /// overlay draws a figure from a guess (Mulla: nothing computed of our own).
    #[test]
    fn no_spec_no_priced_overlays() {
        assert!(priced(None, &[], None).is_none());
        let spec = SymbolSpec { contract: 100.0, digits: 2, point: 0.01, tick_size: 0.01, volume_step: 0.01, volume_min: 0.01, volume_max: 100.0, stops_level_usd: 0.0, value_per_lot: 100.0 };
        let b = priced(Some(&spec), &[], None).expect("a book with the spec");
        assert_eq!((b.value_per_lot, b.tick_size), (100.0, 0.01));
    }
}

//! The order ticket on the Trade tab (design "Order ticket", parity D3.1-D3.9): Sell | Buy with
//! live prices, Lots / Take profit / Stop loss with `−5 −1 [value] +1 +5` steppers (plan.md's
//! stepper contract), each band's price, distance and "if hit", the basis line, Orders 1-5 + Any,
//! Safe lot, the armed switch, the counter-trend warning, the Go button and the note line. The
//! levels and amounts come from `order_math` on the broker's value per lot and tick size (figures
//! from MT5's data). Locked and Cooldown cover the ticket with the guard's overlay, which holds
//! today's override controls. Every row has a fixed place: nothing moves with the data.

use crate::discipline::{GuardStateKind, UNLOCK_PHRASE};
use crate::engine::{Engine, LiveSnapshot, OrderOutcome};
use crate::indicators::TrendDir;
use crate::model::{Dollars, Lots, Price};
use crate::order_math::{amount_at, level_for_amount, Level};
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{self, StepRule};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// One band of the plan: where the level goes and what it is worth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub price: Price,
    /// How far the level sits from the entry, in price (always positive).
    pub distance: f64,
    /// What one order makes (target) or loses (stop, negative) at the snapped level.
    pub amount: Dollars,
}

/// What the ticket would send, worked out on the live quote (D3.7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TicketPlan {
    pub entry: Price,
    pub target: Option<Band>,
    pub stop: Option<Band>,
    /// The spread paid on every order together.
    pub spread_cost: Dollars,
    /// What every order together makes or loses per $1 of gold move.
    pub per_dollar: Dollars,
}

/// The plan for `count` orders of `lots` at the live quote: a buy enters at the ask, a sell at the
/// bid; each band's level is where its amount puts it, snapped to the tick, and the amount shown
/// is the snapped level's (D3.7).
pub fn ticket_plan(buy: bool, lots: Lots, count: usize, target: Option<Dollars>, stop: Option<Dollars>, quote: (Price, Price), value_per_lot: f64, tick: f64) -> TicketPlan {
    let (bid, ask) = quote;
    let entry = if buy { ask } else { bid };
    let band = |dollars: Option<Dollars>, level: Level| {
        dollars.map(|d| {
            let price = level_for_amount(buy, lots, entry, d, level, value_per_lot, tick);
            Band { price, distance: (price.get() - entry.get()).abs(), amount: amount_at(buy, lots, entry, price, value_per_lot).round_cents() }
        })
    };
    let all_lots = lots.times(count).get();
    TicketPlan {
        entry,
        target: band(target, Level::Target),
        stop: band(stop, Level::Stop),
        spread_cost: Dollars::new((ask.get() - bid.get()) * all_lots * value_per_lot).round_cents(),
        per_dollar: Dollars::new(all_lots * value_per_lot).round_cents(),
    }
}

/// Whether the Go button may send: armed, a plan, not already sending, and the guard open.
pub fn can_send(armed: bool, plan_valid: bool, busy: bool, guard_open: bool) -> bool {
    armed && plan_valid && !busy && guard_open
}

/// The Go button's text (D3.8): `Sell 0.05 · +$5.00 / −$35.00`, `Buy 3 × 0.05 · ...` with totals
/// for every order, parts that are off left out; "Sending…" while busy, "Locked" while unarmed.
pub fn go_label(buy: bool, lots: Lots, count: usize, plan: Option<&TicketPlan>, armed: bool, busy: bool) -> String {
    let (head, figures) = go_parts(buy, lots, count, plan, armed, busy);
    if figures.is_empty() {
        head
    } else {
        format!("{head} · {}", figures.join(" / "))
    }
}

/// The Go button's words and its figures apart: ("Buy 0.05", ["+$5.00", "−$35.00"]).
pub fn go_parts(buy: bool, lots: Lots, count: usize, plan: Option<&TicketPlan>, armed: bool, busy: bool) -> (String, Vec<String>) {
    if busy {
        return ("Sending…".into(), Vec::new());
    }
    if !armed {
        return ("Locked".into(), Vec::new());
    }
    let side = if buy { "Buy" } else { "Sell" };
    let head = if count > 1 { format!("{side} {count} × {lots:.2}") } else { format!("{side} {lots:.2}") };
    let n = count as f64;
    let figures = plan
        .map(|p| {
            [p.target, p.stop]
                .into_iter()
                .flatten()
                .map(|b| theme::fmt_signed_money(b.amount.get() * n))
                .collect()
        })
        .unwrap_or_default();
    (head, figures)
}

/// The note line's hint when there is no recent result (D3.1, D3.9): it follows whether the
/// ticket has a plan it could send.
pub fn note_hint(armed: bool, has_quote: bool, has_plan: bool) -> &'static str {
    if !armed {
        "Turn the switch on to place orders."
    } else if !has_quote {
        "Waiting for a price from MetaTrader 5."
    } else if has_plan {
        "Fills at the market price. A target or stop that is on is set from the fill."
    } else {
        "Enter lots, and turn on the profit target, the stop, or both."
    }
}

fn side_word(side: &str) -> String {
    let mut s = side.to_string();
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}

/// The note line after a send (D3.9), and whether it is an error: one fill with its levels,
/// several with their spread of prices and totals, or how far a batch got before it stopped.
pub fn result_note(o: &OrderOutcome) -> (String, bool) {
    let last = o.fills.last();
    let each = last.map_or_else(String::new, |f| format!("{} {:.2}", side_word(&f.side), f.volume));
    let levels = |f: &crate::engine::Fill| {
        let mut parts = Vec::new();
        if f.tp > 0.0 {
            parts.push(format!("target {} ({})", theme::fmt_level(f.tp), theme::fmt_signed_money(f.profit)));
        }
        if f.sl > 0.0 {
            parts.push(format!("stop {} ({})", theme::fmt_level(f.sl), theme::fmt_signed_money(f.loss)));
        }
        if parts.is_empty() { "No target or stop.".to_string() } else { parts.join(", ") }
    };
    match (o.fills.len(), &o.error, last) {
        (1, None, Some(f)) => (format!("{each} filled at {}. {}", theme::fmt_level(f.price), levels(f)), false),
        (n, None, Some(f)) => {
            let mut outcome = Vec::new();
            if o.use_profit {
                outcome.push(format!("{} if every target is hit", theme::fmt_signed_money(o.fills.iter().map(|f| f.profit).sum())));
            }
            if o.use_loss {
                outcome.push(format!("{} if every stop is hit", theme::fmt_signed_money(o.fills.iter().map(|f| f.loss).sum())));
            }
            (format!("{n} × {each} filled, from {} to {}. {}", theme::fmt_level(o.fills[0].price), theme::fmt_level(f.price), outcome.join(". ")), false)
        }
        (0, Some(e), _) => (e.clone(), true),
        (n, Some(e), _) => (format!("{n} of {} filled, then stopped: {e}", o.want), true),
        _ => (String::new(), false),
    }
}

/// A band's second line (D3.4, D3.5): `3,778.600 · Up $5.000 · +$25.00 if hit`, `if all 3 hit`
/// for several orders, or why it shows nothing.
pub fn band_text(band: Option<&Band>, on: bool, level: Level, buy: bool, count: usize) -> String {
    if !on {
        return match level {
            Level::Target => "Off · No take profit on this order.".into(),
            Level::Stop => "Off · No stop loss on this order.".into(),
        };
    }
    let Some(b) = band else { return theme::PLACEHOLDER.into() };
    let up = match level {
        Level::Target => buy,
        Level::Stop => !buy,
    };
    let hit = if count > 1 { format!("if all {count} hit") } else { "if hit".into() };
    format!(
        "{} · {} ${:.3} · {} {hit}",
        theme::fmt_level(b.price.get()),
        if up { "Up" } else { "Down" },
        b.distance,
        theme::fmt_signed_money(b.amount.get() * count as f64)
    )
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The ticket's fixed height (the value boxes and quick amounts of Mulla's pick "B", 2026-12-12;
/// the room came from the account strip moving to the top bar, plus the compact Auto-BE toggle).
pub const TICKET_H: f32 = 642.0;
/// The note line's fixed room: two lines.
const NOTE_H: f32 = 32.0;
const ROW_H: f32 = 30.0;
/// The label column of the Orders row.
const LABEL_W: f32 = 64.0;
/// A tile's heading line: its name, and Safe or the band's switch at the right.
const HEAD_H: f32 = 20.0;
/// The quick amounts' row.
const CHIPS_H: f32 = 22.0;
/// The room between the rows of a tile.
const TILE_GAP: f32 = 6.0;
/// Quick amounts (Mulla's pick "B"): lots, the target's and the stop's dollars.
const LOT_CHIPS: [f64; 5] = [0.01, 0.02, 0.03, 0.05, 0.10];
pub const TP_CHIPS: [f64; 5] = [3.0, 5.0, 10.0, 20.0, 50.0];
pub const SL_CHIPS: [f64; 5] = [10.0, 20.0, 35.0, 50.0, 100.0];

/// The lot chips the rule allows: none under the broker's minimum or over today's per-order cap.
pub fn lot_chips(rule: &StepRule) -> Vec<f64> {
    LOT_CHIPS.into_iter().filter(|v| *v >= rule.min - 1e-9 && *v <= rule.max + 1e-9).collect()
}
/// The Sell and Buy price tiles.
const SIDE_H: f32 = 40.0;
/// Inside a tile: the room after its edge and before its right side.
const TILE_PAD: f32 = 6.0;
/// The Orders row inside the Lots tile.
const ORDERS_ROW_H: f32 = ROW_H;
/// The Lots tile: heading, value box, quick amounts and the Orders row (36 px with "Any" on and
/// its stepper). A band's tile: heading, value box, quick amounts and its line.
const LOTS_TILE_H: f32 = 6.0 + HEAD_H + widgets::VALUE_BOX_H + CHIPS_H + 36.0 + 3.0 * TILE_GAP;
const BAND_TILE_H: f32 = 6.0 + HEAD_H + widgets::VALUE_BOX_H + CHIPS_H + 18.0 + 3.0 * TILE_GAP;
/// The compact Auto-BE toggle tile under Stop loss.
const AUTOBE_TILE_H: f32 = 28.0;

/// Where the ticket's Go button was drawn (tests click it).
pub struct TicketOutput {
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the ticket's tests"))]
    pub go: egui::Rect,
    /// How far any tile's content or the note runs past its room (at most 0 when all fit).
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the ticket's tests"))]
    pub overflow: f32,
}

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> TicketOutput {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TICKET_H), Sense::hover());
    // Tinted by side, as the old ticket (D3.1).
    let tint = if state.side_buy { theme::UP } else { theme::DOWN };
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, tint.gamma_multiply(0.45)), StrokeKind::Inside);
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(theme::CARD_PADDING as f32)));
    // Narrowed, never widened: inside a scrolled tab the ticket must not draw or take clicks
    // outside the tab's own clip.
    body.shrink_clip_rect(rect);
    let (go, overflow) = ticket_body(&mut body, engine, snap, state);

    let guard_open = snap.guard.as_ref().is_none_or(|g| g.can_trade);
    if !guard_open {
        if let Some(g) = snap.guard.clone() {
            widgets::overlay(ui, "ticket_lock", rect, |ui| lock_overlay(ui, engine, &g, state));
        }
    }
    TicketOutput { go, overflow }
}

fn ticket_body(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> (egui::Rect, f32) {
    if state.auto_be_synced_default != Some(snap.config.auto_be.default_on) {
        state.auto_be = snap.config.auto_be.default_on;
        state.auto_be_synced_default = Some(snap.config.auto_be.default_on);
    }
    let card_bottom = ui.max_rect().bottom();
    let mut overflow = f32::MIN;
    ui.spacing_mut().item_spacing.y = 6.0;
    let spec = snap.desk.as_ref().and_then(|d| d.spec.as_ref());
    let step = spec.map_or(0.01, |s| s.volume_step);
    let min = spec.map_or(0.01, |s| s.volume_min);
    let value_per_lot = spec.map(|s| s.value_per_lot);
    let tick = spec.map_or(0.01, |s| s.tick_size);
    let cap = snap.guard.as_ref().map_or(snap.config.discipline.max_order_lots, |g| g.effective_rules.max_order_lots).get();
    let quote = snap.tick.as_ref().map(|t| (Price::new(t.bid), Price::new(t.ask)));
    let guard_open = snap.guard.as_ref().is_none_or(|g| g.can_trade);
    let mut go_rect = egui::Rect::NOTHING;
    let mut has_plan = false;

    // Header: title and the armed switch (starts locked).
    ui.horizontal(|ui| {
        ui.label(RichText::new("New order").font(theme::font_semibold(theme::FONT_TITLE)).color(theme::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            widgets::switch(ui, &mut state.ticket_armed).on_hover_text("Lock/Unlock new orders");
            ui.label(RichText::new(if state.ticket_armed { "Live" } else { "Locked" }).size(theme::FONT_SMALL).color(if state.ticket_armed { theme::GOLD } else { theme::TEXT_MUTED }));
        });
    });

    ui.add_enabled_ui(state.ticket_armed, |ui| {
        // Sell | Buy with live prices.
        // Two price tiles (Mulla's mix, 2026-12-11): the chosen side outlined in its colour.
        side_tiles(ui, &mut state.side_buy, quote);

        // The counter-trend warning keeps its line whether or not it shows.
        let warning = snap
            .config
            .discipline
            .warn_counter_trend
            .then(|| counter_trend_warning(snap.radar.as_ref().and_then(|r| r.trend_15m.as_ref()), state.side_buy))
            .flatten();
        let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
        if let Some(w) = warning {
            ui.painter().text(line.left_center(), Align2::LEFT_CENTER, w, theme::font_semibold(theme::FONT_SMALL), theme::WARNING);
        }

        // Lots and Orders share a tile with a neutral edge.
        let rule = StepRule::lots(step, min, cap);
        let mut lots_changed = false;
        let ((), over) = edged_tile(ui, LOTS_TILE_H, theme::BORDER_POPOVER, |ui| {
        // Heading: "Lots", and the radar's safe size at the right (gold, a click takes it).
        let safe = snap.radar.as_ref().map(|r| r.suggested_lot);
        if tile_head(ui, "Lots", theme::TEXT_SECONDARY, |ui| safe_lot(ui, safe)) {
            if let Some(s) = safe {
                // Kept inside the broker's minimum and the guard's per-order cap, as a step is.
                state.lots_str = rule.plain(rule.apply(s, 0));
            }
        }
        ui.add_space(TILE_GAP);
        lots_changed = widgets::value_box(ui, "lots", &rule, &mut state.lots_str, "");
        ui.add_space(TILE_GAP);
        let current = state.lots_str.trim().parse::<f64>().ok();
        if let Some(v) = widgets::amount_chips(ui, "lot_chips", &rule, &lot_chips(&rule), current, "") {
            state.lots_str = rule.plain(v);
        }
        ui.add_space(TILE_GAP);

        // Orders: 1-5, or Any with its own stepper (1-20) in the same row; Any again goes back.
        ui.horizontal(|ui| {
            ui.set_height(ORDERS_ROW_H);
            field_label(ui, "Orders");
            if state.count_any {
                if ui.add(egui::Button::new(RichText::new("Any").size(theme::FONT_SMALL)).selected(true).min_size(Vec2::new(36.0, 24.0))).on_hover_text("Back to 1-5").clicked() {
                    (state.count_any, state.count) = (false, state.count.min(5));
                }
                let mut n = state.count as f64;
                if widgets::stepper(ui, "count", &StepRule::count(), &mut n, 40.0) {
                    state.count = n as usize;
                }
            } else {
                for n in 1..=5 {
                    let on = state.count == n;
                    if ui.add(egui::Button::new(RichText::new(n.to_string()).size(theme::FONT_SMALL)).selected(on).min_size(Vec2::new(26.0, 24.0))).clicked() {
                        state.count = n;
                    }
                }
                if ui.add(egui::Button::new(RichText::new("Any").size(theme::FONT_SMALL)).min_size(Vec2::new(36.0, 24.0))).clicked() {
                    (state.count_any, state.count) = (true, 5);
                }
            }
        });
        });
        overflow = overflow.max(over);

        // Lots the broker and the guard would take: inside the broker's minimum and maximum and
        // today's per-order cap (D3.2); anything else gives no plan, so nothing to send.
        let lots = state.sendable_lots(snap);
        let target = state.amount(Level::Target);
        let stop = state.amount(Level::Stop);
        let plan = match (lots, quote, value_per_lot) {
            (Some(l), Some(q), Some(vpl)) => Some(ticket_plan(state.side_buy, l, state.count, target, stop, q, vpl, tick)),
            _ => None,
        };

        // Take profit and stop loss.
        // Take profit and stop loss, each in a tile with its colour edge and its switch inside.
        for level in [Level::Target, Level::Stop] {
            let edge = if state.band_on(level) { band_color(level) } else { theme::BORDER_POPOVER };
            let ((), over) = edged_tile(ui, BAND_TILE_H, edge, |ui| band_row(ui, state, level, plan.as_ref()));
            overflow = overflow.max(over);
        }

        // Per-trade Auto-BE toggle tile (armed when switched on and eligible).
        let ab_eligible = auto_be_is_eligible(&snap.config.auto_be, plan.as_ref(), state.use_tp);
        let ab_active = state.auto_be && ab_eligible;
        let ab_edge = if ab_active { theme::GOLD } else { theme::BORDER_POPOVER };
        let ((), over) = edged_tile(ui, AUTOBE_TILE_H, ab_edge, |ui| auto_be_row(ui, snap, state, plan.as_ref()));
        overflow = overflow.max(over);

        // The basis line (D3.6).
        let basis = plan.map_or_else(
            || theme::PLACEHOLDER.to_string(),
            |p| format!("Entry now {} · Spread cost {} · {} per $1", theme::fmt_level(p.entry.get()), theme::fmt_signed_money(-p.spread_cost.get()), theme::fmt_money(p.per_dollar.get())),
        );
        ui.label(RichText::new(basis).font(theme::font_numbers(theme::FONT_SMALL)).color(theme::TEXT_MUTED));

        // Go. Keep disabled on the exact frame Lots mutated (e.g. blur-clamping an out-of-range
        // typo like "50" -> "2.00") so clicking a disabled Go can never fire a clamped order.
        let bands_ok = (!state.use_tp || target.is_some()) && (!state.use_sl || stop.is_some());
        let ready = can_send(state.ticket_armed, plan.is_some() && bands_ok, snap.busy_trade, guard_open) && !lots_changed;
        let lots_shown = lots.unwrap_or(Lots::ZERO);
        // Under the guard's lock the button reads "Locked", like an unarmed ticket.
        let armed_open = state.ticket_armed && guard_open;
        let (head, figures) = go_parts(state.side_buy, lots_shown, state.count, plan.as_ref(), armed_open, snap.busy_trade);
        let (fill, text) = if state.side_buy { (theme::UP, Color32::BLACK) } else { (theme::DOWN, Color32::WHITE) };
        let go = egui::Button::new("").fill(fill).min_size(Vec2::new(ui.available_width(), 36.0));
        let resp = ui.add_enabled(ready, go);
        go_rect = resp.rect;
        // The words at the left after the side's arrow, the target and stop figures at the right.
        let p = ui.painter_at(resp.rect);
        // An unarmed ticket's painter already fades; the words keep the button's own colour.
        let tc = text;
        let cy = resp.rect.center().y;
        let mut x = resp.rect.left() + 12.0;
        if armed_open && !snap.busy_trade {
            widgets::triangle(&p, Pos2::new(x + 4.0, cy), state.side_buy, tc);
            x += 16.0;
        }
        p.text(Pos2::new(x, cy), Align2::LEFT_CENTER, &head, theme::font_semibold(theme::FONT_BODY), tc);
        let mut rx = resp.rect.right() - 12.0;
        for (i, f) in figures.iter().enumerate().rev() {
            let c = if i == 0 { tc } else { tc.gamma_multiply(0.75) };
            let r = p.text(Pos2::new(rx, cy), Align2::RIGHT_CENTER, f, theme::font_numbers(theme::FONT_BODY), c);
            rx = r.left() - 10.0;
        }
        let resp = resp.on_hover_text(go_label(state.side_buy, lots_shown, state.count, plan.as_ref(), armed_open, snap.busy_trade));
        if resp.clicked() {
            if let Some(l) = lots {
                let side = if state.side_buy { "buy" } else { "sell" }.to_string();
                let count = state.count;
                // One order again after each send (D3.3).
                (state.count, state.count_any) = (1, false);
                // Milliseconds, so a second send in the same second shows its own result.
                state.sent_at = Some(chrono::Utc::now().timestamp_millis());
                // A refusal before sending (the guard, demo mode) comes back here; a send's fills
                // or error come back as the engine's `last_order`.
                let ab_eligible = auto_be_is_eligible(&snap.config.auto_be, plan.as_ref(), state.use_tp);
                state.send_error = engine.place_orders(side, l, target, stop, count, state.auto_be && ab_eligible).err();
            }
        }
        has_plan = plan.is_some() && bands_ok;
    });

    // The note line, two lines at most: the last send's result, else a hint.
    let sent = state.sent_at;
    let result = snap.last_order.as_ref().filter(|o| sent.is_some_and(|t| o.at_ms >= t)).map(result_note);
    let (text, color) = match (result, &state.send_error) {
        (Some((text, error)), _) => (text, if error { theme::DOWN } else { theme::TEXT_SECONDARY }),
        (None, Some(e)) if sent.is_some() => (e.clone(), theme::DOWN),
        _ => (note_hint(state.ticket_armed, quote.is_some(), has_plan).to_string(), theme::TEXT_MUTED),
    };
    let (note, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), NOTE_H), Sense::hover());
    let mut note_ui = ui.new_child(egui::UiBuilder::new().max_rect(note));
    note_ui.shrink_clip_rect(note);
    // Two lines show; the whole text (a long bridge error ends with what to do) is on hover.
    note_ui.label(RichText::new(&text).size(theme::FONT_SMALL).color(color)).on_hover_text(&text);
    (go_rect, overflow.max(note.bottom() - card_bottom))
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, ROW_H), Sense::hover());
    ui.painter().text(Pos2::new(rect.left(), rect.center().y), Align2::LEFT_CENTER, text, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
}

/// The colour of a band that is on: the target green, the stop red (Mulla, 2026-12-11).
pub fn band_color(level: Level) -> Color32 {
    match level {
        Level::Target => theme::UP,
        Level::Stop => theme::DOWN,
    }
}

fn auto_be_is_eligible(ab_cfg: &crate::config::AutoBeConfig, plan: Option<&TicketPlan>, tp_on: bool) -> bool {
    let clean = ab_cfg.sanitized();
    if !tp_on {
        return clean.min_move > 0.05;
    }
    let Some(dist) = plan.and_then(|p| p.target.map(|b| b.distance)) else {
        return true;
    };
    let move_needed = (dist * (clean.trigger_pct / 100.0)).max(clean.min_move);
    dist > 0.05 && move_needed < dist - 0.02
}

fn auto_be_row(ui: &mut egui::Ui, snap: &LiveSnapshot, state: &mut CockpitState, plan: Option<&TicketPlan>) {
    let ab_cfg = snap.config.auto_be.sanitized();
    let tp_on = state.use_tp;
    let can_toggle = tp_on || ab_cfg.min_move > 0.05;
    let eligible = auto_be_is_eligible(&ab_cfg, plan, tp_on);
    let active = state.auto_be && eligible;
    let subtitle = if !tp_on {
        if ab_cfg.min_move <= 0.05 {
            "Needs TP or min move".to_string()
        } else if active {
            if let Some(entry) = plan.map(|p| p.entry.get()) {
                let trig = if state.side_buy { entry + ab_cfg.min_move } else { entry - ab_cfg.min_move };
                format!("At {} (+${:.2})", theme::fmt_level(trig), ab_cfg.min_move)
            } else {
                format!("At +${:.2} move", ab_cfg.min_move)
            }
        } else {
            format!("At +${:.2} move", ab_cfg.min_move)
        }
    } else if let Some((entry, dist)) = plan.and_then(|p| p.target.map(|b| (p.entry.get(), b.distance))) {
        let move_needed = (dist * (ab_cfg.trigger_pct / 100.0)).max(ab_cfg.min_move);
        if dist <= 0.05 || move_needed >= dist - 0.02 {
            format!("Target too small (min ${:.2})", ab_cfg.min_move)
        } else if active {
            let trig = if state.side_buy { entry + move_needed } else { entry - move_needed };
            format!("At {} ({:.0}%)", theme::fmt_level(trig), ab_cfg.trigger_pct)
        } else {
            format!("{:.0}% of target \u{b7} min ${:.2}", ab_cfg.trigger_pct, ab_cfg.min_move)
        }
    } else {
        format!("{:.0}% of target \u{b7} min ${:.2}", ab_cfg.trigger_pct, ab_cfg.min_move)
    };
    let trail_note = if ab_cfg.trail_enabled {
        format!(" Then Hillclimb trails ${:.2} behind price (step ${:.2}).", ab_cfg.trail_distance, ab_cfg.trail_step)
    } else {
        String::new()
    };
    let tip = if tp_on {
        format!(
            "Per-trade Auto-BE: moves stop to entry once price reaches {:.0}% of target and at least ${:.2} gold move.{trail_note} Configure in Guard.",
            ab_cfg.trigger_pct, ab_cfg.min_move
        )
    } else {
        format!(
            "Per-trade Auto-BE (no TP): moves stop to entry once price moves ${:.2} in your favour.{trail_note} Configure in Guard.",
            ab_cfg.min_move
        )
    };
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, 20.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_enabled_ui(can_toggle, |ui| {
            widgets::switch(ui, &mut state.auto_be).on_hover_text(&tip);
        });
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let title_col = if active { theme::GOLD } else if can_toggle { theme::TEXT_SECONDARY } else { theme::TEXT_MUTED };
            let sub_col = if active { theme::TEXT_SECONDARY } else { theme::TEXT_MUTED };
            ui.label(RichText::new("Auto-BE").size(theme::FONT_SMALL + 1.0).color(title_col)).on_hover_text(&tip);
            ui.add_space(4.0);
            ui.label(RichText::new(subtitle).font(theme::font_numbers(theme::FONT_SMALL)).color(sub_col)).on_hover_text(&tip);
        });
    });
}

fn band_row(ui: &mut egui::Ui, state: &mut CockpitState, level: Level, plan: Option<&TicketPlan>) {
    let (name, tip, chips) = match level {
        Level::Target => ("Take profit", "Turn the target on or off.", &TP_CHIPS),
        Level::Stop => ("Stop loss", "Turn the stop on. It starts at the profit amount.", &SL_CHIPS),
    };
    let on = state.band_on(level);
    let color = if on { band_color(level) } else { theme::TEXT_SECONDARY };
    // Heading: the band's name, and its switch at the right.
    let mut switched = on;
    tile_head(ui, name, color, |ui| {
        widgets::switch(ui, &mut switched).on_hover_text(tip);
        false
    });
    if switched != on {
        state.set_band(level, switched);
    }
    ui.add_space(TILE_GAP);
    let rule = StepRule::dollars();
    let text = match level {
        Level::Target => &mut state.tp_str,
        Level::Stop => &mut state.sl_str,
    };
    // Typing or a step turns the band on directly without overwriting the user's typed SL with TP.
    if widgets::value_box(ui, name, &rule, text, "$") {
        match level {
            Level::Target => state.use_tp = true,
            Level::Stop => state.use_sl = true,
        }
    }
    ui.add_space(TILE_GAP);
    let current = state.band_on(level).then(|| state.amount_value(level));
    if let Some(v) = widgets::amount_chips(ui, &format!("{name} chips"), &rule, chips, current, "$") {
        state.set_amount_value(level, v);
    }
    ui.add_space(TILE_GAP);
    let band = plan.and_then(|p| match level {
        Level::Target => p.target,
        Level::Stop => p.stop,
    });
    // Its price, distance and "if hit".
    let text = band_text(band.as_ref(), state.band_on(level), level, state.side_buy, state.count);
    ui.label(RichText::new(text).font(theme::font_numbers(theme::FONT_SMALL)).color(if state.band_on(level) { band_color(level) } else { theme::TEXT_MUTED }));
}

/// A tile's heading line: `name` at the left, `right` at the right; returns what `right` returns.
fn tile_head(ui: &mut egui::Ui, name: &str, color: Color32, right: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, HEAD_H), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let r = right(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(RichText::new(name).size(theme::FONT_SMALL + 1.0).color(color));
        });
        r
    })
    .inner
}

/// The radar's safe size ("Safe 0.03", gold, clickable); true when it was clicked.
fn safe_lot(ui: &mut egui::Ui, safe: Option<f64>) -> bool {
    let Some(lot) = safe else { return false };
    let resp = ui
        .add(egui::Label::new(RichText::new(format!("Safe {lot:.2}")).font(theme::font_numbers(theme::FONT_SMALL)).color(theme::GOLD)).sense(Sense::click()))
        .on_hover_text("Auto-scaled to your current equity; click to use it");
    if resp.hovered() {
        ui.painter().hline(resp.rect.x_range(), resp.rect.bottom(), Stroke::new(1.0_f32, theme::GOLD));
    }
    resp.clicked()
}

/// Sell and Buy as two price tiles; the chosen side outlined in its colour on a light wash.
fn side_tiles(ui: &mut egui::Ui, side_buy: &mut bool, quote: Option<(Price, Price)>) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, SIDE_H), Sense::hover());
    let half = (w - 6.0) / 2.0;
    for (i, buy) in [false, true].into_iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(i as f32 * (half + 6.0), 0.0), Vec2::new(half, SIDE_H));
        let resp = ui.interact(r, ui.id().with(("side", buy)), Sense::click());
        let on = *side_buy == buy;
        let col = if buy { theme::UP } else { theme::DOWN };
        let fill = if on { col.gamma_multiply(0.12) } else if resp.hovered() { theme::BG_HOVER } else { Color32::TRANSPARENT };
        let painter = ui.painter();
        painter.rect(r, CornerRadius::same(theme::RADIUS_S), fill, Stroke::new(1.0_f32, if on { col } else { theme::BORDER }), StrokeKind::Inside);
        let word = if buy { "BUY" } else { "SELL" };
        let price = quote.map_or_else(|| theme::PLACEHOLDER.to_string(), |(b, a)| theme::fmt_price(if buy { a.get() } else { b.get() }));
        painter.text(r.center() - Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, word, theme::font_semibold(10.0), if on { col } else { theme::TEXT_MUTED });
        painter.text(r.center() + Vec2::new(0.0, 7.0), Align2::CENTER_CENTER, price, theme::font_numbers(theme::FONT_BODY), if on { col } else { theme::TEXT_SECONDARY });
        if resp.clicked() {
            *side_buy = buy;
        }
    }
}

/// A dark tile with a colour edge, as the radar and the status line; `content` lays out inside.
/// Returns what `content` returns and how far it ran past the tile's inner room.
fn edged_tile<R>(ui: &mut egui::Ui, h: f32, edge: Color32, content: impl FnOnce(&mut egui::Ui) -> R) -> (R, f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, theme::BG_BASE);
    ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, h)), CornerRadius::ZERO, edge);
    let inner = Rect::from_min_max(rect.min + Vec2::new(3.0 + TILE_PAD, 3.0), rect.max - Vec2::new(TILE_PAD, 3.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    child.shrink_clip_rect(rect);
    child.spacing_mut().item_spacing.y = 0.0;
    let r = content(&mut child);
    let used = child.min_rect();
    (r, (used.bottom() - inner.bottom()).max(used.right() - inner.right()))
}

fn lock_overlay(ui: &mut egui::Ui, engine: &Arc<Engine>, g: &crate::discipline::GuardSnapshot, state: &mut CockpitState) {
    // Below the ticket's dimmed title, with today's strings.
    ui.add_space(30.0);
    let title = if g.state == GuardStateKind::Locked { "IRON GUARD — TRADING LOCKED FOR TODAY" } else { "IRON GUARD — ANTI-TILT COOLDOWN" };
    ui.label(RichText::new(title).font(theme::font_semibold(theme::FONT_BODY)).color(theme::DOWN));
    if let Some(ref r) = g.lock_reason {
        ui.label(RichText::new(r).size(theme::FONT_SMALL).color(theme::TEXT));
    } else if let Some(ref r) = g.cooldown_reason {
        ui.label(RichText::new(format!("{r} ({} left)", theme::fmt_duration(g.cooldown_remaining_secs))).size(theme::FONT_SMALL).color(theme::TEXT));
    }
    ui.label(RichText::new("Closing positions and moving stops still work.").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
    if g.allow_override && g.override_count >= 1 {
        ui.add_space(6.0);
        ui.label(RichText::new("Already overridden once today. This lock holds until tomorrow.").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
    } else if g.allow_override {
        ui.add_space(6.0);
        ui.collapsing(RichText::new("Emergency Override (not recommended)").size(theme::FONT_SMALL).color(theme::TEXT_MUTED), |ui| {
            ui.label(RichText::new(format!("Type exact phrase: {UNLOCK_PHRASE}")).size(theme::FONT_SMALL).color(theme::WARNING));
            ui.text_edit_singleline(&mut state.override_input);
            if let Some(ref err) = state.override_err {
                ui.label(RichText::new(err).color(theme::DOWN).size(theme::FONT_SMALL));
            }
            if ui.button("Unlock Override").clicked() {
                match engine.try_override_lock(&state.override_input) {
                    Ok(()) => {
                        state.override_input.clear();
                        state.override_err = None;
                    }
                    Err(e) => state.override_err = Some(e),
                }
            }
        });
    }
}


/// The ticket's counter-trend line: the side picked against the plain 15m trend (EMA20 against
/// EMA50), the same arrow the radar card shows. A reminder only; it never blocks.
pub fn counter_trend_warning(trend_15m: Option<&TrendDir>, side_buy: bool) -> Option<String> {
    let (trend, picked) = match (trend_15m?, side_buy) {
        (TrendDir::Up, false) => ("UP", "SELL"),
        (TrendDir::Down, true) => ("DOWN", "BUY"),
        _ => return None,
    };
    Some(format!("[!] Counter-trend: the 15m trend is {trend}, you selected {picked}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(v: f64) -> Price {
        Price::new(v)
    }
    fn usd(v: f64) -> Dollars {
        Dollars::new(v)
    }
    fn lot(v: f64) -> Lots {
        Lots::new(v)
    }
    const QUOTE: (f64, f64) = (3773.46, 3773.60);

    fn plan(buy: bool, lots: f64, count: usize, tp: Option<f64>, sl: Option<f64>) -> TicketPlan {
        ticket_plan(buy, lot(lots), count, tp.map(usd), sl.map(usd), (px(QUOTE.0), px(QUOTE.1)), 100.0, 0.01)
    }

    #[test]
    fn the_counter_trend_line_reads_the_plain_15m_trend() {
        let line = |t: Option<TrendDir>, buy| counter_trend_warning(t.as_ref(), buy);
        assert_eq!(line(Some(TrendDir::Up), false).as_deref(), Some("[!] Counter-trend: the 15m trend is UP, you selected SELL."));
        assert_eq!(line(Some(TrendDir::Down), true).as_deref(), Some("[!] Counter-trend: the 15m trend is DOWN, you selected BUY."));
        assert_eq!(line(Some(TrendDir::Up), true), None, "with the trend");
        assert_eq!(line(Some(TrendDir::Down), false), None, "with the trend");
        assert_eq!(line(Some(TrendDir::Flat), true), None, "no trend");
        assert_eq!(line(None, false), None, "no 15m read yet");
    }

    #[test]
    fn a_buy_enters_at_the_ask_and_its_bands_sit_where_the_amounts_put_them() {
        // Mulla's case: 0.05 lots, a $25 target, buy at the ask 3,773.60: 25 / (0.05 x 100) = $5.
        let p = plan(true, 0.05, 1, Some(25.0), Some(35.0));
        assert_eq!(p.entry, px(3773.60));
        assert_eq!(p.target, Some(Band { price: px(3778.60), distance: 3778.60 - 3773.60, amount: usd(25.0) }));
        // The stop: $35 is $7 below, at 3,766.60, worth −$35.
        let stop = p.stop.unwrap();
        assert_eq!((stop.price, stop.amount), (px(3766.60), usd(-35.0)));
        // Spread 0.14 x 0.05 x 100 = $0.70; $5.00 per $1 of move.
        assert_eq!((p.spread_cost, p.per_dollar), (usd(0.70), usd(5.0)));
    }

    #[test]
    fn a_sell_enters_at_the_bid_and_several_orders_add_up() {
        // 3 sells of 0.10 at the bid 3,773.46, $25 target each: 25 / 10 = $2.50 below.
        let p = plan(false, 0.10, 3, Some(25.0), None);
        assert_eq!(p.entry, px(3773.46));
        assert_eq!(p.target.unwrap().price, px(3770.96));
        assert_eq!(p.stop, None);
        // Spread on all three: 0.14 x 0.30 x 100 = $4.20; $30 per $1.
        assert_eq!((p.spread_cost, p.per_dollar), (usd(4.20), usd(30.0)));
        assert_eq!(go_label(false, lot(0.10), 3, Some(&p), true, false), "Sell 3 × 0.10 · +$75.00");
    }

    #[test]
    fn the_amount_shown_is_the_snapped_levels() {
        // $10 on 0.03 lots is $3.333 away: 3,776.9333 snaps to 3,776.93, worth $9.99.
        let p = plan(true, 0.03, 1, Some(10.0), None);
        assert_eq!(p.target.unwrap().price, px(3776.93));
        assert_eq!(p.target.unwrap().amount, usd(9.99));
    }

    #[test]
    fn the_go_label_and_the_note_line() {
        let p = plan(true, 0.05, 1, Some(5.0), Some(35.0));
        assert_eq!(go_label(true, lot(0.05), 1, Some(&p), true, false), "Buy 0.05 · +$5.00 / \u{2212}$35.00");
        assert_eq!(go_label(true, lot(0.05), 1, Some(&p), false, false), "Locked");
        assert_eq!(go_label(true, lot(0.05), 1, Some(&p), true, true), "Sending…");
        assert_eq!(go_label(true, lot(0.05), 1, None, true, false), "Buy 0.05");
        // The Go button draws its words at the left and the figures at the right (Mulla's mix).
        assert_eq!(go_parts(true, lot(0.05), 1, Some(&p), true, false), ("Buy 0.05".to_string(), vec!["+$5.00".to_string(), "\u{2212}$35.00".to_string()]));
        assert_eq!(go_parts(true, lot(0.05), 1, Some(&p), false, false), ("Locked".to_string(), vec![]));
        assert_eq!(go_parts(true, lot(0.05), 1, None, true, false), ("Buy 0.05".to_string(), vec![]));
        assert_eq!(note_hint(false, true, true), "Turn the switch on to place orders.");
        assert_eq!(note_hint(true, false, true), "Waiting for a price from MetaTrader 5.");
        assert_eq!(note_hint(true, true, true), "Fills at the market price. A target or stop that is on is set from the fill.");
        assert_eq!(note_hint(true, true, false), "Enter lots, and turn on the profit target, the stop, or both.");
    }

    #[test]
    fn band_lines() {
        let p = plan(true, 0.05, 1, Some(25.0), Some(35.0));
        assert_eq!(band_text(p.target.as_ref(), true, Level::Target, true, 1), "3,778.600 · Up $5.000 · +$25.00 if hit");
        assert_eq!(band_text(p.stop.as_ref(), true, Level::Stop, true, 1), "3,766.600 · Down $7.000 · \u{2212}$35.00 if hit");
        let three = plan(true, 0.05, 3, Some(25.0), None);
        assert!(band_text(three.target.as_ref(), true, Level::Target, true, 3).ends_with("+$75.00 if all 3 hit"));
        assert_eq!(band_text(None, false, Level::Stop, true, 1), "Off · No stop loss on this order.");
        assert_eq!(band_text(None, true, Level::Target, true, 1), "-");
    }

    #[test]
    fn the_quick_amounts_stay_inside_the_rules() {
        use crate::ui::widgets::StepRule;
        // A per-order cap of 0.05 leaves out 0.10; the broker's minimum leaves out what is under it.
        assert_eq!(lot_chips(&StepRule::lots(0.01, 0.01, 0.05)), vec![0.01, 0.02, 0.03, 0.05]);
        assert_eq!(lot_chips(&StepRule::lots(0.01, 0.02, 2.0)), vec![0.02, 0.03, 0.05, 0.10]);
        assert_eq!((TP_CHIPS, SL_CHIPS), ([3.0, 5.0, 10.0, 20.0, 50.0], [10.0, 20.0, 35.0, 50.0, 100.0]));
    }

    #[test]
    fn a_step_turns_its_band_on_and_the_stop_starts_at_the_profit() {
        let mut s = CockpitState::default();
        s.use_tp = false;
        s.set_amount_value(Level::Target, 26.0);
        assert!(s.use_tp);
        assert_eq!(s.amount(Level::Target), Some(usd(26.0)));
        // Turning the stop on starts it at the profit amount (D3.5).
        s.use_sl = false;
        s.set_band(Level::Stop, true);
        assert_eq!(s.amount(Level::Stop), Some(usd(26.0)));
        // A band that is off has no amount, whatever is typed.
        s.set_band(Level::Target, false);
        assert_eq!(s.amount(Level::Target), None);
    }

    fn fill(side: &str, price: f64, tp: f64, sl: f64, profit: f64, loss: f64) -> crate::engine::Fill {
        crate::engine::Fill { side: side.into(), volume: 0.01, price, tp, sl, profit, loss }
    }

    fn outcome(fills: Vec<crate::engine::Fill>, error: Option<&str>, want: usize) -> OrderOutcome {
        OrderOutcome { fills, error: error.map(str::to_string), want, use_profit: true, use_loss: true, at_ms: 0 }
    }

    #[test]
    fn the_result_notes_read_as_the_old_ticket() {
        // D3.9: one fill with its levels.
        let one = outcome(vec![fill("sell", 4123.456, 4124.456, 4122.456, 1.0, -1.0)], None, 1);
        assert_eq!(result_note(&one), ("Sell 0.01 filled at 4,123.456. target 4,124.456 (+$1.00), stop 4,122.456 (\u{2212}$1.00)".to_string(), false));
        let bare = outcome(vec![fill("buy", 4123.456, 0.0, 0.0, 0.0, 0.0)], None, 1);
        assert_eq!(result_note(&bare).0, "Buy 0.01 filled at 4,123.456. No target or stop.");
        // Several, with their totals.
        let three = outcome(vec![fill("buy", 4123.1, 4124.1, 4122.1, 1.0, -1.0), fill("buy", 4123.2, 4124.2, 4122.2, 1.0, -1.0), fill("buy", 4123.3, 4124.3, 4122.3, 1.0, -1.0)], None, 3);
        assert_eq!(result_note(&three).0, "3 × Buy 0.01 filled, from 4,123.100 to 4,123.300. +$3.00 if every target is hit. \u{2212}$3.00 if every stop is hit");
        // Stopped part way, or before any fill.
        let part = outcome(vec![fill("buy", 4123.1, 0.0, 0.0, 0.0, 0.0)], Some("Market closed"), 3);
        assert_eq!(result_note(&part), ("1 of 3 filled, then stopped: Market closed".to_string(), true));
        assert_eq!(result_note(&outcome(vec![], Some("Algo Trading is off"), 1)), ("Algo Trading is off".to_string(), true));
    }

    #[test]
    fn go_sends_nothing_while_the_ticket_is_locked() {
        use crate::demo::{self, DemoState};
        use crate::ui::test_support::Harness;
        let now = chrono::Utc::now().timestamp();
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, now), demo::candle_store(now));
        let snap = engine.state.read().clone();
        for armed in [false, true] {
            let mut state = CockpitState { ticket_armed: armed, ..CockpitState::default() };
            let mut h = Harness::new(Vec2::new(420.0, 700.0));
            h.click_after(|ui| render(ui, &engine, &snap, &mut state).go.center());
            // Unarmed, the click does nothing; armed, it sends (the demo engine refuses it).
            assert_eq!(state.sent_at.is_some(), armed, "armed = {armed}");
            assert_eq!(state.send_error.is_some(), armed);
        }
    }

    #[test]
    fn go_sends_nothing_while_the_guard_is_locked() {
        use crate::demo::{self, DemoState};
        use crate::ui::test_support::Harness;
        let now = chrono::Utc::now().timestamp();
        let engine = Engine::demo(demo::snapshot(DemoState::Locked, now), demo::candle_store(now));
        let snap = engine.state.read().clone();
        assert!(!snap.guard.as_ref().unwrap().can_trade);
        let mut state = CockpitState { ticket_armed: true, ..CockpitState::default() };
        let mut h = Harness::new(Vec2::new(420.0, 700.0));
        h.click_after(|ui| render(ui, &engine, &snap, &mut state).go.center());
        assert_eq!(state.sent_at, None, "the overlay and the disabled button keep the click from Go");
    }

    #[test]
    fn the_target_is_green_and_the_stop_red() {
        assert_eq!((band_color(Level::Target), band_color(Level::Stop)), (theme::UP, theme::DOWN));
    }

    #[test]
    fn every_row_of_the_ticket_fits_its_tile_and_the_card() {
        use crate::demo::{self, DemoState};
        use crate::ui::test_support::Harness;
        let now = chrono::Utc::now().timestamp();
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, now), demo::candle_store(now));
        let snap = engine.state.read().clone();
        for any in [false, true] {
            let mut state = CockpitState { ticket_armed: true, count_any: any, ..CockpitState::default() };
            let mut over = f32::MAX;
            // The narrowest panel's ticket, and a wide one: nothing runs past its tile, down or
            // to the right (the old TP switch sat on its "+$5" button).
            for w in [340.0, 560.0] {
                let mut h = Harness::new(Vec2::new(w + 20.0, 900.0));
                h.frame(|ui| {
                    ui.set_width(w);
                    over = render(ui, &engine, &snap, &mut state).overflow;
                });
                assert!(over <= 0.0, "Any {any}, {w} px: a row runs {over} px past its room");
            }
        }
    }

    #[test]
    fn nothing_goes_out_unless_armed_planned_idle_and_open() {
        assert!(can_send(true, true, false, true));
        assert!(!can_send(false, true, false, true), "locked");
        assert!(!can_send(true, false, false, true), "no plan");
        assert!(!can_send(true, true, true, true), "already sending");
        assert!(!can_send(true, true, false, false), "the guard is locked or cooling down");
    }

    #[test]
    fn auto_be_eligibility_matches_engine_minimum_headroom() {
        use crate::config::AutoBeConfig;
        use crate::model::{Dollars, Price};
        let cfg = AutoBeConfig { default_on: true, trigger_pct: 40.0, min_move: 0.50, ..AutoBeConfig::default() };
        let plan_with_dist = |dist: f64| TicketPlan {
            entry: Price::new(3700.0),
            target: Some(Band { price: Price::new(3700.0 + dist), distance: dist, amount: Dollars::new(dist * 5.0) }),
            stop: None,
            spread_cost: Dollars::new(0.5),
            per_dollar: Dollars::new(5.0),
        };
        // Distance $0.51 -> move_needed = max(0.204, 0.50) = 0.50 >= 0.51 - 0.02 (0.49) -> NOT eligible
        assert!(!auto_be_is_eligible(&cfg, Some(&plan_with_dist(0.51)), true));
        // Distance $0.60 -> move_needed = 0.50 < 0.58 -> eligible
        assert!(auto_be_is_eligible(&cfg, Some(&plan_with_dist(0.60)), true));
        // No-TP mode: eligible when min_move > 0.05, refused when min_move == 0
        assert!(auto_be_is_eligible(&cfg, None, false));
        let zero_min = AutoBeConfig { min_move: 0.0, ..cfg };
        assert!(!auto_be_is_eligible(&zero_min, None, false));
    }
}

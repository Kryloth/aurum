//! The right panel's tab contents and the Orders dock's positions, moved as they were into
//! their new homes (design "Layout"). Later phases rebuild each one.

use crate::config::ConfigDraft;
use crate::discipline::{GuardStateKind, UNLOCK_PHRASE};
use crate::engine::{Engine, LiveSnapshot};
use crate::indicators::{SetupVerdict, TrendDir};
use crate::model::{AccountTrade, Dollars, Lots, Price};
use crate::sound::{self, SoundKind};
use crate::order_math::{amount_at, Level};
use crate::ui::chart::ChartFocus;
use crate::ui::theme;
use crate::ui::widgets::{self, card_frame, tinted_frame};
use chrono::{FixedOffset, TimeZone, Utc};
use egui::{Align2, Color32, Id, Pos2, RichText, Stroke, Vec2};
use std::sync::Arc;
use std::time::Instant;

/// "Done for today" keeps its own 4 s confirm window (as before).
const DONE_DOUBLE_CLICK_GUARD_MS: u128 = 400;

/// The right panel's tabs, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskTab {
    Trade,
    History,
    Guard,
    Market,
    News,
    Settings,
}

impl DeskTab {
    pub const ALL: [DeskTab; 6] = [Self::Trade, Self::History, Self::Guard, Self::Market, Self::News, Self::Settings];

    /// The id used by `--tab` and the saved `ui_state.tab`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Trade => "trade",
            Self::History => "history",
            Self::Guard => "guard",
            Self::Market => "market",
            Self::News => "news",
            Self::Settings => "settings",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id.to_ascii_lowercase())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Trade => "Trade",
            Self::History => "History",
            Self::Guard => "Guard",
            Self::Market => "Market",
            Self::News => "News",
            Self::Settings => "Settings",
        }
    }
}

pub struct CockpitState {
    pub tab: DeskTab,
    pub ticket_armed: bool,
    pub close_unlocked: bool,
    pub side_buy: bool,
    pub lots_str: String,
    pub count: usize,
    pub use_tp: bool,
    pub tp_str: String,
    pub use_sl: bool,
    pub sl_str: String,
    pub override_input: String,
    pub override_err: Option<String>,
    /// The one settings draft the Guard and Settings tabs share (re-synced every frame).
    pub draft: Option<ConfigDraft>,
    pub confirm_done_day: Option<Instant>,
}

impl Default for CockpitState {
    fn default() -> Self {
        Self {
            tab: DeskTab::Trade,
            ticket_armed: false,
            close_unlocked: false,
            side_buy: true,
            lots_str: "0.05".into(),
            count: 1,
            use_tp: true,
            tp_str: "5".into(),
            use_sl: true,
            sl_str: "35".into(),
            override_input: String::new(),
            override_err: None,
            draft: None,
            confirm_done_day: None,
        }
    }
}

impl CockpitState {
    /// Esc with nothing floating open: disarm the ticket and re-lock closing.
    pub fn disarm(&mut self) {
        self.ticket_armed = false;
        self.close_unlocked = false;
    }

    /// A ticket amount from a dragged preview line on the chart: that band turns on.
    pub fn set_amount(&mut self, level: Level, dollars: Dollars) {
        let text = format!("{dollars:.0}");
        match level {
            Level::Target => (self.use_tp, self.tp_str) = (true, text),
            Level::Stop => (self.use_sl, self.sl_str) = (true, text),
        }
    }

    /// The lots an order from the ticket goes out with: the typed lots snapped half up to the
    /// broker's volume step, or `None` when they are not a positive number (the ticket refuses
    /// to send). The chart's preview uses the same figure, so it shows the real levels.
    pub fn order_lots(&self, volume_step: f64) -> Option<Lots> {
        let raw = self.lots_str.trim().parse::<f64>().ok()?;
        (volume_step > 0.0 && raw > 0.0)
            .then(|| (((raw / volume_step) + 0.5).floor() * volume_step * 1e8).round() / 1e8)
            .filter(|v| *v > 0.0)
            .map(Lots::new)
    }

    /// Brings the shared settings draft in line with the live config (call every frame).
    pub fn sync_draft(&mut self, snap: &LiveSnapshot) {
        self.draft
            .get_or_insert_with(|| ConfigDraft::new(&snap.config))
            .sync(&snap.config);
    }
}

/// A drag field over a money value: it edits the number inside and keeps the type (what
/// `DragValue::new` does for a plain `f64`).
fn drag_typed<'a, T: Copy>(value: &'a mut T, get: fn(T) -> f64, make: fn(f64) -> T) -> egui::DragValue<'a> {
    egui::DragValue::from_get_set(move |n| {
        if let Some(n) = n {
            *value = make(n);
        }
        get(*value)
    })
}

fn live_pos_profit(p: &AccountTrade, snap: &LiveSnapshot) -> f64 {
    let Some(ref tick) = snap.tick else {
        return p.profit.unwrap_or(0.0);
    };
    let Some(ref desk) = snap.desk else {
        return p.profit.unwrap_or(0.0);
    };
    if p.symbol != desk.symbol {
        return p.profit.unwrap_or(0.0);
    }
    let per = desk.spec.as_ref().map(|s| s.value_per_lot).unwrap_or(100.0);
    let sell = p.side.starts_with("sell");
    let px = Price::new(if sell { tick.ask } else { tick.bid });
    amount_at(!sell, p.volume, p.price, px, per).round_cents().get()
}

/// The body of the right panel's active tab. The shell draws the tab bar and scrolls this
/// inside a fixed slot.
/// `focus` is the chart's selection: History rows set it (C2.23).
pub fn render_tab(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState, focus: &mut Option<ChartFocus>) {
    match state.tab {
        DeskTab::Trade => render_trade_tab(ui, engine, snap, state),
        DeskTab::History => render_history_tab(ui, engine, snap, focus),
        DeskTab::Guard => render_guard_tab(ui, engine, snap, state),
        DeskTab::Market => render_market_tab(ui, snap),
        DeskTab::News => render_news_tab(ui, snap),
        DeskTab::Settings => render_settings_tab(ui, engine, snap, state),
    }
}

fn render_trade_tab(
    ui: &mut egui::Ui,
    engine: &Arc<Engine>,
    snap: &LiveSnapshot,
    state: &mut CockpitState,
) {
    // 1. SETUP RADAR CARD
    if let Some(ref radar) = snap.radar {
        let (accent, bg) = match radar.verdict {
            SetupVerdict::BuyDip => (theme::UP, theme::UP_BG),
            SetupVerdict::SellBounce => (theme::DOWN, theme::DOWN_BG),
            SetupVerdict::AlignedUp | SetupVerdict::AlignedDown => (theme::EMA20, Color32::from_rgb(13, 28, 44)),
            SetupVerdict::Chasing | SetupVerdict::Chop => (theme::WARNING, theme::WARNING_BG),
            SetupVerdict::DangerSession => (theme::DOWN, theme::DOWN_BG),
        };
        tinted_frame(bg, accent.gamma_multiply(0.55)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("SETUP RADAR").size(theme::FONT_SMALL).strong().color(theme::TEXT_MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("Score {}/100", radar.quality_score))
                            .monospace()
                            .size(theme::FONT_SMALL)
                            .strong()
                            .color(accent),
                    );
                });
            });
            ui.label(RichText::new(&radar.headline).color(accent).strong().size(theme::FONT_BODY));
            ui.add_space(4.0);

            // MTF trend pills (1m, 5m, 15m, 1h, 4h)
            ui.horizontal_wrapped(|ui| {
                for tf in &radar.mtf {
                    let (arrow, col) = match tf.dir {
                        TrendDir::Up => ("UP", theme::UP),
                        TrendDir::Down => ("DN", theme::DOWN),
                        TrendDir::Flat => ("--", theme::TEXT_MUTED),
                    };
                    let lbl = match tf.tf.as_str() {
                        "M1" => "1m",
                        "M5" => "5m",
                        "M15" => "15m",
                        "H1" => "1h",
                        "H4" => "4h",
                        x => x,
                    };
                    widgets::pill(ui, &format!("{lbl} {arrow}"), col, theme::BG_BASE);
                }
                if let Some(m1) = radar.mtf.first() {
                    if let Some(rsi) = m1.rsi14 {
                        let rcol = if rsi >= 70.0 {
                            theme::DOWN
                        } else if rsi <= 30.0 {
                            theme::UP
                        } else {
                            theme::TEXT_MUTED
                        };
                        ui.label(RichText::new(format!("RSI {rsi:.0}")).monospace().size(theme::FONT_SMALL).color(rcol));
                    }
                }
                if let Some(st) = radar.stretch_atr {
                    let scol = if st.abs() >= 1.5 { theme::WARNING } else { theme::TEXT_MUTED };
                    ui.label(RichText::new(format!("ATR {st:+.1}×")).monospace().size(theme::FONT_SMALL).color(scol));
                }
            });

            if !radar.cautions.is_empty() {
                ui.add_space(3.0);
                for c in &radar.cautions {
                    ui.label(RichText::new(format!("[!] {c}")).size(theme::FONT_SMALL).color(theme::WARNING));
                }
            }
        });
        ui.add_space(6.0);
    }

    // 2. IRON GUARD LOCK OVERLAY OR ORDER TICKET
    let guard_blocked = snap.guard.as_ref().map(|g| !g.can_trade).unwrap_or(false);
    if guard_blocked {
        if let Some(ref g) = snap.guard {
            tinted_frame(theme::DOWN_BG, theme::DOWN).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(if g.state == GuardStateKind::Locked {
                        "IRON GUARD — TRADING LOCKED FOR TODAY"
                    } else {
                        "IRON GUARD — ANTI-TILT COOLDOWN"
                    })
                    .color(theme::DOWN)
                    .strong()
                    .size(theme::FONT_BODY),
                );
                if let Some(ref r) = g.lock_reason {
                    ui.label(RichText::new(r).color(theme::TEXT).size(theme::FONT_SMALL));
                } else if let Some(ref r) = g.cooldown_reason {
                    ui.label(
                        RichText::new(format!(
                            "{r} ({} left)",
                            theme::fmt_duration(g.cooldown_remaining_secs)
                        ))
                        .color(theme::TEXT)
                        .size(theme::FONT_SMALL),
                    );
                }
                if g.allow_override && g.override_count >= 1 {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Already overridden once today. This lock holds until tomorrow.")
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                } else if g.allow_override {
                    ui.add_space(6.0);
                    ui.collapsing(
                        RichText::new("Emergency Override (not recommended)").size(theme::FONT_SMALL).color(theme::TEXT_MUTED),
                        |ui| {
                            ui.label(
                                RichText::new(format!("Type exact phrase: {UNLOCK_PHRASE}"))
                                    .size(theme::FONT_SMALL)
                                    .color(theme::WARNING),
                            );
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
                        },
                    );
                }
            });
        }
    } else {
        // Guard soft warnings (e.g. target hit!)
        if let Some(ref g) = snap.guard {
            for w in &g.warnings {
                tinted_frame(theme::WARNING_BG, theme::WARNING).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("[!] {w}")).color(theme::GOLD).size(theme::FONT_SMALL));
                });
                ui.add_space(4.0);
            }
        }

        // Order Ticket Card
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("NEW ORDER").strong().size(theme::FONT_SMALL).color(theme::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let arm_lbl = if state.ticket_armed { "ARMED" } else { "LOCKED" };
                    let arm_btn = egui::Button::new(
                        RichText::new(arm_lbl)
                            .size(theme::FONT_SMALL)
                            .strong()
                            .color(if state.ticket_armed { Color32::BLACK } else { theme::TEXT_MUTED }),
                    )
                    .fill(if state.ticket_armed { theme::GOLD } else { theme::BG_RAISED });
                    if ui.add(arm_btn).clicked() {
                        state.ticket_armed = !state.ticket_armed;
                    }
                });
            });

            ui.add_space(4.0);
            ui.add_enabled_ui(state.ticket_armed, |ui| {
                // Buy / Sell toggle
                ui.columns(2, |cols| {
                    let sell_btn = egui::Button::new(
                        RichText::new("SELL")
                            .strong()
                            .size(theme::FONT_BODY)
                            .color(if !state.side_buy { Color32::WHITE } else { theme::DOWN }),
                    )
                    .fill(if !state.side_buy { theme::DOWN } else { theme::BG_RAISED })
                    .min_size(Vec2::new(cols[0].available_width(), 30.0));
                    if cols[0].add(sell_btn).clicked() {
                        state.side_buy = false;
                    }

                    let buy_btn = egui::Button::new(
                        RichText::new("BUY")
                            .strong()
                            .size(theme::FONT_BODY)
                            .color(if state.side_buy { Color32::BLACK } else { theme::UP }),
                    )
                    .fill(if state.side_buy { theme::UP } else { theme::BG_RAISED })
                    .min_size(Vec2::new(cols[1].available_width(), 30.0));
                    if cols[1].add(buy_btn).clicked() {
                        state.side_buy = true;
                    }
                });

                // Counter-trend / chasing pre-trade warning!
                if snap.config.discipline.warn_counter_trend {
                    if let Some(ref radar) = snap.radar {
                        if let Some(ref fav) = radar.favored_side {
                            let chosen = if state.side_buy { "buy" } else { "sell" };
                            if fav != chosen {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!(
                                        "[!] COUNTER-TREND: 15m favours {} — you selected {}.",
                                        fav.to_uppercase(),
                                        chosen.to_uppercase()
                                    ))
                                    .color(theme::WARNING)
                                    .size(theme::FONT_SMALL)
                                    .strong(),
                                );
                            }
                        }
                    }
                }

                ui.add_space(5.0);
                // Lots row + presets
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Lots").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                    ui.add(egui::TextEdit::singleline(&mut state.lots_str).desired_width(54.0));
                    for preset in ["0.01", "0.03", "0.05", "0.10"] {
                        if ui.small_button(preset).clicked() {
                            state.lots_str = preset.into();
                        }
                    }
                    if let Some(ref radar) = snap.radar {
                        if ui
                            .small_button(format!("Safe {:.2}", radar.suggested_lot))
                            .on_hover_text("Auto-scaled to your current equity")
                            .clicked()
                        {
                            state.lots_str = format!("{:.2}", radar.suggested_lot);
                        }
                    }
                });

                // Order count
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Orders").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                    for n in 1..=5 {
                        let on = state.count == n;
                        let b = egui::Button::new(
                            RichText::new(format!("{n}"))
                                .size(theme::FONT_SMALL)
                                .color(if on { Color32::BLACK } else { theme::TEXT_SECONDARY }),
                        )
                        .fill(if on { theme::GOLD } else { theme::BG_RAISED });
                        if ui.add(b).clicked() {
                            state.count = n;
                        }
                    }
                });

                // Take profit
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.use_tp, "TP $");
                    ui.add_enabled(
                        state.use_tp,
                        egui::TextEdit::singleline(&mut state.tp_str).desired_width(50.0),
                    );
                    for p in ["2", "5", "10", "20"] {
                        if ui.small_button(format!("${p}")).clicked() {
                            state.use_tp = true;
                            state.tp_str = p.into();
                        }
                    }
                });

                // Emergency Stop Loss
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.use_sl, "SL $");
                    ui.add_enabled(
                        state.use_sl,
                        egui::TextEdit::singleline(&mut state.sl_str).desired_width(50.0),
                    );
                    for s in ["25", "40", "60"] {
                        if ui.small_button(format!("-${s}")).clicked() {
                            state.use_sl = true;
                            state.sl_str = s.into();
                        }
                    }
                    if !state.use_sl {
                        ui.label(RichText::new("NO STOP").color(theme::WARNING).size(theme::FONT_SMALL).strong());
                    }
                });

                // Parse & snap volume identically to backend half-up rounding
                let step = snap
                    .desk
                    .as_ref()
                    .and_then(|d| d.spec.as_ref())
                    .map(|s| s.volume_step)
                    .unwrap_or(0.01);
                let per_lot = snap
                    .desk
                    .as_ref()
                    .and_then(|d| d.spec.as_ref())
                    .map(|s| s.value_per_lot)
                    .unwrap_or(100.0);
                let snapped_vol = state.order_lots(step).unwrap_or(Lots::ZERO);
                let tp_val = if state.use_tp {
                    state.tp_str.trim().parse::<f64>().ok().filter(|&v| v > 0.0).map(Dollars::new)
                } else {
                    None
                };
                let sl_val = if state.use_sl {
                    state.sl_str.trim().parse::<f64>().ok().filter(|&v| v > 0.0).map(Dollars::new)
                } else {
                    None
                };
                let valid = snapped_vol > Lots::ZERO
                    && (!state.use_tp || tp_val.is_some())
                    && (!state.use_sl || sl_val.is_some())
                    && snap.tick.is_some()
                    && !snap.busy_trade;

                // Spread cost & live entry line
                if let Some(ref tick) = snap.tick {
                    let entry = if state.side_buy { tick.ask } else { tick.bid };
                    let spread_cost = (tick.ask - tick.bid) * snapped_vol.get() * per_lot * state.count as f64;
                    ui.label(
                        RichText::new(format!(
                            "Entry {:.3} · Spread cost -${:.2} · ${:.1}/$1 move",
                            entry,
                            spread_cost,
                            snapped_vol.get() * per_lot * state.count as f64
                        ))
                        .monospace()
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_MUTED),
                    );
                }

                ui.add_space(4.0);
                let action_lbl = if snap.busy_trade {
                    "Sending…".to_string()
                } else {
                    let side_w = if state.side_buy { "BUY" } else { "SELL" };
                    let qty = if state.count > 1 {
                        format!("{}× {:.2}L", state.count, snapped_vol)
                    } else {
                        format!("{:.2}L", snapped_vol)
                    };
                    let tp_t = tp_val
                        .map(|v| format!("  +${:.0}", v.get() * state.count as f64))
                        .unwrap_or_default();
                    let sl_t = sl_val
                        .map(|v| format!(" / -${:.0}", v.get() * state.count as f64))
                        .unwrap_or_default();
                    format!("{side_w} {qty}{tp_t}{sl_t}")
                };

                let submit_btn = egui::Button::new(
                    RichText::new(action_lbl)
                        .strong()
                        .size(theme::FONT_BODY)
                        .color(if state.side_buy { Color32::BLACK } else { Color32::WHITE }),
                )
                .fill(if state.side_buy { theme::UP } else { theme::DOWN })
                .min_size(Vec2::new(ui.available_width(), 34.0));
                if ui.add_enabled(valid, submit_btn).clicked() {
                    let side = if state.side_buy { "buy" } else { "sell" }.to_string();
                    let cnt = state.count;
                    state.count = 1; // Safety reset back to 1 order after sending
                    // A refusal is reported by the engine as a notice.
                    let _ = engine.place_orders(side, snapped_vol, tp_val, sl_val, cnt);
                }
            });
        });
    }
}

/// The Orders dock's body: open positions with closing and stop controls (as they were in the
/// Trade tab; Phase 6 rebuilds the rows).
/// The Orders dock's body. A click on a row selects that order on the chart (C2.21), again
/// clears it.
pub fn render_orders(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState, focus: &mut Option<ChartFocus>) {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let positions = snap
            .desk
            .as_ref()
            .map(|d| d.positions.clone())
            .unwrap_or_default();
        let floating: f64 = positions.iter().map(|p| live_pos_profit(p, snap) + p.swap).sum();
        let equity = snap
            .desk
            .as_ref()
            .and_then(|d| d.account.as_ref())
            .map(|a| a.equity)
            .unwrap_or(0.0);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("OPEN POSITIONS ({})", positions.len()))
                    .strong()
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT),
            );
            if !positions.is_empty() {
                let fcol = if floating >= 0.0 { theme::UP } else { theme::DOWN };
                let pct = if equity > 0.0 {
                    format!(" ({:+.1}%)", floating / equity * 100.0)
                } else {
                    String::new()
                };
                ui.label(
                    RichText::new(format!("{}{pct}", theme::fmt_signed_money(floating)))
                        .monospace()
                        .strong()
                        .size(theme::FONT_SMALL)
                        .color(fcol),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let lbl = if state.close_unlocked { "CLOSE LIVE" } else { "LOCKED" };
                let b = egui::Button::new(
                    RichText::new(lbl)
                        .size(theme::FONT_SMALL)
                        .strong()
                        .color(if state.close_unlocked { Color32::WHITE } else { theme::TEXT_MUTED }),
                )
                .fill(if state.close_unlocked { theme::DOWN } else { theme::BG_RAISED });
                if ui.add(b).clicked() {
                    state.close_unlocked = !state.close_unlocked;
                }
            });
        });

        // Batch Close Buttons (400ms anti-double-click confirm!)
        if !positions.is_empty() {
            ui.add_space(4.0);
            let losers: Vec<i64> = positions
                .iter()
                .filter(|p| live_pos_profit(p, snap) + p.swap < 0.0)
                .map(|p| p.ticket)
                .collect();
            let winners: Vec<i64> = positions
                .iter()
                .filter(|p| live_pos_profit(p, snap) + p.swap > 0.0)
                .map(|p| p.ticket)
                .collect();
            let all_tkts: Vec<i64> = positions.iter().map(|p| p.ticket).collect();

            let can_close = state.close_unlocked && !snap.busy_trade;
            ui.horizontal(|ui| {
                let (n_losers, n_winners, n_all) = (losers.len(), winners.len(), all_tkts.len());
                if widgets::two_step_button(ui, Id::new("batch_losers"), can_close && n_losers > 0, |armed| {
                    egui::Button::new(if armed { "Confirm?".to_string() } else { format!("Close losers ({n_losers})") })
                }) {
                    let _ = engine.close_tickets(losers);
                }
                if widgets::two_step_button(ui, Id::new("batch_winners"), can_close && n_winners > 0, |armed| {
                    egui::Button::new(if armed { "Confirm?".to_string() } else { format!("Close winners ({n_winners})") })
                }) {
                    let _ = engine.close_tickets(winners);
                }
                if widgets::two_step_button(ui, Id::new("batch_all"), can_close, |armed| {
                    let label = if armed { "Confirm ALL?".to_string() } else { format!("Close all ({n_all})") };
                    egui::Button::new(RichText::new(label).color(theme::DOWN)).fill(theme::DOWN_BG)
                }) {
                    let _ = engine.close_tickets(all_tkts);
                }
            });
        }

        ui.add_space(6.0);
        if positions.is_empty() {
            ui.label(RichText::new("No open positions.").color(theme::TEXT_MUTED).size(theme::FONT_SMALL));
        } else {
            let now = Utc::now().timestamp();
            let warn_s = snap.config.discipline.scalp_time_warn_secs;
            let default_sl = snap.config.discipline.default_emergency_sl;
            let per_lot = snap
                .desk
                .as_ref()
                .and_then(|d| d.spec.as_ref())
                .map(|s| s.value_per_lot)
                .unwrap_or(100.0);

            for p in &positions {
                let sell = p.side.starts_with("sell");
                let pl = live_pos_profit(p, snap) + p.swap;
                let held = (now - p.time_utc).max(0);
                let overheld = warn_s > 0 && held >= warn_s && pl < 0.0;
                let selected = *focus == Some(ChartFocus::Order(p.ticket));
                let border = if selected {
                    theme::GOLD
                } else if overheld {
                    theme::DOWN
                } else if sell {
                    theme::DOWN.gamma_multiply(0.4)
                } else {
                    theme::UP.gamma_multiply(0.4)
                };

                let row = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| tinted_frame(theme::BG_BASE, border).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        widgets::pill(
                            ui,
                            if sell { "SELL" } else { "BUY" },
                            if sell { theme::DOWN } else { theme::UP },
                            if sell { theme::DOWN_BG } else { theme::UP_BG },
                        );
                        ui.label(RichText::new(format!("{:.2}L", p.volume)).monospace().strong());
                        let held_col = if overheld {
                            theme::DOWN
                        } else if held >= 120 {
                            theme::WARNING
                        } else {
                            theme::TEXT_MUTED
                        };
                        let held_lbl = if overheld {
                            format!("{} OVERHELD!", theme::fmt_duration(held))
                        } else {
                            theme::fmt_duration(held)
                        };
                        ui.label(RichText::new(held_lbl).monospace().size(theme::FONT_SMALL).color(held_col));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let pl_col = if pl >= 0.0 { theme::UP } else { theme::DOWN };
                            ui.label(
                                RichText::new(theme::fmt_signed_money(pl))
                                    .monospace()
                                    .strong()
                                    .size(theme::FONT_BODY)
                                    .color(pl_col),
                            );
                        });
                    });

                    ui.horizontal(|ui| {
                        let tp_t = if p.tp > Price::ZERO { format!("{:.2}", p.tp) } else { "None".into() };
                        let sl_t = if p.sl > Price::ZERO { format!("{:.2}", p.sl) } else { "NO SL".into() };
                        ui.label(
                            RichText::new(format!(
                                "In {:.2} → TP {} · SL {}",
                                p.price, tp_t, sl_t
                            ))
                            .monospace()
                            .size(theme::FONT_SMALL)
                            .color(if p.sl <= Price::ZERO { theme::WARNING } else { theme::TEXT_MUTED }),
                        );
                    });

                    ui.horizontal(|ui| {
                        // 1-click Move SL to Breakeven (when profitable!)
                        if pl > 1.5
                            && ui
                                .small_button("Move SL→BE")
                                .on_hover_text("Lock stop-loss just past your entry price")
                                .clicked()
                        {
                            let _ = engine.move_to_breakeven(p.ticket, p.price, p.side.clone());
                        }
                        // 1-click Emergency SL if naked
                        if p.sl <= Price::ZERO
                            && ui
                                .small_button(format!("+SL -${default_sl:.0}"))
                                .on_hover_text("Attach emergency stop-loss right now")
                                .clicked()
                        {
                            // Kept as it was (no behaviour change in this refactor): this turns
                            // dollars into a price by hand, rounded to 3 dp, instead of through
                            // order_math::level_for_amount (tick-snapped). Phase 6 rebuilds it.
                            let dist = default_sl.get() / (p.volume.get() * per_lot).max(1.0);
                            let entry = p.price.get();
                            let sl_px = if sell { entry + dist } else { entry - dist };
                            let sl_px = Price::new((sl_px * 1000.0).round() / 1000.0);
                            let _ = engine.set_positions_sltp(vec![p.ticket], Some(sl_px), None);
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_close = state.close_unlocked && !snap.busy_trade;
                            if widgets::two_step_button(ui, Id::new(("close", p.ticket)), can_close, |armed| {
                                let label = if armed { "Confirm?" } else { "Close" };
                                egui::Button::new(RichText::new(label).color(theme::DOWN))
                            }) {
                                let _ = engine.close_tickets(vec![p.ticket]);
                            }
                        });
                    });
                }));
                if row.response.on_hover_text("Show this order on the chart").clicked() {
                    ChartFocus::toggle(focus, ChartFocus::Order(p.ticket));
                }
                ui.add_space(4.0);
            }
        }
    });
}

fn render_guard_tab(
    ui: &mut egui::Ui,
    engine: &Arc<Engine>,
    snap: &LiveSnapshot,
    state: &mut CockpitState,
) {
    // Active Guard Lock/Cooldown banner at top of Guard tab when triggered
    if let Some(ref g) = snap.guard {
        if !g.can_trade {
            tinted_frame(theme::DOWN_BG, theme::DOWN).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(if g.state == GuardStateKind::Locked {
                        "LOCKED FOR TODAY"
                    } else {
                        "COOLDOWN ACTIVE"
                    })
                    .color(theme::DOWN)
                    .strong()
                    .size(theme::FONT_SMALL),
                );
                if let Some(reason) = g.lock_reason.as_ref().or(g.cooldown_reason.as_ref()) {
                    ui.label(RichText::new(reason).color(theme::TEXT).size(theme::FONT_SMALL));
                }
            });
            ui.add_space(6.0);
        }
    }

    // Intraday Equity Curve + Peak & Floor Plot
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("TODAY'S P&L CURVE & IRON GUARD FLOOR").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.add_space(4.0);

        let curve = snap
            .desk
            .as_ref()
            .and_then(|d| d.account.as_ref())
            .map(|a| a.intraday_curve.as_slice())
            .unwrap_or(&[]);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6.0, theme::BG_BASE);

        let peak = snap.guard.as_ref().map(|g| g.peak_pnl.get()).unwrap_or(0.0);
        let floor = snap.guard.as_ref().and_then(|g| g.peak_lock_floor.map(Dollars::get));
        let mut vals = vec![0.0, peak];
        if let Some(fl) = floor {
            vals.push(fl);
        }
        for pt in curve {
            vals.push(pt.cum_pnl);
        }
        let max_v = vals.iter().copied().fold(20.0_f64, f64::max);
        let min_v = vals.iter().copied().fold(-20.0_f64, f64::min);
        let span = (max_v - min_v).max(10.0);
        let y_of = |v: f64| rect.min.y + 8.0 + ((max_v - v) / span) as f32 * (rect.height() - 16.0);

        // Zero line (only when curve has points so empty placeholder text stays clean)
        let y0 = y_of(0.0);
        if !curve.is_empty() {
            p.line_segment([Pos2::new(rect.min.x, y0), Pos2::new(rect.max.x, y0)], Stroke::new(1.0_f32, theme::BORDER));
        }
        // Peak line
        if peak > 0.0 {
            let yp = y_of(peak);
            p.line_segment([Pos2::new(rect.min.x, yp), Pos2::new(rect.max.x, yp)], Stroke::new(1.0_f32, theme::GOLD));
            p.text(Pos2::new(rect.min.x + 5.0, yp - 2.0), Align2::LEFT_BOTTOM, format!("Peak +${peak:.0}"), theme::font_numbers(theme::FONT_SMALL), theme::GOLD);
        }
        // Give-back lock floor line
        if let Some(fl) = floor {
            let yf = y_of(fl);
            p.line_segment([Pos2::new(rect.min.x, yf), Pos2::new(rect.max.x, yf)], Stroke::new(1.2_f32, theme::DOWN));
            p.text(Pos2::new(rect.max.x - 5.0, yf - 2.0), Align2::RIGHT_BOTTOM, format!("Lock Floor +${fl:.0}"), theme::font_numbers(theme::FONT_SMALL), theme::DOWN);
        }
        // Curve points
        if !curve.is_empty() {
            let mut pts = Vec::with_capacity(curve.len() + 1);
            pts.push(Pos2::new(rect.min.x + 4.0, y0));
            let denom = curve.len().max(1) as f32;
            for (i, pt) in curve.iter().enumerate() {
                let x = rect.min.x + 4.0 + ((i + 1) as f32 / denom) * (rect.width() - 8.0);
                pts.push(Pos2::new(x, y_of(pt.cum_pnl)));
            }
            let last_val = curve.last().unwrap().cum_pnl;
            let col = if last_val >= 0.0 { theme::UP } else { theme::DOWN };
            p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, col)));
        } else {
            p.text(rect.center(), Align2::CENTER_CENTER, "No closed trades today yet", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        }

        if let Some(ref g) = snap.guard {
            let eff = &g.effective_rules;
            ui.add_space(6.0);
            progress_row(ui, &format!("Daily Target (+${:.0})", eff.daily_profit_target), g.target_progress_pct, theme::UP);
            progress_row(ui, &format!("Hard Ceiling (+${:.0})", eff.daily_profit_ceiling), g.ceiling_progress_pct, theme::GOLD);
            progress_row(ui, &format!("Daily Loss Limit (-${:.0})", eff.daily_loss_limit), g.loss_progress_pct, theme::DOWN);
            ui.add_space(5.0);
            ui.label(
                RichText::new(format!(
                    "ACTIVE TODAY (frozen until next day): Loss -${:.0} · Give-back ${:.0} (arms +${:.0}) · Caps {:.2}L/ord {:.2}L/batch",
                    eff.daily_loss_limit,
                    eff.peak_giveback_limit,
                    eff.peak_lock_arm_at,
                    eff.max_order_lots,
                    eff.max_batch_lots
                ))
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
            );
            if g.has_pending_rule_changes {
                ui.add_space(3.0);
                ui.label(
                    RichText::new("[!] Pending rule edits saved — will take effect next trading day (cannot loosen mid-session).")
                        .size(theme::FONT_SMALL)
                        .color(theme::WARNING),
                );
            }
        }
    });

    ui.add_space(6.0);

    // Big Action Buttons: Lock Today & Done For Today
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("WALK AWAY CLEAN").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.add_space(4.0);
        if ui
            .add(
                egui::Button::new(RichText::new("Lock Trading For Rest of Today").strong().color(theme::GOLD))
                    .fill(theme::WARNING_BG)
                    .min_size(Vec2::new(ui.available_width(), 30.0)),
            )
            .clicked()
        {
            let _ = engine.lock_for_today(None);
        }
        ui.add_space(4.0);
        let done_armed = state
            .confirm_done_day
            .map(|t| Instant::now().duration_since(t).as_millis() <= 4000)
            .unwrap_or(false);
        let done_lbl = if done_armed {
            if snap.config.close_mt5_on_done {
                "Click again: Lock + Close Aurum & MT5"
            } else {
                "Click again: Lock + Exit Aurum"
            }
        } else if snap.config.close_mt5_on_done {
            "Done For Today (Lock + Close Aurum & MT5)"
        } else {
            "Done For Today (Lock + Exit Aurum)"
        };
        if ui
            .add(
                egui::Button::new(RichText::new(done_lbl).strong().color(theme::DOWN))
                    .fill(theme::DOWN_BG)
                    .min_size(Vec2::new(ui.available_width(), 32.0)),
            )
            .clicked()
        {
            if let Some(at) = state.confirm_done_day {
                let elapsed = Instant::now().duration_since(at).as_millis();
                if elapsed >= DONE_DOUBLE_CLICK_GUARD_MS && elapsed <= 4000 {
                    if engine.done_for_today(snap.config.close_mt5_on_done).is_ok() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else if elapsed > 4000 {
                    state.confirm_done_day = Some(Instant::now());
                }
            } else {
                state.confirm_done_day = Some(Instant::now());
            }
        }
    });

    ui.add_space(6.0);

    // Editable Iron Guard Rules
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let draft = &mut shared.edit;
    let mut saved = false;
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("IRON GUARD RULES (CHANGES APPLY NEXT DAY)").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.add_space(4.0);
        egui::Grid::new("guard_rules").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Daily profit target ($)");
            ui.add(drag_typed(&mut draft.discipline.daily_profit_target, Dollars::get, Dollars::new).speed(5.0).range(1.0..=50000.0));
            ui.end_row();

            ui.label("Hard daily ceiling ($)");
            ui.add(drag_typed(&mut draft.discipline.daily_profit_ceiling, Dollars::get, Dollars::new).speed(10.0).range(1.0..=50000.0));
            ui.end_row();

            ui.label("Peak lock arms at (+$)");
            ui.add(drag_typed(&mut draft.discipline.peak_lock_arm_at, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            ui.end_row();

            ui.label("Peak give-back lock ($)");
            ui.add(drag_typed(&mut draft.discipline.peak_giveback_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            ui.end_row();

            ui.label("Daily loss limit ($)");
            ui.add(drag_typed(&mut draft.discipline.daily_loss_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            ui.end_row();

            ui.label("Post-loss cooldown (sec)");
            ui.add(egui::DragValue::new(&mut draft.discipline.loss_cooldown_secs).speed(30).range(0..=7200));
            ui.end_row();

            ui.label("Max open positions");
            ui.add(egui::DragValue::new(&mut draft.discipline.max_open_positions).range(1..=20));
            ui.end_row();

            ui.label("Max total lots");
            ui.add(drag_typed(&mut draft.discipline.max_total_lots, Lots::get, Lots::new).speed(0.01).range(0.01..=10.0));
            ui.end_row();

            ui.label("Max lots / order");
            ui.add(drag_typed(&mut draft.discipline.max_order_lots, Lots::get, Lots::new).speed(0.05).range(0.01..=10.0));
            ui.end_row();

            ui.label("Max lots / batch");
            ui.add(drag_typed(&mut draft.discipline.max_batch_lots, Lots::get, Lots::new).speed(0.1).range(0.01..=25.0));
            ui.end_row();

            ui.label("Scalp overhold alert (sec)");
            ui.add(egui::DragValue::new(&mut draft.discipline.scalp_time_warn_secs).speed(15).range(0..=3600));
            ui.end_row();
        });
        ui.checkbox(&mut draft.discipline.require_stop_loss, "Require Emergency SL on every order");
        ui.checkbox(&mut draft.discipline.warn_counter_trend, "Warn on counter-15m entries");
        ui.checkbox(&mut draft.discipline.allow_override, "Allow deliberate override phrase (next day)");
        ui.add_space(4.0);
        if ui.button("Save Rules for Next Day").clicked() {
            saved = engine.save_new_config(draft.clone()).is_ok();
        }
    });
    if saved {
        shared.saved();
    }
}

fn progress_row(ui: &mut egui::Ui, label: &str, pct: f64, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{pct:.0}%")).monospace().size(theme::FONT_SMALL).color(color));
        });
    });
    widgets::progress_bar(ui, Vec2::new(ui.available_width(), 6.0), pct / 100.0, color);
    ui.add_space(3.0);
}

/// A click on a closed trade shows it on the chart (C2.23, E4.6); again clears it.
fn render_history_tab(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, focus: &mut Option<ChartFocus>) {
    ui.horizontal(|ui| {
        for (days, lbl) in [(1, "Today"), (7, "7 Days"), (30, "30 Days")] {
            let active = snap.history_days == days;
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .size(theme::FONT_SMALL)
                    .color(if active { Color32::BLACK } else { theme::TEXT_SECONDARY }),
            )
            .fill(if active { theme::GOLD } else { theme::BG_RAISED });
            if ui.add(btn).clicked() {
                let _ = engine.set_history_days(days);
            }
        }
    });
    ui.add_space(6.0);

    if let Some(ref st) = snap.history_stats {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let t = &st.total;
            ui.columns(3, |cols| {
                kpi(&mut cols[0], "Net P&L", &theme::fmt_signed_money(t.net), if t.net >= 0.0 { theme::UP } else { theme::DOWN });
                kpi(&mut cols[1], "Win Rate", &format!("{:.1}% ({}/{})", t.win_rate, t.wins, t.count), theme::GOLD);
                kpi(&mut cols[2], "Profit Factor", &format!("{:.2}", t.profit_factor), if t.profit_factor >= 1.2 { theme::UP } else { theme::WARNING });
            });
            ui.add_space(4.0);
            ui.columns(2, |cols| {
                kpi(&mut cols[0], "Avg Win / Loss", &format!("+${:.2} / -${:.2}", t.avg_win, t.avg_loss.abs()), theme::TEXT);
                kpi(
                    &mut cols[1],
                    "Best / Worst",
                    &format!(
                        "{} / {}",
                        st.best.map(theme::fmt_signed_money).unwrap_or_else(|| "-".into()),
                        st.worst.map(theme::fmt_signed_money).unwrap_or_else(|| "-".into())
                    ),
                    theme::TEXT_SECONDARY,
                );
            });
        });

        ui.add_space(6.0);
        // Discipline / Leak Scorecard!
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("DISCIPLINE & LEAK SCORECARD").strong().size(theme::FONT_SMALL).color(theme::GOLD));
            ui.add_space(4.0);
            for b in &st.by_hold {
                bucket_row(ui, b);
            }
            ui.separator();
            bucket_row(ui, &st.with_m15);
            bucket_row(ui, &st.counter_m15);
        });
    }

    ui.add_space(6.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("RECENT CLOSED TRADES").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.add_space(4.0);
        let tz = FixedOffset::east_opt(snap.config.timezone_offset_mins * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
        if snap.history_trades.is_empty() {
            ui.label(RichText::new("No closed trades in this window.").color(theme::TEXT_MUTED));
        }
        for t in snap.history_trades.iter().take(60) {
            let sell = t.side == "sell";
            let dur = (t.close_utc - t.open_utc).max(0);
            let ts = tz
                .timestamp_opt(t.close_utc, 0)
                .single()
                .map(|d| d.format("%m-%d %H:%M").to_string())
                .unwrap_or_default();
            let selected = *focus == Some(ChartFocus::Closed(t.position));
            let row = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| ui.horizontal(|ui| {
                if selected {
                    ui.painter().rect_filled(ui.max_rect(), 3.0, theme::GOLD_BG);
                }
                ui.label(
                    RichText::new(if sell { "S" } else { "B" })
                        .monospace()
                        .strong()
                        .color(if sell { theme::DOWN } else { theme::UP }),
                );
                ui.label(RichText::new(format!("{:.2}", t.volume)).monospace().size(theme::FONT_SMALL));
                ui.label(RichText::new(format!("{ts} · {}", theme::fmt_duration(dur))).monospace().size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                ui.label(RichText::new(&t.reason).size(theme::FONT_SMALL).color(if t.reason == "stop out" { theme::DOWN } else { theme::TEXT_MUTED }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(theme::fmt_signed_money(t.net))
                            .monospace()
                            .strong()
                            .size(theme::FONT_SMALL)
                            .color(if t.net >= 0.0 { theme::UP } else { theme::DOWN }),
                    );
                });
            }));
            if row.response.on_hover_text("Show this trade on the chart").clicked() {
                ChartFocus::toggle(focus, ChartFocus::Closed(t.position));
            }
        }
    });
}

fn kpi(ui: &mut egui::Ui, label: &str, val: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        ui.label(RichText::new(val).monospace().strong().size(theme::FONT_SMALL).color(color));
    });
}

fn bucket_row(ui: &mut egui::Ui, b: &crate::analytics::BucketStats) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&b.label).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let col = if b.net >= 0.0 { theme::UP } else { theme::DOWN };
            ui.label(
                RichText::new(format!(
                    "{} ({} · {:.0}% · PF {:.2})",
                    theme::fmt_signed_money(b.net),
                    b.count,
                    b.win_rate,
                    b.profit_factor
                ))
                .monospace()
                .size(theme::FONT_SMALL)
                .color(col),
            );
        });
    });
}

/// Market tab: flow, crowd and the swing outlook (Phase 7 ports the old Outlook and summary).
fn render_market_tab(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    // 1. Live Flow & Crowd Sentiment
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("MARKET FLOW & CROWD").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.add_space(4.0);
        if let Some(ref fl) = snap.flow {
            ui.label(
                RichText::new(format!(
                    "5m Tick Pressure: Buy {:.0}% / Sell {:.0}%  (Activity {:.1}× · Net {:+.2})",
                    fl.buy_pct,
                    100.0 - fl.buy_pct,
                    fl.activity.unwrap_or(1.0),
                    fl.moved
                ))
                .monospace()
                .size(theme::FONT_SMALL)
                .color(if fl.buy_pct >= 56.0 {
                    theme::UP
                } else if fl.buy_pct <= 44.0 {
                    theme::DOWN
                } else {
                    theme::TEXT_SECONDARY
                }),
            );
        }
        if let Some(ref rt) = snap.retail {
            ui.label(
                RichText::new(format!(
                    "Retail Sentiment ({}): {:.0}% Long / {:.0}% Short",
                    rt.source, rt.long_pct, rt.short_pct
                ))
                .monospace()
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
            );
        }
        if snap.flow.is_none() && snap.retail.is_none() {
            ui.label(
                RichText::new("Open MetaTrader 5 for live 5m tick pressure · Fetching FXSSI crowd sentiment…")
                    .size(theme::FONT_SMALL)
                    .color(theme::TEXT_MUTED),
            );
        }
    });

    ui.add_space(6.0);
    // 2. Empirical Swing Outlook
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("EXPECTED SWING RANGE (80% BAND)").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.add_space(4.0);
        for (lbl, est) in [
            ("Next 1h", &snap.outlook_1h),
            ("Next 4h", &snap.outlook_4h),
            ("Next 12h", &snap.outlook_12h),
        ] {
            if let Some(o) = est {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(lbl).strong().size(theme::FONT_SMALL));
                    ui.label(
                        RichText::new(format!(
                            "${:.0} – ${:.0}  (typ ±${:.0} · {})",
                            o.likely_low, o.likely_high, o.typical_swing, o.bias_label
                        ))
                        .monospace()
                        .size(theme::FONT_SMALL)
                        .color(theme::TEXT_SECONDARY),
                    );
                });
            }
        }
    });
}

/// News tab: the calendar and headlines (Phase 7 rebuilds it as Coming up | All news).
fn render_news_tab(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    // 3. Upcoming Calendar
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("UPCOMING ECONOMIC NEWS").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.add_space(4.0);
        let now = Utc::now().timestamp();
        let tz = FixedOffset::east_opt(snap.config.timezone_offset_mins * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
        if snap.upcoming.is_empty() {
            ui.label(RichText::new("No upcoming USD/high-impact news loaded yet.").color(theme::TEXT_MUTED));
        }
        for u in snap.upcoming.iter().take(12) {
            let wait = (u.event.time_utc - now).max(0);
            let when = tz
                .timestamp_opt(u.event.time_utc, 0)
                .single()
                .map(|d| d.format("%a %H:%M").to_string())
                .unwrap_or_default();
            let imp_col = if u.event.importance >= 3 { theme::NEWS_BIG } else { theme::GOLD };
            ui.horizontal(|ui| {
                widgets::dot(ui, imp_col, 3.5);
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("{} ({})", u.event.name, u.event.currency)).size(theme::FONT_SMALL).color(theme::TEXT));
                    let hist = u
                        .typical_1h_move
                        .map(|m| format!(" · typ ~${m:.0}/1h"))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!("{when} · in {}{hist}", theme::fmt_duration(wait)))
                            .monospace()
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT_MUTED),
                    );
                });
            });
            ui.add_space(2.0);
        }
    });

    ui.add_space(6.0);
    // 4. Headlines
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("LATEST GOLD HEADLINES").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.add_space(4.0);
        for h in snap.headlines.iter().take(18) {
            let dot_col = if h.tone > 0.05 {
                theme::UP
            } else if h.tone < -0.05 {
                theme::DOWN
            } else {
                theme::TEXT_MUTED
            };
            ui.horizontal_wrapped(|ui| {
                widgets::dot(ui, dot_col, 3.0);
                ui.label(RichText::new(&h.title).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
            });
        }
    });
}

fn render_settings_tab(
    ui: &mut egui::Ui,
    engine: &Arc<Engine>,
    snap: &LiveSnapshot,
    state: &mut CockpitState,
) {
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let draft = &mut shared.edit;
    let mut saved = false;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("TERMINAL & GENERAL").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Gold symbol:");
            ui.text_edit_singleline(&mut draft.symbol);
        });
        ui.horizontal(|ui| {
            ui.label("Timezone offset (min, 420 = UTC+7):");
            ui.add(egui::DragValue::new(&mut draft.timezone_offset_mins).range(-720..=840));
        });
        ui.checkbox(&mut draft.sound_enabled, "Enable native Windows audio chimes");
        ui.checkbox(&mut draft.close_mt5_on_done, "Close MetaTrader 5 when clicking 'Done For Today'");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Save Settings").clicked() {
                saved = engine.save_new_config(draft.clone()).is_ok();
            }
            if ui.button("Test Win Chime").clicked() {
                sound::play(SoundKind::WinClose, true);
            }
            if ui.button("Test Alarm").clicked() {
                sound::play(SoundKind::ScalpWarn, true);
            }
        });
    });
    if saved {
        shared.saved();
    }

    ui.add_space(6.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("MT5 SERVICES (1ms Ticks + Calendar)").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.label(RichText::new(&snap.service_status).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        ui.add_space(4.0);
        if ui.button("Install / Verify MT5 Services").clicked() {
            let _ = engine.trigger_install_services();
        }
    });

    ui.add_space(6.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("BUILT-IN MCP SERVER").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.label(
            RichText::new("Run `Aurum.exe --mcp` from any AI client (Antigravity / Claude / Cursor) to query Setup Radar, Iron Guard status, news, and swing outlooks directly from SQLite.")
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
        ui.add_space(4.0);
        if ui.button("Copy MCP JSON Config").clicked() {
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.to_str().map(|s| s.replace('\\', "\\\\")))
                .unwrap_or_else(|| "Aurum.exe".into());
            let snippet = format!(
                "{{\n  \"mcpServers\": {{\n    \"aurum\": {{\n      \"command\": \"{exe}\",\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}"
            );
            ui.ctx().copy_text(snippet);
            engine.set_notice("Copied Aurum MCP JSON config to clipboard.", false);
        }
    });

    ui.add_space(6.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("KEYBOARD SHORTCUTS").strong().size(theme::FONT_SMALL).color(theme::TEXT));
        ui.label(
            RichText::new("1–7 : Switch timeframe (1m → 1D)   ·   R : Reset chart zoom\nDouble-click chart : Snap to live   ·   Esc : Disarm ticket & close lock")
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    });
}

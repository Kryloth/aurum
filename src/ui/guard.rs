//! The Guard tab (design "Right panel tabs": "as today, restyled, plus the three config fields
//! that have no UI"). Four fixed slots: the guard's status, today's P/L curve with the target,
//! ceiling and loss-limit bars, "Walk away clean" (lock today, Done for today), and the rules
//! for the next day. The rules, the lock, the override and Done for today behave as before.

use crate::config::ConfigDraft;
use crate::discipline::{GuardSnapshot, GuardStateKind};
use crate::engine::{Engine, LiveSnapshot};
use crate::model::{Dollars, Lots};
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{self, fixed_card, slot};
use egui::{Align2, Color32, Pos2, RichText, Stroke, Vec2};
use std::sync::Arc;
use std::time::Instant;

/// The title and up to three lines of the lock or cooldown reason, in full (as the old banner).
pub const STATUS_H: f32 = 96.0;
/// Room for the pending-rules note at the narrowest panel (330 ran 8 px short).
pub const CURVE_H: f32 = 350.0;
pub const ACTIONS_H: f32 = 124.0;
/// Fourteen rule rows, three switches and the save button at the narrowest panel.
pub const RULES_H: f32 = 610.0;
/// The new rule that waits for the next day like the other limits (it is in
/// `DisciplineConfig::daily_limits_differ`).
pub const NEXT_DAY_NEW_RULES: [&str; 1] = ["Block around big US news (min)"];
/// The two new settings that apply as soon as they are saved (the engine reads them from the
/// live config, not from today's frozen rules).
pub const IMMEDIATE_RULES: [&str; 2] = ["Emergency stop, +SL ($)", "Spread warning above ($)"];

/// "Done for today" ignores a second click this soon (an accidental double-click), and forgets
/// the first after 4 s (as before).
const DONE_DOUBLE_CLICK_GUARD_MS: u128 = 400;
const DONE_CONFIRM_MS: u128 = 4000;

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "guard.status", Vec2::new(w, STATUS_H), |ui| status_card(ui, snap.guard.as_ref()));
    slot(ui, "guard.curve", Vec2::new(w, CURVE_H), |ui| curve_card(ui, snap));
    slot(ui, "guard.actions", Vec2::new(w, ACTIONS_H), |ui| actions_card(ui, engine, snap, state));
    slot(ui, "guard.rules", Vec2::new(w, RULES_H), |ui| rules_card(ui, engine, snap, state));
}

/// The status card's title and its line under it, for each state.
pub fn status_text(g: Option<&GuardSnapshot>) -> (&'static str, Option<String>, Color32) {
    let Some(g) = g else { return ("Iron Guard", Some("Waiting for the account.".into()), theme::TEXT_MUTED) };
    match g.state {
        GuardStateKind::Locked => ("Locked for today", g.lock_reason.clone(), theme::DOWN),
        GuardStateKind::Cooldown => ("Cooldown active", g.cooldown_reason.clone().or_else(|| g.lock_reason.clone()), theme::DOWN),
        GuardStateKind::TargetReached => ("Daily target reached", Some("Trading stays open up to the hard ceiling.".into()), theme::GOLD),
        GuardStateKind::Open => ("Iron Guard open", Some("Trading is open.".into()), theme::UP),
    }
}

fn status_card(ui: &mut egui::Ui, g: Option<&GuardSnapshot>) -> f32 {
    fixed_card(ui, |ui| {
        let (title, line, color) = status_text(g);
        ui.label(RichText::new(title).font(theme::font_semibold(theme::FONT_BODY)).color(color));
        if let Some(line) = line {
            ui.label(RichText::new(line).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
        }
    })
}

/// The rules in force today, in one line (as before).
pub fn active_line(g: &GuardSnapshot) -> String {
    let eff = &g.effective_rules;
    format!(
        "Active today, frozen until the next day: loss \u{2212}${:.0} \u{b7} give-back ${:.0} (arms at +${:.0}) \u{b7} caps {:.2} lot per order, {:.2} per batch",
        eff.daily_loss_limit,
        eff.peak_giveback_limit,
        eff.peak_lock_arm_at,
        eff.max_order_lots,
        eff.max_batch_lots
    )
}

fn curve_card(ui: &mut egui::Ui, snap: &LiveSnapshot) -> f32 {
    fixed_card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new("Today's P/L and the Iron Guard floor").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::GOLD));
        let curve = snap.desk.as_ref().and_then(|d| d.account.as_ref()).map(|a| a.intraday_curve.as_slice()).unwrap_or(&[]);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6.0, theme::BG_BASE);
        let peak = snap.guard.as_ref().map(|g| g.peak_pnl.get()).unwrap_or(0.0);
        let floor = snap.guard.as_ref().and_then(|g| g.peak_lock_floor.map(Dollars::get));
        let mut vals = vec![0.0, peak];
        vals.extend(floor);
        vals.extend(curve.iter().map(|pt| pt.cum_pnl));
        let max_v = vals.iter().copied().fold(20.0_f64, f64::max);
        let min_v = vals.iter().copied().fold(-20.0_f64, f64::min);
        let span = (max_v - min_v).max(10.0);
        let y_of = |v: f64| rect.min.y + 8.0 + ((max_v - v) / span) as f32 * (rect.height() - 16.0);
        let y0 = y_of(0.0);
        if !curve.is_empty() {
            p.line_segment([Pos2::new(rect.min.x, y0), Pos2::new(rect.max.x, y0)], Stroke::new(1.0_f32, theme::BORDER));
        }
        if peak > 0.0 {
            let yp = y_of(peak);
            p.line_segment([Pos2::new(rect.min.x, yp), Pos2::new(rect.max.x, yp)], Stroke::new(1.0_f32, theme::GOLD));
            p.text(Pos2::new(rect.min.x + 5.0, yp - 2.0), Align2::LEFT_BOTTOM, format!("Peak +${peak:.0}"), theme::font_numbers(theme::FONT_SMALL), theme::GOLD);
        }
        if let Some(fl) = floor {
            let yf = y_of(fl);
            p.line_segment([Pos2::new(rect.min.x, yf), Pos2::new(rect.max.x, yf)], Stroke::new(1.2_f32, theme::DOWN));
            p.text(Pos2::new(rect.max.x - 5.0, yf - 2.0), Align2::RIGHT_BOTTOM, format!("Lock floor +${fl:.0}"), theme::font_numbers(theme::FONT_SMALL), theme::DOWN);
        }
        if let Some(last) = curve.last() {
            let mut pts = vec![Pos2::new(rect.min.x + 4.0, y0)];
            let denom = curve.len() as f32;
            for (i, pt) in curve.iter().enumerate() {
                pts.push(Pos2::new(rect.min.x + 4.0 + ((i + 1) as f32 / denom) * (rect.width() - 8.0), y_of(pt.cum_pnl)));
            }
            p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, if last.cum_pnl >= 0.0 { theme::UP } else { theme::DOWN })));
        } else {
            p.text(rect.center(), Align2::CENTER_CENTER, "No closed trades today yet", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        }
        let Some(g) = snap.guard.as_ref() else { return };
        let eff = &g.effective_rules;
        progress_row(ui, &format!("Daily target +${:.0}", eff.daily_profit_target), g.target_progress_pct, theme::UP);
        progress_row(ui, &format!("Hard ceiling +${:.0}", eff.daily_profit_ceiling), g.ceiling_progress_pct, theme::GOLD);
        progress_row(ui, &format!("Daily loss limit \u{2212}${:.0}", eff.daily_loss_limit), g.loss_progress_pct, theme::DOWN);
        ui.label(RichText::new(active_line(g)).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        if g.has_pending_rule_changes {
            ui.label(
                RichText::new("[!] Rule edits are saved and take effect the next trading day (they cannot loosen mid-session).")
                    .size(theme::FONT_SMALL)
                    .color(theme::WARNING),
            );
        }
    })
}

fn progress_row(ui: &mut egui::Ui, label: &str, pct: f64, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{pct:.0}%")).font(theme::font_numbers(theme::FONT_SMALL)).color(color));
        });
    });
    widgets::progress_bar(ui, Vec2::new(ui.available_width(), 6.0), pct / 100.0, color);
}

/// "Done for today"'s label: armed (waiting for the second click) or not, and whether MT5 closes
/// too (as before).
pub fn done_label(armed: bool, close_mt5: bool) -> &'static str {
    match (armed, close_mt5) {
        (true, true) => "Click again: lock, and close Aurum and MT5",
        (true, false) => "Click again: lock, and exit Aurum",
        (false, true) => "Done for today (lock, and close Aurum and MT5)",
        (false, false) => "Done for today (lock, and exit Aurum)",
    }
}

fn actions_card(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> f32 {
    fixed_card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("Walk away clean").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
        let lock = egui::Button::new(RichText::new("Lock trading for the rest of today").color(theme::GOLD))
            .fill(theme::WARNING_BG)
            .min_size(Vec2::new(ui.available_width(), 30.0));
        if ui.add(lock).clicked() {
            if let Err(e) = engine.lock_for_today(None) {
                engine.set_notice(e, true);
            }
        }
        let armed = state.confirm_done_day.is_some_and(|t| Instant::now().duration_since(t).as_millis() <= DONE_CONFIRM_MS);
        let done = egui::Button::new(RichText::new(done_label(armed, snap.config.close_mt5_on_done)).color(theme::DOWN))
            .fill(theme::DOWN_BG)
            .min_size(Vec2::new(ui.available_width(), 32.0));
        if ui.add(done).clicked() {
            match state.confirm_done_day {
                Some(at) => {
                    let elapsed = Instant::now().duration_since(at).as_millis();
                    if (DONE_DOUBLE_CLICK_GUARD_MS..=DONE_CONFIRM_MS).contains(&elapsed) {
                        if engine.done_for_today(snap.config.close_mt5_on_done).is_ok() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else if elapsed > DONE_CONFIRM_MS {
                        state.confirm_done_day = Some(Instant::now());
                    }
                }
                None => state.confirm_done_day = Some(Instant::now()),
            }
        }
    })
}

/// A drag field over a money or lots value: it edits the number inside and keeps the type.
fn drag_typed<'a, T: Copy>(value: &'a mut T, get: fn(T) -> f64, make: fn(f64) -> T) -> egui::DragValue<'a> {
    egui::DragValue::from_get_set(move |n| {
        if let Some(n) = n {
            *value = make(n);
        }
        get(*value)
    })
}

fn rules_card(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> f32 {
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let mut saved = false;
    let over = fixed_card(ui, |ui| {
        let d = &mut shared.edit.discipline;
        ui.label(RichText::new("Iron Guard rules (changes apply the next day)").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
        egui::Grid::new("guard_rules").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            let row = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.label(RichText::new(label).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
                add(ui);
                ui.end_row();
            };
            row(ui, "Daily profit target ($)", &mut |ui| {
                ui.add(drag_typed(&mut d.daily_profit_target, Dollars::get, Dollars::new).speed(5.0).range(1.0..=50000.0));
            });
            row(ui, "Hard daily ceiling ($)", &mut |ui| {
                ui.add(drag_typed(&mut d.daily_profit_ceiling, Dollars::get, Dollars::new).speed(10.0).range(1.0..=50000.0));
            });
            row(ui, "Peak lock arms at (+$)", &mut |ui| {
                ui.add(drag_typed(&mut d.peak_lock_arm_at, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            });
            row(ui, "Peak give-back lock ($)", &mut |ui| {
                ui.add(drag_typed(&mut d.peak_giveback_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            });
            row(ui, "Daily loss limit ($)", &mut |ui| {
                ui.add(drag_typed(&mut d.daily_loss_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0));
            });
            row(ui, "Post-loss cooldown (sec)", &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.loss_cooldown_secs).speed(30).range(0..=7200));
            });
            row(ui, "Max open positions", &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.max_open_positions).range(1..=20));
            });
            row(ui, "Max total lots", &mut |ui| {
                ui.add(drag_typed(&mut d.max_total_lots, Lots::get, Lots::new).speed(0.01).range(0.01..=10.0));
            });
            row(ui, "Max lots per order", &mut |ui| {
                ui.add(drag_typed(&mut d.max_order_lots, Lots::get, Lots::new).speed(0.05).range(0.01..=10.0));
            });
            row(ui, "Max lots per batch", &mut |ui| {
                ui.add(drag_typed(&mut d.max_batch_lots, Lots::get, Lots::new).speed(0.1).range(0.01..=25.0));
            });
            row(ui, "Scalp overhold alert (sec)", &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.scalp_time_warn_secs).speed(15).range(0..=3600));
            });
            // One of the three that had no UI (design "Right panel tabs", Guard). Its range is the
            // guard's own (`sanitized`), so drawing it never clamps a stored value.
            row(ui, NEXT_DAY_NEW_RULES[0], &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.news_block_mins).speed(1).range(0..=i64::MAX))
                    .on_hover_text("No new orders from this many minutes before a big US release until up to 5 minutes after it. 0 warns only.");
            });
        });
        // The other two apply as soon as they are saved: say so where they are set.
        ui.label(RichText::new("These two apply as soon as you save:").size(theme::FONT_SMALL).color(theme::WARNING));
        egui::Grid::new("guard_rules_now").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label(RichText::new(IMMEDIATE_RULES[0]).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
            ui.add(drag_typed(&mut d.default_emergency_sl, Dollars::get, Dollars::new).speed(1.0).range(f64::MIN_POSITIVE..=f64::MAX))
                .on_hover_text("The stop +SL sets on a position without one, in dollars from its entry.");
            ui.end_row();
            ui.label(RichText::new(IMMEDIATE_RULES[1]).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
            ui.add(egui::DragValue::new(&mut d.max_spread_warn).speed(0.01).range(f64::MIN_POSITIVE..=f64::MAX).fixed_decimals(2))
                .on_hover_text("The setup radar warns when the spread is wider than this.");
            ui.end_row();
        });
        ui.checkbox(&mut d.require_stop_loss, RichText::new("Require an emergency stop on every order").size(theme::FONT_SMALL));
        ui.checkbox(&mut d.warn_counter_trend, RichText::new("Warn on entries against the 15m trend").size(theme::FONT_SMALL));
        ui.checkbox(&mut d.allow_override, RichText::new("Allow the deliberate override phrase (next day)").size(theme::FONT_SMALL));
        let save = ui.button("Save rules").on_hover_text("The limits apply from the next trading day; the emergency stop and the spread warning at once.");
        if save.clicked() {
            saved = engine.save_new_config(shared.edit.clone()).is_ok();
        }
    });
    if saved {
        shared.saved();
    }
    over
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DisciplineConfig;
    use crate::demo::{self, DemoState};
    use crate::ui::test_support::Harness;

    /// The three new fields keep their values through the settings draft and the save path's
    /// checks, and a value the guard cannot use goes back to its default.
    #[test]
    fn the_three_new_rules_survive_the_draft_and_saving() {
        let live = crate::config::AppConfig::default();
        let mut draft = ConfigDraft::new(&live);
        draft.edit.discipline.default_emergency_sl = Dollars::new(22.0);
        draft.edit.discipline.news_block_mins = 15;
        draft.edit.discipline.max_spread_warn = 0.6;
        let saved: crate::config::AppConfig = serde_json::from_value(serde_json::to_value(&draft.edit).unwrap()).unwrap();
        let d = saved.discipline.sanitized();
        assert_eq!((d.default_emergency_sl, d.news_block_mins, d.max_spread_warn), (Dollars::new(22.0), 15, 0.6));
        let bad = DisciplineConfig { default_emergency_sl: Dollars::new(0.0), news_block_mins: -5, max_spread_warn: f64::NAN, ..DisciplineConfig::default() }.sanitized();
        assert_eq!((bad.default_emergency_sl, bad.news_block_mins, bad.max_spread_warn), (Dollars::new(35.0), 0, 0.45));
    }

    /// The card says when each new rule applies, and the engine agrees: a change to the news
    /// block waits for the next day (it is one of the frozen limits); a change to the emergency
    /// stop or the spread warning does not.
    #[test]
    fn the_card_says_when_each_new_rule_applies() {
        let base = DisciplineConfig::default();
        let stop = DisciplineConfig { default_emergency_sl: Dollars::new(20.0), ..base.clone() };
        let spread = DisciplineConfig { max_spread_warn: 0.9, ..base.clone() };
        let news = DisciplineConfig { news_block_mins: 15, ..base.clone() };
        assert!(!base.daily_limits_differ(&stop) && !base.daily_limits_differ(&spread), "these apply at once");
        assert!(base.daily_limits_differ(&news), "the news block waits for the next day");
        assert_eq!(IMMEDIATE_RULES, ["Emergency stop, +SL ($)", "Spread warning above ($)"]);
        assert!(NEXT_DAY_NEW_RULES.contains(&"Block around big US news (min)"));
    }

    /// Drawing the card never rewrites a stored value the guard accepts, however large.
    #[test]
    fn opening_the_rules_leaves_stored_values_alone() {
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, 1_796_817_600), demo::candle_store(1_796_817_600));
        let snap = engine.state.read().clone();
        let mut state = CockpitState::default();
        let mut draft = ConfigDraft::new(&snap.config);
        (draft.edit.discipline.news_block_mins, draft.edit.discipline.default_emergency_sl, draft.edit.discipline.max_spread_warn) = (300, Dollars::new(20_000.0), 50.0);
        state.draft = Some(draft);
        let mut h = Harness::new(Vec2::new(400.0, 900.0));
        h.frame(|ui| {
            widgets::SlotRegistry::begin_frame(ui.ctx());
            slot(ui, "r", Vec2::new(380.0, RULES_H), |ui| rules_card(ui, &engine, &snap, &mut state));
        });
        let d = &state.draft.as_ref().unwrap().edit.discipline;
        assert_eq!((d.news_block_mins, d.default_emergency_sl, d.max_spread_warn), (300, Dollars::new(20_000.0), 50.0));
    }

    #[test]
    fn done_for_today_says_what_it_will_do() {
        assert_eq!(done_label(false, true), "Done for today (lock, and close Aurum and MT5)");
        assert_eq!(done_label(true, false), "Click again: lock, and exit Aurum");
    }

    /// Every card fits its slot at the narrowest panel, in each guard state.
    #[test]
    fn the_guard_cards_fit_their_slots_at_the_narrowest_panel() {
        let w = theme::PANEL_MIN_W - 2.0 * theme::SPACE_M;
        for st in [DemoState::Normal, DemoState::Cooldown, DemoState::Locked] {
            let engine = Engine::demo(demo::snapshot(st, 1_796_817_600), demo::candle_store(1_796_817_600));
            let mut snap = engine.state.read().clone();
            // The longest the status line and the pending note can be.
            if let Some(g) = snap.guard.as_mut() {
                g.has_pending_rule_changes = true;
            }
            let mut state = CockpitState::default();
            let mut h = Harness::new(Vec2::new(w + 16.0, 1600.0));
            h.frame(|ui| {
                widgets::SlotRegistry::begin_frame(ui.ctx());
                let fits = [
                    ("status", slot(ui, "s", Vec2::new(w, STATUS_H), |ui| status_card(ui, snap.guard.as_ref()))),
                    ("curve", slot(ui, "c", Vec2::new(w, CURVE_H), |ui| curve_card(ui, &snap))),
                    ("actions", slot(ui, "a", Vec2::new(w, ACTIONS_H), |ui| actions_card(ui, &engine, &snap, &mut state))),
                    ("rules", slot(ui, "r", Vec2::new(w, RULES_H), |ui| rules_card(ui, &engine, &snap, &mut state))),
                ];
                for (name, over) in fits {
                    assert!(over <= 0.0, "{st:?}: the {name} card runs {over} px past its slot");
                }
            });
        }
    }
}

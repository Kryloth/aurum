//! The Guard tab (design "Right panel tabs"; "B · Gauges", Mulla's pick, 2026-12-11). Four fixed
//! slots: the guard's status with today's P/L, today's P/L curve with the target, ceiling and
//! loss-limit gauges under it, the lock for today, and the rules in two folding groups. "Done for
//! today" left the tab (Mulla: "just lock for today button is enough").

use crate::config::{AppConfig, AutoBeConfig, ConfigDraft, DisciplineConfig};
use crate::discipline::{GuardSnapshot, GuardStateKind};
use crate::engine::{Engine, LiveSnapshot};
use crate::model::{Dollars, Lots};
use crate::ui::cockpit::CockpitState;
use crate::ui::account::TILE_NEUTRAL;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, Pos2, RichText, Stroke, Vec2};
use std::sync::Arc;

/// The title and up to three lines of the lock or cooldown reason, in full (as the old banner).
pub const STATUS_H: f32 = 96.0;
/// The curve card: the title, the curve, the separator and the gauges, at any panel width (the
/// rules in force moved to the Active Rules card).
pub const CURVE_H: f32 = 264.0;
/// A tile of the Active Rules card, and the card: its title, two headings, seven rows of today's
/// rules and four of the live ones, the pending line and the padding.
const RULE_TILE_H: f32 = 42.0;
pub const ACTIVE_H: f32 = 22.0 + 2.0 * 22.0 + 11.0 * (RULE_TILE_H + 4.0) + 20.0 + 16.0;
/// The lock button alone.
pub const ACTIONS_H: f32 = 40.0;
/// A rule's row, a group's header, and the card's fixed parts (title, padding, Save).
const RULE_ROW_H: f32 = 28.0;
const GROUP_H: f32 = 30.0;
const RULES_FIXED_H: f32 = 24.0 + 22.0 + 2.0 * GROUP_H + 54.0;
const RING_R: f32 = 28.0;

/// The rules card's height with its groups open or folded: a fixed slot that only the user's
/// folding changes, never the data.
pub fn rules_h(open: [bool; 2]) -> f32 {
    let rows = |next_day: bool| RULES.iter().filter(|r| r.next_day == next_day).count() as f32 * RULE_ROW_H;
    RULES_FIXED_H + if open[0] { rows(true) } else { 0.0 } + if open[1] { rows(false) } else { 0.0 }
}

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "guard.status", Vec2::new(w, STATUS_H), |ui| status_card(ui, snap.guard.as_ref()));
    slot(ui, "guard.curve", Vec2::new(w, CURVE_H), |ui| curve_card(ui, snap));
    // The lock sits right under the day's figures, above the Active Rules (Mulla, 2026-12-11).
    slot(ui, "guard.actions", Vec2::new(w, ACTIONS_H), |ui| actions_card(ui, engine, snap, state));
    slot(ui, "guard.active", Vec2::new(w, ACTIVE_H), |ui| active_card(ui, snap));
    slot(ui, "guard.rules", Vec2::new(w, rules_h(state.guard_rules_open)), |ui| rules_card(ui, engine, snap, state));
}

/// The status card's title and its line under it, for each state.
/// How much of the cooldown is left, 0-1 (the ring drains with it); none outside a cooldown.
pub fn cooldown_fraction(g: &GuardSnapshot) -> Option<f32> {
    let len = g.effective_rules.loss_cooldown_secs;
    (g.state == GuardStateKind::Cooldown && len > 0).then(|| (g.cooldown_remaining_secs as f32 / len as f32).clamp(0.0, 1.0))
}

/// The status card's title and its line under it, for each state.
pub fn status_text(g: Option<&GuardSnapshot>) -> (String, Option<String>, Color32) {
    let Some(g) = g else { return ("Iron Guard".into(), Some("Waiting for the account.".into()), theme::TEXT_MUTED) };
    match g.state {
        GuardStateKind::Locked => ("Locked for today".into(), g.lock_reason.clone(), theme::DOWN),
        GuardStateKind::Cooldown => ("Cooldown active".into(), g.cooldown_reason.clone().or_else(|| g.lock_reason.clone()), theme::DOWN),
        GuardStateKind::TargetReached => ("Daily target reached".into(), Some("Trading stays open up to the hard ceiling.".into()), theme::GOLD),
        GuardStateKind::Open => ("Iron Guard open".into(), Some("Trading is open.".into()), theme::UP),
    }
}

/// A dark card with a colour edge, as the rest of the panel; `add` lays out inside. Returns how
/// far the content runs past the card's padding (at most 0 when it fits).
fn edged_card(ui: &mut egui::Ui, edge: Color32, inset_left: f32, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, egui::CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_M, se: theme::RADIUS_M }, theme::BG_BASE);
    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), egui::CornerRadius::ZERO, edge);
    let inner = egui::Rect::from_min_max(rect.min + Vec2::new(3.0 + 12.0 + inset_left, 10.0), rect.max - Vec2::new(12.0, 10.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    child.shrink_clip_rect(rect);
    add(&mut child);
    let used = child.min_rect();
    (used.bottom() - inner.bottom()).max(used.right() - inner.right())
}

/// The words in the status ring under the shield: the state, or during a cooldown the time
/// left and "left" under it (Mulla: "add a time for the cooldown active so user know how much
/// longer the cooldown is").
pub fn ring_words(g: Option<&GuardSnapshot>) -> (String, Option<&'static str>) {
    match g.map(|g| (&g.state, g.cooldown_remaining_secs)) {
        Some((GuardStateKind::Cooldown, left)) => (theme::fmt_duration(left), Some("left")),
        Some((GuardStateKind::Open, _)) => ("Open".into(), None),
        Some((GuardStateKind::TargetReached, _)) => ("Target".into(), None),
        Some((GuardStateKind::Locked, _)) => ("Locked".into(), None),
        None => ("Waiting".into(), None),
    }
}

fn status_card(ui: &mut egui::Ui, g: Option<&GuardSnapshot>) -> f32 {
    let (title, line, color) = status_text(g);
    let rect = ui.max_rect();
    // The state as the Guard's shield in a ring of its colour, at the left.
    let c = Pos2::new(rect.left() + 3.0 + 12.0 + RING_R + 2.0, rect.center().y);
    let over = edged_card(ui, color, 2.0 * RING_R + 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&title).font(theme::font_semibold(theme::FONT_BODY)).color(color));
            // Today's P/L at the right of the title.
            if let Some(g) = g {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = g.realized_today.get();
                    ui.label(RichText::new(theme::fmt_signed_money(r)).font(theme::font_numbers(theme::FONT_BODY)).color(if r >= 0.0 { theme::UP } else { theme::DOWN }));
                    ui.label(RichText::new("Today").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                });
            }
        });
        if let Some(line) = line {
            ui.label(RichText::new(line).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
        }
    });
    let p = ui.painter_at(rect);
    // A cooldown's ring drains as it runs out; otherwise the ring is whole.
    match g.and_then(cooldown_fraction) {
        Some(f) => {
            widgets::ring(&p, c, RING_R, 4.0, f, color);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        None => {
            p.circle_stroke(c, RING_R, Stroke::new(4.0_f32, color));
        }
    }
    let (word, under) = ring_words(g);
    match under {
        // The time left, large, and "left" under it; the shield above.
        Some(under) => {
            widgets::shield(&p, c - Vec2::new(0.0, 12.0), color);
            p.text(c + Vec2::new(0.0, 3.0), Align2::CENTER_CENTER, word, theme::font_numbers(10.0), color);
            p.text(c + Vec2::new(0.0, 14.0), Align2::CENTER_CENTER, under, theme::font(9.0), color);
        }
        None => {
            widgets::shield(&p, c - Vec2::new(0.0, 5.0), color);
            p.text(c + Vec2::new(0.0, 11.0), Align2::CENTER_CENTER, word, theme::font(9.0), color);
        }
    }
    over
}

/// One rule in force as a tile: its name, its figure, and the colour of its edge.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleTile {
    pub label: &'static str,
    pub value: String,
    pub edge: Color32,
}

/// Every rule in force (Mulla, 2026-12-11, "Active Rules"): today's frozen limits from `frozen`,
/// and the live ones that apply as soon as they are saved from `live` and `auto_be`.
pub fn active_rules(frozen: &DisciplineConfig, live: &DisciplineConfig, auto_be: &AutoBeConfig) -> (Vec<RuleTile>, Vec<RuleTile>) {
    let t = |label, value: String, edge| RuleTile { label, value, edge };
    let n = TILE_NEUTRAL;
    let on = |b: bool| if b { "On".to_string() } else { "Off".to_string() };
    let f = frozen;
    let frozen_tiles = vec![
        t("Daily profit target", format!("+${:.0}", f.daily_profit_target), theme::UP),
        t("Hard daily ceiling", format!("+${:.0}", f.daily_profit_ceiling), theme::GOLD),
        t("Peak lock arms at", format!("+${:.0}", f.peak_lock_arm_at), theme::GOLD),
        t("Peak give-back lock", format!("${:.0}", f.peak_giveback_limit), theme::GOLD),
        t("Daily loss limit", format!("\u{2212}${:.0}", f.daily_loss_limit), theme::DOWN),
        t("Post-loss cooldown", if f.loss_cooldown_secs > 0 { theme::fmt_duration(f.loss_cooldown_secs) } else { "Off".into() }, theme::WARNING),
        t("Max open positions", f.max_open_positions.to_string(), n),
        t("Max total lots", format!("{:.2} lot", f.max_total_lots), n),
        t("Max lots per order", format!("{:.2} lot", f.max_order_lots), n),
        t("Max lots per batch", format!("{:.2} lot", f.max_batch_lots), n),
        t("News block", if f.news_block_mins > 0 { format!("\u{b1}{} min", f.news_block_mins) } else { "Warn only".into() }, theme::NEWS_BIG),
        t("Stop on every order", on(f.require_stop_loss), n),
        t("Override phrase", on(f.allow_override), n),
    ];
    let l = live;
    let live_tiles = vec![
        t("Scalp overhold alert", if l.scalp_time_warn_secs > 0 { theme::fmt_duration(l.scalp_time_warn_secs) } else { "Off".into() }, theme::WARNING),
        t("Counter-trend warning", on(l.warn_counter_trend), theme::WARNING),
        t("Emergency stop, +SL", format!("${:.0}", l.default_emergency_sl), theme::DOWN),
        t("Spread warning above", format!("${:.2}", l.max_spread_warn), n),
        t("Auto-BE default", on(auto_be.default_on), theme::GOLD),
        t("Auto-BE trigger", format!("{:.0}% \u{b7} min ${:.2}", auto_be.trigger_pct, auto_be.min_move), theme::GOLD),
        t(
            "Hillclimb trail",
            if auto_be.trail_enabled {
                format!("${:.2} (step ${:.2})", auto_be.trail_distance, auto_be.trail_step)
            } else {
                "Off".into()
            },
            theme::GOLD,
        ),
    ];
    (frozen_tiles, live_tiles)
}

/// The "Active Rules" card: today's frozen rules and the live ones, each as an edged tile, two
/// to a row (the last of an odd group spans the row), under their headings.
fn active_card(ui: &mut egui::Ui, snap: &LiveSnapshot) -> f32 {
    let frozen = snap.guard.as_ref().map(|g| g.effective_rules.clone()).unwrap_or_else(|| snap.config.discipline.clone());
    let (today, live) = active_rules(&frozen, &snap.config.discipline, &snap.config.auto_be);
    let pending = snap.guard.as_ref().is_some_and(|g| g.has_pending_rule_changes);
    edged_card(ui, theme::BORDER_POPOVER, 0.0, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new("Active Rules").font(theme::font_semibold(theme::FONT_BODY)).color(theme::TEXT));
        for (heading, color, tiles) in [("Frozen until the next trading day", theme::TEXT_MUTED, &today), ("Live, from the saved settings", theme::WARNING, &live)] {
            ui.add_space(2.0);
            ui.label(RichText::new(heading).size(theme::FONT_SMALL).color(color));
            let rows = tiles.len().div_ceil(2);
            let (grid, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), rows as f32 * (RULE_TILE_H + 4.0) - 4.0), egui::Sense::hover());
            let p = ui.painter_at(grid);
            let cell = (grid.width() - 4.0) / 2.0;
            for (i, tile) in tiles.iter().enumerate() {
                let (col, row) = (i % 2, i / 2);
                let wide = i + 1 == tiles.len() && tiles.len() % 2 == 1;
                let w = if wide { grid.width() } else { cell };
                let r = egui::Rect::from_min_size(grid.min + Vec2::new(col as f32 * (cell + 4.0), row as f32 * (RULE_TILE_H + 4.0)), Vec2::new(w, RULE_TILE_H));
                p.rect_filled(r, egui::CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_S, se: theme::RADIUS_S }, theme::BG_PANEL);
                p.rect_filled(egui::Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), egui::CornerRadius::ZERO, tile.edge);
                p.text(r.left_top() + Vec2::new(10.0, 5.0), Align2::LEFT_TOP, tile.label, theme::font(theme::FONT_SMALL - 1.0), theme::TEXT_MUTED);
                p.text(r.left_bottom() + Vec2::new(10.0, -5.0), Align2::LEFT_BOTTOM, &tile.value, theme::font_numbers(theme::FONT_BODY), theme::TEXT);
            }
        }
        // One line, so the card keeps no empty room for it; the whole sentence on hover.
        if pending {
            ui.add(egui::Label::new(RichText::new("[!] Saved rule edits start the next trading day.").size(theme::FONT_SMALL).color(theme::WARNING)).truncate())
                .on_hover_text("Rule edits are saved and take effect the next trading day (they cannot loosen mid-session).");
        }
    })
}

fn curve_card(ui: &mut egui::Ui, snap: &LiveSnapshot) -> f32 {
    edged_card(ui, theme::GOLD, 0.0, |ui| {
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
            // Above its line, or under it when the line is near the top (it was cut off there).
            let (at, align) = if yp - 16.0 < rect.min.y { (yp + 2.0, Align2::LEFT_TOP) } else { (yp - 2.0, Align2::LEFT_BOTTOM) };
            p.text(Pos2::new(rect.min.x + 5.0, at), align, format!("Peak +${peak:.0}"), theme::font_numbers(theme::FONT_SMALL), theme::GOLD);
        }
        if let Some(fl) = floor {
            let yf = y_of(fl);
            p.line_segment([Pos2::new(rect.min.x, yf), Pos2::new(rect.max.x, yf)], Stroke::new(1.2_f32, theme::DOWN));
            let fl_txt = if fl < 0.0 { format!("Lock floor \u{2212}${:.0}", -fl) } else { format!("Lock floor +${fl:.0}") };
            p.text(Pos2::new(rect.max.x - 5.0, yf - 2.0), Align2::RIGHT_BOTTOM, fl_txt, theme::font_numbers(theme::FONT_SMALL), theme::DOWN);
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
        // The three limits as gauges under the curve (Mulla: "move the gauge below the line chart").
        let gauges = [
            ("Daily target", format!("+${:.0}", eff.daily_profit_target), g.target_progress_pct, theme::UP),
            ("Hard ceiling", format!("+${:.0}", eff.daily_profit_ceiling), g.ceiling_progress_pct, theme::GOLD),
            ("Daily loss limit", format!("\u{2212}${:.0}", eff.daily_loss_limit), g.loss_progress_pct, theme::DOWN),
        ];
        // A hairline between the curve and the gauges.
        ui.add_space(6.0);
        let (sep, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0_f32, theme::BORDER));
        ui.add_space(2.0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), GAUGES_H), egui::Sense::hover());
        let p = ui.painter_at(row);
        let cell = row.width() / 3.0;
        for (i, (label, amount, pct, color)) in gauges.into_iter().enumerate() {
            let cx = row.left() + cell * (i as f32 + 0.5);
            let c = Pos2::new(cx, row.top() + 6.0 + GAUGE_R);
            widgets::ring(&p, c, GAUGE_R, 6.0, (pct / 100.0) as f32, color);
            p.text(c, Align2::CENTER_CENTER, format!("{pct:.0}%"), theme::font_numbers(theme::FONT_SMALL), color);
            p.text(Pos2::new(cx, c.y + GAUGE_R + 13.0), Align2::CENTER_CENTER, label, theme::font(theme::FONT_SMALL - 1.0), theme::TEXT_MUTED);
            p.text(Pos2::new(cx, c.y + GAUGE_R + 27.0), Align2::CENTER_CENTER, amount, theme::font_numbers(theme::FONT_SMALL), theme::TEXT_SECONDARY);
        }

    })
}

/// The gauges' row and their rings.
const GAUGES_H: f32 = 96.0;
const GAUGE_R: f32 = 21.0;

/// The lock for the rest of today, outlined in amber with a painted padlock.
fn actions_card(ui: &mut egui::Ui, engine: &Arc<Engine>, _snap: &LiveSnapshot, _state: &mut CockpitState) -> f32 {
    let rect = ui.max_rect();
    let b = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 34.0));
    let resp = ui.interact(b, ui.id().with("lock_today"), egui::Sense::click());
    let p = ui.painter_at(rect);
    let fill = if resp.hovered() { theme::WARNING.gamma_multiply(0.12) } else { Color32::TRANSPARENT };
    p.rect(b, egui::CornerRadius::same(theme::RADIUS_S), fill, Stroke::new(1.0_f32, theme::WARNING), egui::StrokeKind::Inside);
    let label = "Lock trading for the rest of today";
    let font = theme::font(theme::FONT_SMALL + 1.0);
    let w = p.layout_no_wrap(label.to_string(), font.clone(), theme::WARNING).size().x + 18.0;
    let x = b.center().x - w / 2.0;
    // A padlock: its body and its shackle.
    let c = Pos2::new(x + 5.0, b.center().y + 2.0);
    p.rect_filled(egui::Rect::from_center_size(c, Vec2::new(10.0, 8.0)), egui::CornerRadius::same(2), theme::WARNING);
    let shackle: Vec<Pos2> = (0..=12).map(|i| {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
        Pos2::new(c.x + 3.2 * a.cos(), c.y - 4.0 + 3.6 * a.sin())
    }).collect();
    p.add(egui::Shape::line(shackle, Stroke::new(1.6_f32, theme::WARNING)));
    p.text(Pos2::new(x + 18.0, b.center().y), Align2::LEFT_CENTER, label, font, theme::WARNING);
    if resp.on_hover_text("No new orders until tomorrow. Closing and moving stops still work.").clicked() {
        if let Err(e) = engine.lock_for_today(None) {
            engine.set_notice(e, true);
        }
    }
    b.bottom() - rect.bottom()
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

/// One rule on the card: its label, whether it waits for the next trading day (one of the
/// frozen daily limits) or applies as soon as it is saved, its control, and (for the test) a
/// change to its field.
pub struct Rule {
    pub label: &'static str,
    pub next_day: bool,
    draw: fn(&mut egui::Ui, &mut AppConfig),
    #[cfg_attr(not(test), expect(dead_code, reason = "the timing test changes each rule with it"))]
    bump: fn(&mut AppConfig),
}

/// Every rule, in the card's order. `next_day` must match the engine's frozen limits
/// (`DisciplineConfig::daily_limits_differ`); a test checks each one.
pub const RULES: [Rule; 23] = [
    Rule { label: "Daily profit target ($)", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.daily_profit_target, Dollars::get, Dollars::new).speed(5.0).range(1.0..=50000.0)); }, bump: |c| c.discipline.daily_profit_target = Dollars::new(c.discipline.daily_profit_target.get() + 1.0) },
    Rule { label: "Hard daily ceiling ($)", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.daily_profit_ceiling, Dollars::get, Dollars::new).speed(10.0).range(1.0..=50000.0)); }, bump: |c| c.discipline.daily_profit_ceiling = Dollars::new(c.discipline.daily_profit_ceiling.get() + 1.0) },
    Rule { label: "Peak lock arms at (+$)", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.peak_lock_arm_at, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0)); }, bump: |c| c.discipline.peak_lock_arm_at = Dollars::new(c.discipline.peak_lock_arm_at.get() + 1.0) },
    Rule { label: "Peak give-back lock ($)", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.peak_giveback_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0)); }, bump: |c| c.discipline.peak_giveback_limit = Dollars::new(c.discipline.peak_giveback_limit.get() + 1.0) },
    Rule { label: "Daily loss limit ($)", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.daily_loss_limit, Dollars::get, Dollars::new).speed(5.0).range(1.0..=10000.0)); }, bump: |c| c.discipline.daily_loss_limit = Dollars::new(c.discipline.daily_loss_limit.get() + 1.0) },
    Rule { label: "Post-loss cooldown (sec)", next_day: true, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.discipline.loss_cooldown_secs).speed(30).range(0..=7200)); }, bump: |c| c.discipline.loss_cooldown_secs += 1 },
    Rule { label: "Max open positions", next_day: true, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.discipline.max_open_positions).range(1..=20)); }, bump: |c| c.discipline.max_open_positions += 1 },
    Rule { label: "Max total lots", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.max_total_lots, Lots::get, Lots::new).speed(0.01).range(0.01..=10.0)); }, bump: |c| c.discipline.max_total_lots = Lots::new(c.discipline.max_total_lots.get() + 0.01) },
    Rule { label: "Max lots per order", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.max_order_lots, Lots::get, Lots::new).speed(0.05).range(0.01..=10.0)); }, bump: |c| c.discipline.max_order_lots = Lots::new(c.discipline.max_order_lots.get() + 0.01) },
    Rule { label: "Max lots per batch", next_day: true, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.max_batch_lots, Lots::get, Lots::new).speed(0.1).range(0.01..=25.0)); }, bump: |c| c.discipline.max_batch_lots = Lots::new(c.discipline.max_batch_lots.get() + 0.01) },
    // The news block: one of the three that had no UI; the guard's own range, so drawing it
    // never clamps a stored value.
    Rule { label: "Block around big US news (min)", next_day: true, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.discipline.news_block_mins).speed(1).range(0..=i64::MAX)).on_hover_text("No new orders from this many minutes before a big US release until up to 5 minutes after it. 0 warns only."); }, bump: |c| c.discipline.news_block_mins += 1 },
    Rule { label: "Require an emergency stop on every order", next_day: true, draw: |ui, c| { ui.checkbox(&mut c.discipline.require_stop_loss, ""); }, bump: |c| c.discipline.require_stop_loss = !c.discipline.require_stop_loss },
    Rule { label: "Allow the deliberate override phrase", next_day: true, draw: |ui, c| { ui.checkbox(&mut c.discipline.allow_override, ""); }, bump: |c| c.discipline.allow_override = !c.discipline.allow_override },
    // These apply as soon as they are saved: the engine reads them from the live config.
    Rule { label: "Scalp overhold alert (sec)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.discipline.scalp_time_warn_secs).speed(15).range(0..=3600)); }, bump: |c| c.discipline.scalp_time_warn_secs += 1 },
    Rule { label: "Warn on entries against the 15m trend", next_day: false, draw: |ui, c| { ui.checkbox(&mut c.discipline.warn_counter_trend, ""); }, bump: |c| c.discipline.warn_counter_trend = !c.discipline.warn_counter_trend },
    Rule { label: "Emergency stop, +SL ($)", next_day: false, draw: |ui, c| { ui.add(drag_typed(&mut c.discipline.default_emergency_sl, Dollars::get, Dollars::new).speed(1.0).range(1.0..=f64::MAX)).on_hover_text("The stop +SL sets on a position without one, in dollars from its entry."); }, bump: |c| c.discipline.default_emergency_sl = Dollars::new(c.discipline.default_emergency_sl.get() + 1.0) },
    Rule { label: "Spread warning above ($)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.discipline.max_spread_warn).speed(0.01).range(0.01..=f64::MAX).fixed_decimals(2)).on_hover_text("The setup radar warns when the spread is wider than this."); }, bump: |c| c.discipline.max_spread_warn += 0.01 },
    Rule { label: "Auto-BE on new orders", next_day: false, draw: |ui, c| { ui.checkbox(&mut c.auto_be.default_on, "").on_hover_text("Default new orders to Auto-BE / Hillclimb on (still toggleable per trade in New order and Orders)."); }, bump: |c| c.auto_be.default_on = !c.auto_be.default_on },
    Rule { label: "Auto-BE trigger (% of TP)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.auto_be.trigger_pct).speed(1.0).range(10.0..=95.0).fixed_decimals(0).suffix("%")).on_hover_text("Moves the stop to entry once price reaches this % of the take-profit distance."); }, bump: |c| c.auto_be.trigger_pct += 1.0 },
    Rule { label: "Auto-BE min gold move ($)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.auto_be.min_move).speed(0.05).range(0.0..=20.0).fixed_decimals(2)).on_hover_text("Minimum favourable gold price move ($) before Auto-BE can fire."); }, bump: |c| c.auto_be.min_move += 0.1 },
    Rule { label: "Hillclimb trail after BE", next_day: false, draw: |ui, c| { ui.checkbox(&mut c.auto_be.trail_enabled, "").on_hover_text("After breakeven locks, keep ratcheting SL forward behind price on larger moves (never moves SL backward)."); }, bump: |c| c.auto_be.trail_enabled = !c.auto_be.trail_enabled },
    Rule { label: "Hillclimb trail distance ($)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.auto_be.trail_distance).speed(0.1).range(0.25..=25.0).fixed_decimals(2)).on_hover_text("Gold price cushion ($) behind live price for Hillclimb trailing stops."); }, bump: |c| c.auto_be.trail_distance += 0.25 },
    Rule { label: "Hillclimb trail step ($)", next_day: false, draw: |ui, c| { ui.add(egui::DragValue::new(&mut c.auto_be.trail_step).speed(0.05).range(0.05..=5.0).fixed_decimals(2)).on_hover_text("Minimum gold ($) improvement before Hillclimb moves your stop higher."); }, bump: |c| c.auto_be.trail_step += 0.05 },
];

fn rules_card(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> f32 {
    let mut open = state.guard_rules_open;
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let mut saved = false;
    let over = edged_card(ui, theme::BORDER_POPOVER, 0.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let cfg = &mut shared.edit;
        ui.label(RichText::new("Iron Guard rules").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
        ui.add_space(6.0);
        // Two groups, each under the words that say when it applies (the engine's own split); each
        // folds from its header (Mulla's pick, "B · Gauges").
        for (i, (next_day, heading, color)) in [(true, "From the next trading day", theme::TEXT), (false, "As soon as you save", theme::WARNING)].into_iter().enumerate() {
            let count = RULES.iter().filter(|r| r.next_day == next_day).count();
            let (head, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), GROUP_H), egui::Sense::click());
            let p = ui.painter_at(head);
            if resp.hovered() {
                p.rect_filled(head, egui::CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
            }
            let a = Pos2::new(head.left() + 6.0, head.center().y);
            let tri = if open[i] {
                vec![a + Vec2::new(-4.0, -2.0), a + Vec2::new(4.0, -2.0), a + Vec2::new(0.0, 3.0)]
            } else {
                vec![a + Vec2::new(-2.0, -4.0), a + Vec2::new(3.0, 0.0), a + Vec2::new(-2.0, 4.0)]
            };
            p.add(egui::Shape::convex_polygon(tri, theme::TEXT_SECONDARY, Stroke::NONE));
            p.text(Pos2::new(head.left() + 16.0, head.center().y), Align2::LEFT_CENTER, heading, theme::font_semibold(theme::FONT_SMALL), color);
            p.text(Pos2::new(head.right() - 4.0, head.center().y), Align2::RIGHT_CENTER, count.to_string(), theme::font_numbers(theme::FONT_SMALL), theme::TEXT_MUTED);
            if resp.on_hover_text(if open[i] { "Fold these rules" } else { "Show these rules" }).clicked() {
                open[i] = !open[i];
            }
            if open[i] {
                egui::Grid::new(("guard_rules", next_day)).num_columns(2).min_row_height(RULE_ROW_H - 4.0).spacing([10.0, 4.0]).show(ui, |ui| {
                    for rule in RULES.iter().filter(|r| r.next_day == next_day) {
                        ui.label(RichText::new(rule.label).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
                        (rule.draw)(ui, cfg);
                        ui.end_row();
                    }
                });
            }
        }
        ui.add_space(8.0);
        let (b, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
        let fill = if resp.hovered() { theme::GOLD.gamma_multiply(0.12) } else { Color32::TRANSPARENT };
        ui.painter().rect(b, egui::CornerRadius::same(theme::RADIUS_S), fill, Stroke::new(1.0_f32, theme::GOLD), egui::StrokeKind::Inside);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, "Save rules", theme::font(theme::FONT_SMALL + 1.0), theme::GOLD);
        if resp.on_hover_text("The limits apply from the next trading day; the rules under \"As soon as you save\" at once.").clicked() {
            saved = engine.save_new_config(shared.edit.clone()).is_ok();
        }
    });
    state.guard_rules_open = open;
    if saved {
        if let Some(d) = state.draft.as_mut() {
            d.saved();
        }
    }
    over
}

#[cfg(test)]
mod tests {
    use super::*;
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

    /// Every rule sits under the words that say when it applies, as the engine does it: changing
    /// a next-day rule alone marks the day's limits as pending, changing an at-once rule does not.
    #[test]
    fn every_rule_is_grouped_by_when_the_engine_applies_it() {
        let base = AppConfig::default();
        for rule in &RULES {
            let mut changed = base.clone();
            (rule.bump)(&mut changed);
            assert_ne!(changed, base, "{}: the test's change must change something", rule.label);
            assert_eq!(base.discipline.daily_limits_differ(&changed.discipline), rule.next_day, "{} is shown under the wrong heading", rule.label);
        }
        let now: Vec<&str> = RULES.iter().filter(|r| !r.next_day).map(|r| r.label).collect();
        assert_eq!(
            now,
            [
                "Scalp overhold alert (sec)",
                "Warn on entries against the 15m trend",
                "Emergency stop, +SL ($)",
                "Spread warning above ($)",
                "Auto-BE on new orders",
                "Auto-BE trigger (% of TP)",
                "Auto-BE min gold move ($)",
                "Hillclimb trail after BE",
                "Hillclimb trail distance ($)",
                "Hillclimb trail step ($)",
            ]
        );
    }

    /// Drawing the card never rewrites a stored value the guard accepts, however large.
    #[test]
    fn opening_the_rules_leaves_stored_values_alone() {
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, 1_796_817_600), demo::candle_store(1_796_817_600));
        let snap = engine.state.read().clone();
        // Both groups open, so every field is drawn.
        let mut state = CockpitState { guard_rules_open: [true, true], ..CockpitState::default() };
        let mut draft = ConfigDraft::new(&snap.config);
        (draft.edit.discipline.news_block_mins, draft.edit.discipline.default_emergency_sl, draft.edit.discipline.max_spread_warn) = (300, Dollars::new(20_000.0), 50.0);
        state.draft = Some(draft);
        let mut h = Harness::new(Vec2::new(400.0, 900.0));
        h.frame(|ui| {
            widgets::SlotRegistry::begin_frame(ui.ctx());
            slot(ui, "r", Vec2::new(380.0, rules_h([true, true])), |ui| rules_card(ui, &engine, &snap, &mut state));
        });
        let d = &state.draft.as_ref().unwrap().edit.discipline;
        assert_eq!((d.news_block_mins, d.default_emergency_sl, d.max_spread_warn), (300, Dollars::new(20_000.0), 50.0));
    }

    #[test]
    fn active_rules_show_every_rule_in_force() {
        // Mulla: "it's better to show the full currently active rules / name the section Active
        // Rules". Today's frozen limits, then the live ones that apply as soon as they are saved.
        let d = DisciplineConfig::default();
        let ab = AutoBeConfig::default();
        let (frozen, live) = active_rules(&d, &d, &ab);
        assert_eq!((frozen.len(), live.len()), (13, 7));
        let get = |v: &[RuleTile], l: &str| v.iter().find(|t| t.label == l).map(|t| (t.value.clone(), t.edge)).unwrap();
        assert_eq!(get(&frozen, "Daily profit target"), ("+$150".into(), theme::UP));
        assert_eq!(get(&frozen, "Daily loss limit"), ("\u{2212}$100".into(), theme::DOWN));
        assert_eq!(get(&frozen, "Peak give-back lock"), ("$60".into(), theme::GOLD));
        assert_eq!(get(&frozen, "Post-loss cooldown").0, theme::fmt_duration(600));
        assert_eq!(get(&frozen, "Max lots per order").0, "2.00 lot");
        assert_eq!(get(&frozen, "News block").0, "Warn only");
        assert_eq!((get(&frozen, "Stop on every order").0, get(&frozen, "Override phrase").0), ("Off".into(), "Off".into()));
        assert_eq!(get(&live, "Emergency stop, +SL").0, "$35");
        assert_eq!(get(&live, "Spread warning above").0, "$0.45");
        assert_eq!(get(&live, "Counter-trend warning").0, "On");
        assert_eq!(get(&live, "Auto-BE default"), ("Off".into(), theme::GOLD));
        assert_eq!(get(&live, "Auto-BE trigger"), ("25% \u{b7} min $1.50".into(), theme::GOLD));
        assert_eq!(get(&live, "Hillclimb trail"), ("$1.50 (step $0.25)".into(), theme::GOLD));
        // The frozen ones come from today's rules, the live ones from the saved settings.
        let mut saved = d.clone();
        (saved.daily_loss_limit, saved.max_spread_warn) = (Dollars::new(50.0), 0.6);
        let ab_on = AutoBeConfig { default_on: true, trigger_pct: 75.0, min_move: 0.80, trail_enabled: false, trail_distance: 2.0, trail_step: 0.50 };
        let (frozen, live) = active_rules(&d, &saved, &ab_on);
        assert_eq!((get(&frozen, "Daily loss limit").0, get(&live, "Spread warning above").0), ("\u{2212}$100".into(), "$0.60".into()));
        assert_eq!((get(&live, "Auto-BE default").0, get(&live, "Auto-BE trigger").0, get(&live, "Hillclimb trail").0), ("On".into(), "75% \u{b7} min $0.80".into(), "Off".into()));
    }

    #[test]
    fn a_cooldown_says_how_long_is_left_and_its_ring_drains() {
        // Mulla: "add a time for the cooldown active so user know how much longer".
        let mut g = demo::snapshot(DemoState::Cooldown, 1_796_817_600).guard.unwrap();
        g.effective_rules.loss_cooldown_secs = 600;
        g.cooldown_remaining_secs = 150;
        // The time sits in the ring (the title row has today's P/L at its right).
        assert_eq!(status_text(Some(&g)).0, "Cooldown active");
        assert_eq!(ring_words(Some(&g)), (theme::fmt_duration(150), Some("left")));
        assert_eq!(cooldown_fraction(&g), Some(0.25));
        let open = demo::snapshot(DemoState::Normal, 1_796_817_600).guard.unwrap();
        assert_eq!((status_text(Some(&open)).0, cooldown_fraction(&open)), ("Iron Guard open".to_string(), None));
        assert_eq!(ring_words(Some(&open)), ("Open".to_string(), None));
    }

    #[test]
    fn the_rules_slot_grows_only_with_the_groups_you_open() {
        // Mulla's pick (B): the rules fold into two groups, both folded until opened.
        assert_eq!(CockpitState::default().guard_rules_open, [false, false]);
        let (none, limits, alerts, both) = (rules_h([false, false]), rules_h([true, false]), rules_h([false, true]), rules_h([true, true]));
        assert!(none < alerts && alerts < limits && limits < both, "{none} {alerts} {limits} {both}");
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
            // Both rule groups open: the tallest the rules card gets.
            let mut state = CockpitState { guard_rules_open: [true, true], ..CockpitState::default() };
            let mut h = Harness::new(Vec2::new(w + 16.0, 1600.0));
            h.frame(|ui| {
                widgets::SlotRegistry::begin_frame(ui.ctx());
                let fits = [
                    ("status", slot(ui, "s", Vec2::new(w, STATUS_H), |ui| status_card(ui, snap.guard.as_ref()))),
                    ("curve", slot(ui, "c", Vec2::new(w, CURVE_H), |ui| curve_card(ui, &snap))),
                    ("active", slot(ui, "x", Vec2::new(w, ACTIVE_H), |ui| active_card(ui, &snap))),
                    ("actions", slot(ui, "a", Vec2::new(w, ACTIONS_H), |ui| actions_card(ui, &engine, &snap, &mut state))),
                    ("rules", slot(ui, "r", Vec2::new(w, rules_h([true, true])), |ui| rules_card(ui, &engine, &snap, &mut state))),
                ];
                for (name, over) in fits {
                    assert!(over <= 0.0, "{st:?}: the {name} card runs {over} px past its slot");
                }
            });
        }
    }
}

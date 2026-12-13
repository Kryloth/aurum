//! The Settings tab (design: "as today's Setup tab", restyled; it says which time zone is in use,
//! and the shortcut text says what the keys really do). Four fixed slots: general, the MT5
//! services, the MCP server, the shortcuts, drawn as a settings list (design B). Every control
//! behaves as before.

use crate::config::ConfigDraft;
use crate::engine::{Engine, LiveSnapshot};
use crate::sound::{self, SoundKind};
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::chart::overlays::draw;
use crate::ui::widgets::{self, slot};
use egui::{Align, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder, Vec2};
use std::sync::Arc;

/// Design "B · Settings list" (Mulla's pick, 2026-12-11): General, MetaTrader 5 and AI clients
/// as groups of one card across three slots, then the shortcuts card.
pub const GENERAL_H: f32 = 264.0;
pub const SERVICES_H: f32 = 124.0;
pub const MCP_H: f32 = 94.0;
pub const SHORTCUTS_H: f32 = 254.0;

/// The services button; the bridge's restart message names it (`mt5::RESTART_TO_INSTALL`).
pub const VERIFY_LABEL: &str = "Install or verify";

/// The keys and clicks, as the code does them (`shell.rs` keyboard, the chart's double-clicks,
/// `widgets::handle_escape`).
pub const SHORTCUTS: [(&str, &str); 6] = [
    ("1 to 7", "Each candle = 1m, 5m, 15m, 30m, 1h, 4h, 1D"),
    ("R", "Reset the chart view"),
    ("A", "Price scale back to auto"),
    ("Double-click the chart", "Go to the latest bar, keeping the zoom"),
    ("Double-click the price axis", "Price scale back to auto"),
    ("Esc", "Close a pop-over or menu; otherwise lock the ticket and closing"),
];

/// The zone in use, as Settings says it: "UTC+7 (420 minutes)", "UTC−3:30 (−210 minutes)".
pub fn zone_text(offset_mins: i32) -> String {
    let sign = if offset_mins < 0 { "\u{2212}" } else { "+" };
    let (h, m) = (offset_mins.abs() / 60, offset_mins.abs() % 60);
    let hm = if m == 0 { format!("{h}") } else { format!("{h}:{m:02}") };
    let mins = if offset_mins < 0 { format!("\u{2212}{}", offset_mins.abs()) } else { offset_mins.to_string() };
    format!("UTC{sign}{hm} ({mins} minutes)")
}

/// The MT5 services' dot, read from the bridge's message (`mt5::install_mt5_services`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Ready,
    Checking,
    Attention,
}

pub fn service_state(msg: &str) -> ServiceState {
    if msg.contains("installed and enabled") {
        ServiceState::Ready
    } else if msg.starts_with("Checking") {
        ServiceState::Checking
    } else {
        ServiceState::Attention
    }
}

/// A shortcut's key caps: "1 to 7" is two caps with "to" between them.
pub fn key_caps(key: &str) -> Vec<&str> {
    match key.split_once(" to ") {
        Some((a, b)) => vec![a, b],
        None => vec![key],
    }
}

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) {
    let w = ui.available_width();
    // The three groups touch, so they read as one card.
    ui.spacing_mut().item_spacing.y = 0.0;
    slot(ui, "settings.general", Vec2::new(w, GENERAL_H), |ui| general(ui, engine, snap, state));
    slot(ui, "settings.services", Vec2::new(w, SERVICES_H), |ui| services(ui, engine, snap));
    slot(ui, "settings.mcp", Vec2::new(w, MCP_H), |ui| mcp(ui, engine));
    ui.add_space(theme::SPACE_S);
    slot(ui, "settings.shortcuts", Vec2::new(w, SHORTCUTS_H), shortcuts);
}

const SMALLER: f32 = theme::FONT_SMALL - 1.0;
/// A row's height around which its controls centre (a name over a one-line description).
const ROW_H: f32 = 30.0;

/// Which part of the card a slot paints, so the groups join into one card.
#[derive(Clone, Copy)]
enum Part {
    Top,
    Middle,
    Bottom,
    Whole,
}

/// A part of a list card filling its slot; how far its contents run past the slot.
fn list_card(ui: &mut egui::Ui, part: Part, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    let rect = ui.max_rect();
    let r = theme::RADIUS_M;
    let corners = match part {
        Part::Top => CornerRadius { nw: r, ne: r, sw: 0, se: 0 },
        Part::Middle => CornerRadius::ZERO,
        Part::Bottom => CornerRadius { nw: 0, ne: 0, sw: r, se: r },
        Part::Whole => CornerRadius::same(r),
    };
    ui.painter().rect_filled(rect, corners, theme::BG_BASE);
    let inner = Rect::from_min_max(rect.min + Vec2::new(12.0, 6.0), rect.max - Vec2::new(12.0, 6.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    child.shrink_clip_rect(rect);
    child.spacing_mut().item_spacing.y = 0.0;
    add(&mut child);
    let used = child.min_rect();
    (used.bottom() - inner.bottom()).max(used.right() - inner.right())
}

/// A group's heading: "GENERAL".
fn group(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(theme::font_semibold(SMALLER)).color(theme::TEXT_MUTED));
}

/// One setting: its name over a muted description at the left, an optional status dot before
/// them, its controls at the right (added right to left).
fn row(ui: &mut egui::Ui, dot: Option<Color32>, name: &str, desc: &str, controls: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(7.0);
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, ROW_H), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        controls(ui);
        ui.add_space(4.0);
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            if let Some(c) = dot {
                let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(Pos2::new(r.left() + 4.0, r.center().y), 4.0, c);
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(name).size(theme::FONT_SMALL).color(theme::TEXT));
                ui.label(RichText::new(desc).size(SMALLER).color(theme::TEXT_MUTED));
            });
        });
    });
    ui.add_space(7.0);
}

/// A thin line between two rows of a group.
fn rule(ui: &mut egui::Ui) {
    let y = ui.cursor().top();
    let r = ui.max_rect();
    ui.painter().hline(r.left()..=r.right(), y, Stroke::new(1.0_f32, theme::BG_RAISED));
    ui.add_space(1.0);
}

/// A small outlined button.
fn outlined(ui: &mut egui::Ui, label: &str, color: Color32, outline: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(theme::FONT_SMALL).color(color))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, outline))
            .corner_radius(CornerRadius::same(theme::RADIUS_S)),
    )
}

fn general(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> f32 {
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let changed = shared.changed();
    let mut saved = false;
    let over = list_card(ui, Part::Top, |ui| {
        let draft = &mut shared.edit;
        group(ui, "GENERAL");
        row(ui, None, "Gold symbol", "The MT5 symbol Aurum trades", |ui| {
            ui.add(egui::TextEdit::singleline(&mut draft.symbol).desired_width(110.0));
        });
        rule(ui);
        // The zone the app runs on now; an edit applies once saved.
        row(ui, None, "Time zone", &format!("In use: {}", zone_text(snap.config.timezone_offset_mins)), |ui| {
            ui.add(egui::DragValue::new(&mut draft.timezone_offset_mins).range(-720..=840).suffix(" min"));
        });
        rule(ui);
        row(ui, None, "Sounds", "Windows chimes on wins and alarms", |ui| {
            widgets::switch(ui, &mut draft.sound_enabled).on_hover_text("Sounds on or off");
            if outlined(ui, "Alarm", theme::TEXT_SECONDARY, theme::BORDER_POPOVER).on_hover_text("Play the alarm").clicked() {
                sound::play(SoundKind::ScalpWarn, true);
            }
            if outlined(ui, "Win", theme::TEXT_SECONDARY, theme::BORDER_POPOVER).on_hover_text("Play the win chime").clicked() {
                sound::play(SoundKind::WinClose, true);
            }
        });
        rule(ui);
        row(ui, None, "Auto-BE", "Stop to entry near target", |ui| {
            widgets::switch(ui, &mut draft.auto_be.default_on).on_hover_text("Default new orders to Auto-BE on");
            ui.add(egui::DragValue::new(&mut draft.auto_be.min_move).range(0.0..=5.0).speed(0.05).prefix("$").max_decimals(2))
                .on_hover_text("Minimum gold price move ($) before Auto-BE can fire");
            ui.add(egui::DragValue::new(&mut draft.auto_be.trigger_pct).range(35.0..=95.0).speed(1.0).suffix("%").max_decimals(0))
                .on_hover_text("Percent of take-profit distance that triggers Auto-BE");
        });
        // Save is gold while the shared draft (Settings and the Guard's rules) holds edits, and
        // dashed and grey otherwise; only its colour changes.
        let w = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(w, 26.0), Layout::right_to_left(Align::Center), |ui| {
            if changed {
                if outlined(ui, "Save settings", theme::GOLD, theme::GOLD).clicked() {
                    saved = engine.save_new_config(draft.clone()).is_ok();
                }
            } else {
                let resp = ui.add(egui::Button::new(RichText::new("Save settings").size(theme::FONT_SMALL).color(theme::TEXT_MUTED)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE));
                let r = resp.rect.shrink(0.5);
                let points = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                draw::dashed_polyline(ui.painter(), &points, 4.0, 3.0, Stroke::new(1.0_f32, theme::BORDER_POPOVER));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (text, color) = if changed { ("Unsaved changes", theme::GOLD) } else { ("No unsaved changes", theme::TEXT_MUTED) };
                ui.label(RichText::new(text).size(SMALLER).color(color));
            });
        });
    });
    if saved {
        shared.saved();
    }
    over
}

fn services(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) -> f32 {
    list_card(ui, Part::Middle, |ui| {
        group(ui, "METATRADER 5");
        let dot = match service_state(&snap.service_status) {
            ServiceState::Ready => theme::UP,
            ServiceState::Checking => theme::TEXT_MUTED,
            ServiceState::Attention => theme::WARNING,
        };
        // The bridge's message in full, as before: it can be a two-line instruction.
        row(ui, Some(dot), "Tick and calendar services", &snap.service_status, |ui| {
            if outlined(ui, VERIFY_LABEL, theme::TEXT_SECONDARY, theme::BORDER_POPOVER).on_hover_text("Install or verify the MT5 services (1 ms ticks and the calendar)").clicked() {
                if let Err(e) = engine.trigger_install_services() {
                    engine.set_notice(e, true);
                }
            }
        });
    })
}

fn mcp(ui: &mut egui::Ui, engine: &Arc<Engine>) -> f32 {
    list_card(ui, Part::Bottom, |ui| {
        group(ui, "AI CLIENTS");
        row(ui, Some(theme::NEWS_BIG), "Built-in MCP server", "Aurum.exe --mcp reads the radar, Guard, news and outlook", |ui| {
            if outlined(ui, "Copy config", theme::TEXT_SECONDARY, theme::BORDER_POPOVER).on_hover_text("Copy the MCP JSON config").clicked() {
                let exe = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.to_str().map(|s| s.replace('\\', "\\\\")))
                    .unwrap_or_else(|| "Aurum.exe".into());
                let snippet = format!("{{\n  \"mcpServers\": {{\n    \"aurum\": {{\n      \"command\": \"{exe}\",\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}");
                ui.ctx().copy_text(snippet);
                engine.set_notice("Copied Aurum MCP JSON config to clipboard.", false);
            }
        });
    })
}

/// A key cap: raised, with a heavier bottom edge.
fn keycap(ui: &mut egui::Ui, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::font_semibold(SMALLER), theme::TEXT);
    let (rect, _) = ui.allocate_exact_size(g.size() + Vec2::new(12.0, 5.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), theme::BG_RAISED);
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, theme::BORDER_POPOVER), StrokeKind::Inside);
    p.hline(rect.left() + 2.0..=rect.right() - 2.0, rect.bottom() - 1.0, Stroke::new(1.5_f32, theme::BORDER_POPOVER));
    p.galley(rect.center() - g.size() / 2.0 - Vec2::new(0.0, 0.5), g, theme::TEXT);
}

fn shortcuts(ui: &mut egui::Ui) -> f32 {
    list_card(ui, Part::Whole, |ui| {
        group(ui, "SHORTCUTS");
        for (i, (key, what)) in SHORTCUTS.iter().enumerate() {
            if i > 0 {
                rule(ui);
            }
            ui.add_space(6.0);
            let w = ui.available_width();
            ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let caps = key_caps(key);
                for (j, cap) in caps.iter().rev().enumerate() {
                    if j > 0 {
                        ui.label(RichText::new("to").size(SMALLER).color(theme::TEXT_MUTED));
                    }
                    keycap(ui, cap);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.label(RichText::new(*what).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
                });
            });
            ui.add_space(6.0);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};
    use crate::ui::test_support::Harness;
    use crate::ui::widgets;

    #[test]
    fn the_zone_in_use_is_named_plainly() {
        assert_eq!(zone_text(420), "UTC+7 (420 minutes)");
        assert_eq!(zone_text(0), "UTC+0 (0 minutes)");
        assert_eq!(zone_text(-210), "UTC\u{2212}3:30 (\u{2212}210 minutes)");
        assert_eq!(zone_text(345), "UTC+5:45 (345 minutes)");
    }

    #[test]
    fn the_services_dot_reads_the_bridge_message() {
        assert_eq!(service_state("AurumCalendar and AurumTickPush (1ms) services installed and enabled."), ServiceState::Ready);
        assert_eq!(service_state("Checking MT5 services\u{2026}"), ServiceState::Checking);
        assert_eq!(service_state("Demo mode: MetaTrader 5 services are not checked."), ServiceState::Attention);
        assert_eq!(service_state(crate::engine::RESTART_TO_INSTALL), ServiceState::Attention);
        assert_eq!(service_state("No MetaTrader 5 data folder found."), ServiceState::Attention);
        // The restart message names the button as Settings now labels it.
        assert!(crate::engine::RESTART_TO_INSTALL.contains(&format!("\"{VERIFY_LABEL}\"")));
    }

    #[test]
    fn save_lights_up_only_while_the_draft_differs() {
        let live = crate::config::AppConfig::default();
        let mut draft = ConfigDraft::new(&live);
        assert!(!draft.changed());
        draft.edit.symbol.push('x');
        assert!(draft.changed());
        draft.saved();
        assert!(!draft.changed());
    }

    #[test]
    fn a_key_range_is_two_caps() {
        assert_eq!(key_caps("1 to 7"), vec!["1", "7"]);
        assert_eq!(key_caps("Esc"), vec!["Esc"]);
        assert_eq!(key_caps("Double-click the chart"), vec!["Double-click the chart"]);
    }

    #[test]
    fn the_settings_cards_fit_their_slots_at_the_narrowest_panel() {
        let w = theme::PANEL_MIN_W - 2.0 * theme::SPACE_M;
        let engine = Engine::demo(demo::snapshot(DemoState::Normal, 1_796_817_600), demo::candle_store(1_796_817_600));
        let mut snap = engine.state.read().clone();
        // The longest services message the bridge sets (`mt5.rs`).
        snap.service_status = crate::engine::RESTART_TO_INSTALL.to_string();
        let mut state = CockpitState::default();
        let mut h = Harness::new(Vec2::new(w + 16.0, 1200.0));
        h.frame(|ui| {
            widgets::SlotRegistry::begin_frame(ui.ctx());
            let fits = [
                ("general", slot(ui, "g", Vec2::new(w, GENERAL_H), |ui| general(ui, &engine, &snap, &mut state))),
                ("services", slot(ui, "s", Vec2::new(w, SERVICES_H), |ui| services(ui, &engine, &snap))),
                ("mcp", slot(ui, "m", Vec2::new(w, MCP_H), |ui| mcp(ui, &engine))),
                ("shortcuts", slot(ui, "k", Vec2::new(w, SHORTCUTS_H), shortcuts)),
            ];
            for (name, over) in fits {
                assert!(over <= 0.0, "the {name} card runs {over} px past its slot");
            }
        });
    }
}

//! The Settings tab (design: "as today's Setup tab", restyled; it says which time zone is in use,
//! and the shortcut text says what the keys really do). Four fixed slots: general, the MT5
//! services, the MCP server, the shortcuts. Every control behaves as before.

use crate::config::ConfigDraft;
use crate::engine::{Engine, LiveSnapshot};
use crate::sound::{self, SoundKind};
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{fixed_card, slot};
use egui::{RichText, Vec2};
use std::sync::Arc;

pub const GENERAL_H: f32 = 230.0;
pub const SERVICES_H: f32 = 140.0;
pub const MCP_H: f32 = 150.0;
pub const SHORTCUTS_H: f32 = 230.0;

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

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "settings.general", Vec2::new(w, GENERAL_H), |ui| general(ui, engine, snap, state));
    slot(ui, "settings.services", Vec2::new(w, SERVICES_H), |ui| services(ui, engine, snap));
    slot(ui, "settings.mcp", Vec2::new(w, MCP_H), |ui| mcp(ui, engine));
    slot(ui, "settings.shortcuts", Vec2::new(w, SHORTCUTS_H), shortcuts);
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
}

fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY)
}

fn general(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) -> f32 {
    let shared = state.draft.get_or_insert_with(|| ConfigDraft::new(&snap.config));
    let mut saved = false;
    let over = fixed_card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let draft = &mut shared.edit;
        title(ui, "Terminal and general");
        ui.horizontal(|ui| {
            ui.label(small("Gold symbol"));
            ui.text_edit_singleline(&mut draft.symbol);
        });
        ui.horizontal(|ui| {
            ui.label(small("Time zone offset (minutes)"));
            ui.add(egui::DragValue::new(&mut draft.timezone_offset_mins).range(-720..=840));
        });
        // The zone the app runs on now; an edit applies once saved.
        ui.label(small(format!("In use: {}", zone_text(snap.config.timezone_offset_mins))).color(theme::TEXT_MUTED));
        ui.checkbox(&mut draft.sound_enabled, small("Sounds (Windows chimes)"));
        ui.checkbox(&mut draft.close_mt5_on_done, small("Close MetaTrader 5 on \"Done for today\""));
        ui.horizontal(|ui| {
            if ui.button("Save settings").clicked() {
                saved = engine.save_new_config(draft.clone()).is_ok();
            }
            if ui.button("Test win chime").clicked() {
                sound::play(SoundKind::WinClose, true);
            }
            if ui.button("Test alarm").clicked() {
                sound::play(SoundKind::ScalpWarn, true);
            }
        });
    });
    if saved {
        shared.saved();
    }
    over
}

fn services(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) -> f32 {
    fixed_card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        title(ui, "MT5 services (1 ms ticks and the calendar)");
        // In full, as before: it can be a two-line instruction.
        ui.label(small(&snap.service_status).color(theme::TEXT_MUTED));
        if ui.button("Install or verify the MT5 services").clicked() {
            if let Err(e) = engine.trigger_install_services() {
                engine.set_notice(e, true);
            }
        }
    })
}

fn mcp(ui: &mut egui::Ui, engine: &Arc<Engine>) -> f32 {
    fixed_card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        title(ui, "Built-in MCP server");
        ui.label(small(
            "Run `Aurum.exe --mcp` from an AI client to read the setup radar, the Iron Guard, the news and the outlook from Aurum's database.",
        ).color(theme::TEXT_MUTED));
        if ui.button("Copy the MCP JSON config").clicked() {
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.to_str().map(|s| s.replace('\\', "\\\\")))
                .unwrap_or_else(|| "Aurum.exe".into());
            let snippet = format!("{{\n  \"mcpServers\": {{\n    \"aurum\": {{\n      \"command\": \"{exe}\",\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}");
            ui.ctx().copy_text(snippet);
            engine.set_notice("Copied Aurum MCP JSON config to clipboard.", false);
        }
    })
}

fn shortcuts(ui: &mut egui::Ui) -> f32 {
    fixed_card(ui, |ui| {
        title(ui, "Keyboard and mouse");
        ui.spacing_mut().item_spacing.y = 4.0;
        // The key, then what it does on the same line, wrapping under it on a narrow panel.
        for (key, what) in SHORTCUTS {
            let mut job = egui::text::LayoutJob::default();
            job.append(key, 0.0, egui::TextFormat::simple(theme::font_semibold(theme::FONT_SMALL), theme::TEXT));
            job.append(&format!("  {what}"), 0.0, egui::TextFormat::simple(theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY));
            ui.label(job);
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

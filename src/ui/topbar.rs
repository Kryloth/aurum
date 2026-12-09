//! The top strip (56 px): market facts in fixed-width slots. Phase 1 moves today's items here
//! as they were; Phase 5 rebuilds the strip per the design (24h, Today, Week, Spread, ...).

use crate::discipline::GuardStateKind;
use crate::engine::{Engine, LiveSnapshot};
use crate::indicators::SessionQuality;
use crate::ui::cockpit::DeskTab;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, Layout, Pos2, RichText, Vec2};
use std::sync::Arc;

const BRAND_W: f32 = 132.0;
const PRICE_W: f32 = 230.0;
const SESSION_W: f32 = 190.0;
const GUARD_W: f32 = 210.0;

pub fn render_top_strip(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, active_tab: &mut DeskTab) {
    let h = ui.available_height();
    ui.spacing_mut().item_spacing.x = theme::SPACE_M;
    ui.horizontal(|ui| {
        slot(ui, "top.brand", Vec2::new(BRAND_W, h), |ui| brand(ui, snap.tick_live));
        slot(ui, "top.price", Vec2::new(PRICE_W, h), |ui| price(ui, engine, snap));
        slot(ui, "top.session", Vec2::new(SESSION_W, h), |ui| {
            if let Some(ref radar) = snap.radar {
                let (fg, bg) = match radar.session.quality {
                    SessionQuality::Prime => (theme::UP, theme::UP_BG),
                    SessionQuality::Normal => (theme::TEXT_SECONDARY, theme::BG_RAISED),
                    SessionQuality::Caution => (theme::WARNING, theme::WARNING_BG),
                    SessionQuality::Danger => (theme::DOWN, theme::DOWN_BG),
                };
                ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                    widgets::pill(ui, &radar.session.label, fg, bg);
                });
            }
        });
        let spacer = ui.available_width() - GUARD_W - theme::SPACE_M;
        ui.add_space(spacer.max(0.0));
        slot(ui, "top.guard", Vec2::new(GUARD_W, h), |ui| guard_chip(ui, snap, active_tab));
    });
}

fn brand(ui: &mut egui::Ui, live: bool) {
    let rect = ui.max_rect();
    let cy = rect.center().y;
    let painter = ui.painter();
    widgets::diamond(painter, Pos2::new(rect.left() + 7.0, cy), 13.0, theme::GOLD);
    painter.text(
        Pos2::new(rect.left() + 20.0, cy),
        Align2::LEFT_CENTER,
        "Aurum",
        theme::font_semibold(theme::FONT_TITLE + 2.0),
        theme::GOLD,
    );
    let dot = Pos2::new(rect.left() + 86.0, cy);
    painter.circle_filled(dot, 4.0, if live { theme::UP } else { theme::DOWN });
    let hover = egui::Rect::from_center_size(dot, Vec2::splat(12.0));
    ui.interact(hover, ui.id().with("live_dot"), egui::Sense::hover()).on_hover_text(if live {
        "MT5 live prices connected"
    } else {
        "Disconnected from MetaTrader 5"
    });
}

fn price(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) {
    ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
        if let Some(ref tick) = snap.tick {
            let spread = tick.ask - tick.bid;
            let sp_col = if spread > snap.config.discipline.max_spread_warn { theme::DOWN } else { theme::TEXT_MUTED };
            ui.vertical(|ui| {
                ui.add_space(5.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new(theme::fmt_price(tick.bid)).font(theme::font_numbers(theme::FONT_PRICE)).color(theme::TEXT));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let small = theme::font_numbers(theme::FONT_SMALL);
                    ui.label(RichText::new(format!("Ask {}", theme::fmt_price(tick.ask))).font(small.clone()).color(theme::TEXT_SECONDARY));
                    ui.label(RichText::new(format!("· Spread {spread:.2}")).font(small).color(sp_col));
                });
            });
        } else if let Some(ref setup_msg) = snap.bootstrap_status {
            widgets::pill(ui, setup_msg, theme::GOLD, theme::GOLD_BG);
        } else {
            ui.label(RichText::new("MT5 offline").color(theme::TEXT_MUTED));
            if ui
                .add(egui::Button::new(RichText::new("Open MT5").color(theme::GOLD)))
                .on_hover_text("Launch MetaTrader 5 terminal")
                .clicked()
            {
                let _ = engine.launch_mt5_terminal();
            }
        }
    });
}

fn guard_chip(ui: &mut egui::Ui, snap: &LiveSnapshot, active_tab: &mut DeskTab) {
    let Some(ref g) = snap.guard else { return };
    let (label, fg, bg) = match g.state {
        GuardStateKind::Open => (
            match g.peak_lock_floor {
                Some(fl) => format!("GUARD · Floor +${fl:.0}"),
                None => "GUARD OPEN".into(),
            },
            theme::UP,
            theme::UP_BG,
        ),
        GuardStateKind::TargetReached => (format!("TARGET HIT (+${:.0})", g.realized_today), theme::GOLD, theme::GOLD_BG),
        GuardStateKind::Cooldown => (
            format!("COOLDOWN {}", theme::fmt_duration(g.cooldown_remaining_secs)),
            theme::WARNING,
            theme::WARNING_BG,
        ),
        GuardStateKind::Locked => ("LOCKED TODAY".into(), theme::DOWN, theme::DOWN_BG),
    };
    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
        let btn = egui::Button::new(RichText::new(label).color(fg).font(theme::font_semibold(theme::FONT_SMALL)))
            .fill(bg)
            .stroke(egui::Stroke::new(1.0_f32, fg.gamma_multiply(0.6)))
            .min_size(Vec2::new(GUARD_W, theme::CONTROL_H));
        if ui.add(btn).clicked() {
            *active_tab = DeskTab::Guard;
        }
    });
}

/// A toggle chip for the chart toolbar.
pub fn toggle_chip(ui: &mut egui::Ui, label: &str, flag: &mut bool, accent: Color32) {
    let btn = egui::Button::new(RichText::new(label).color(if *flag { accent } else { theme::TEXT_MUTED }))
        .fill(if *flag {
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 24)
        } else {
            theme::BG_CARD
        })
        .stroke(egui::Stroke::new(1.0_f32, if *flag { accent.gamma_multiply(0.6) } else { theme::BORDER }));
    if ui.add(btn).clicked() {
        *flag = !*flag;
    }
}

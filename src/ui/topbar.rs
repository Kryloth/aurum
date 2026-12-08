use crate::discipline::GuardStateKind;
use crate::engine::{LiveSnapshot, TIMEFRAMES};
use crate::indicators::SessionQuality;
use crate::ui::chart::ChartState;
use crate::ui::cockpit::DeskTab;
use crate::ui::theme;
use egui::{Color32, RichText};

pub fn render_topbar(
    ui: &mut egui::Ui,
    snap: &LiveSnapshot,
    chart: &mut ChartState,
    active_tab: &mut DeskTab,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // Brand + Live indicator (GPU vector shapes — zero missing glyph boxes)
        let live_col = if snap.tick_live { theme::GREEN } else { theme::RED };
        theme::diamond(ui, theme::GOLD, 12.0);
        ui.label(RichText::new("AURUM").color(theme::GOLD).strong().size(14.0));
        theme::dot(ui, live_col, 4.0).on_hover_text(if snap.tick_live {
            "MT5 live prices connected"
        } else {
            "Disconnected from MetaTrader 5"
        });

        // Big live price or Open MT5 button when offline
        if let Some(ref tick) = snap.tick {
            ui.label(
                RichText::new(format!("${:.2}", tick.bid))
                    .monospace()
                    .strong()
                    .color(theme::TEXT_BRIGHT)
                    .size(16.0),
            );
            let spread = tick.ask - tick.bid;
            let sp_col = if spread > snap.config.discipline.max_spread_warn {
                theme::RED_SOFT
            } else {
                theme::TEXT_MUTED
            };
            ui.label(RichText::new(format!("Sp ${spread:.2}")).monospace().size(11.0).color(sp_col));
        } else if let Some(ref setup_msg) = snap.bootstrap_status {
            theme::pill(ui, setup_msg, theme::GOLD, theme::AMBER_BG);
        } else {
            ui.label(RichText::new("MT5 Offline").size(11.5).color(theme::TEXT_MUTED));
            if ui
                .add(
                    egui::Button::new(RichText::new("Open MT5").size(10.5).color(theme::GOLD))
                        .fill(theme::BG_ELEVATED),
                )
                .on_hover_text("Launch MetaTrader 5 terminal")
                .clicked()
            {
                crate::mt5::launch_mt5_terminal();
            }
        }

        ui.separator();

        // Session Quality Pill
        if let Some(ref radar) = snap.radar {
            let (fg, bg) = match radar.session.quality {
                SessionQuality::Prime => (theme::GREEN_SOFT, theme::GREEN_BG),
                SessionQuality::Normal => (theme::SKY, Color32::from_rgb(14, 34, 52)),
                SessionQuality::Caution => (theme::AMBER, theme::AMBER_BG),
                SessionQuality::Danger => (theme::RED_SOFT, theme::RED_BG),
            };
            theme::pill(ui, &radar.session.label, fg, bg);
        }

        // Account HUD
        if let Some(acct) = snap.desk.as_ref().and_then(|d| d.account.as_ref()) {
            ui.separator();
            ui.label(RichText::new("Bal").size(10.5).color(theme::TEXT_MUTED));
            ui.label(
                RichText::new(theme::fmt_money(acct.balance))
                    .monospace()
                    .strong()
                    .color(theme::TEXT_BRIGHT)
                    .size(12.0),
            );

            ui.label(RichText::new("Eq").size(10.5).color(theme::TEXT_MUTED));
            let eq_col = if acct.equity < acct.balance {
                theme::RED_SOFT
            } else if acct.equity > acct.balance {
                theme::GREEN_SOFT
            } else {
                theme::TEXT_BRIGHT
            };
            ui.label(
                RichText::new(theme::fmt_money(acct.equity))
                    .monospace()
                    .strong()
                    .color(eq_col)
                    .size(12.0),
            );

            ui.label(RichText::new("Today").size(10.5).color(theme::TEXT_MUTED));
            let td_col = if acct.realized_today > 0.0 {
                theme::GREEN_SOFT
            } else if acct.realized_today < 0.0 {
                theme::RED_SOFT
            } else {
                theme::TEXT_BODY
            };
            ui.label(
                RichText::new(theme::fmt_signed(acct.realized_today))
                    .monospace()
                    .strong()
                    .color(td_col)
                    .size(12.0),
            );
        }

        // Iron Guard Status Pill (clickable -> opens Guard tab)
        if let Some(ref g) = snap.guard {
            ui.separator();
            let (label, fg, bg) = match g.state {
                GuardStateKind::Open => (
                    if let Some(fl) = g.peak_lock_floor {
                        format!("GUARD · Floor +${fl:.0}")
                    } else {
                        "GUARD OPEN".into()
                    },
                    theme::GREEN_SOFT,
                    theme::GREEN_BG,
                ),
                GuardStateKind::TargetReached => (
                    format!("TARGET HIT (+${:.0})", g.realized_today),
                    theme::GOLD,
                    theme::AMBER_BG,
                ),
                GuardStateKind::Cooldown => (
                    format!("COOLDOWN {}", theme::fmt_duration(g.cooldown_remaining_secs)),
                    theme::AMBER,
                    theme::AMBER_BG,
                ),
                GuardStateKind::Locked => ("LOCKED TODAY".into(), theme::RED_SOFT, theme::RED_BG),
            };
            let btn = egui::Button::new(RichText::new(label).color(fg).strong().size(11.0))
                .fill(bg)
                .stroke(egui::Stroke::new(1.0_f32, fg.gamma_multiply(0.6)));
            if ui.add(btn).clicked() {
                *active_tab = DeskTab::Guard;
            }
        }

        // Right-aligned Timeframe & Overlay controls
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for &tf in TIMEFRAMES.iter().rev() {
                let selected = chart.tf == tf;
                let lbl = match tf {
                    "M1" => "1m",
                    "M5" => "5m",
                    "M15" => "15m",
                    "M30" => "30m",
                    "H1" => "1h",
                    "H4" => "4h",
                    _ => "1D",
                };
                let btn = egui::Button::new(
                    RichText::new(lbl)
                        .size(11.0)
                        .strong()
                        .color(if selected { Color32::BLACK } else { theme::TEXT_BODY }),
                )
                .fill(if selected { theme::GOLD } else { theme::BG_ELEVATED });
                if ui.add(btn).clicked() {
                    chart.tf = tf.to_string();
                }
            }

            ui.separator();

            toggle_chip(ui, "News", &mut chart.overlays.show_news, theme::RED_SOFT);
            toggle_chip(ui, "Sess", &mut chart.overlays.show_sessions, theme::GOLD);
            toggle_chip(ui, "Lvl", &mut chart.overlays.show_levels, theme::GREEN_SOFT);
            toggle_chip(ui, "VWAP", &mut chart.overlays.show_vwap, theme::VIOLET);
            toggle_chip(ui, "15m", &mut chart.overlays.show_m15_ema, theme::AMBER);
            toggle_chip(ui, "EMA", &mut chart.overlays.show_ema, theme::SKY);
        });
    });
}

fn toggle_chip(ui: &mut egui::Ui, label: &str, flag: &mut bool, accent: Color32) {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(10.5)
            .color(if *flag { accent } else { theme::TEXT_MUTED }),
    )
    .fill(if *flag {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 24)
    } else {
        theme::BG_CARD
    })
    .stroke(egui::Stroke::new(
        1.0_f32,
        if *flag {
            accent.gamma_multiply(0.6)
        } else {
            theme::BORDER
        },
    ));
    if ui.add(btn).clicked() {
        *flag = !*flag;
    }
}

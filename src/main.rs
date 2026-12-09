#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analytics;
mod config;
mod db;
mod demo;
mod discipline;
mod engine;
mod indicators;
mod mcp;
mod mt5;
mod news;
mod sound;
mod ui;

use eframe::egui;
use engine::Engine;
use std::sync::Arc;
use std::time::Duration;
use ui::chart::ChartState;
use ui::cockpit::CockpitState;

struct AurumApp {
    engine: Arc<Engine>,
    chart: ChartState,
    cockpit: CockpitState,
    dump_frame_path: Option<String>,
    frame_count: u32,
    screenshot_requested: bool,
}

impl AurumApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        engine: Arc<Engine>,
        dump_frame_path: Option<String>,
        initial_tab: ui::cockpit::DeskTab,
    ) -> Self {
        ui::fonts::install(&cc.egui_ctx);
        ui::theme::apply_theme(&cc.egui_ctx);
        let mut cockpit = CockpitState::default();
        cockpit.tab = initial_tab;
        Self {
            engine,
            chart: ChartState::default(),
            cockpit,
            dump_frame_path,
            frame_count: 0,
            screenshot_requested: false,
        }
    }
}

impl eframe::App for AurumApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.saturating_add(1);
        if let Some(ref out_path) = self.dump_frame_path {
            if !self.screenshot_requested && self.frame_count >= 12 {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = captured {
                let [w, h] = img.size;
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                ppm.reserve(w * h * 3);
                for px in &img.pixels {
                    ppm.push(px.r());
                    ppm.push(px.g());
                    ppm.push(px.b());
                }
                let _ = std::fs::write(out_path, ppm);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        // Keep live ticks, timers, and countdowns smooth (~20Hz idle, instant on mouse/drag)
        ctx.request_repaint_after(Duration::from_millis(50));

        let snap = self.engine.state.read().clone();

        // Global keyboard shortcuts when no text input has focus
        if !ctx.wants_keyboard_input() {
            ctx.input(|i| {
                if i.key_pressed(egui::Key::Escape) {
                    self.cockpit.ticket_armed = false;
                    self.cockpit.close_unlocked = false;
                }
                if i.key_pressed(egui::Key::R) {
                    self.chart.right_offset_bars = 10.0;
                    self.chart.bar_px = 9.0;
                }
                let tf_keys = [
                    (egui::Key::Num1, "M1"),
                    (egui::Key::Num2, "M5"),
                    (egui::Key::Num3, "M15"),
                    (egui::Key::Num4, "M30"),
                    (egui::Key::Num5, "H1"),
                    (egui::Key::Num6, "H4"),
                    (egui::Key::Num7, "D1"),
                ];
                for (k, tf) in tf_keys {
                    if i.key_pressed(k) {
                        self.chart.tf = tf.to_string();
                    }
                }
            });
        }

        egui::TopBottomPanel::top("aurum_topbar")
            .frame(
                egui::Frame::new()
                    .fill(ui::theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, ui::theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                ui::topbar::render_topbar(ui, &snap, &mut self.chart, &mut self.cockpit.tab);
            });

        egui::SidePanel::right("aurum_cockpit")
            .resizable(true)
            .default_width(420.0)
            .min_width(360.0)
            .max_width(540.0)
            .frame(
                egui::Frame::new()
                    .fill(ui::theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, ui::theme::BORDER))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                ui::cockpit::render_cockpit(ui, ctx, &self.engine, &snap, &mut self.cockpit);
            });

        let preview = if self.cockpit.ticket_armed {
            Some(ui::chart::OrderPreview {
                side_buy: self.cockpit.side_buy,
                lots: self.cockpit.lots_str.trim().parse::<f64>().unwrap_or(0.05),
                tp_pts: if self.cockpit.use_tp {
                    self.cockpit.tp_str.trim().parse::<f64>().ok()
                } else {
                    None
                },
                sl_pts: if self.cockpit.use_sl {
                    self.cockpit.sl_str.trim().parse::<f64>().ok()
                } else {
                    None
                },
            })
        } else {
            None
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(ui::theme::BG_BASE).inner_margin(0))
            .show(ctx, |ui| {
                ui::chart::render_chart(ui, &mut self.chart, &snap, preview.as_ref());
            });
    }
}

fn load_window_icon() -> egui::IconData {
    let rgba = include_bytes!("../icons/icon_32.rgba").to_vec();
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        mcp::run_stdio_mcp();
        return Ok(());
    }

    let dump_frame_path = args
        .windows(2)
        .find(|w| w[0] == "--dump-frame")
        .map(|w| w[1].clone());
    let initial_tab = args
        .windows(2)
        .find(|w| w[0] == "--tab")
        .map(|w| match w[1].to_lowercase().as_str() {
            "guard" => ui::cockpit::DeskTab::Guard,
            "history" => ui::cockpit::DeskTab::History,
            "news" => ui::cockpit::DeskTab::News,
            "settings" => ui::cockpit::DeskTab::Settings,
            _ => ui::cockpit::DeskTab::Trade,
        })
        .unwrap_or(ui::cockpit::DeskTab::Trade);

    let engine = Engine::start();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Aurum — Gold Trading Desk")
            .with_icon(Arc::new(load_window_icon()))
            .with_inner_size([1520.0, 920.0])
            .with_min_inner_size([1100.0, 680.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Aurum — Gold Trading Desk",
        options,
        Box::new(move |cc| Ok(Box::new(AurumApp::new(cc, engine, dump_frame_path, initial_tab)))),
    )
}

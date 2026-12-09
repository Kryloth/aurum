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

use demo::DemoState;
use eframe::egui;
use engine::Engine;
use std::sync::Arc;
use std::time::Duration;
use ui::cockpit::DeskTab;
use ui::shell::{OpenAtStart, Shell};

/// Command-line flags.
#[derive(Debug, Default, PartialEq)]
struct Args {
    /// `--mcp`: run the stdio MCP server instead of the window.
    mcp: bool,
    /// `--demo` (or any `--demo-*` flag): the generated sample, no MetaTrader 5.
    demo: Option<DemoState>,
    /// `--demo-open <popover-id>|desk|ticket`.
    demo_open: Option<OpenAtStart>,
    /// `--dump-frame <file.ppm>`: write a screenshot after 12 frames and exit.
    dump_frame: Option<String>,
    /// `--tab trade|history|guard|market|news|settings`.
    tab: Option<DeskTab>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter().skip(1);
    // A value that looks like a flag means the real value is missing.
    let value = |flag: &str, it: &mut dyn Iterator<Item = &String>| match it.next() {
        Some(v) if !v.starts_with("--") => Ok(v.clone()),
        _ => Err(format!("{flag} needs a value")),
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--mcp" => out.mcp = true,
            "--demo" => out.demo = out.demo.or(Some(DemoState::Normal)),
            "--demo-state" => {
                let v = value(arg, &mut it)?;
                out.demo = Some(DemoState::parse(&v).ok_or_else(|| format!("--demo-state {v}: use normal, cooldown or locked"))?);
            }
            "--demo-open" => {
                let v = value(arg, &mut it)?;
                out.demo_open = Some(OpenAtStart::parse(&v).ok_or_else(|| format!("--demo-open {v}: nothing opens by that name"))?);
                out.demo = out.demo.or(Some(DemoState::Normal));
            }
            "--dump-frame" => out.dump_frame = Some(value(arg, &mut it)?),
            "--tab" => {
                let v = value(arg, &mut it)?;
                out.tab = Some(DeskTab::from_id(&v).ok_or_else(|| format!("--tab {v}: unknown tab"))?);
            }
            // Stop on anything unknown: falling through would start the live engine.
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(out)
}

struct AurumApp {
    engine: Arc<Engine>,
    shell: Shell,
    dump_frame_path: Option<String>,
    frame_count: u32,
    screenshot_requested: bool,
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
        self.shell.show(ctx, &self.engine);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shell.flush_ui_state(&self.engine);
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
    let args = match parse_args(&std::env::args().collect::<Vec<_>>()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Aurum: {e}");
            std::process::exit(2);
        }
    };
    if args.mcp {
        mcp::run_stdio_mcp();
        return Ok(());
    }

    let (engine, mut ui_state) = match args.demo {
        Some(state) => {
            let now = chrono::Utc::now().timestamp();
            (Engine::demo(demo::snapshot(state, now)), config::UiState::default())
        }
        None => (Engine::start(), config::load_ui_state()),
    };
    if let Some(tab) = args.tab {
        ui_state.tab = tab.id().into();
    }
    let shell = Shell::new(ui_state, args.demo_open);
    let title = if engine.is_demo() { "Aurum — Gold Trading Desk (demo)" } else { "Aurum — Gold Trading Desk" };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_icon(Arc::new(load_window_icon()))
        .with_inner_size([1520.0, 920.0])
        .with_min_inner_size([1100.0, 680.0]);
    if args.dump_frame.is_some() {
        // A screenshot run must not flash a window at whoever is using the PC: open it far
        // outside the desktop, out of the taskbar and without taking focus.
        viewport = viewport.with_position([-20_000.0, -20_000.0]).with_taskbar(false).with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        // A saved window position would override the off-screen one; screenshot runs neither
        // read nor write it.
        persist_window: args.dump_frame.is_none(),
        ..Default::default()
    };

    let dump_frame_path = args.dump_frame;
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            ui::fonts::install(&cc.egui_ctx);
            ui::theme::apply_theme(&cc.egui_ctx);
            Ok(Box::new(AurumApp {
                engine,
                shell,
                dump_frame_path,
                frame_count: 0,
                screenshot_requested: false,
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        let v: Vec<String> = std::iter::once("Aurum.exe").chain(args.iter().copied()).map(String::from).collect();
        parse_args(&v)
    }

    #[test]
    fn demo_flags_parse_and_any_demo_flag_means_demo() {
        assert_eq!(parse(&[]).unwrap(), Args::default());
        assert_eq!(parse(&["--demo"]).unwrap().demo, Some(DemoState::Normal));
        let a = parse(&["--demo", "--demo-state", "locked", "--tab", "guard", "--dump-frame", "x.ppm"]).unwrap();
        assert_eq!((a.demo, a.tab, a.dump_frame.as_deref()), (Some(DemoState::Locked), Some(DeskTab::Guard), Some("x.ppm")));
        // A --demo-* flag without --demo still never starts the live engine.
        assert_eq!(parse(&["--demo-state", "cooldown"]).unwrap().demo, Some(DemoState::Cooldown));
        assert_eq!(parse(&["--demo-open", "desk"]).unwrap().demo, Some(DemoState::Normal));
        assert_eq!(parse(&["--demo-open", "equity"]).unwrap().demo_open, Some(OpenAtStart::Popover("equity".into())));
        assert!(parse(&["--demo-state", "panic"]).is_err());
        assert!(parse(&["--tab", "nowhere"]).is_err());
        assert!(parse(&["--dump-frame"]).is_err());
    }

    /// A mistyped flag must stop the program, never fall through to the live engine: a screenshot
    /// run opens off-screen, so a live app started by accident would go unseen.
    #[test]
    fn unknown_or_malformed_flags_are_refused() {
        assert!(parse(&["--demo-state=locked", "--dump-frame", "x.ppm"]).is_err());
        assert!(parse(&["--demo_state", "locked"]).is_err());
        assert!(parse(&["--dump-frame", "--demo"]).is_err());
        assert!(parse(&["--demo-open", "nowhere"]).is_err());
        assert!(parse(&["stray"]).is_err());
    }
}

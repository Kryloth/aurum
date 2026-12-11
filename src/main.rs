#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analytics;
mod calendar;
mod candles;
mod config;
mod db;
mod demo;
mod digest;
mod discipline;
mod engine;
mod explain;
mod indicators;
mod market;
mod mcp;
mod model;
mod mt5;
mod news;
mod order_math;
mod outlook;
mod reactions;
mod sessions;
mod sound;
mod ui;

use demo::DemoState;
use eframe::egui;
use engine::Engine;
use std::sync::Arc;
use std::time::Duration;
use ui::cockpit::DeskTab;
use ui::shell::{OpenAtStart, Shell};

/// The smallest window Aurum allows (inner size, points).
const MIN_WINDOW: [f32; 2] = [1100.0, 680.0];

/// Command-line flags.
#[derive(Debug, Default, PartialEq)]
struct Args {
    /// `--mcp`: run the stdio MCP server instead of the window.
    mcp: bool,
    /// `--demo` (or any `--demo-*` flag): the generated sample, no MetaTrader 5.
    demo: Option<DemoState>,
    /// `--demo-open <popover-id>|desk|desk-full|ticket`.
    demo_open: Option<OpenAtStart>,
    /// `--dump-frame <file.ppm>`: write a screenshot after 12 frames and exit.
    dump_frame: Option<String>,
    /// `--tab trade|history|guard|market|news|settings`.
    tab: Option<DeskTab>,
    /// `--tf 1m|5m|15m|30m|1h|4h|1D` (or `M1` .. `D1`): the chart timeframe.
    tf: Option<String>,
    /// `--demo-chart spacing=12,offset=-300,price=3760:3790,pointer=600:400`: a zoomed, panned
    /// or manual-price view and a pointer position, for screenshots.
    demo_chart: Option<DemoChart>,
    /// `--demo-window 1100x680`: the window's inner size for a screenshot (at least the minimum,
    /// 1100 x 680).
    demo_window: Option<(f32, f32)>,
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
            "--tf" => {
                let v = value(arg, &mut it)?;
                let tf = ui::chart::TIMEFRAME_LABELS.iter().find(|(id, label)| *id == v || *label == v);
                out.tf = Some(tf.ok_or_else(|| format!("--tf {v}: use 1m, 5m, 15m, 30m, 1h, 4h or 1D"))?.0.to_string());
            }
            "--demo-chart" => {
                let v = value(arg, &mut it)?;
                out.demo_chart = Some(DemoChart::parse(&v).map_err(|e| format!("--demo-chart {v}: {e}"))?);
                out.demo = out.demo.or(Some(DemoState::Normal));
            }
            "--demo-window" => {
                let v = value(arg, &mut it)?;
                let size = v.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                let (w, h) = size.ok_or_else(|| format!("--demo-window {v}: use WIDTHxHEIGHT"))?;
                if w < MIN_WINDOW[0] || h < MIN_WINDOW[1] {
                    return Err(format!("--demo-window {v}: the window is at least {}x{}", MIN_WINDOW[0], MIN_WINDOW[1]));
                }
                out.demo_window = Some((w, h));
                out.demo = out.demo.or(Some(DemoState::Normal));
            }
            // Stop on anything unknown: falling through would start the live engine.
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(out)
}

/// The chart view `--demo-chart` asks for; a key left out keeps its default (spacing 6 px,
/// offset 8 bars, price auto, no pointer).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct DemoChart {
    /// Bar spacing in px.
    spacing: Option<f32>,
    /// Right offset in bars (negative: scrolled into history).
    offset: Option<f32>,
    /// A manual price range `lo:hi`.
    price: Option<(f64, f64)>,
    /// Pointer position `x:y` in window points (the crosshair and HUD follow it).
    pointer: Option<(f32, f32)>,
    /// `focus=order` selects the first open position, `focus=closed` the newest closed trade.
    focus: Option<DemoFocus>,
    /// `span=today|week|yesterday` shades that span.
    span: Option<DemoSpan>,
    /// `release=past|next` opens the newest big release whose hour is over, or the next big
    /// one ahead, with the releases due with it, in the release desk.
    release: Option<DemoRelease>,
    /// `expand=<row>` opens that desk row (0 is the first).
    expand: Option<usize>,
    /// `news=off` turns the News toggle off.
    news: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DemoRelease {
    Past,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DemoFocus {
    Order,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DemoSpan {
    Today,
    Week,
    Yesterday,
}

impl DemoChart {
    fn parse(s: &str) -> Result<Self, String> {
        let num = |v: &str| v.parse::<f64>().map_err(|_| format!("{v} is not a number"));
        let pair = |v: &str| -> Result<(f64, f64), String> {
            let (a, b) = v.split_once(':').ok_or_else(|| format!("{v}: use a:b"))?;
            Ok((num(a)?, num(b)?))
        };
        let mut out = Self::default();
        for part in s.split(',') {
            let (key, v) = part.split_once('=').ok_or_else(|| format!("{part}: use key=value"))?;
            match key {
                "spacing" => out.spacing = Some(num(v)? as f32),
                "offset" => out.offset = Some(num(v)? as f32),
                "price" => {
                    let (lo, hi) = pair(v)?;
                    if lo >= hi {
                        return Err("price needs lo:hi with lo below hi".into());
                    }
                    out.price = Some((lo, hi));
                }
                "pointer" => out.pointer = Some(pair(v).map(|(x, y)| (x as f32, y as f32))?),
                "focus" => {
                    out.focus = Some(match v {
                        "order" => DemoFocus::Order,
                        "closed" => DemoFocus::Closed,
                        _ => return Err(format!("focus={v}: use order or closed")),
                    })
                }
                "span" => {
                    out.span = Some(match v {
                        "today" => DemoSpan::Today,
                        "week" => DemoSpan::Week,
                        "yesterday" => DemoSpan::Yesterday,
                        _ => return Err(format!("span={v}: use today, week or yesterday")),
                    })
                }
                "release" => {
                    out.release = Some(match v {
                        "past" => DemoRelease::Past,
                        "next" => DemoRelease::Next,
                        _ => return Err(format!("release={v}: use past or next")),
                    })
                }
                "expand" => out.expand = Some(v.parse().map_err(|_| format!("expand={v}: use a row number"))?),
                "news" => {
                    out.news = Some(match v {
                        "on" => true,
                        "off" => false,
                        _ => return Err(format!("news={v}: use on or off")),
                    })
                }
                other => return Err(format!("unknown key {other}")),
            }
        }
        Ok(out)
    }
}

struct AurumApp {
    engine: Arc<Engine>,
    shell: Shell,
    dump_frame_path: Option<String>,
    /// `--demo-chart pointer=x:y`: the pointer is held there on every frame.
    demo_pointer: Option<egui::Pos2>,
    frame_count: u32,
    screenshot_requested: bool,
}

impl eframe::App for AurumApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(p) = self.demo_pointer {
            raw_input.events.push(egui::Event::PointerMoved(p));
        }
    }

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

    /// Demo runs keep nothing between runs (panel sizes, scroll positions), so every screenshot
    /// starts from the same layout.
    fn persist_egui_memory(&self) -> bool {
        !self.engine.is_demo()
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
            (demo::engine(state, now), config::UiState::default())
        }
        None => (Engine::start(), config::load_ui_state()),
    };
    if let Some(tab) = args.tab {
        ui_state.tab = tab.id().into();
    }
    if let Some(tf) = &args.tf {
        ui_state.timeframe = tf.clone();
    }
    let mut shell = Shell::new(ui_state, args.demo_open);
    if let Some(view) = args.demo_chart {
        let candles = engine.select_timeframe(&shell.chart.tf);
        if view.spacing.is_some() || view.offset.is_some() || view.price.is_some() {
            let time = ui::chart::scale::TimeScale {
                bar_spacing: view.spacing.unwrap_or(6.0),
                right_offset: view.offset.unwrap_or(ui::chart::scale::LATEST_RIGHT_OFFSET),
            };
            let price = match view.price {
                Some((lo, hi)) => ui::chart::scale::PriceScale::Manual { lo, hi },
                None => ui::chart::scale::PriceScale::Auto,
            };
            shell.chart.set_view(time, price, &candles);
        }
        let snap = engine.state.read().clone();
        shell.chart.focus = match view.focus {
            Some(DemoFocus::Order) => snap.desk.as_ref().and_then(|d| d.positions.first()).map(|p| ui::chart::ChartFocus::Order(p.ticket)),
            Some(DemoFocus::Closed) => snap.history_trades.first().map(|c| ui::chart::ChartFocus::Closed(c.position)),
            None => None,
        };
        let (now, tz) = (chrono::Utc::now().timestamp(), snap.config.timezone_offset_mins);
        let big = |e: &&calendar::NewsEvent| e.event.importance >= 3;
        let pick = match view.release {
            Some(DemoRelease::Past) => snap.news.events().iter().rev().filter(big).find(|e| e.event.time_utc <= now - 3600),
            Some(DemoRelease::Next) => snap.news.events().iter().filter(big).find(|e| e.event.time_utc > now),
            None => None,
        };
        if let Some(e) = pick {
            shell.open_releases(snap.news.bundle(e.event.value_id));
            if let Some(row) = view.expand {
                let shown = ui::release_desk::loaded(&snap.news, &shell.chart.releases);
                if let Some(e) = shown.get(row) {
                    shell.desk.expanded.insert(e.event.value_id);
                }
            }
        }
        if let Some(on) = view.news {
            shell.chart.overlays.show_news = on;
        }
        shell.chart.span = view.span.map(|s| match s {
            DemoSpan::Today => ui::chart::ChartSpan::today(now, tz),
            DemoSpan::Week => ui::chart::ChartSpan::this_week(now, tz),
            DemoSpan::Yesterday => ui::chart::ChartSpan::yesterday(now, tz),
        });
    }
    let demo_pointer = args.demo_chart.and_then(|v| v.pointer).map(|(x, y)| egui::pos2(x, y));
    let title = if engine.is_demo() { "Aurum — Gold Trading Desk (demo)" } else { "Aurum — Gold Trading Desk" };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_icon(Arc::new(load_window_icon()))
        .with_inner_size(args.demo_window.map_or([1520.0, 920.0], |(w, h)| [w, h]))
        .with_min_inner_size(MIN_WINDOW);
    if args.dump_frame.is_some() {
        // A screenshot run must not flash a window at whoever is using the PC: open it far
        // outside the desktop, out of the taskbar and without taking focus.
        viewport = viewport.with_position([-20_000.0, -20_000.0]).with_taskbar(false).with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        // A saved window position and size would override the off-screen place and
        // `--demo-window`; screenshot runs neither write them (`persist_window`) nor read them:
        // eframe reads the saved window whatever `persist_window` says, so they keep their state
        // in a file of their own, which never holds a window.
        persist_window: args.dump_frame.is_none(),
        persistence_path: args.dump_frame.is_some().then(|| std::env::temp_dir().join("aurum-screenshot-state.ron")),
        ..Default::default()
    };

    let dump_frame_path = args.dump_frame;
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            if engine.is_demo() {
                // Forget what an earlier demo run left in eframe's storage.
                cc.egui_ctx.memory_mut(|m| *m = egui::Memory::default());
            }
            ui::fonts::install(&cc.egui_ctx);
            ui::theme::apply_theme(&cc.egui_ctx);
            Ok(Box::new(AurumApp {
                engine,
                shell,
                dump_frame_path,
                demo_pointer,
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
        assert!(parse(&["--tf", "2m"]).is_err());
        assert!(parse(&["--demo-chart", "zoom=3"]).is_err());
        assert!(parse(&["--demo-chart", "price=3790:3760"]).is_err());
        assert!(parse(&["--demo-chart", "spacing=wide"]).is_err());
    }

    #[test]
    fn chart_screenshot_flags_parse_and_mean_demo() {
        assert_eq!(parse(&["--tf", "15m"]).unwrap().tf.as_deref(), Some("M15"));
        assert_eq!(parse(&["--tf", "D1"]).unwrap().tf.as_deref(), Some("D1"));
        let a = parse(&["--demo-chart", "spacing=12,offset=-300,price=3760:3790.5,pointer=600:400"]).unwrap();
        assert_eq!(a.demo, Some(DemoState::Normal));
        assert_eq!(
            a.demo_chart,
            Some(DemoChart {
                spacing: Some(12.0),
                offset: Some(-300.0),
                price: Some((3760.0, 3790.5)),
                pointer: Some((600.0, 400.0)),
                focus: None,
                span: None,
                release: None,
                expand: None,
                news: None,
            })
        );
        let a = parse(&["--demo-chart", "focus=closed,span=week"]).unwrap().demo_chart.unwrap();
        assert_eq!((a.focus, a.span), (Some(DemoFocus::Closed), Some(DemoSpan::Week)));
        assert!(parse(&["--demo-chart", "focus=everything"]).is_err());
        assert!(parse(&["--demo-chart", "span=month"]).is_err());
        let a = parse(&["--demo-chart", "release=past,expand=1"]).unwrap().demo_chart.unwrap();
        assert_eq!((a.release, a.expand), (Some(DemoRelease::Past), Some(1)));
        assert!(parse(&["--demo-chart", "release=soon"]).is_err());
        assert!(parse(&["--demo-chart", "expand=first"]).is_err());
        assert_eq!(parse(&["--demo-chart", "news=off"]).unwrap().demo_chart.unwrap().news, Some(false));
        assert!(parse(&["--demo-chart", "news=hidden"]).is_err());
        // The window size: at least the minimum; it means demo too.
        let a = parse(&["--demo-window", "1100x680"]).unwrap();
        assert_eq!((a.demo_window, a.demo), (Some((1100.0, 680.0)), Some(DemoState::Normal)));
        assert!(parse(&["--demo-window", "900x680"]).is_err());
        assert!(parse(&["--demo-window", "wide"]).is_err());
    }
}

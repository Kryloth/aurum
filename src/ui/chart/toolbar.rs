//! The chart toolbar (B1.12, B1.13, design "Chart column"): "Each candle =" timeframes, the EMA
//! menu with the 15m trend pill, overlay toggles, the legend toggle and "Go to latest"; and the
//! legend strip under it (B1.14).

use super::{tf_label, ChartState, TIMEFRAME_LABELS};
use crate::candles::{live_bar, tf_seconds, LiveBar};
use crate::model::Candle;
use crate::engine::LiveSnapshot;
use crate::indicators::ema_series;
use crate::model::Tick;
use crate::ui::theme;
use crate::ui::topbar::toggle_chip;
use crate::ui::widgets;
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// Pop-over ids the chart opens (for `--demo-open`).
pub const CHART_POPOVERS: [&str; 1] = ["ema"];

/// Tooltip words for each timeframe button (B1.13).
const TIMEFRAME_WORDS: [&str; 7] = ["1 minute", "5 minutes", "15 minutes", "30 minutes", "1 hour", "4 hours", "1 day"];
/// The EMA button keeps one width whatever the trend pill says.
const EMA_BUTTON: Vec2 = Vec2::new(104.0, theme::CONTROL_H);
const EMA_MENU_W: f32 = 260.0;

/// Which way EMA 20 points against EMA 50 (B1.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    Up,
    Down,
    Flat,
}

impl Trend {
    /// Flat when the two are within a cent; up when EMA 20 is above EMA 50.
    pub fn of(ema20: f64, ema50: f64) -> Self {
        if (ema20 - ema50).abs() < 0.01 {
            Self::Flat
        } else if ema20 > ema50 {
            Self::Up
        } else {
            Self::Down
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Flat => "Flat",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Up => theme::UP,
            Self::Down => theme::DOWN,
            Self::Flat => theme::TEXT_MUTED,
        }
    }
}

/// EMA 20 and 50 at the newest bar (live bid applied) and their direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmaRead {
    pub ema20: f64,
    pub ema50: f64,
    pub trend: Trend,
}

fn ema_read(bars: &[Candle], bar_secs: i64, tick: Option<&Tick>) -> Option<EmaRead> {
    let mut closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    match tick.and_then(|t| live_bar(bars, bar_secs, t.time_utc, t.bid)) {
        Some(LiveBar::Update(c)) => *closes.last_mut()? = c.close,
        Some(LiveBar::Append(c)) => closes.push(c.close),
        None => {}
    }
    let (ema20, ema50) = (*ema_series(&closes, 20).last()?, *ema_series(&closes, 50).last()?);
    Some(EmaRead { ema20, ema50, trend: Trend::of(ema20, ema50) })
}

/// The cue line under the trend blocks on 1m and 5m when both trends point somewhere (B1.12).
pub fn ema_cue(tf: &str, m15: Trend, chart: Trend) -> Option<String> {
    Some(match (m15, chart) {
        (Trend::Up, Trend::Down) => format!("{tf} pullback inside 15m uptrend (buy-dip zone)"),
        (Trend::Down, Trend::Up) => format!("{tf} bounce inside 15m downtrend (sell-bounce zone)"),
        (Trend::Up, Trend::Up) => format!("15m and {tf} both pointing up"),
        (Trend::Down, Trend::Down) => format!("15m and {tf} both pointing down"),
        _ => return None,
    })
}

fn short_tf(tf: &str) -> bool {
    tf == "M1" || tf == "M5"
}

/// The toolbar (40 px). "Go to latest" is pinned at the right; the rest scrolls sideways when the
/// window is too narrow for it, so no control is ever cut off.
pub fn render_toolbar(ui: &mut egui::Ui, chart: &mut ChartState, snap: &LiveSnapshot) {
    const LATEST_W: f32 = 96.0;
    let rect = ui.max_rect();
    let latest_rect = Rect::from_center_size(Pos2::new(rect.right() - LATEST_W / 2.0, rect.center().y), Vec2::new(LATEST_W, theme::CONTROL_H));
    let rest = Rect::from_min_max(rect.min, Pos2::new(latest_rect.left() - theme::SPACE_S, rect.bottom()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
        egui::ScrollArea::horizontal().id_salt("chart_toolbar").auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                ui.label(RichText::new("Each candle =").color(theme::TEXT_MUTED))
                    .on_hover_text("How much time each candle on the chart covers");
                timeframes(ui, chart);
                ui.add_space(theme::SPACE_M);
                ema_button(ui, chart, snap);
                let o = &mut chart.overlays;
                toggle_chip(ui, "VWAP", &mut o.show_vwap, theme::VWAP);
                toggle_chip(ui, "Levels", &mut o.show_levels, theme::UP);
                toggle_chip(ui, "Sessions", &mut o.show_sessions, theme::GOLD);
                toggle_chip(ui, "News", &mut o.show_news, theme::NEWS_BIG);
                ui.add_space(theme::SPACE_M);
                toggle_chip(ui, "Legend", &mut o.show_legend, theme::TEXT_SECONDARY);
            });
        });
    });
    let latest = ui
        .put(latest_rect, egui::Button::new("Go to latest").fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, theme::BORDER_POPOVER)))
        .on_hover_text("Back to the newest candles (double-click the chart)");
    widgets::SlotRegistry::record(ui.ctx(), "chart.toolbar.latest", latest.rect);
    if latest.clicked() {
        chart.go_to_latest();
    }
}

/// The timeframes as one outlined control, the one in use in gold (Mulla's pick, 2026-12-11).
fn timeframes(ui: &mut egui::Ui, chart: &mut ChartState) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let font = theme::font(theme::FONT_BODY);
        let mut all = Rect::NOTHING;
        for (i, ((tf, label), words)) in TIMEFRAME_LABELS.into_iter().zip(TIMEFRAME_WORDS).enumerate() {
            let selected = chart.tf == tf;
            let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), theme::TEXT).size().x + 18.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, TIMEFRAME_H), Sense::click());
            let painter = ui.painter();
            if selected {
                painter.rect_filled(rect.shrink(1.0), CornerRadius::ZERO, theme::GOLD.gamma_multiply(0.16));
            } else if resp.hovered() {
                painter.rect_filled(rect.shrink(1.0), CornerRadius::ZERO, theme::BG_HOVER);
            }
            if i > 0 {
                painter.vline(rect.left(), rect.top()..=rect.bottom(), Stroke::new(1.0_f32, theme::BORDER));
            }
            let color = if selected { theme::GOLD } else { theme::TEXT_SECONDARY };
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font.clone(), color);
            if resp.on_hover_text(words).clicked() {
                chart.tf = tf.to_string();
            }
            all = all.union(rect);
        }
        ui.painter().rect_stroke(all, CornerRadius::same(theme::RADIUS_S), Stroke::new(1.0_f32, theme::BORDER), egui::StrokeKind::Inside);
    });
}

/// The timeframe control's height.
const TIMEFRAME_H: f32 = 24.0;

/// "EMA" with the live 15m trend pill; opens the EMA menu.
fn ema_button(ui: &mut egui::Ui, chart: &mut ChartState, snap: &LiveSnapshot) {
    let m15_tick = snap.chart.m15_synced.then_some(snap.tick.as_ref()).flatten();
    let m15 = ema_read(&snap.chart.m15, 900, m15_tick);
    let on = chart.overlays.show_ema || (chart.overlays.show_m15_ema && short_tf(&chart.tf));
    let (rect, resp) = ui.allocate_exact_size(EMA_BUTTON, Sense::click());
    let painter = ui.painter();
    // Outlined in the EMA's colour while on, dashed while off (as the other toggles).
    let fill = if resp.hovered() { theme::BG_HOVER } else { Color32::TRANSPARENT };
    painter.rect(rect, CornerRadius::same(theme::RADIUS_S), fill, if on { Stroke::new(1.0_f32, theme::EMA20) } else { Stroke::NONE }, egui::StrokeKind::Inside);
    if !on {
        let r = rect.shrink(0.5);
        let points = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        crate::ui::chart::overlays::draw::dashed_polyline(painter, &points, 4.0, 3.0, Stroke::new(1.0_f32, theme::BORDER_POPOVER));
    }
    let text_color = if on { theme::EMA20 } else { theme::TEXT_MUTED };
    painter.text(Pos2::new(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, "EMA", theme::font(theme::FONT_BODY), text_color);
    // The pill: "15m" and a painted arrow (or a dot when flat).
    let trend = m15.map_or(Trend::Flat, |r| r.trend);
    let pill = Rect::from_min_size(Pos2::new(rect.right() - 58.0, rect.top() + 5.0), Vec2::new(52.0, rect.height() - 10.0));
    let pill_bg = match trend {
        Trend::Up => theme::UP_BG,
        Trend::Down => theme::DOWN_BG,
        Trend::Flat => theme::BG_RAISED,
    };
    painter.rect_filled(pill, CornerRadius::same(4), pill_bg);
    painter.text(Pos2::new(pill.left() + 7.0, pill.center().y), Align2::LEFT_CENTER, "15m", theme::font_semibold(theme::FONT_SMALL), trend.color());
    trend_mark(painter, Pos2::new(pill.right() - 10.0, pill.center().y), trend);
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), "ema");
    }
    let resp = resp.on_hover_text("EMA 20 / 50 overlay and 15m trend filter");
    widgets::popover(ui.ctx(), "ema", resp.rect, EMA_MENU_W, |ui| ema_menu(ui, chart, snap, m15));
}

/// A painted up or down triangle, or a dot for flat.
fn trend_mark(painter: &egui::Painter, center: Pos2, trend: Trend) {
    match trend {
        Trend::Up => widgets::triangle_up(painter, center, 8.0, trend.color()),
        Trend::Down => widgets::triangle_down(painter, center, 8.0, trend.color()),
        Trend::Flat => {
            painter.circle_filled(center, 2.0, trend.color());
        }
    }
}

fn ema_menu(ui: &mut egui::Ui, chart: &mut ChartState, snap: &LiveSnapshot, m15: Option<EmaRead>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.label(RichText::new("EMA 20 / 50 overlay").font(theme::font_semibold(theme::FONT_TITLE)));
    let tf = tf_label(&chart.tf).to_string();
    ui.checkbox(&mut chart.overlays.show_ema, format!("{tf} EMA 20 / 50 (solid)"));
    let short = short_tf(&chart.tf);
    if short {
        ui.checkbox(&mut chart.overlays.show_m15_ema, "15m EMA 20 / 50 (dashed)");
    }
    ui.separator();
    trend_block(ui, "15m", m15);
    let tf_tick = snap.chart.synced.then_some(snap.tick.as_ref()).flatten();
    let chart_read = (snap.chart.tf == chart.tf)
        .then(|| ema_read(&snap.chart.bars, tf_seconds(&chart.tf), tf_tick))
        .flatten();
    if short {
        trend_block(ui, &tf, chart_read);
        if let (Some(a), Some(b)) = (m15, chart_read) {
            if let Some(cue) = ema_cue(&tf, a.trend, b.trend) {
                ui.label(RichText::new(cue).color(theme::GOLD));
            }
        }
    }
}

/// "15m trend: Up ▲" and "EMA20 x · EMA50 y" under it.
fn trend_block(ui: &mut egui::Ui, name: &str, read: Option<EmaRead>) {
    let Some(r) = read else {
        ui.label(RichText::new(format!("{name} trend: {}", theme::PLACEHOLDER)).color(theme::TEXT_MUTED));
        return;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
        ui.label(format!("{name} trend:"));
        ui.label(RichText::new(r.trend.word()).color(r.trend.color()).font(theme::font_semibold(theme::FONT_BODY)));
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
        trend_mark(ui.painter(), mark.center(), r.trend);
    });
    ui.label(
        RichText::new(format!("EMA20 {} · EMA50 {}", theme::fmt_price(r.ema20), theme::fmt_price(r.ema50)))
            .font(theme::font_numbers(theme::FONT_SMALL))
            .color(theme::TEXT_MUTED),
    );
}

/// How a legend item's sample is drawn.
#[derive(Clone, Copy)]
enum Swatch {
    Fill(Color32),
    Line(Color32),
    Dashed(Color32),
    Dotted(Color32),
    Dot(Color32),
    Band(Color32),
    Stripes(Color32, Color32),
}

fn paint_swatch(painter: &egui::Painter, r: Rect, swatch: Swatch) {
    let y = r.center().y;
    let line = |c: Color32, dash: f32, gap: f32| {
        let mut x = r.left();
        while x < r.right() {
            painter.hline(x..=(x + dash).min(r.right()), y, Stroke::new(2.0_f32, c));
            x += dash + gap;
        }
    };
    match swatch {
        Swatch::Fill(c) => {
            painter.rect_filled(r.shrink2(Vec2::new(3.0, 2.0)), CornerRadius::same(2), c);
        }
        Swatch::Line(c) => line(c, r.width(), 0.0),
        Swatch::Dashed(c) => line(c, 4.0, 3.0),
        Swatch::Dotted(c) => line(c, 2.0, 2.0),
        Swatch::Dot(c) => {
            painter.circle_filled(r.center(), 4.0, c);
        }
        Swatch::Band(c) => {
            painter.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(2), c.gamma_multiply(0.45));
        }
        Swatch::Stripes(a, b) => {
            let r = r.shrink2(Vec2::new(0.0, 1.0));
            let clip = painter.with_clip_rect(r);
            let mut x = r.left() - r.height();
            let mut k = 0;
            while x < r.right() {
                let c = if k % 2 == 0 { a } else { b };
                clip.line_segment([Pos2::new(x, r.bottom()), Pos2::new(x + r.height(), r.top())], Stroke::new(3.0_f32, c.gamma_multiply(0.7)));
                x += 4.0;
                k += 1;
            }
        }
    }
}

/// The legend strip (B1.14): one line, clipped at the right if the window is narrow.
pub fn render_legend(ui: &mut egui::Ui, chart: &ChartState) {
    let o = &chart.overlays;
    let short = short_tf(&chart.tf);
    let mut items: Vec<(Swatch, &str, Option<&str>)> = vec![
        (Swatch::Fill(theme::UP), "price went up", None),
        (Swatch::Fill(theme::DOWN), "price went down", None),
    ];
    if o.show_ema {
        items.push((Swatch::Line(theme::EMA20), "EMA 20", None));
        items.push((Swatch::Line(theme::EMA50), "EMA 50", None));
    }
    if o.show_m15_ema && short {
        items.push((Swatch::Dashed(theme::EMA20), "15m EMA", None));
    }
    items.extend([
        (Swatch::Dot(theme::NEWS_BIG), "big news", None),
        (Swatch::Dot(theme::NEWS_MEDIUM), "medium news", None),
        (Swatch::Band(theme::SESSION_SYDNEY), "Sydney", Some("Pacific session, 08:00–17:00 Sydney time")),
        (Swatch::Band(theme::SESSION_TOKYO), "Tokyo", Some("Asian session, 09:00–18:00 Tokyo time")),
        (Swatch::Band(theme::SESSION_LONDON), "London", Some("08:00–17:00 London time")),
        (Swatch::Band(theme::SESSION_NEW_YORK), "New York", Some("08:00–17:00 New York time")),
        (Swatch::Stripes(theme::SESSION_LONDON, theme::SESSION_NEW_YORK), "overlap", Some("Two sessions open at once")),
        (Swatch::Dotted(theme::GOLD), "potential", Some("Profit for the selected order if price hits this level")),
        (Swatch::Line(theme::DOWN), "your order", None),
        (Swatch::Dotted(theme::UP), "buy price (ask)", None),
    ]);
    let rect = ui.max_rect();
    let painter = ui.painter_at(rect);
    let font = theme::font(theme::FONT_SMALL);
    let mut x = rect.left() + theme::SPACE_S;
    let y = rect.center().y;
    // An item that does not fit whole is left out (never cut mid-word); the hint goes first.
    for (i, (swatch, text, tip)) in items.into_iter().enumerate() {
        let galley = painter.layout_no_wrap(text.to_string(), font.clone(), theme::TEXT_SECONDARY);
        let sw = Rect::from_min_size(Pos2::new(x, y - 5.0), Vec2::new(12.0, 10.0));
        let text_pos = Pos2::new(sw.right() + theme::SPACE_XS, y - galley.size().y * 0.5);
        let item = Rect::from_min_max(Pos2::new(sw.left(), rect.top()), Pos2::new(text_pos.x + galley.size().x, rect.bottom()));
        if item.right() > rect.right() - theme::SPACE_S {
            return;
        }
        paint_swatch(&painter, sw, swatch);
        painter.galley(text_pos, galley, theme::TEXT_SECONDARY);
        if let Some(tip) = tip {
            ui.interact(item, ui.id().with(("legend", i)), Sense::hover()).on_hover_text(tip);
        }
        x = item.right() + 10.0;
    }
    let hint = painter.layout_no_wrap("Click a marked candle to see what happened".into(), font, theme::TEXT_MUTED);
    if x + hint.size().x <= rect.right() - theme::SPACE_S {
        painter.galley(Pos2::new(x, y - hint.size().y * 0.5), hint, theme::TEXT_MUTED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At the narrowest chart (a 1,100 px window with the panel at its widest, 480 px), "Go to
    /// latest" is whole inside the toolbar, and the controls before it never run under it.
    #[test]
    fn go_to_latest_is_reachable_at_the_narrowest_chart() {
        use crate::demo::{self, DemoState};
        use crate::ui::test_support::Harness;
        let snap = demo::snapshot(DemoState::Normal, 1_796_817_600);
        let mut chart = ChartState::default();
        let w = 1100.0 - crate::ui::theme::PANEL_MAX_W;
        // The harness frame has 8 px margins: this gives the toolbar its real 40 px height.
        let mut h = Harness::new(Vec2::new(w + 16.0, 56.0));
        let mut toolbar = Rect::NOTHING;
        h.frame(|ui| {
            widgets::SlotRegistry::begin_frame(ui.ctx());
            toolbar = ui.max_rect();
            render_toolbar(ui, &mut chart, &snap);
        });
        let latest = widgets::SlotRegistry::current(&h.ctx).get("chart.toolbar.latest").expect("the button is drawn");
        assert!(toolbar.contains_rect(latest), "Go to latest {latest:?} is cut by the toolbar {toolbar:?}");
    }

    #[test]
    fn trend_is_flat_within_a_cent_and_follows_ema20_otherwise() {
        assert_eq!(Trend::of(3770.005, 3770.0), Trend::Flat);
        assert_eq!(Trend::of(3770.02, 3770.0), Trend::Up);
        assert_eq!(Trend::of(3769.98, 3770.0), Trend::Down);
    }

    #[test]
    fn the_cue_reads_the_two_trends_together() {
        assert_eq!(ema_cue("1m", Trend::Up, Trend::Down).as_deref(), Some("1m pullback inside 15m uptrend (buy-dip zone)"));
        assert_eq!(ema_cue("5m", Trend::Down, Trend::Up).as_deref(), Some("5m bounce inside 15m downtrend (sell-bounce zone)"));
        assert_eq!(ema_cue("1m", Trend::Up, Trend::Up).as_deref(), Some("15m and 1m both pointing up"));
        assert_eq!(ema_cue("1m", Trend::Down, Trend::Down).as_deref(), Some("15m and 1m both pointing down"));
        assert_eq!(ema_cue("1m", Trend::Flat, Trend::Up), None);
    }

    #[test]
    fn the_ema_read_steps_the_live_bid_into_the_newest_bar() {
        let bars: Vec<Candle> = (0..60)
            .map(|i| Candle { time: i * 900, open: 100.0, high: 101.0, low: 99.0, close: 100.0 + i as f64 * 0.1, tick_volume: 1, spread: 1 })
            .collect();
        let flat = ema_read(&bars, 900, None).unwrap();
        assert_eq!(flat.trend, Trend::Up, "a rising series");
        let tick = Tick { symbol: "XAUUSD".into(), time_utc: 59 * 900 + 10, time_msc_utc: 0, bid: 50.0, ask: 50.1 };
        let live = ema_read(&bars, 900, Some(&tick)).unwrap();
        assert!(live.ema20 < flat.ema20, "the bid replaced the newest close");
    }
}

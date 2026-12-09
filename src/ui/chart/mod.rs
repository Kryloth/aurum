//! The price chart (design "The chart (TradingView behaviour)").
//!
//! - `scale`: the time and price scales (pure maths).
//! - `ticks`: grid steps and axis labels (pure).
//! - `frame`: `ChartFrame`, everything an overlay needs for one frame.
//! - `overlays`: what is drawn on the plot besides candles, volume, grid, tags and crosshair.
//! - `toolbar`: the toolbar, the EMA menu and the legend strip.
//!
//! Interaction: wheel zooms around the cursor; drag pans (and pans price once the price scale
//! is manual); dragging the time axis zooms; dragging the price axis scales price and turns
//! auto-fit off; double-click on the price axis, the "A" corner button or the A key restore it;
//! double-click on the plot goes to the latest bar.

pub mod frame;
pub mod overlays;
pub mod scale;
pub mod ticks;
mod toolbar;

pub use overlays::{ChartAction, OrderPreview};
pub use toolbar::{render_legend, render_toolbar, CHART_POPOVERS};

use crate::candles::{live_bar, tf_seconds, ChartCandles};
use crate::config::ChartOverlays;
use crate::engine::LiveSnapshot;
use crate::indicators::ema_series;
use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use frame::{tag_rect, BarView, ChartFrame, TAG_H};
use scale::{future_slots, PriceMap, PriceScale, TimeScale};

/// Price labels and grid lines at least this far apart.
const PRICE_LABEL_MIN_PX: f32 = 44.0;
/// Time labels at least this far apart.
const TIME_LABEL_MIN_PX: f32 = 90.0;
/// Volume fills the bottom 15% of the plot (C2.2).
const VOLUME_SHARE: f32 = 0.15;
/// One mouse-wheel notch (egui reports 50 points) zooms by this factor.
const WHEEL_NOTCH_ZOOM: f32 = 1.12;

/// Timeframe labels, in toolbar order.
pub const TIMEFRAME_LABELS: [(&str, &str); 7] =
    [("M1", "1m"), ("M5", "5m"), ("M15", "15m"), ("M30", "30m"), ("H1", "1h"), ("H4", "4h"), ("D1", "1D")];

/// The short label ("1m") of a timeframe id ("M1").
pub fn tf_label(tf: &str) -> &str {
    TIMEFRAME_LABELS.iter().find(|(id, _)| *id == tf).map_or(tf, |(_, l)| l)
}

/// The chart's view and choices.
pub struct ChartState {
    pub tf: String,
    pub time: TimeScale,
    pub price: PriceScale,
    pub overlays: ChartOverlays,
    /// The timeframe and generation the view was set up for; when the data differs (a new
    /// timeframe, or a reload), the next frame applies the first-load view.
    view_for: Option<(String, u64)>,
    /// Older bars were asked for at this oldest bar (timeframe, generation, bar time), so one
    /// scroll asks once.
    older_asked: Option<(String, u64, i64)>,
    /// What the overlays keep between frames (`overlays::interact`).
    pub overlay_state: overlays::OverlayState,
}

impl Default for ChartState {
    fn default() -> Self {
        Self {
            tf: "M1".to_string(),
            time: TimeScale::first_load(1000.0),
            price: PriceScale::Auto,
            overlays: ChartOverlays::default(),
            view_for: None,
            older_asked: None,
            overlay_state: overlays::OverlayState::default(),
        }
    }
}

impl ChartState {
    /// R: the first-load view again (last 140 bars and 30 future slots, price auto).
    pub fn reset_view(&mut self) {
        self.view_for = None;
    }

    /// "Go to latest" and a double-click on the plot: back to the newest bar, zoom kept.
    pub fn go_to_latest(&mut self) {
        self.time.go_to_latest();
    }

    /// Sets the view as if the user had zoomed and panned there (screenshot runs); the
    /// first-load view no longer replaces it for the current data.
    pub fn set_view(&mut self, time: TimeScale, price: PriceScale, data: &ChartCandles) {
        self.time = time;
        self.price = price;
        self.view_for = Some((data.tf.clone(), data.generation));
    }
}

/// What the chart needs from its caller after a frame.
#[derive(Debug, Default, PartialEq)]
pub struct ChartOutput {
    /// The view reached the oldest loaded bars: ask the engine for older ones.
    pub wants_older: bool,
    /// An overlay asked for this (a dragged stop released, say): make the engine call.
    pub action: Option<ChartAction>,
}

/// Draws the chart in all the space `ui` has, from `data` (the snapshot's chart candles, or a
/// fresher copy after a timeframe change this frame).
pub fn render_chart(
    ui: &mut egui::Ui,
    chart: &mut ChartState,
    snap: &LiveSnapshot,
    data: &ChartCandles,
    preview: Option<&OrderPreview>,
) -> ChartOutput {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let plot = Rect::from_min_max(
        rect.min,
        Pos2::new(
            (rect.right() - theme::PRICE_AXIS_W).max(rect.left() + 120.0),
            (rect.bottom() - theme::TIME_AXIS_H).max(rect.top() + 120.0),
        ),
    );
    let price_axis = Rect::from_min_max(Pos2::new(plot.right(), rect.top()), Pos2::new(rect.right(), plot.bottom()));
    let time_axis = Rect::from_min_max(Pos2::new(rect.left(), plot.bottom()), Pos2::new(plot.right(), rect.bottom()));
    let corner = Rect::from_min_max(plot.right_bottom(), rect.right_bottom());

    // The chart's own pointer regions, registered before any overlay's (overlays win).
    let id = ui.id().with("chart");
    let plot_resp = ui.interact(plot, id.with("plot"), Sense::click_and_drag());
    let price_resp = ui.interact(price_axis, id.with("price_axis"), Sense::click_and_drag());
    let time_resp = ui.interact(time_axis, id.with("time_axis"), Sense::drag());
    let corner_resp = ui.interact(corner, id.with("auto"), Sense::click());

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::BG_BASE);
    let border = Stroke::new(1.0_f32, theme::BORDER);
    painter.vline(plot.right(), rect.y_range(), border);
    painter.hline(rect.x_range(), plot.bottom(), border);

    let base: &[crate::db::Candle] = if data.tf == chart.tf { &data.bars } else { &[] };
    let bar_secs = tf_seconds(&chart.tf);
    let live = snap.tick.as_ref().and_then(|t| live_bar(base, bar_secs, t.time_utc, t.bid));
    let bars = BarView::new(base, live);
    if bars.is_empty() {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Waiting for MetaTrader 5 candles…\nOpen MetaTrader 5 and log in to start streaming.",
            theme::font(theme::FONT_TITLE),
            theme::TEXT_MUTED,
        );
        return ChartOutput::default();
    }

    // A new timeframe or a reload: the first-load view.
    let key = (chart.tf.clone(), data.generation);
    if chart.view_for.as_ref() != Some(&key) {
        chart.time = TimeScale::first_load(plot.width());
        chart.price.set_auto();
        chart.view_for = Some(key);
        chart.older_asked = None;
    }

    // Time axis: pan, zoom, axis drag.
    let n = bars.len();
    let last = (n - 1) as f32;
    let width = plot.width();
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if plot_resp.dragged() {
        let d = plot_resp.drag_delta();
        chart.time.pan(d.x);
        chart.price.pan(d.y, plot.height());
    }
    if plot_resp.double_clicked() {
        chart.go_to_latest();
    }
    if time_resp.dragged() {
        if let Some(p) = time_resp.interact_pointer_pos() {
            let to = p.x - plot.left();
            chart.time.drag_axis(to - time_resp.drag_delta().x, to, width);
        }
    }
    if plot_resp.hovered() || time_resp.hovered() {
        let (scroll, zoom) = ui.input(|i| (i.raw_scroll_delta, i.zoom_delta()));
        let factor = WHEEL_NOTCH_ZOOM.powf(scroll.y / 50.0) * zoom;
        if let Some(p) = pointer.filter(|_| (factor - 1.0).abs() > 1e-4) {
            chart.time.zoom_at(p.x - plot.left(), factor, last, width);
        }
        if scroll.x.abs() > 0.0 {
            chart.time.pan(scroll.x);
        }
    }
    chart.time.clamp(n, future_slots(bar_secs));

    let first_slot = chart.time.index_at(0.0, last, width).floor() as isize;
    let last_slot = chart.time.index_at(width, last, width).ceil() as isize;
    let first_bar = first_slot.clamp(0, n as isize - 1) as usize;
    let last_bar = last_slot.clamp(0, n as isize - 1) as usize;

    // Price axis: auto-fit to the visible bars, or the manual range.
    let mut data_range = (f64::INFINITY, f64::NEG_INFINITY);
    for i in first_bar..=last_bar {
        let b = bars.get(i);
        data_range = (data_range.0.min(b.low), data_range.1.max(b.high));
    }
    if let (Some(t), true) = (&snap.tick, last_bar + 1 == n) {
        data_range = (data_range.0.min(t.bid), data_range.1.max(t.ask));
    }
    let current = chart.price.resolve(Some(data_range)).unwrap_or(data_range);
    if price_resp.dragged() {
        chart.price.drag_axis(current, price_resp.drag_delta().y, plot.height());
    }
    if price_resp.double_clicked() || corner_resp.clicked() {
        chart.price.set_auto();
    }
    let (lo, hi) = chart.price.resolve(Some(data_range)).unwrap_or(current);

    // Cursors.
    if plot_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if plot_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    } else if price_resp.hovered() || price_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    } else if time_resp.hovered() || time_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let (ema20, ema50) = if chart.overlays.show_ema {
        let closes = bars.closes();
        (ema_series(&closes, 20), ema_series(&closes, 50))
    } else {
        (Vec::new(), Vec::new())
    };
    let f = ChartFrame {
        plot,
        price_axis,
        time_axis,
        time: chart.time,
        price: PriceMap { lo, hi, top: plot.top(), height: plot.height() },
        bars: &bars,
        tf: &chart.tf,
        bar_secs,
        first_bar,
        last_bar,
        hover: pointer.filter(|p| plot.contains(*p)),
        snap,
        overlays: &chart.overlays,
        tz_offset_secs: snap.config.timezone_offset_mins as i64 * 60,
        ema20: &ema20,
        ema50: &ema50,
        painter: painter.with_clip_rect(plot),
        axis_painter: painter.with_clip_rect(price_axis),
    };

    let time_ticks = grid(&f, first_slot, last_slot);
    overlays::paint_under(&f);
    volume_and_candles(&f);
    overlays::paint_over(&f, preview);
    let action = overlays::interact(ui, &f, &mut chart.overlay_state);
    axis_labels(&f, &painter, &time_ticks);
    price_tags(&f);
    let hud_bar = crosshair(&f, &painter);
    hud(&f, hud_bar.unwrap_or(n - 1));
    auto_button(&painter, corner, chart.price.is_auto(), corner_resp.hovered());
    corner_resp.on_hover_text("Fit the price scale to the candles (A). Drag the price axis to set it yourself.");

    // Near the oldest loaded bar: ask once per oldest bar.
    let oldest = bars.get(0).time;
    let ask_key = (chart.tf.clone(), data.generation, oldest);
    let wants_older =
        chart.time.wants_older(last, width) && !data.older_exhausted && chart.older_asked.as_ref() != Some(&ask_key);
    if wants_older {
        chart.older_asked = Some(ask_key);
    }
    ChartOutput { wants_older, action }
}

/// Grid lines; returns the time ticks as (slot index, label) for the axis labels.
fn grid(f: &ChartFrame, first_slot: isize, last_slot: isize) -> Vec<(isize, String)> {
    let stroke = Stroke::new(1.0_f32, theme::CHART_GRID);
    for p in ticks::price_ticks(f.price.lo, f.price.hi, f.plot.height(), PRICE_LABEL_MIN_PX) {
        let y = f.y(p).round() + 0.5;
        f.painter.hline(f.plot.x_range(), y, stroke);
    }
    // One slot before the view, so its first slot can carry a label.
    let start = (first_slot - 1).max(0);
    let times: Vec<i64> = (start..=last_slot.max(start)).map(|i| f.time_of_index(i)).collect();
    let ticks: Vec<(isize, String)> =
        ticks::time_ticks(&times, f.tz_offset_secs, f.bar_secs, f.time.bar_spacing, TIME_LABEL_MIN_PX)
            .into_iter()
            .map(|t| (start + t.index as isize, t.text))
            .collect();
    for (i, _) in &ticks {
        let x = f.x(*i as f32).round() + 0.5;
        f.painter.vline(x, f.plot.y_range(), stroke);
    }
    ticks
}

/// Volume in the bottom 15%, then the candles over it.
fn volume_and_candles(f: &ChartFrame) {
    let s = f.time.bar_spacing;
    let half = (s * 0.35).floor().max(0.0);
    let max_vol = (f.first_bar..=f.last_bar).map(|i| f.bars.get(i).tick_volume).max().unwrap_or(1).max(1) as f32;
    let vol_h = f.plot.height() * VOLUME_SHARE;
    for i in f.first_bar..=f.last_bar {
        let b = f.bars.get(i);
        let cx = f.x(i as f32).round();
        let up = b.close >= b.open;
        let h = b.tick_volume as f32 / max_vol * vol_h;
        let vol = Rect::from_min_max(Pos2::new(cx - half, f.plot.bottom() - h), Pos2::new(cx + 1.0 + half, f.plot.bottom()));
        f.painter.rect_filled(vol, 0.0, if up { theme::UP } else { theme::DOWN }.gamma_multiply(0.28));
    }
    for i in f.first_bar..=f.last_bar {
        let b = f.bars.get(i);
        let cx = f.x(i as f32).round();
        let color = if b.close >= b.open { theme::UP } else { theme::DOWN };
        f.painter.vline(cx + 0.5, f.y(b.high)..=f.y(b.low), Stroke::new(1.0_f32, color));
        let (yo, yc) = (f.y(b.open), f.y(b.close));
        let top = yo.min(yc).round();
        let bottom = yo.max(yc).round().max(top + 1.0);
        f.painter.rect_filled(Rect::from_min_max(Pos2::new(cx - half, top), Pos2::new(cx + 1.0 + half, bottom)), 0.0, color);
    }
}

/// Price labels on the right axis and time labels under the plot.
fn axis_labels(f: &ChartFrame, painter: &egui::Painter, time_ticks: &[(isize, String)]) {
    let font = theme::font_numbers(theme::FONT_SMALL);
    for p in ticks::price_ticks(f.price.lo, f.price.hi, f.plot.height(), PRICE_LABEL_MIN_PX) {
        let y = f.y(p);
        // A label the plot edge would cut in half is left out.
        if y < f.plot.top() + 8.0 || y > f.plot.bottom() - 8.0 {
            continue;
        }
        f.axis_painter.text(Pos2::new(f.price_axis.left() + 8.0, y), Align2::LEFT_CENTER, theme::fmt_price(p), font.clone(), theme::TEXT_MUTED);
    }
    let time_painter = painter.with_clip_rect(f.time_axis);
    for (i, text) in time_ticks {
        let x = f.x(*i as f32);
        time_painter.text(Pos2::new(x, f.time_axis.center().y), Align2::CENTER_CENTER, text, font.clone(), theme::TEXT_MUTED);
    }
}

/// A dashed line across the plot at `y`.
fn dashed_hline(f: &ChartFrame, y: f32, dash: f32, gap: f32, color: Color32) {
    let y = y.round() + 0.5;
    let mut x = f.plot.left();
    while x < f.plot.right() {
        f.painter.hline(x..=(x + dash).min(f.plot.right()), y, Stroke::new(1.0_f32, color));
        x += dash + gap;
    }
}

/// The ask (Buy) line and tag, then the bid line and the last-price tag with the countdown to
/// the bar's close (C2.6, design "Last price tag").
fn price_tags(f: &ChartFrame) {
    let Some(last) = f.bars.last() else { return };
    let bid = f.snap.tick.as_ref().map_or(last.close, |t| t.bid);
    let y_bid = f.y(bid);
    let font = theme::font_numbers(theme::FONT_SMALL);
    // The last-price tag: the price, and under it the time left in the bar.
    let countdown = ticks::bar_countdown(last.time, f.bar_secs, chrono::Utc::now().timestamp());
    let bid_h = if countdown.is_some() { TAG_H * 2.0 - 2.0 } else { TAG_H };
    let bid_rect = tag_rect(f.price_axis, y_bid - TAG_H * 0.5 + bid_h * 0.5, bid_h);

    if let Some(t) = &f.snap.tick {
        let y_ask = f.y(t.ask);
        if f.plot.y_range().contains(y_ask) {
            dashed_hline(f, y_ask, 2.0, 3.0, theme::UP);
            f.painter.text(
                Pos2::new(f.plot.right() - 6.0, y_ask - 2.0),
                Align2::RIGHT_BOTTOM,
                "Buy (ask)",
                theme::font(theme::FONT_SMALL),
                theme::UP,
            );
        }
        // Keep the ask tag clear of the last-price tag: it sits just above it when they meet.
        let mut ask_rect = tag_rect(f.price_axis, y_ask, TAG_H);
        if ask_rect.intersects(bid_rect) {
            ask_rect = ask_rect.translate(Vec2::new(0.0, bid_rect.top() - 1.0 - ask_rect.bottom()));
        }
        f.axis_painter.rect_filled(ask_rect, CornerRadius::same(3), theme::UP);
        f.axis_painter.text(ask_rect.center(), Align2::CENTER_CENTER, theme::fmt_price(t.ask), font.clone(), theme::TEXT_ON_ACCENT);
    }

    if f.plot.y_range().contains(y_bid) {
        dashed_hline(f, y_bid, 3.0, 3.0, theme::GOLD);
    }
    f.axis_painter.rect_filled(bid_rect, CornerRadius::same(3), theme::GOLD);
    let line1 = Pos2::new(bid_rect.center().x, bid_rect.top() + TAG_H * 0.5);
    f.axis_painter.text(line1, Align2::CENTER_CENTER, theme::fmt_price(bid), font.clone(), theme::TEXT_ON_ACCENT);
    if let Some(c) = countdown {
        let line2 = Pos2::new(bid_rect.center().x, bid_rect.top() + TAG_H * 1.5 - 2.0);
        f.axis_painter.text(line2, Align2::CENTER_CENTER, c, font, theme::TEXT_ON_ACCENT);
    }
}

/// The crosshair (snapped to the bar under the pointer) with its price and time tags; returns
/// the bar under it, if it is a loaded bar.
fn crosshair(f: &ChartFrame, painter: &egui::Painter) -> Option<usize> {
    let p = f.hover?;
    let slot = f.index_at(p.x).round() as isize;
    let x = f.x(slot as f32).round() + 0.5;
    let color = theme::TEXT_MUTED.gamma_multiply(0.7);
    let mut y = f.plot.top();
    while y < f.plot.bottom() {
        f.painter.vline(x, y..=(y + 4.0).min(f.plot.bottom()), Stroke::new(1.0_f32, color));
        y += 8.0;
    }
    dashed_hline(f, p.y, 4.0, 4.0, color);
    f.axis_tag(p.y, &theme::fmt_price(f.price_at(p.y)), theme::BG_RAISED, theme::TEXT);
    let text = ticks::crosshair_label(f.time_of_index(slot), f.tz_offset_secs, f.bar_secs);
    let font = theme::font_numbers(theme::FONT_SMALL);
    let w = painter.layout_no_wrap(text.clone(), font.clone(), theme::TEXT).size().x + 16.0;
    let cx = x.clamp(f.time_axis.left() + w * 0.5, f.time_axis.right() - w * 0.5);
    let tag = Rect::from_center_size(Pos2::new(cx, f.time_axis.center().y), Vec2::new(w, TAG_H));
    let time_painter = painter.with_clip_rect(f.time_axis);
    time_painter.rect_filled(tag, CornerRadius::same(3), theme::BG_RAISED);
    time_painter.text(tag.center(), Align2::CENTER_CENTER, text, font, theme::TEXT);
    (slot >= 0 && (slot as usize) < f.bars.len()).then_some(slot as usize)
}

/// The top-left readout for bar `i`: symbol and timeframe, O H L C, change and %, volume, and
/// the EMA values when they are shown. Every value sits in a fixed-width cell, so nothing
/// shifts as the pointer moves.
fn hud(f: &ChartFrame, i: usize) {
    let b = f.bars.get(i);
    let prev_close = if i > 0 { f.bars.get(i - 1).close } else { b.open };
    let change = b.close - prev_close;
    let pct = if prev_close != 0.0 { change / prev_close * 100.0 } else { 0.0 };
    let dir = if b.close >= b.open { theme::UP } else { theme::DOWN };
    let change_color = if change > 0.0 {
        theme::UP
    } else if change < 0.0 {
        theme::DOWN
    } else {
        theme::TEXT_SECONDARY
    };
    const PRICE: &str = "99,999.99";
    let mut cells: Vec<(&str, String, Color32, &str)> = vec![
        ("O", theme::fmt_price(b.open), dir, PRICE),
        ("H", theme::fmt_price(b.high), dir, PRICE),
        ("L", theme::fmt_price(b.low), dir, PRICE),
        ("C", theme::fmt_price(b.close), dir, PRICE),
        ("", format!("{} ({}%)", theme::fmt_signed(change), theme::fmt_signed(pct)), change_color, "+999.99 (+99.99%)"),
        ("Vol", theme::fmt_count(b.tick_volume), theme::TEXT_SECONDARY, "9,999,999"),
    ];
    if f.ema20.len() == f.bars.len() {
        cells.push(("EMA 20", theme::fmt_price(f.ema20[i]), theme::EMA20, PRICE));
        cells.push(("EMA 50", theme::fmt_price(f.ema50[i]), theme::EMA50, PRICE));
    }
    let painter = &f.painter;
    let numbers = theme::font_numbers(theme::FONT_SMALL);
    let label_font = theme::font(theme::FONT_SMALL);
    let width = |text: &str, font: &egui::FontId| painter.layout_no_wrap(text.to_string(), font.clone(), theme::TEXT).size().x;
    let title = format!("{} · {}", f.snap.config.symbol, tf_label(f.tf));
    let title_font = theme::font_semibold(theme::FONT_SMALL);
    let mut total = width(&title, &title_font) + theme::SPACE_M;
    for (label, _, _, template) in &cells {
        let label_w = if label.is_empty() { 0.0 } else { width(label, &label_font) + theme::SPACE_XS };
        total += label_w + width(template, &numbers) + theme::SPACE_M;
    }
    let bg = Rect::from_min_size(f.plot.min + Vec2::new(theme::SPACE_S, theme::SPACE_S), Vec2::new(total + theme::SPACE_S, 22.0));
    painter.rect_filled(bg, CornerRadius::same(4), theme::BG_BASE.gamma_multiply(0.85));
    let y = bg.center().y;
    let mut x = bg.left() + theme::SPACE_S;
    painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, &title, title_font.clone(), theme::TEXT);
    x += width(&title, &title_font) + theme::SPACE_M;
    for (label, value, color, template) in cells {
        if !label.is_empty() {
            painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, label, label_font.clone(), theme::TEXT_MUTED);
            x += width(label, &label_font) + theme::SPACE_XS;
        }
        painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, value, numbers.clone(), color);
        x += width(template, &numbers) + theme::SPACE_M;
    }
}

/// The "A" corner button: gold while the price scale fits the candles automatically.
fn auto_button(painter: &egui::Painter, rect: Rect, auto: bool, hovered: bool) {
    if hovered {
        painter.rect_filled(rect.shrink(3.0), CornerRadius::same(4), theme::BG_HOVER);
    }
    let color = if auto { theme::GOLD } else { theme::TEXT_MUTED };
    painter.text(rect.center(), Align2::CENTER_CENTER, "A", theme::font_semibold(theme::FONT_BODY), color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};
    use crate::ui::test_support::Harness;
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton};

    const NOW: i64 = 1_796_800_000;
    const SCREEN: Vec2 = Vec2::new(1100.0, 600.0);

    /// The chart's rect inside the harness's central panel (8 px margin).
    fn chart_rect() -> Rect {
        Rect::from_min_max(Pos2::new(8.0, 8.0), Pos2::new(SCREEN.x - 8.0, SCREEN.y - 8.0))
    }

    fn plot_width() -> f32 {
        chart_rect().width() - theme::PRICE_AXIS_W
    }

    /// Runs one frame of the chart per event list; returns the last output.
    fn run(chart: &mut ChartState, snap: &LiveSnapshot, h: &mut Harness, frames: Vec<Vec<Event>>) -> ChartOutput {
        let mut out = ChartOutput::default();
        for events in frames {
            h.frame_with(events, |ui| out = render_chart(ui, chart, snap, &snap.chart, None));
        }
        out
    }

    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    /// Press at `from`, move to `to` in steps, release.
    fn drag(from: Pos2, to: Pos2) -> Vec<Vec<Event>> {
        let mut frames = vec![vec![Event::PointerMoved(from)], vec![press(from, true)]];
        for k in 1..=4 {
            frames.push(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 4.0))]);
        }
        frames.push(vec![press(to, false)]);
        frames.push(vec![]);
        frames
    }

    fn setup() -> (ChartState, LiveSnapshot, Harness) {
        let snap = demo::snapshot(DemoState::Normal, NOW);
        let mut chart = ChartState::default();
        let mut h = Harness::new(SCREEN);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        (chart, snap, h)
    }

    #[test]
    fn the_first_frame_shows_140_bars_and_30_future_slots() {
        let (chart, _, _) = setup();
        assert_eq!(chart.time, TimeScale::first_load(plot_width()));
        assert!(chart.price.is_auto());
    }

    #[test]
    fn the_wheel_zooms_around_the_pointer() {
        let (mut chart, snap, mut h) = setup();
        let at = Pos2::new(400.0, 300.0);
        let before = chart.time;
        let wheel = Event::MouseWheel { unit: MouseWheelUnit::Point, delta: Vec2::new(0.0, 50.0), modifiers: Modifiers::NONE };
        run(&mut chart, &snap, &mut h, vec![vec![Event::PointerMoved(at)], vec![wheel], vec![]]);
        assert!((chart.time.bar_spacing - before.bar_spacing * WHEEL_NOTCH_ZOOM).abs() < 1e-3, "{:?}", chart.time);
        let last = (demo::BARS_PER_TIMEFRAME - 1) as f32;
        let x = at.x - chart_rect().left();
        let moved = before.index_at(x, last, plot_width()) - chart.time.index_at(x, last, plot_width());
        assert!(moved.abs() < 1e-2, "the bar under the pointer moved by {moved}");
    }

    #[test]
    fn dragging_the_price_axis_turns_auto_off_and_the_a_button_restores_it() {
        let (mut chart, snap, mut h) = setup();
        let axis_x = chart_rect().right() - theme::PRICE_AXIS_W * 0.5;
        run(&mut chart, &snap, &mut h, drag(Pos2::new(axis_x, 200.0), Pos2::new(axis_x, 300.0)));
        let PriceScale::Manual { lo, hi } = chart.price else { panic!("still auto: {:?}", chart.price) };
        // A vertical drag in the plot now pans price.
        run(&mut chart, &snap, &mut h, drag(Pos2::new(400.0, 200.0), Pos2::new(400.0, 260.0)));
        let PriceScale::Manual { lo: lo2, hi: hi2 } = chart.price else { panic!() };
        assert!(lo2 > lo && hi2 > hi && ((hi2 - lo2) - (hi - lo)).abs() < 1e-6, "panned, same span");
        // The corner "A" button.
        let corner = Pos2::new(axis_x, chart_rect().bottom() - theme::TIME_AXIS_H * 0.5);
        run(&mut chart, &snap, &mut h, vec![vec![Event::PointerMoved(corner)], vec![press(corner, true)], vec![press(corner, false)], vec![]]);
        assert!(chart.price.is_auto());
    }

    #[test]
    fn a_drag_in_the_plot_pans_time_but_leaves_auto_price_alone() {
        let (mut chart, snap, mut h) = setup();
        let before = chart.time.right_offset;
        run(&mut chart, &snap, &mut h, drag(Pos2::new(400.0, 200.0), Pos2::new(500.0, 300.0)));
        assert!(chart.price.is_auto());
        assert!(chart.time.right_offset < before, "dragging right pans into history");
    }

    #[test]
    fn scrolling_to_the_oldest_bars_asks_for_older_ones_once() {
        let (mut chart, snap, mut h) = setup();
        let out = run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert!(!out.wants_older, "the newest bars are far from the oldest");
        chart.time.right_offset = -2950.0;
        let out = run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert!(out.wants_older);
        let again = run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert!(!again.wants_older, "asked once for this oldest bar");
    }

    #[test]
    fn an_overlay_keeps_its_drag_across_frames_and_its_action_reaches_the_caller() {
        let (mut chart, snap, mut h) = setup();
        let grip = Rect::from_center_size(Pos2::new(400.0, 200.0), Vec2::splat(20.0));
        chart.overlay_state.probe = Some(overlays::probe::Probe { grip, dragging_to: None });
        let before = chart.time;
        let frames = drag(grip.center(), grip.center() + Vec2::new(0.0, 120.0));
        let mut actions = Vec::new();
        let mut mid_drag = None;
        for (i, events) in frames.into_iter().enumerate() {
            h.frame_with(events, |ui| actions.extend(render_chart(ui, &mut chart, &snap, &snap.chart, None).action));
            if i == 4 {
                mid_drag = chart.overlay_state.probe.as_ref().and_then(|p| p.dragging_to);
            }
        }
        let mid = mid_drag.expect("the drag was kept in the chart's overlay state");
        let [ChartAction::SetPositionSltp { ticket: 7, sl: Some(sl), tp: None }] = actions[..] else {
            panic!("one action on release: {actions:?}")
        };
        assert!(sl < mid, "dragged down: a lower stop ({sl} < {mid})");
        assert_eq!(chart.time, before, "the chart did not pan");
    }

    #[test]
    fn an_overlay_rect_registered_after_the_chart_takes_the_drag() {
        let (mut chart, snap, mut h) = setup();
        let grip = Rect::from_center_size(Pos2::new(400.0, 200.0), Vec2::splat(20.0));
        let before = chart.time;
        let mut dragged = false;
        for events in drag(grip.center(), grip.center() + Vec2::new(150.0, 0.0)) {
            h.frame_with(events, |ui| {
                render_chart(ui, &mut chart, &snap, &snap.chart, None);
                // What an overlay does from `overlays::interact`.
                dragged |= ui.interact(grip, egui::Id::new("test_grip"), Sense::drag()).dragged();
            });
        }
        assert!(dragged, "the overlay got the drag");
        assert_eq!(chart.time, before, "the chart did not pan");
    }
}

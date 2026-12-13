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
pub mod labels;
pub mod overlays;
pub mod scale;
pub mod ticks;
mod toolbar;

pub use overlays::news::dot_color as news_dot_color;
pub use overlays::{ChartAction, ChartFocus, ChartSpan, OrderPreview};
pub use toolbar::{render_legend, render_toolbar, CHART_POPOVERS};

use crate::candles::{live_bar, tf_seconds, ChartCandles};
use crate::config::ChartOverlays;
use crate::engine::LiveSnapshot;
use crate::indicators::ema_series;
use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use frame::{BarView, ChartFrame, TAG_H};
use labels::{AxisTag, Labels, WEIGHT_POINTER, WEIGHT_PRICE};
use scale::{future_slots, PriceMap, PriceScale, TimeScale};

/// Price labels and grid lines at least this far apart.
const PRICE_LABEL_MIN_PX: f32 = 44.0;
/// Time labels at least this far apart.
const TIME_LABEL_MIN_PX: f32 = 90.0;
/// Volume fills the bottom 15% of the plot (C2.2).
const VOLUME_SHARE: f32 = 0.15;
/// One mouse-wheel notch (egui reports 50 points) zooms by this factor.
const WHEEL_NOTCH_ZOOM: f32 = 1.12;
/// Bars a focused trade or span needs and that are still missing are asked for again after
/// this long, then twice as long each time, up to `RANGE_RETRY_MAX_SECS`.
const RANGE_RETRY_SECS: i64 = 10;
const RANGE_RETRY_MAX_SECS: i64 = 300;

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
    /// The order or closed trade the dock or History selected (C2.21-C2.23).
    pub focus: Option<ChartFocus>,
    /// The day or week being shaded (C2.18).
    pub span: Option<ChartSpan>,
    /// The focus or span the view was last zoomed to, so each zooms the view once per
    /// timeframe; and when its missing bars were last asked of the engine.
    zoomed_to: Option<String>,
    range_asked: Option<RangeAsked>,
    /// The newest bar of the data last drawn, to tell how many bars arrived since.
    newest: Option<(String, u64, i64)>,
    /// The releases the release desk shows (value ids); the first is highlighted (C2.14).
    pub releases: Vec<i64>,
    /// The first and last time the view shows (UTC seconds), set every frame; All news's
    /// "match chart" reads it (I8.1).
    pub visible: Option<(i64, i64)>,
    /// The release the view was last zoomed to (timeframe and value id), so it zooms once;
    /// and when its missing bars were last asked of the engine.
    zoomed_release: Option<String>,
    release_range_asked: Option<RangeAsked>,
    /// Where a press on the plot began, to tell a click (under 4 px) from a pan.
    press: Option<Pos2>,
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
            focus: None,
            span: None,
            zoomed_to: None,
            range_asked: None,
            newest: None,
            releases: Vec::new(),
            visible: None,
            zoomed_release: None,
            release_range_asked: None,
            press: None,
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

/// Missing bars asked for a focus or span (its zoom key) in one data generation: when last, and
/// how many times, for the back-off.
#[derive(Debug, Clone, PartialEq)]
struct RangeAsked {
    key: String,
    generation: u64,
    at: i64,
    tries: u32,
}

impl RangeAsked {
    /// May `key` in `generation` be asked for again at `now`? Yes for another selection or
    /// data; otherwise after 10 s, then 20 s, 40 s, ... up to 5 minutes.
    fn may_ask(this: &Option<Self>, key: &str, generation: u64, now: i64) -> bool {
        match this {
            Some(a) if a.key == key && a.generation == generation => {
                let wait = (RANGE_RETRY_SECS << (a.tries - 1).min(16)).min(RANGE_RETRY_MAX_SECS);
                now >= a.at + wait
            }
            _ => true,
        }
    }

    fn record(this: &mut Option<Self>, key: &str, generation: u64, now: i64) {
        let tries = match this {
            Some(a) if a.key == key && a.generation == generation => a.tries + 1,
            _ => 1,
        };
        *this = Some(RangeAsked { key: key.to_string(), generation, at: now, tries });
    }
}

/// What the chart needs from its caller after a frame.
#[derive(Debug, Default, PartialEq)]
pub struct ChartOutput {
    /// The view reached the oldest loaded bars: ask the engine for older ones.
    pub wants_older: bool,
    /// An overlay asked for this (a dragged stop released, say): make the engine call.
    pub action: Option<ChartAction>,
    /// The focused trade or shaded span needs bars from `.0` to `.1` (UTC seconds) that are
    /// not loaded: ask the engine (`ensure_range`).
    pub wants_range: Option<(i64, i64)>,
}

/// Draws the chart in all the space `ui` has, from `data` (the snapshot's chart candles, or a
/// fresher copy after a timeframe change this frame), as of `now` (UTC seconds; countdowns,
/// the news banner and the spike note read it).
pub fn render_chart(
    ui: &mut egui::Ui,
    chart: &mut ChartState,
    snap: &LiveSnapshot,
    data: &ChartCandles,
    preview: Option<&OrderPreview>,
    now: i64,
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

    let base: &[crate::model::Candle] = if data.tf == chart.tf { &data.bars } else { &[] };
    let bar_secs = tf_seconds(&chart.tf);
    // Do NOT synthesize a fake forming bar across an unsynced SQLite cache gap: it looks live
    // while hiding missing bars. Only apply live_bar once live MT5 candles have synced.
    let live = if data.synced {
        snap.tick.as_ref().and_then(|t| live_bar(base, bar_secs, t.time_utc, t.bid))
    } else {
        None
    };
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
    // Bars that arrived since the last frame: the view follows them only while the newest bar
    // is on screen.
    let newest = (chart.tf.clone(), data.generation, bars.get(n - 1).time);
    if let Some((tf, generation, before)) = &chart.newest {
        if (tf, *generation) == (&newest.0, newest.1) && newest.2 > *before {
            chart.time.on_new_bars((n - 1) - bars.index_at_or_before(*before).unwrap_or(n - 1));
        }
    }
    chart.newest = Some(newest);
    // One range a frame: a release asks (and zooms) once the trade or span has what it needs.
    let wants_range = match zoom_to_selection(chart, snap, &bars, bar_secs, data, now, width) {
        Some(range) => Some(range),
        None => zoom_to_release(chart, snap, &bars, bar_secs, data, now, width),
    };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let click = plot_click(ui, chart, &plot_resp);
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
        now,
        focus: chart.focus,
        span: chart.span.as_ref(),
        preview,
        releases: &chart.releases,
        click,
        tz_offset_secs: snap.config.timezone_offset_mins as i64 * 60,
        ema20: &ema20,
        ema50: &ema50,
        painter: painter.with_clip_rect(plot),
        axis_painter: painter.with_clip_rect(price_axis),
        labels: Labels::default(),
    };

    chart.visible = Some((f.time_of_index(first_slot), f.time_of_index(last_slot)));
    let action = overlays::interact(ui, &f, &mut chart.overlay_state);
    let time_ticks = grid(&f, first_slot, last_slot);
    overlays::paint_under(&f);
    volume_and_candles(&f);
    // Lines that cross the plot go under every tag and label.
    price_lines(&f);
    crosshair_lines(&f);
    let hud_cells = hud_cells(&f, crosshair_bar(&f).unwrap_or(n - 1));
    f.labels.reserve(hud_rect(&f, &hud_cells));
    let news_hits = overlays::paint_over(&f, &chart.overlay_state);
    price_tags(&f);
    crosshair_price_tag(&f);
    // Every price tag, stacked as one column, over the grid's labels.
    let tags = f.labels.resolve_axis(f.price_axis);
    axis_labels(&f, &painter, &time_ticks, &tags);
    labels::paint_axis(&f.axis_painter, &tags);
    crosshair_time_tag(&f, &painter);
    paint_hud(&f, &hud_cells);
    if !data.synced {
        paint_sync_banner(&f, snap);
    }
    auto_button(&painter, corner, chart.price.is_auto(), corner_resp.hovered());
    chart.overlay_state.news = news_hits;
    corner_resp.on_hover_text("Fit the price scale to the candles (A). Drag the price axis to set it yourself.");

    // Near the oldest loaded bar: ask once per oldest bar.
    let oldest = bars.get(0).time;
    let ask_key = (chart.tf.clone(), data.generation, oldest);
    let wants_older =
        chart.time.wants_older(last, width) && !data.older_exhausted && chart.older_asked.as_ref() != Some(&ask_key);
    if wants_older {
        chart.older_asked = Some(ask_key);
    }
    // The readout card's close button only touches the chart.
    let action = match action {
        Some(ChartAction::ClearSpan) => {
            chart.span = None;
            None
        }
        other => other,
    };
    ChartOutput { wants_older, action, wants_range }
}

/// Zooms the view once (per timeframe) onto the focused closed trade (C2.23: its candles with a
/// pad of 6 bars or 20%) or else the shaded span (C2.18: 4 bars or 6%), once their candles are
/// loaded. Returns the range to load when they are not.
fn zoom_to_selection(
    chart: &mut ChartState,
    snap: &LiveSnapshot,
    bars: &BarView,
    bar_secs: i64,
    data: &ChartCandles,
    now: i64,
    width: f32,
) -> Option<(i64, i64)> {
    let closed = match chart.focus {
        Some(ChartFocus::Closed(id)) => snap.history_trades.iter().find(|c| c.position == id),
        _ => None,
    };
    let (key, from, to, is_trade) = match (closed, &chart.span) {
        (Some(c), _) => (format!("{}:closed:{}", chart.tf, c.position), c.open_utc, c.close_utc, true),
        (None, Some(span)) => (format!("{}:span:{}", chart.tf, span.key()), span.start, span.end.min(now), false),
        (None, None) => {
            chart.zoomed_to = None;
            return None;
        }
    };
    if chart.zoomed_to.as_deref() == Some(key.as_str()) {
        return None;
    }
    if bars.get(0).time > from && !data.older_exhausted {
        // Keyed on the selection, not on `to`: a live span's end is now, which moves every
        // second. Asked again only after a back-off, in case the first request failed.
        if !RangeAsked::may_ask(&chart.range_asked, &key, data.generation, now) {
            return None;
        }
        RangeAsked::record(&mut chart.range_asked, &key, data.generation, now);
        return Some((from - 8 * bar_secs, to + 8 * bar_secs));
    }
    let a = bars.position_of_time(from, bar_secs) + 0.5;
    let b = (bars.position_of_time(to, bar_secs) - 0.5).max(a);
    let pad = if is_trade { (0.2 * (b - a).max(12.0)).max(6.0) } else { (0.06 * (b - a)).max(4.0) };
    chart.time = TimeScale::fit(a - pad, b + pad, (bars.len() - 1) as f32, width);
    chart.price.set_auto();
    chart.zoomed_to = Some(key);
    None
}

/// A click on the plot this frame: the press began on the plot itself (not on a grip or card an
/// overlay registered over it) and the release came within 4 px of it (hit priority and the
/// threshold: design, Settled). A wider move was a pan.
fn plot_click(ui: &egui::Ui, chart: &mut ChartState, plot_resp: &egui::Response) -> Option<Pos2> {
    let (pressed, released, pos) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.interact_pos()));
    if pressed {
        chart.press = pos.filter(|_| plot_resp.is_pointer_button_down_on());
    }
    if !released {
        return None;
    }
    let from = chart.press.take()?;
    pos.filter(|p| p.distance(from) <= overlays::DRAG_START_PX)
}

/// Zooms the view once (per timeframe) onto the selected release: four hours before it to
/// eight after (C2.14), once those candles are loaded. Returns the range to load when they are
/// not (asked again after the same back-off as a closed trade's).
fn zoom_to_release(
    chart: &mut ChartState,
    snap: &LiveSnapshot,
    bars: &BarView,
    bar_secs: i64,
    data: &ChartCandles,
    now: i64,
    width: f32,
) -> Option<(i64, i64)> {
    let Some(e) = chart.releases.first().and_then(|id| snap.news.get(*id)) else {
        chart.zoomed_release = None;
        return None;
    };
    let key = format!("{}:{}", chart.tf, e.event.value_id);
    if chart.zoomed_release.as_deref() == Some(key.as_str()) {
        return None;
    }
    let (from, to) = (e.event.time_utc - 4 * 3600, e.event.time_utc + 8 * 3600);
    if bars.get(0).time > from && !data.older_exhausted {
        if !RangeAsked::may_ask(&chart.release_range_asked, &key, data.generation, now) {
            return None;
        }
        RangeAsked::record(&mut chart.release_range_asked, &key, data.generation, now);
        return Some((from - 8 * bar_secs, to + 8 * bar_secs));
    }
    let (a, b) = (bars.position_of_time(from, bar_secs), bars.position_of_time(to, bar_secs));
    chart.time = TimeScale::fit(a, b, (bars.len() - 1) as f32, width);
    chart.price.set_auto();
    chart.zoomed_release = Some(key);
    None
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

/// Price labels on the right axis (a label under a price tag is left out) and time labels
/// under the plot.
fn axis_labels(f: &ChartFrame, painter: &egui::Painter, time_ticks: &[(isize, String)], tags: &[(AxisTag, Rect)]) {
    let font = theme::font_numbers(theme::FONT_SMALL);
    for p in ticks::price_ticks(f.price.lo, f.price.hi, f.plot.height(), PRICE_LABEL_MIN_PX) {
        let y = f.y(p);
        // A label the plot edge would cut in half is left out.
        if y < f.plot.top() + 8.0 || y > f.plot.bottom() - 8.0 {
            continue;
        }
        let under = Rect::from_x_y_ranges(f.price_axis.x_range(), y - 7.0..=y + 7.0);
        if tags.iter().any(|(_, r)| r.intersects(under)) {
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
    overlays::draw::hdash(&f.painter, y.round() + 0.5, f.plot.left(), f.plot.right(), dash, gap, Stroke::new(1.0_f32, color));
}

/// The ask (Buy) dotted line and the bid dashed line (C2.6); their tags come later.
fn price_lines(f: &ChartFrame) {
    let Some(last) = f.bars.last() else { return };
    if let Some(t) = &f.snap.tick {
        let y_ask = f.y(t.ask);
        if f.plot.y_range().contains(y_ask) {
            dashed_hline(f, y_ask, 2.0, 3.0, theme::UP);
        }
    }
    let y_bid = f.y(f.snap.tick.as_ref().map_or(last.close, |t| t.bid));
    if f.plot.y_range().contains(y_bid) {
        dashed_hline(f, y_bid, 3.0, 3.0, theme::GOLD);
    }
}

/// The ask tag and the last-price tag with the countdown to the bar's close under the price
/// (design "Last price tag"), into the axis column; the last price barely moves for others.
fn price_tags(f: &ChartFrame) {
    let Some(last) = f.bars.last() else { return };
    let bid = f.snap.tick.as_ref().map_or(last.close, |t| t.bid);
    if let Some(t) = &f.snap.tick {
        f.labels.axis_tag(AxisTag { weight: WEIGHT_PRICE / 2.0, ..AxisTag::new(f.y(t.ask), theme::fmt_price(t.ask), theme::UP, theme::TEXT_ON_ACCENT) });
    }
    let countdown = ticks::bar_countdown(last.time, f.bar_secs, f.now);
    f.labels.axis_tag(AxisTag {
        second: countdown,
        weight: WEIGHT_PRICE,
        ..AxisTag::new(f.y(bid), theme::fmt_price(bid), theme::GOLD, theme::TEXT_ON_ACCENT)
    });
}

/// The crosshair's slot under the pointer, and the loaded bar there (if it is one).
fn crosshair_slot(f: &ChartFrame) -> Option<isize> {
    f.hover.map(|p| f.index_at(p.x).round() as isize)
}

fn crosshair_bar(f: &ChartFrame) -> Option<usize> {
    crosshair_slot(f).filter(|s| *s >= 0 && (*s as usize) < f.bars.len()).map(|s| s as usize)
}

/// The crosshair's lines (snapped to the bar under the pointer), under every tag and label.
fn crosshair_lines(f: &ChartFrame) {
    let (Some(p), Some(slot)) = (f.hover, crosshair_slot(f)) else { return };
    let x = f.x(slot as f32).round() + 0.5;
    let color = theme::TEXT_MUTED.gamma_multiply(0.7);
    overlays::draw::vdash(&f.painter, x, f.plot.top(), f.plot.bottom(), 4.0, 4.0, Stroke::new(1.0_f32, color));
    dashed_hline(f, p.y, 4.0, 4.0, color);
}

/// The crosshair's price tag (into the axis column, held at the pointer).
fn crosshair_price_tag(f: &ChartFrame) {
    let Some(p) = f.hover else { return };
    f.labels.axis_tag(AxisTag { weight: WEIGHT_POINTER, ..AxisTag::new(p.y, theme::fmt_price(f.price_at(p.y)), theme::BG_RAISED, theme::TEXT) });
}

/// The crosshair's time tag on the bottom axis, painted after `axis_labels` so it sits cleanly
/// over any regular time tick underneath.
fn crosshair_time_tag(f: &ChartFrame, painter: &egui::Painter) {
    let Some(slot) = crosshair_slot(f) else { return };
    let x = f.x(slot as f32).round() + 0.5;
    let text = ticks::crosshair_label(f.time_of_index(slot), f.tz_offset_secs, f.bar_secs);
    let font = theme::font_numbers(theme::FONT_SMALL);
    let w = painter.layout_no_wrap(text.clone(), font.clone(), theme::TEXT).size().x + 16.0;
    let cx = x.clamp(f.time_axis.left() + w * 0.5, f.time_axis.right() - w * 0.5);
    let tag = Rect::from_center_size(Pos2::new(cx, f.time_axis.center().y), Vec2::new(w, TAG_H));
    let time_painter = painter.with_clip_rect(f.time_axis);
    time_painter.rect(tag, CornerRadius::same(3), theme::BG_RAISED, Stroke::new(1.0_f32, theme::BORDER_POPOVER), egui::StrokeKind::Inside);
    time_painter.text(tag.center(), Align2::CENTER_CENTER, text, font, theme::TEXT);
}

/// The room before the HUD's change for its up or down arrow (always kept, so nothing shifts).
const HUD_ARROW_W: f32 = 12.0;

/// One HUD cell: label, value, colour, and the widest value it may hold (its fixed width).
type HudCell = (&'static str, String, Color32, &'static str);

/// The top-left readout for bar `i`: symbol and timeframe, O H L C, change and %, volume, and
/// the EMA values when they are shown. Every value sits in a fixed-width cell, so nothing
/// shifts as the pointer moves (and the HUD's place can be reserved before it is painted).
fn hud_cells(f: &ChartFrame, i: usize) -> Vec<HudCell> {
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
    let mut cells: Vec<HudCell> = vec![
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
    cells
}

fn hud_title(f: &ChartFrame) -> String {
    format!("{} · {}", f.snap.config.symbol, tf_label(f.tf))
}

fn text_width(f: &ChartFrame, text: &str, font: &egui::FontId) -> f32 {
    f.painter.layout_no_wrap(text.to_string(), font.clone(), theme::TEXT).size().x
}

/// Where the HUD sits.
fn hud_rect(f: &ChartFrame, cells: &[HudCell]) -> Rect {
    let (numbers, label_font, title_font) = (theme::font_numbers(theme::FONT_SMALL), theme::font(theme::FONT_SMALL), theme::font_semibold(theme::FONT_SMALL));
    let mut total = text_width(f, &hud_title(f), &title_font) + theme::SPACE_M;
    for (label, _, _, template) in cells {
        // The change cell has no label: its room holds the direction arrow.
        let label_w = if label.is_empty() { HUD_ARROW_W } else { text_width(f, label, &label_font) + theme::SPACE_XS };
        total += label_w + text_width(f, template, &numbers) + theme::SPACE_M;
    }
    Rect::from_min_size(f.plot.min + Vec2::new(theme::SPACE_S, theme::SPACE_S), Vec2::new(total + theme::SPACE_S + 3.0, 22.0))
}

fn paint_hud(f: &ChartFrame, cells: &[HudCell]) {
    let painter = &f.painter;
    let (numbers, label_font, title_font) = (theme::font_numbers(theme::FONT_SMALL), theme::font(theme::FONT_SMALL), theme::font_semibold(theme::FONT_SMALL));
    let bg = hud_rect(f, cells);
    // A dark tile with a gold edge, as the top strip and the dock (Mulla's pick, 2026-12-11).
    painter.rect_filled(bg, CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, theme::BG_BASE.gamma_multiply(0.92));
    painter.rect_filled(Rect::from_min_size(bg.min, Vec2::new(3.0, bg.height())), CornerRadius::ZERO, theme::GOLD);
    let y = bg.center().y;
    let mut x = bg.left() + theme::SPACE_S + 3.0;
    let title = hud_title(f);
    painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, &title, title_font.clone(), theme::TEXT);
    x += text_width(f, &title, &title_font) + theme::SPACE_M;
    for (label, value, color, template) in cells {
        if label.is_empty() {
            if *color == theme::UP || *color == theme::DOWN {
                crate::ui::widgets::triangle(painter, Pos2::new(x + 4.0, y), *color == theme::UP, *color);
            }
            x += HUD_ARROW_W;
        } else {
            painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, *label, label_font.clone(), theme::TEXT_MUTED);
            x += text_width(f, label, &label_font) + theme::SPACE_XS;
        }
        painter.text(Pos2::new(x, y), Align2::LEFT_CENTER, value, numbers.clone(), *color);
        x += text_width(f, template, &numbers) + theme::SPACE_M;
    }
}

/// Prominent banner when the chart is still displaying cold SQLite cached candles before MT5 has
/// synced live bars, so the trader can never mistake stale candles for live price action.
fn paint_sync_banner(f: &ChartFrame, snap: &LiveSnapshot) {
    let disconnected = snap.desk.as_ref().is_some_and(|d| !d.connected);
    let text = if disconnected {
        "Cached candles — MetaTrader 5 disconnected"
    } else {
        "Syncing live candles from MetaTrader 5…"
    };
    let font = theme::font_semibold(theme::FONT_SMALL);
    let color = if disconnected { theme::DOWN } else { theme::WARNING };
    let bg_col = if disconnected { theme::DOWN_BG } else { theme::WARNING_BG };
    let g = f.painter.layout_no_wrap(text.to_string(), font, color);
    let pad = Vec2::new(12.0, 5.0);
    let size = g.size() + pad * 2.0;
    let center = Pos2::new(f.plot.center().x, f.plot.top() + 52.0);
    let rect = Rect::from_center_size(center, size);
    f.painter.rect(rect, CornerRadius::same(theme::RADIUS_S), bg_col, Stroke::new(1.0_f32, color), egui::StrokeKind::Inside);
    f.painter.galley(rect.min + pad, g, color);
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
    use crate::model::{Dollars, Lots};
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
            h.frame_with(events, |ui| out = render_chart(ui, chart, snap, &snap.chart, None, NOW));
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

    /// The manual price range the grip tests use, so the demo's lines are on screen: 25 dollars
    /// over the 558 px plot (8..566).
    const LO: f64 = 3760.0;
    const HI: f64 = 3785.0;
    const PLOT_H: f64 = 558.0;

    fn manual(chart: &mut ChartState) {
        chart.price = PriceScale::Manual { lo: LO, hi: HI };
    }

    /// Runs `frames` with the ticket preview `preview`; returns every action the chart passed out
    /// and the drag state after the fifth frame (mid-drag).
    fn frames_with(
        chart: &mut ChartState,
        snap: &LiveSnapshot,
        h: &mut Harness,
        preview: Option<&OrderPreview>,
        frames: Vec<Vec<Event>>,
    ) -> (Vec<ChartAction>, Option<overlays::Drag>) {
        let mut actions = Vec::new();
        let mut mid = None;
        for (i, events) in frames.into_iter().enumerate() {
            h.frame_with(events, |ui| actions.extend(render_chart(ui, chart, snap, &snap.chart, preview, NOW).action));
            if i == 4 {
                mid = chart.overlay_state.drag.clone();
            }
        }
        (actions, mid)
    }

    fn grip_rect(chart: &ChartState, grip: &overlays::Grip) -> Rect {
        chart.overlay_state.grips.iter().find(|(g, _)| g == grip).map(|(_, r)| *r).unwrap_or_else(|| panic!("no grip {grip:?}"))
    }

    /// The demo's two buys share their target at 3,775.20.
    fn shared_target() -> overlays::Grip {
        overlays::Grip::Positions { level: crate::order_math::Level::Target, tickets: vec![51_000_100, 51_000_101] }
    }

    #[test]
    fn dragging_a_target_tag_moves_every_position_on_the_line() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let tag = grip_rect(&chart, &shared_target());
        let before = chart.time;
        let (actions, mid) = frames_with(&mut chart, &snap, &mut h, None, drag(tag.center(), tag.center() - Vec2::new(0.0, 60.0)));
        assert!(matches!(mid, Some(overlays::Drag::Line { .. })), "the drag is kept across frames: {mid:?}");
        let [ChartAction::SetPositionSltp { ref tickets, sl: None, tp: Some(tp) }] = actions[..] else {
            panic!("one action on release: {actions:?}")
        };
        assert_eq!(tickets, &vec![51_000_100, 51_000_101]);
        // 60 px up is 60 x 25 / 558 = $2.69 higher, snapped to the cent.
        let want = 3775.20 + 60.0 * (HI - LO) / PLOT_H;
        assert!((tp.get() - want).abs() < 0.011, "{tp} vs {want}");
        assert_eq!(tp, crate::order_math::snap_to_tick(tp, 0.01));
        assert_eq!(chart.time, before, "the chart did not pan");
        assert_eq!(chart.overlay_state.drag, None);
    }

    #[test]
    fn a_click_on_a_target_tag_asks_the_broker_for_nothing() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let at = grip_rect(&chart, &shared_target()).center();
        // Press and release without moving; then a 2 px wiggle, under the drag threshold.
        let click = vec![vec![Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], vec![], vec![], vec![]];
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, None, click);
        assert_eq!(actions, vec![], "a click is not a drag");
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, None, drag(at, at + Vec2::new(0.0, 2.0)));
        assert_eq!(actions, vec![], "a 2 px wiggle is not a drag");
        assert_eq!(chart.overlay_state.drag, None);
    }

    #[test]
    fn a_drop_back_at_the_same_level_asks_for_nothing() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let at = grip_rect(&chart, &shared_target()).center();
        // Down 40 px and back: the line was dragged, but lands on the level it had.
        let mut frames = vec![vec![Event::PointerMoved(at)], vec![press(at, true)]];
        for dy in [10.0, 25.0, 40.0, 20.0, 0.0] {
            frames.push(vec![Event::PointerMoved(at + Vec2::new(0.0, dy))]);
        }
        frames.push(vec![press(at, false)]);
        frames.push(vec![]);
        let (actions, mid) = frames_with(&mut chart, &snap, &mut h, None, frames);
        assert!(matches!(mid, Some(overlays::Drag::Line { .. })), "it was a drag: {mid:?}");
        assert_eq!(actions, vec![]);
    }

    #[test]
    fn a_target_dragged_past_the_plot_edge_keeps_its_drag_and_lands_there() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let tag = grip_rect(&chart, &shared_target());
        // Up past the plot's top (8) to y = 1: the line leaves the 3,760-3,785 range.
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, None, drag(tag.center(), Pos2::new(tag.center().x, 1.0)));
        let [ChartAction::SetPositionSltp { sl: None, tp: Some(tp), .. }] = actions[..] else { panic!("one action: {actions:?}") };
        // The pointer moved 1 - centre px from where the 3,775.20 line was grabbed.
        let want = 3775.20 + (tag.center().y - 1.0) as f64 * (HI - LO) / PLOT_H;
        assert!(tp.get() > HI && (tp.get() - want).abs() < 0.011, "{tp} vs {want}");
    }

    #[test]
    fn a_target_above_the_visible_range_can_still_be_grabbed_at_the_edge() {
        let (mut chart, snap, mut h) = setup();
        chart.price = PriceScale::Manual { lo: 3760.0, hi: 3772.0 };
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        // 3,775.20 is above 3,772: its tag is pinned to the plot's top.
        let tag = grip_rect(&chart, &shared_target());
        assert_eq!(tag.top(), 8.0, "{tag:?}");
    }

    #[test]
    fn esc_cancels_a_drag_and_nothing_moves() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let tag = grip_rect(&chart, &shared_target());
        let mut frames = drag(tag.center(), tag.center() - Vec2::new(0.0, 60.0));
        frames[4].push(Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, None, frames);
        assert_eq!(actions, vec![]);
        assert_eq!(chart.overlay_state.drag, None);
        // The tag is back where it was.
        assert_eq!(grip_rect(&chart, &shared_target()), tag);
    }

    #[test]
    fn a_target_dropped_past_the_price_snaps_back_with_a_notice() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let tag = grip_rect(&chart, &shared_target());
        // 150 px down is $6.72 lower, under the bid (3,773.46): a buy's target cannot go there.
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, None, drag(tag.center(), tag.center() + Vec2::new(0.0, 150.0)));
        let [ChartAction::Refused(ref why)] = actions[..] else { panic!("{actions:?}") };
        assert!(why.contains("wrong side of the price"), "{why}");
        assert_eq!(grip_rect(&chart, &shared_target()), tag, "snapped back");
    }

    #[test]
    fn dragging_a_preview_line_sets_the_ticket_amount() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        let p = OrderPreview { buy: true, lots: Lots::new(0.05), target_usd: Some(Dollars::new(25.0)), stop_usd: Some(Dollars::new(35.0)) };
        frames_with(&mut chart, &snap, &mut h, Some(&p), vec![vec![]]);
        let grip = overlays::Grip::Preview(crate::order_math::Level::Target);
        let tag = grip_rect(&chart, &grip);
        // The preview target sits at 3,778.60 (ask 3,773.60 + 25 / (0.05 x 100)).
        let y_target = 8.0 + ((HI - 3778.60) / (HI - LO) * PLOT_H) as f32;
        assert!((tag.center().y - y_target).abs() < 0.5, "{} vs {y_target}", tag.center().y);
        // 112 px up is $5.02 more: 3,783.62 is $10.02 above the entry, $50.10 on 0.05 lots.
        let (actions, _) = frames_with(&mut chart, &snap, &mut h, Some(&p), drag(tag.center(), tag.center() - Vec2::new(0.0, 112.0)));
        assert_eq!(actions, vec![ChartAction::SetTicketAmount { level: crate::order_math::Level::Target, dollars: Dollars::new(50.0) }]);
    }

    #[test]
    fn double_clicking_the_price_axis_restores_auto() {
        let (mut chart, snap, mut h) = setup();
        manual(&mut chart);
        let at = Pos2::new(chart_rect().right() - theme::PRICE_AXIS_W * 0.5, 300.0);
        let mut frames = vec![vec![Event::PointerMoved(at)]];
        for _ in 0..2 {
            frames.push(vec![press(at, true)]);
            frames.push(vec![press(at, false)]);
        }
        frames.push(vec![]);
        run(&mut chart, &snap, &mut h, frames);
        assert!(chart.price.is_auto());
    }

    #[test]
    fn double_clicking_the_plot_goes_to_the_latest_bar_keeping_the_zoom() {
        let (mut chart, snap, mut h) = setup();
        chart.time = TimeScale { bar_spacing: 12.0, right_offset: -400.0 };
        let at = Pos2::new(400.0, 300.0);
        let mut frames = vec![vec![Event::PointerMoved(at)]];
        for _ in 0..2 {
            frames.push(vec![press(at, true)]);
            frames.push(vec![press(at, false)]);
        }
        frames.push(vec![]);
        run(&mut chart, &snap, &mut h, frames);
        assert_eq!(chart.time, TimeScale { bar_spacing: 12.0, right_offset: scale::LATEST_RIGHT_OFFSET });
    }

    /// The snapshot's candles with one more bar after the newest.
    fn one_more_bar(snap: &LiveSnapshot) -> ChartCandles {
        let mut bars = (*snap.chart.bars).clone();
        let last = bars.last().unwrap().clone();
        bars.push(crate::model::Candle { time: last.time + 60, ..last });
        ChartCandles { bars: std::sync::Arc::new(bars), ..snap.chart.clone() }
    }

    #[test]
    fn a_new_bar_leaves_a_scrolled_back_view_where_it_is() {
        let (mut chart, mut snap, mut h) = setup();
        snap.tick = None;
        chart.time.right_offset = -300.0;
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let n = snap.chart.bars.len() as f32;
        let before = chart.time.index_at(400.0, n - 1.0, plot_width());
        snap.chart = one_more_bar(&snap);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert_eq!(chart.time.right_offset, -301.0);
        assert!((chart.time.index_at(400.0, n, plot_width()) - before).abs() < 1e-3, "the bars on screen did not move");
        // At the newest bars the view follows the new one.
        let (mut chart, mut snap, mut h) = setup();
        snap.tick = None;
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        let offset = chart.time.right_offset;
        snap.chart = one_more_bar(&snap);
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert_eq!(chart.time.right_offset, offset);
    }

    #[test]
    fn a_closed_trade_zooms_the_view_once_and_asks_for_missing_bars() {
        let (mut chart, mut snap, mut h) = setup();
        let trade = snap.history_trades[3].clone();
        chart.focus = Some(ChartFocus::Closed(trade.position));
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        // Its candles are on screen, with room either side.
        let n = snap.chart.bars.len();
        let bars = BarView::new(&snap.chart.bars, None);
        let (open, close) = (bars.position_of_time(trade.open_utc, 60), bars.position_of_time(trade.close_utc, 60));
        let last = (n - 1) as f32;
        let (left, right) = (chart.time.index_at(0.0, last, plot_width()), chart.time.index_at(plot_width(), last, plot_width()));
        assert!(left < open - 5.0 && close + 5.0 < right, "{left} < {open}, {close} < {right}");
        // Once: a pan afterwards stays.
        chart.time.right_offset -= 50.0;
        let panned = chart.time;
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert_eq!(chart.time, panned);
        // A trade older than the loaded bars asks for them, once.
        let first = snap.chart.bars[0].time;
        let mut old = trade.clone();
        old.position = 1;
        old.open_utc = first - 7_200;
        old.close_utc = first - 3_600;
        snap.history_trades.push(old);
        chart.focus = Some(ChartFocus::Closed(1));
        let out = run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert_eq!(out.wants_range, Some((first - 7_200 - 480, first - 3_600 + 480)));
        assert_eq!(run(&mut chart, &snap, &mut h, vec![vec![]]).wants_range, None);
    }

    #[test]
    fn a_live_span_asks_for_its_missing_bars_once_then_backs_off() {
        let (mut chart, snap, _) = setup();
        chart.span = Some(ChartSpan::this_week(NOW, snap.config.timezone_offset_mins));
        let bars = BarView::new(&snap.chart.bars, None);
        let mut ask = |now: i64| zoom_to_selection(&mut chart, &snap, &bars, 60, &snap.chart, now, plot_width());
        // The week began before the oldest loaded bar (3,000 minutes back).
        assert!(ask(NOW).is_some());
        // The span runs on to now, which moves every second; that is not a new span.
        for s in 1..RANGE_RETRY_SECS {
            assert_eq!(ask(NOW + s), None, "asked again {s} s later");
        }
        assert!(ask(NOW + RANGE_RETRY_SECS).is_some(), "retried after 10 s");
        assert_eq!(ask(NOW + 2 * RANGE_RETRY_SECS), None, "the next wait is 20 s");
        assert!(ask(NOW + 3 * RANGE_RETRY_SECS).is_some());
    }

    #[test]
    fn the_readout_cards_close_button_clears_the_shading() {
        let (mut chart, snap, mut h) = setup();
        chart.span = Some(ChartSpan::today(NOW, snap.config.timezone_offset_mins));
        run(&mut chart, &snap, &mut h, vec![vec![]]);
        // The card sits at the plot's top left, 100 px down; its × at its top right corner.
        let close = Pos2::new(8.0 + 8.0 + 240.0 - 12.0 - 10.0, 8.0 + 100.0 + 12.0 + 10.0);
        run(&mut chart, &snap, &mut h, vec![vec![Event::PointerMoved(close)], vec![press(close, true)], vec![press(close, false)], vec![]]);
        assert_eq!(chart.span, None);
    }

    /// Runs `frames` at `now`; returns every action passed out.
    fn actions_at(chart: &mut ChartState, snap: &LiveSnapshot, h: &mut Harness, now: i64, frames: Vec<Vec<Event>>) -> Vec<ChartAction> {
        let mut actions = Vec::new();
        for events in frames {
            h.frame_with(events, |ui| actions.extend(render_chart(ui, chart, snap, &snap.chart, None, now).action));
        }
        actions
    }

    fn click_at(at: Pos2) -> Vec<Vec<Event>> {
        vec![vec![Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], vec![]]
    }

    /// Screen x of bar `i` in the current view.
    fn bar_x(chart: &ChartState, snap: &LiveSnapshot, i: usize) -> f32 {
        chart_rect().left() + chart.time.x_of(i as f32, (snap.chart.bars.len() - 1) as f32, plot_width())
    }

    /// The demo's ADP release sits on the 1-minute bar at the last quarter hour.
    fn adp_bar(snap: &LiveSnapshot) -> usize {
        let t = NOW / 900 * 900;
        snap.chart.bars.iter().position(|b| b.time == t).unwrap()
    }

    #[test]
    fn a_click_on_a_candle_opens_its_releases_and_a_pan_does_not() {
        let (mut chart, snap, mut h) = setup();
        let at = Pos2::new(bar_x(&chart, &snap, adp_bar(&snap)), 400.0);
        let actions = actions_at(&mut chart, &snap, &mut h, NOW, click_at(at));
        assert_eq!(actions, vec![ChartAction::OpenReleases(vec![9000])], "ADP, value id 90 x 100");
        // A 2 px wiggle (under the 4 px threshold, inside the 5.9 px bar) is still a click; a
        // 20 px drag is a pan.
        let moved = at + Vec2::new(2.0, 0.0);
        let wiggle = vec![vec![Event::PointerMoved(at)], vec![press(at, true)], vec![Event::PointerMoved(moved)], vec![press(moved, false)], vec![]];
        let (mut chart, snap, mut h) = setup();
        let got = actions_at(&mut chart, &snap, &mut h, NOW, wiggle);
        assert_eq!(got.len(), 1, "{got:?} press {:?}", chart.press);
        assert_eq!(actions_at(&mut chart, &snap, &mut h, NOW, drag(at, at + Vec2::new(20.0, 0.0))), vec![]);
        // 5 px is past the threshold even before egui calls it a drag (6 px): not a click.
        let (mut chart, snap, mut h) = setup();
        let far = at + Vec2::new(0.0, 5.0);
        let nudge = vec![vec![Event::PointerMoved(at)], vec![press(at, true)], vec![Event::PointerMoved(far)], vec![press(far, false)], vec![]];
        assert_eq!(actions_at(&mut chart, &snap, &mut h, NOW, nudge), vec![]);
        // A candle with no release: nothing.
        let (mut chart, snap, mut h) = setup();
        let quiet = Pos2::new(bar_x(&chart, &snap, adp_bar(&snap) - 3), 400.0);
        assert_eq!(actions_at(&mut chart, &snap, &mut h, NOW, click_at(quiet)), vec![]);
    }

    #[test]
    fn the_banner_shows_15_minutes_ahead_and_opens_the_releases_due_together() {
        let (mut chart, snap, mut h) = setup();
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        let (rect, lead) = chart.overlay_state.news.banner.expect("CPI is due at the next quarter hour, 500 s ahead");
        let actions = actions_at(&mut chart, &snap, &mut h, NOW, click_at(rect.center()));
        assert_eq!(actions, vec![ChartAction::OpenReleases(snap.news.bundle(lead))]);
        assert_eq!(snap.news.bundle(lead).len(), 3, "CPI, Core CPI and retail sales");
        // An hour earlier nothing is due within 15 minutes.
        actions_at(&mut chart, &snap, &mut h, NOW - 3600, vec![vec![]]);
        assert_eq!(chart.overlay_state.news.banner, None);
    }

    #[test]
    fn a_dot_click_wins_over_the_candle_under_it() {
        let (mut chart, snap, mut h) = setup();
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        let hits = chart.overlay_state.news.clone();
        let (dots, bar) = hits.dots.iter().find(|(_, t)| *t == NOW / 900 * 900).cloned().expect("ADP's dot on screen");
        // 6 px right of the dots' centre is the next candle (5.9 px apart), which has no release:
        // only the dot can open ADP there.
        let actions = actions_at(&mut chart, &snap, &mut h, NOW, click_at(dots.center() + Vec2::new(6.0, 0.0)));
        assert_eq!(actions, vec![ChartAction::OpenReleases(snap.news.in_bar(bar, 60))]);
    }

    #[test]
    fn the_spike_pill_opens_the_report_that_explains_it() {
        let (mut chart, snap, mut h) = setup();
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        let (rect, bar) = chart.overlay_state.news.pill.expect("the newest 1-minute bar is a spike");
        assert_eq!(bar, NOW / 900 * 900);
        let actions = actions_at(&mut chart, &snap, &mut h, NOW, click_at(rect.center()));
        assert_eq!(actions, vec![ChartAction::OpenReleases(vec![9000])]);
    }

    #[test]
    fn the_banner_never_covers_an_order_tag() {
        // A chart as wide as the default window's, zoomed so that the positions' shared target
        // (3,775.20) is the only line on the plot, 22 px under its top: its tag sits at the top
        // right, where the banner would go first (the HUD takes the top centre).
        let snap = demo::snapshot(DemoState::Normal, NOW);
        let mut chart = ChartState::default();
        let mut h = Harness::new(Vec2::new(1520.0, 600.0));
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        chart.price = PriceScale::Manual { lo: 3774.0, hi: 3775.25 };
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![], vec![]]);
        let (banner, _) = chart.overlay_state.news.banner.expect("CPI is due within 15 minutes");
        let target = grip_rect(&chart, &shared_target());
        assert!((target.center().y - 30.3).abs() < 1.0, "{target:?}");
        for (grip, rect) in &chart.overlay_state.grips {
            assert!(!banner.intersects(*rect), "the banner {banner:?} covers {grip:?} at {rect:?}");
        }
    }

    #[test]
    fn hiding_news_keeps_the_banner_and_the_spike_note() {
        // As the old app: the News toggle hides the dots, names and stems only.
        let (mut chart, snap, mut h) = setup();
        chart.overlays.show_news = false;
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        let hits = &chart.overlay_state.news;
        assert!(hits.banner.is_some(), "the big-news banner");
        assert!(hits.pill.is_some(), "the spike note");
        assert!(hits.dots.is_empty(), "no dots");
    }

    #[test]
    fn a_selected_release_zooms_once_to_four_hours_before_and_eight_after() {
        let (mut chart, snap, mut h) = setup();
        let engine = crate::demo::engine(DemoState::Normal, NOW);
        let snap = LiveSnapshot { chart: engine.select_timeframe("M15"), ..snap };
        chart.tf = "M15".into();
        // Nonfarm payrolls, eight hours ago (value id 20 x 100).
        chart.releases = vec![2000];
        let t = snap.news.get(2000).unwrap().event.time_utc;
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        let bars = BarView::new(&snap.chart.bars, None);
        let last = (snap.chart.bars.len() - 1) as f32;
        let (left, right) = (chart.time.index_at(0.0, last, plot_width()), chart.time.index_at(plot_width(), last, plot_width()));
        let (a, b) = (bars.position_of_time(t - 4 * 3600, 900), bars.position_of_time(t + 8 * 3600, 900));
        assert!((left - a).abs() < 1.0 && (right - b).abs() < 1.0, "{left}..{right} vs {a}..{b}");
        // Once: a pan afterwards stays.
        chart.time.right_offset -= 20.0;
        let panned = chart.time;
        actions_at(&mut chart, &snap, &mut h, NOW, vec![vec![]]);
        assert_eq!(chart.time, panned);
    }

    #[test]
    fn a_release_older_than_the_loaded_bars_asks_for_them_before_zooming() {
        // Payrolls five days ago (value id 20 x 100 + 5): the 1-minute bars reach two days back.
        let (mut chart, snap, mut h) = setup();
        let t = snap.news.get(2005).unwrap().event.time_utc;
        assert!(t < snap.chart.bars[0].time);
        let before = chart.time;
        chart.releases = vec![2005];
        let out = run(&mut chart, &snap, &mut h, vec![vec![]]);
        assert_eq!(out.wants_range, Some((t - 4 * 3600 - 8 * 60, t + 8 * 3600 + 8 * 60)));
        assert_eq!(chart.time, before, "no zoom onto bars that are not there");
        // Asked once; again only after the back-off.
        assert_eq!(run(&mut chart, &snap, &mut h, vec![vec![]]).wants_range, None);
    }

    #[test]
    fn an_overlay_rect_registered_after_the_chart_takes_the_drag() {
        let (mut chart, snap, mut h) = setup();
        let grip = Rect::from_center_size(Pos2::new(400.0, 200.0), Vec2::splat(20.0));
        let before = chart.time;
        let mut dragged = false;
        for events in drag(grip.center(), grip.center() + Vec2::new(150.0, 0.0)) {
            h.frame_with(events, |ui| {
                render_chart(ui, &mut chart, &snap, &snap.chart, None, NOW);
                // What an overlay does from `overlays::interact`.
                dragged |= ui.interact(grip, egui::Id::new("test_grip"), Sense::drag()).dragged();
            });
        }
        assert!(dragged, "the overlay got the drag");
        assert_eq!(chart.time, before, "the chart did not pan");
    }
}

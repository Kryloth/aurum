//! Chart overlays: everything drawn on the plot besides the candles, volume, grid, price tags
//! and crosshair. Each overlay reads one `ChartFrame` (geometry, transforms, data, painters,
//! pointer, and the chart's selections; see `chart::frame`). `render_chart` calls `interact`
//! first (so this frame's drag is drawn where the pointer is), then `paint_under` and
//! `paint_over`; a new overlay adds its call to the pass it belongs to.
//!
//! - `sessions`: city sessions, overlaps, captions, the "Now" chip (C2.17).
//! - `series`: EMA 20/50, the 15m EMA on 1m/5m, VWAP (C2.8).
//! - `levels`: yesterday's and today's high and low (C2.7).
//! - `day`: day and week shading with the AVG fit, channel, waves and readout card
//!   (C2.18-C2.19); maths in `dayfit`.
//! - `orders`: order lines, the selected order's ladder and zone, a closed trade, the ticket
//!   preview and the draggable target and stop grips (C2.20-C2.23); the lines as data in
//!   `order_lines`.
//! - `news`: release dots, names, stems, the selected release's highlight and one-hour move,
//!   the big-news banner, and clicks that open releases (C2.10-C2.14, C2.25).
//! - `spike`: the spike note on the newest candle and the report that explains it (C2.16).

pub mod day;
pub mod dayfit;
pub(crate) mod draw;
mod levels;
pub mod news;
pub mod order_lines;
mod orders;
pub mod sessions;
mod series;
mod spike;

pub use day::ChartSpan;
pub use order_lines::{Grip, OrderPreview};

use crate::model::{Dollars, Price};
use crate::order_math::Level;
use crate::ui::chart::frame::ChartFrame;

/// What the Orders dock or History selected for the chart (C2.21-C2.23). One at a time:
/// selecting an order clears a closed trade and the other way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartFocus {
    /// An open position or pending order, by ticket.
    Order(i64),
    /// A closed trade from History, by position id.
    Closed(i64),
}

impl ChartFocus {
    /// A row click: selects `pick`, or clears it when it is already selected.
    pub fn toggle(slot: &mut Option<ChartFocus>, pick: ChartFocus) {
        *slot = if *slot == Some(pick) { None } else { Some(pick) };
    }
}

/// A pointer held on a grip. It is only a drag once the pointer has moved `DRAG_START_PX`:
/// a click (press and release in place) moves nothing and asks nothing of the broker.
#[derive(Debug, Clone, PartialEq)]
pub enum Drag {
    /// Pressed at `from_y` on a line at `price`, not moved far enough yet.
    Pressed { grip: Grip, from_y: f32, price: f64 },
    /// Dragging: where the line would land now, and how far above the pointer the line was
    /// grabbed (so it does not jump to the pointer).
    Line { grip: Grip, price: f64, grab: f64 },
    /// Esc cancelled it; it ends with the pointer's release.
    Cancelled,
}

/// How far (px) the pointer must move from the press before a grip starts dragging.
pub const DRAG_START_PX: f32 = 4.0;

/// What overlays keep from one frame to the next. Lives in `ChartState::overlay_state`;
/// `interact` gets it mutably every frame.
#[derive(Debug, Default)]
pub struct OverlayState {
    pub drag: Option<Drag>,
    /// Where each grip's tag was this frame (tests drag them).
    pub grips: Vec<(Grip, egui::Rect)>,
    /// Where the clickable news items were last frame.
    pub news: news::Hits,
}

impl OverlayState {
    /// True while a line is held, so Esc goes to the drag (it cancels it) before anything else.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The grip being dragged and where it is now.
    pub fn dragged(&self) -> Option<(&Grip, Price)> {
        match &self.drag {
            Some(Drag::Line { grip, price, .. }) => Some((grip, Price::new(*price))),
            _ => None,
        }
    }
}

/// What an overlay asks the app to do. `render_chart` handles the ones that only touch the
/// chart (`ClearSpan`) and passes the rest out in `ChartOutput::action`; the shell turns those
/// into engine calls or ticket edits.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartAction {
    /// Move the target or stop of these positions to one price (`Engine::set_positions_sltp`,
    /// one notice for all; `None` keeps that level).
    SetPositionSltp { tickets: Vec<i64>, sl: Option<Price>, tp: Option<Price> },
    /// The ticket's target or stop amount, in whole dollars, from a dragged preview line.
    SetTicketAmount { level: Level, dollars: Dollars },
    /// A drop the broker would refuse snapped back; say why.
    Refused(String),
    /// The readout card's close button: drop the day shading.
    ClearSpan,
    /// A news click: show these releases in the release desk (value ids, the first highlighted).
    OpenReleases(Vec<i64>),
}

/// Behind the volume and candles, over the grid: shading.
pub fn paint_under(f: &ChartFrame) {
    sessions::paint_bands(f);
    day::paint_shade(f);
    orders::paint_zone(f);
}

/// Over the candles and the crosshair lines, under the HUD. Three steps, so that no line runs
/// through a label and no label covers another (`chart::labels`): every line first; then the
/// furniture (the "Now" chip, the readout card), which reserves its place; then the labels,
/// most important first, each taking a free place or left out. Price-axis tags are handed to
/// the board, which the chart stacks and paints last.
///
/// Returns where the clickable news items went, for the next frame's clicks.
pub fn paint_over(f: &ChartFrame, state: &OverlayState) -> news::Hits {
    let mut hits = news::Hits::default();
    series::paint(f);
    levels::paint_lines(f);
    day::paint_fit(f);
    orders::paint_lines(f, state);
    news::paint_lines(f);
    spike::paint_mark(f);

    sessions::paint_now_chip(f);
    day::paint_readout(f);
    news::paint_dots(f, &mut hits);

    orders::paint_tags(f, state);
    spike::paint_pill(f, &mut hits);
    news::paint_names(f);
    news::paint_banner(f, &mut hits);
    news::paint_hour_label(f);
    sessions::paint_captions(f);
    levels::paint_labels(f);
    day::paint_fit_labels(f);
    orders::paint_zone_label(f);
    hits
}

/// Pointer input for overlays, called after the chart registered its own responses, so a rect
/// an overlay registers here (`ui.interact`) takes the pointer before the chart's pan and
/// zoom. Drag state goes in `state`; what the overlay wants done (at most one action a frame)
/// is returned.
pub fn interact(ui: &mut egui::Ui, f: &ChartFrame, state: &mut OverlayState) -> Option<ChartAction> {
    let card = day::interact(ui, f);
    let grips = orders::interact(ui, f, state);
    // A click on news only counts when the press was on the plot itself (not a grip or card).
    let news = news::click(f, &state.news);
    card.or(grips).or(news)
}

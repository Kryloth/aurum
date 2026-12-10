//! What one chart frame knows, handed to every overlay (the overlay interface; see
//! `docs/ui-rebuild/notes.md`, "Phase 2").
//!
//! - Geometry: `plot` (candles), `price_axis`, `time_axis`.
//! - Transforms: `x(index)` / `index_at(x)` on the logical bar axis, `x_of_time(t)` for any
//!   UTC time (inside a bar, in a gap, or in the future slots), `time_of_index(i)`, and
//!   `y(price)` / `price_at(y)`.
//! - Data: `bars` (loaded bars plus the live forming bar), `snap`, `overlays`, the EMA series.
//! - Painters: `painter` clipped to the plot, `axis_painter` clipped to the price axis.
//! - Labels: `labels`, the frame's board (`chart::labels`). An in-plot label takes a free place
//!   from it (`place`, `place_along`) instead of painting where it likes; `axis_tag` adds a
//!   price tag to the axis column, which the chart stacks and paints at the end.
//! - Pointer: `hover` is the pointer over the plot. An overlay that takes input registers its
//!   own `ui.interact(..)` rect after the chart registered its own (that is, from the overlay
//!   pass in `render_chart`); egui gives the later widget the pointer, so the chart does not
//!   pan or zoom while that rect is dragged.

use crate::candles::LiveBar;
use crate::config::ChartOverlays;
use crate::model::Candle;
use crate::engine::LiveSnapshot;
use crate::ui::chart::labels::{AxisTag, Labels};
use crate::ui::chart::overlays::{ChartFocus, ChartSpan, OrderPreview};
use crate::ui::chart::scale::{PriceMap, TimeScale};
use egui::{Color32, Painter, Pos2, Rect, Vec2};

/// The loaded bars with the live forming bar applied, without copying them.
pub struct BarView<'a> {
    base: &'a [Candle],
    live: Option<LiveBar>,
}

impl<'a> BarView<'a> {
    pub fn new(base: &'a [Candle], live: Option<LiveBar>) -> Self {
        Self { base, live }
    }

    pub fn len(&self) -> usize {
        self.base.len() + usize::from(matches!(self.live, Some(LiveBar::Append(_))))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bar `i` (0 = oldest loaded). Panics past the end, like a slice.
    pub fn get(&self, i: usize) -> &Candle {
        match &self.live {
            Some(LiveBar::Update(c)) if i + 1 == self.base.len() => c,
            Some(LiveBar::Append(c)) if i == self.base.len() => c,
            _ => &self.base[i],
        }
    }

    pub fn last(&self) -> Option<&Candle> {
        self.len().checked_sub(1).map(|i| self.get(i))
    }

    /// Index of the last bar opening at or before `t`, if any.
    pub fn index_at_or_before(&self, t: i64) -> Option<usize> {
        let n = self.len();
        // Bars are sorted by time; binary search over the view.
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.get(mid).time <= t {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.checked_sub(1)
    }

    /// Index of the bar whose period contains `t` exactly, if loaded.
    pub fn index_containing(&self, t: i64, bar_secs: i64) -> Option<usize> {
        self.index_at_or_before(t).filter(|&i| t < self.get(i).time + bar_secs)
    }

    /// Where UTC time `t` falls on the logical axis, in bar units from the left edge of bar 0
    /// (so bar `i` spans `i - 0.5 .. i + 0.5`): proportionally inside its bar, at the end of the
    /// bar before a gap (weekend), and one bar per `bar_secs` before the first bar and past the
    /// last (future slots). 0 with no bars.
    pub fn position_of_time(&self, t: i64, bar_secs: i64) -> f32 {
        let n = self.len();
        if n == 0 {
            return 0.0;
        }
        let secs = bar_secs.max(1) as f32;
        match self.index_at_or_before(t) {
            None => -0.5 - (self.get(0).time - t) as f32 / secs,
            Some(i) => {
                let frac = (t - self.get(i).time) as f32 / secs;
                let frac = if i + 1 == n { frac } else { frac.min(1.0) };
                i as f32 - 0.5 + frac
            }
        }
    }

    pub fn closes(&self) -> Vec<f64> {
        (0..self.len()).map(|i| self.get(i).close).collect()
    }
}

/// One frame of the chart, as overlays see it.
pub struct ChartFrame<'a> {
    pub plot: Rect,
    pub price_axis: Rect,
    pub time_axis: Rect,
    pub time: TimeScale,
    pub price: PriceMap,
    pub bars: &'a BarView<'a>,
    /// Timeframe id (`M1` .. `D1`).
    pub tf: &'a str,
    pub bar_secs: i64,
    /// First and last bar indices at least partly on screen (real bars only).
    pub first_bar: usize,
    pub last_bar: usize,
    /// The pointer, when it is over the plot.
    pub hover: Option<Pos2>,
    pub snap: &'a LiveSnapshot,
    pub overlays: &'a ChartOverlays,
    /// The time this frame is drawn for (UTC seconds).
    pub now: i64,
    /// What the dock or History selected, the shaded span, the armed ticket's preview.
    pub focus: Option<ChartFocus>,
    pub span: Option<&'a ChartSpan>,
    pub preview: Option<&'a OrderPreview>,
    /// The releases the desk shows (value ids; the first is highlighted).
    pub releases: &'a [i64],
    /// A click on the plot this frame: a press there released within 4 px (`render_chart`).
    pub click: Option<Pos2>,
    pub tz_offset_secs: i64,
    /// EMA 20 / 50 of the chart timeframe, one value per bar (live bar included).
    pub ema20: &'a [f64],
    pub ema50: &'a [f64],
    /// Clipped to the plot.
    pub painter: Painter,
    /// Clipped to the price axis.
    pub axis_painter: Painter,
    /// Where this frame's labels and tags go, so none covers another.
    pub labels: Labels,
}

impl ChartFrame<'_> {
    fn last_index(&self) -> f32 {
        self.bars.len().saturating_sub(1) as f32
    }

    /// Screen x of the centre of logical index `index` (past the last bar: future slots).
    pub fn x(&self, index: f32) -> f32 {
        self.plot.left() + self.time.x_of(index, self.last_index(), self.plot.width())
    }

    /// The logical index centred at screen x (fractional).
    pub fn index_at(&self, x: f32) -> f32 {
        self.time.index_at(x - self.plot.left(), self.last_index(), self.plot.width())
    }

    pub fn y(&self, price: f64) -> f32 {
        self.price.y_of(price)
    }

    pub fn price_at(&self, y: f32) -> f64 {
        self.price.price_at(y)
    }

    /// Open time of slot `i`: a loaded bar, or a future slot one bar apart after the last.
    pub fn time_of_index(&self, i: isize) -> i64 {
        let n = self.bars.len() as isize;
        if n == 0 {
            return 0;
        }
        let i = i.max(0);
        if i < n {
            self.bars.get(i as usize).time
        } else {
            self.bars.get(n as usize - 1).time + (i - n + 1) as i64 * self.bar_secs
        }
    }

    /// Screen x of UTC time `t` (see `BarView::position_of_time`).
    pub fn x_of_time(&self, t: i64) -> f32 {
        if self.bars.is_empty() {
            return self.plot.right();
        }
        self.x(self.bars.position_of_time(t, self.bar_secs))
    }

    /// A price tag on the axis for the price at `y`. It joins the axis column, which keeps
    /// every tag clear of the others and is painted over the grid's price labels.
    pub fn axis_tag(&self, y: f32, text: &str, bg: Color32, fg: Color32) {
        self.labels.axis_tag(AxisTag::new(y, text.to_string(), bg, fg));
    }
}

/// Height of a one-line axis tag.
pub const TAG_H: f32 = 18.0;

/// A tag of height `h` centred on `y` in the price axis, kept inside it.
pub fn tag_rect(axis: Rect, y: f32, h: f32) -> Rect {
    let top = (y - h * 0.5).clamp(axis.top(), (axis.bottom() - h).max(axis.top()));
    Rect::from_min_size(Pos2::new(axis.left() + 2.0, top), Vec2::new(axis.width() - 4.0, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ChartOverlays;

    fn bar(time: i64) -> Candle {
        Candle { time, open: 1.0, high: 2.0, low: 0.5, close: 1.5, tick_volume: 1, spread: 1 }
    }

    #[test]
    fn the_view_applies_the_live_bar_without_copying() {
        let base = vec![bar(0), bar(60)];
        let updated = BarView::new(&base, Some(LiveBar::Update(Candle { close: 9.0, ..bar(60) })));
        assert_eq!((updated.len(), updated.get(1).close, updated.get(0).close), (2, 9.0, 1.5));
        let appended = BarView::new(&base, Some(LiveBar::Append(bar(120))));
        assert_eq!((appended.len(), appended.last().unwrap().time), (3, 120));
        assert_eq!(appended.index_at_or_before(119), Some(1));
        assert_eq!(appended.index_at_or_before(-1), None);
        assert_eq!(appended.index_containing(150, 60), Some(2));
        assert_eq!(BarView::new(&base, None).index_containing(150, 60), None, "after the last bar's period");
    }

    #[test]
    fn x_of_time_follows_bars_gaps_and_future_slots() {
        // Bars at 0, 60, 120, then a gap to 600. Spacing 10, newest bar at the right edge
        // (offset 0) of a 1000 px plot starting at x = 0: bar 3 centred at 995.
        let base = vec![bar(0), bar(60), bar(120), bar(600)];
        let view = BarView::new(&base, None);
        let snap = crate::demo::snapshot(crate::demo::DemoState::Normal, 1_796_800_000);
        let overlays = ChartOverlays::default();
        let ctx = egui::Context::default();
        let painter = Painter::new(ctx, egui::LayerId::background(), Rect::EVERYTHING);
        let plot = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 500.0));
        let f = ChartFrame {
            plot,
            price_axis: plot,
            time_axis: plot,
            time: TimeScale { bar_spacing: 10.0, right_offset: 0.0 },
            price: PriceMap { lo: 0.0, hi: 1.0, top: 0.0, height: 500.0 },
            bars: &view,
            tf: "M1",
            bar_secs: 60,
            first_bar: 0,
            last_bar: 3,
            hover: None,
            snap: &snap,
            overlays: &overlays,
            now: 0,
            focus: None,
            span: None,
            preview: None,
            releases: &[],
            click: None,
            tz_offset_secs: 0,
            ema20: &[],
            ema50: &[],
            painter: painter.clone(),
            axis_painter: painter,
            labels: Labels::default(),
        };
        // Bar 0 is centred at 965: its period spans 960..970.
        assert_eq!(f.x(0.0), 965.0);
        assert_eq!(f.x_of_time(0), 960.0);
        assert_eq!(f.x_of_time(30), 965.0);
        // Inside the gap after bar 2 (which ends at 180): pinned to bar 2's right edge.
        assert_eq!(f.x_of_time(300), 990.0);
        // Future: half a bar past the last bar's open is its centre; one bar on is the next slot.
        assert_eq!(f.x_of_time(630), 995.0);
        assert_eq!(f.x_of_time(690), 1005.0);
        // Before the first bar: one bar per minute.
        assert_eq!(f.x_of_time(-60), 950.0);
        assert_eq!((f.time_of_index(2), f.time_of_index(5)), (120, 720));
        assert_eq!(f.index_at(995.0), 3.0);
    }

    #[test]
    fn axis_tags_stay_inside_the_axis() {
        let axis = Rect::from_min_max(Pos2::new(900.0, 0.0), Pos2::new(972.0, 400.0));
        assert_eq!(tag_rect(axis, 200.0, 18.0).center().y, 200.0);
        assert_eq!(tag_rect(axis, -50.0, 18.0).top(), 0.0);
        assert_eq!(tag_rect(axis, 999.0, 18.0).bottom(), 400.0);
    }
}

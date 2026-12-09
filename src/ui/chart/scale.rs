//! The chart's time and price scales (design "The chart", Lightweight Charts semantics), as pure
//! maths with no egui state.
//!
//! Time: bars sit on a logical index axis (the oldest loaded bar is 0, the newest `last`); future
//! slots continue past `last`. A `TimeScale` is a bar spacing in pixels and a right offset in
//! bars (how far the newest bar sits from the right edge; negative when scrolled into history).
//! Price: auto-fit to the visible bars with margins, or a manual range once the user drags the
//! price axis.

/// Narrowest and widest bar spacing, in pixels.
pub const MIN_BAR_SPACING: f32 = 3.0;
pub const MAX_BAR_SPACING: f32 = 40.0;
/// A timeframe's first load shows this many bars and future slots (C2.3).
pub const FIRST_LOAD_BARS: f32 = 140.0;
pub const FIRST_LOAD_RIGHT_OFFSET: f32 = 30.0;
/// "Go to latest" leaves this many empty slots right of the newest bar (C2.1).
pub const LATEST_RIGHT_OFFSET: f32 = 8.0;
/// Future slots reach 14 days ahead, never more than this many bars (C2.9).
pub const MAX_FUTURE_SLOTS: usize = 1440;
const FUTURE_SPAN_SECS: i64 = 14 * 86_400;
/// Panning into history stops with this many bars still on screen at the left.
const MIN_BARS_ON_SCREEN: f32 = 2.0;
/// Older bars are requested once the left edge comes this close to the oldest loaded bar (A0.8).
const LOAD_OLDER_WITHIN_BARS: f32 = 20.0;

/// How many empty slots may follow the newest bar on a timeframe of `bar_secs`.
pub fn future_slots(bar_secs: i64) -> usize {
    ((FUTURE_SPAN_SECS / bar_secs.max(1)) as usize).min(MAX_FUTURE_SLOTS)
}

/// The horizontal view: bar spacing and right offset. Positions are in pixels from the plot's
/// left edge; `last` is the newest bar's logical index and `width` the plot width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeScale {
    pub bar_spacing: f32,
    pub right_offset: f32,
}

impl TimeScale {
    /// The view for a timeframe's first load: the last 140 bars plus 30 future slots.
    pub fn first_load(width: f32) -> Self {
        let bar_spacing = (width / (FIRST_LOAD_BARS + FIRST_LOAD_RIGHT_OFFSET)).clamp(MIN_BAR_SPACING, MAX_BAR_SPACING);
        Self { bar_spacing, right_offset: FIRST_LOAD_RIGHT_OFFSET }
    }

    /// Back to the newest bar, keeping the zoom.
    pub fn go_to_latest(&mut self) {
        self.right_offset = LATEST_RIGHT_OFFSET;
    }

    /// Centre x of logical index `index` (fractional indices allowed).
    pub fn x_of(&self, index: f32, last: f32, width: f32) -> f32 {
        width - (last + self.right_offset - index) * self.bar_spacing - self.bar_spacing * 0.5
    }

    /// The logical index whose bar is centred at `x` (fractional; round for the bar under it).
    pub fn index_at(&self, x: f32, last: f32, width: f32) -> f32 {
        last + self.right_offset - (width - x - self.bar_spacing * 0.5) / self.bar_spacing
    }

    /// Zooms by `factor` (above 1 widens bars) keeping the bar under `x` where it is. The
    /// spacing is clamped to 3-40 px.
    pub fn zoom_at(&mut self, x: f32, factor: f32, last: f32, width: f32) {
        let anchor = self.index_at(x, last, width);
        self.bar_spacing = (self.bar_spacing * factor).clamp(MIN_BAR_SPACING, MAX_BAR_SPACING);
        self.right_offset = (width - x - self.bar_spacing * 0.5) / self.bar_spacing + anchor - last;
    }

    /// A horizontal drag in the plot by `dx` pixels: the bars follow the pointer.
    pub fn pan(&mut self, dx: f32) {
        self.right_offset -= dx / self.bar_spacing;
    }

    /// A drag on the time axis from `x_from` to `x_to`: scales around the plot's right edge so
    /// the bar that was grabbed stays under the pointer (dragging left widens the bars).
    pub fn drag_axis(&mut self, x_from: f32, x_to: f32, width: f32) {
        let (from, to) = (width - x_from, width - x_to);
        if from > 1.0 && to > 1.0 {
            self.bar_spacing = (self.bar_spacing * to / from).clamp(MIN_BAR_SPACING, MAX_BAR_SPACING);
        }
    }

    /// Keeps the view inside its limits for `bars` loaded bars and `future` future slots: the
    /// right edge never passes the last future slot, and panning into history stops with a
    /// couple of bars still on screen.
    pub fn clamp(&mut self, bars: usize, future: usize) {
        self.bar_spacing = self.bar_spacing.clamp(MIN_BAR_SPACING, MAX_BAR_SPACING);
        let last = bars.saturating_sub(1) as f32;
        let min = (MIN_BARS_ON_SCREEN - 1.0 - last).min(0.0);
        self.right_offset = self.right_offset.clamp(min, future as f32);
    }

    /// The view that shows logical indices `from..=to` across `width`, centred (bar spacing
    /// clamped to 3-40 px, so a long stretch may not fit whole).
    pub fn fit(from: f32, to: f32, last: f32, width: f32) -> Self {
        let bars = (to - from + 1.0).max(1.0);
        let bar_spacing = (width / bars).clamp(MIN_BAR_SPACING, MAX_BAR_SPACING);
        let centre = (from + to) * 0.5;
        Self { bar_spacing, right_offset: (width * 0.5 - bar_spacing * 0.5) / bar_spacing + centre - last }
    }

    /// `count` new bars arrived after the newest one. Like Lightweight Charts, the view follows
    /// them only while the newest bar is on screen; scrolled back into history, the bars on
    /// screen stay where they are.
    pub fn on_new_bars(&mut self, count: usize) {
        // The newest bar's centre is past the right edge when the offset is below -0.5.
        if self.right_offset < -0.5 {
            self.right_offset -= count as f32;
        }
    }

    /// True when the left edge is close enough to the oldest loaded bar to load older ones.
    pub fn wants_older(&self, last: f32, width: f32) -> bool {
        self.index_at(0.0, last, width) < LOAD_OLDER_WITHIN_BARS
    }
}

/// Fraction of the plot height left empty above the visible bars in auto mode (room for news
/// dots), and below them.
pub const AUTO_MARGIN_TOP: f64 = 0.24;
pub const AUTO_MARGIN_BOTTOM: f64 = 0.10;
/// The smallest price span auto-fit shows, so a flat stretch does not zoom to noise.
const MIN_AUTO_SPAN: f64 = 0.5;
/// Dragging the price axis down by this fraction of the plot height doubles the price span.
const AXIS_DRAG_DOUBLING: f64 = 0.5;

/// The visible price range `[lo, hi]` for bars spanning `data_lo..data_hi`, with the auto
/// margins.
pub fn auto_fit(data_lo: f64, data_hi: f64) -> (f64, f64) {
    let (mut lo, mut hi) = (data_lo.min(data_hi), data_lo.max(data_hi));
    if hi - lo < MIN_AUTO_SPAN {
        let mid = (lo + hi) * 0.5;
        lo = mid - MIN_AUTO_SPAN * 0.5;
        hi = mid + MIN_AUTO_SPAN * 0.5;
    }
    let full = (hi - lo) / (1.0 - AUTO_MARGIN_TOP - AUTO_MARGIN_BOTTOM);
    (lo - full * AUTO_MARGIN_BOTTOM, hi + full * AUTO_MARGIN_TOP)
}

/// The vertical view: auto-fit (default) or a manual range the user set by dragging.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PriceScale {
    Auto,
    Manual { lo: f64, hi: f64 },
}

impl Default for PriceScale {
    fn default() -> Self {
        Self::Auto
    }
}

impl PriceScale {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }

    /// The range to draw: auto-fit to `data` (the visible bars' low and high), or the manual
    /// range. `None` in auto mode with no data.
    pub fn resolve(&self, data: Option<(f64, f64)>) -> Option<(f64, f64)> {
        match *self {
            Self::Auto => data.map(|(lo, hi)| auto_fit(lo, hi)),
            Self::Manual { lo, hi } => Some((lo, hi)),
        }
    }

    /// A drag on the price axis by `dy` pixels (down is positive) from the range `current`:
    /// down widens the span (bars shrink), up narrows it, around the range's middle. Turns
    /// auto off.
    pub fn drag_axis(&mut self, current: (f64, f64), dy: f32, plot_height: f32) {
        let (lo, hi) = current;
        let factor = 2f64.powf(dy as f64 / (plot_height.max(1.0) as f64 * AXIS_DRAG_DOUBLING));
        let mid = (lo + hi) * 0.5;
        let half = ((hi - lo) * 0.5 * factor).max(0.005);
        *self = Self::Manual { lo: mid - half, hi: mid + half };
    }

    /// A vertical drag in the plot by `dy` pixels: in manual mode the prices follow the pointer;
    /// in auto mode nothing happens (auto keeps fitting the bars).
    pub fn pan(&mut self, dy: f32, plot_height: f32) {
        if let Self::Manual { lo, hi } = self {
            let shift = dy as f64 * (*hi - *lo) / plot_height.max(1.0) as f64;
            *lo += shift;
            *hi += shift;
        }
    }

    /// Back to auto-fit (double-click on the price axis, the "A" button or the A key).
    pub fn set_auto(&mut self) {
        *self = Self::Auto;
    }
}

/// Maps prices to y and back for one frame: `lo` at the plot's bottom, `hi` at its top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceMap {
    pub lo: f64,
    pub hi: f64,
    pub top: f32,
    pub height: f32,
}

impl PriceMap {
    pub fn y_of(&self, price: f64) -> f32 {
        self.top + ((self.hi - price) / (self.hi - self.lo)) as f32 * self.height
    }

    pub fn price_at(&self, y: f32) -> f64 {
        self.hi - ((y - self.top) / self.height) as f64 * (self.hi - self.lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    const LAST: f32 = 99.0;
    const W: f32 = 1000.0;

    #[test]
    fn index_and_x_are_inverse_and_worked_by_hand() {
        let s = TimeScale { bar_spacing: 10.0, right_offset: 0.0 };
        // The newest bar is centred half a bar in from the right edge.
        assert!(close(s.x_of(99.0, LAST, W), 995.0));
        assert!(close(s.index_at(495.0, LAST, W), 49.0));
        let s = TimeScale { bar_spacing: 7.0, right_offset: -12.5 };
        for x in [0.0, 333.3, 999.0] {
            assert!(close(s.x_of(s.index_at(x, LAST, W), LAST, W), x));
        }
    }

    #[test]
    fn wheel_zoom_keeps_the_bar_under_the_cursor() {
        // Worked by hand: spacing 10, offset 0, x 495 shows index 49. Doubling the spacing must
        // move the offset to (1000 - 495 - 10) / 20 + 49 - 99 = -25.25.
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: 0.0 };
        s.zoom_at(495.0, 2.0, LAST, W);
        assert!(close(s.bar_spacing, 20.0));
        assert!(close(s.right_offset, -25.25));
        assert!(close(s.index_at(495.0, LAST, W), 49.0));
        for x in [10.0, 500.0, 990.0] {
            for factor in [1.3, 0.7, 4.0, 0.1] {
                let mut z = TimeScale { bar_spacing: 9.0, right_offset: 8.0 };
                let before = z.index_at(x, LAST, W);
                z.zoom_at(x, factor, LAST, W);
                assert!(close(z.index_at(x, LAST, W), before), "x {x} factor {factor}");
            }
        }
    }

    #[test]
    fn bar_spacing_stays_between_3_and_40() {
        let mut s = TimeScale { bar_spacing: 9.0, right_offset: 8.0 };
        s.zoom_at(500.0, 100.0, LAST, W);
        assert_eq!(s.bar_spacing, MAX_BAR_SPACING);
        s.zoom_at(500.0, 0.0001, LAST, W);
        assert_eq!(s.bar_spacing, MIN_BAR_SPACING);
        s.drag_axis(10.0, 990.0, W);
        assert_eq!(s.bar_spacing, MIN_BAR_SPACING);
        assert_eq!((MIN_BAR_SPACING, MAX_BAR_SPACING), (3.0, 40.0));
    }

    #[test]
    fn first_load_shows_140_bars_and_30_future_slots_and_go_to_latest_leaves_8() {
        let s = TimeScale::first_load(1700.0);
        assert_eq!(s, TimeScale { bar_spacing: 10.0, right_offset: 30.0 });
        // 140 bars + 30 slots fill the width exactly.
        assert!(close(s.x_of(LAST - 139.0, LAST, 1700.0) - 5.0, 0.0));
        assert_eq!(TimeScale::first_load(300.0).bar_spacing, 3.0, "clamped on a narrow plot");
        let mut s = TimeScale { bar_spacing: 17.0, right_offset: -400.0 };
        s.go_to_latest();
        assert_eq!(s, TimeScale { bar_spacing: 17.0, right_offset: 8.0 }, "zoom is kept");
    }

    #[test]
    fn future_slots_reach_14_days_and_cap_at_1440() {
        assert_eq!(future_slots(60), 1440);
        assert_eq!(future_slots(300), 1440);
        assert_eq!(future_slots(900), 1344);
        assert_eq!(future_slots(3600), 336);
        assert_eq!(future_slots(14_400), 84);
        assert_eq!(future_slots(86_400), 14);
    }

    #[test]
    fn panning_stops_at_the_last_future_slot_and_before_history_runs_out() {
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: 8.0 };
        s.pan(-1.0e7); // drag far left: towards the future
        s.clamp(3000, 1440);
        assert_eq!(s.right_offset, 1440.0);
        s.pan(1.0e7); // drag far right: into history
        s.clamp(3000, 1440);
        assert_eq!(s.right_offset, -2998.0, "two bars stay on screen at the right edge");
        // Dragging right by one bar moves the view one bar into history.
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: 8.0 };
        s.pan(10.0);
        assert!(close(s.right_offset, 7.0));
    }

    #[test]
    fn time_axis_drag_keeps_the_grabbed_bar_under_the_pointer() {
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: 0.0 };
        let grabbed = s.index_at(500.0, LAST, W);
        s.drag_axis(500.0, 750.0, W);
        assert!(close(s.bar_spacing, 5.0), "dragging right halves the spacing here");
        assert_eq!(s.right_offset, 0.0, "anchored on the right edge");
        assert!(close(s.index_at(750.0, LAST, W), grabbed));
        s.drag_axis(750.0, 500.0, W);
        assert!(close(s.bar_spacing, 10.0), "dragging left widens back");
    }

    #[test]
    fn older_bars_are_wanted_near_the_left_end() {
        let s = TimeScale { bar_spacing: 10.0, right_offset: 0.0 };
        // Left edge shows index 99 - 99.5 = -0.5 with 100 bars: wanted.
        assert!(s.wants_older(LAST, W));
        // With 3000 bars the left edge shows 2899.5: not wanted.
        assert!(!s.wants_older(2999.0, W));
        // Scrolled back: left edge at 2999 - 2870 - 99.5 = 29.5 (not yet), then 19.5 (wanted).
        assert!(!TimeScale { bar_spacing: 10.0, right_offset: -2870.0 }.wants_older(2999.0, W));
        assert!(TimeScale { bar_spacing: 10.0, right_offset: -2880.0 }.wants_older(2999.0, W));
    }

    #[test]
    fn fit_shows_a_range_centred_across_the_width() {
        // 100 bars (100..=199) of 300 across 1000 px: 10 px each, 199 at the right edge.
        let s = TimeScale::fit(100.0, 199.0, 299.0, W);
        assert!(close(s.bar_spacing, 10.0) && close(s.right_offset, -100.0), "{s:?}");
        assert!(close(s.x_of(100.0, 299.0, W), 5.0) && close(s.x_of(199.0, 299.0, W), 995.0));
        // Too many bars for 3 px: clamped, still centred on the middle (149.5 at x 500).
        let s = TimeScale::fit(0.0, 999.0, 999.0, W);
        assert_eq!(s.bar_spacing, MIN_BAR_SPACING);
        assert!(close(s.x_of(499.5, 999.0, W), 500.0));
        // Into the future slots works the same.
        let s = TimeScale::fit(290.0, 309.0, 299.0, W);
        assert!(close(s.x_of(299.5, 299.0, W), 500.0) && close(s.x_of(309.0, 299.0, W), 880.0) && close(s.bar_spacing, 40.0), "{s:?}");
    }

    #[test]
    fn new_bars_move_the_view_only_while_the_newest_bar_is_on_screen() {
        // At the newest bars (offset 8): a new bar keeps the offset, so the view follows it.
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: 8.0 };
        s.on_new_bars(1);
        assert_eq!(s.right_offset, 8.0);
        // The newest bar just on screen (its centre at the right edge's half bar): follows.
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: -0.5 };
        s.on_new_bars(1);
        assert_eq!(s.right_offset, -0.5);
        // Scrolled back 300 bars: the bars on screen stay put. After two new bars the
        // newest bar is two more bars past the right edge; the bar under x 500 stays.
        let mut s = TimeScale { bar_spacing: 10.0, right_offset: -300.0 };
        let before = s.index_at(500.0, LAST, W);
        s.on_new_bars(2);
        assert_eq!(s.right_offset, -302.0);
        assert!(close(s.index_at(500.0, LAST + 2.0, W), before));
    }

    #[test]
    fn auto_fit_leaves_24_percent_above_and_10_percent_below() {
        // Bars span 100..166 (66 = 66% of the height), so the full span is 100.
        let (lo, hi) = auto_fit(100.0, 166.0);
        assert!((lo - 90.0).abs() < 1e-9 && (hi - 190.0).abs() < 1e-9, "{lo} {hi}");
        let (lo, hi) = auto_fit(50.0, 50.0);
        assert!(hi > lo && (hi - lo - MIN_AUTO_SPAN / 0.66).abs() < 1e-9, "a flat stretch gets the minimum span");
    }

    #[test]
    fn dragging_the_price_axis_scales_and_turns_auto_off() {
        let mut p = PriceScale::default();
        assert!(p.is_auto());
        // Dragging down half the plot height doubles the span around the middle (140).
        p.drag_axis((90.0, 190.0), 250.0, 500.0);
        assert_eq!(p, PriceScale::Manual { lo: 40.0, hi: 240.0 });
        // Dragging up narrows it.
        let mut q = PriceScale::default();
        q.drag_axis((90.0, 190.0), -250.0, 500.0);
        assert_eq!(q, PriceScale::Manual { lo: 115.0, hi: 165.0 });
        // The manual range no longer follows the data.
        assert_eq!(p.resolve(Some((0.0, 1.0))), Some((40.0, 240.0)));
    }

    #[test]
    fn double_click_or_a_restores_auto() {
        let mut p = PriceScale::Manual { lo: 1.0, hi: 2.0 };
        p.set_auto();
        assert!(p.is_auto());
        assert_eq!(p.resolve(Some((100.0, 166.0))), Some(auto_fit(100.0, 166.0)));
        assert_eq!(p.resolve(None), None);
    }

    #[test]
    fn plot_vertical_drag_pans_price_only_in_manual_mode() {
        let mut auto = PriceScale::Auto;
        auto.pan(50.0, 500.0);
        assert_eq!(auto, PriceScale::Auto);
        // Manual 90..190 on 500 px: 50 px down shows prices 10 higher at the same y.
        let mut manual = PriceScale::Manual { lo: 90.0, hi: 190.0 };
        manual.pan(50.0, 500.0);
        assert_eq!(manual, PriceScale::Manual { lo: 100.0, hi: 200.0 });
    }

    #[test]
    fn price_map_puts_hi_at_the_top_and_lo_at_the_bottom() {
        let m = PriceMap { lo: 90.0, hi: 190.0, top: 20.0, height: 500.0 };
        assert!(close(m.y_of(190.0), 20.0));
        assert!(close(m.y_of(90.0), 520.0));
        assert!(close(m.y_of(140.0), 270.0));
        assert!((m.price_at(270.0) - 140.0).abs() < 1e-9);
    }
}

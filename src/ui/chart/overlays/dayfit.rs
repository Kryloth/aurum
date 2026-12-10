//! The maths behind day and week shading (C2.18-C2.19), ported from the old app's
//! `waves.ts`: a least-squares line through the candles' midpoints (the "AVG" arrow), a
//! channel at the 90th / 10th percentile of highs and lows around it, swing pivots and the
//! wave legs between them, and the readout card's figures.

use crate::model::Candle;

/// One swing leg, pivot to pivot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    pub t0: i64,
    pub p0: f64,
    pub t1: i64,
    pub p1: f64,
}

impl Wave {
    pub fn change(&self) -> f64 {
        self.p1 - self.p0
    }
}

/// A turning point: the time and price of a swing high or low.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pivot {
    pub time: i64,
    pub price: f64,
}

/// Everything the shading and the readout card draw for one span.
#[derive(Debug, Clone, PartialEq)]
pub struct DayFit {
    /// The fitted line from the first to the last candle (equal to the first candle's open
    /// and the last close when there are too few candles to fit).
    pub t0: i64,
    pub p0: f64,
    pub t1: i64,
    pub p1: f64,
    /// The channel: offsets from the line (upper above, lower below, so `lower <= 0`).
    pub upper: f64,
    pub lower: f64,
    pub waves: Vec<Wave>,
    /// The first candle's open and the last candle's close.
    pub start_price: f64,
    pub end_price: f64,
    pub high: f64,
    pub low: f64,
    pub candles: usize,
    /// Mean high-to-low of a candle.
    pub avg_range: f64,
}

/// The value at fraction `p` of `vals` sorted (nearest rank, as the old app).
pub fn percentile(vals: &[f64], p: f64) -> f64 {
    let mut sorted = vals.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// Swings big enough to see: a turn counts once price reverses by `dev` from the extreme.
pub fn swing_pivots(bars: &[Candle], dev: f64) -> Vec<Pivot> {
    #[derive(PartialEq)]
    enum Mode {
        None,
        Up,
        Down,
    }
    let Some(first) = bars.first() else { return Vec::new() };
    let mut pivots = Vec::new();
    let mut mode = Mode::None;
    let (mut hi, mut hi_t, mut lo, mut lo_t) = (first.high, first.time, first.low, first.time);
    for b in bars {
        match mode {
            Mode::None => {
                if b.high >= hi {
                    (hi, hi_t) = (b.high, b.time);
                }
                if b.low <= lo {
                    (lo, lo_t) = (b.low, b.time);
                }
                if hi - lo < dev {
                    continue;
                }
                if hi_t >= lo_t {
                    pivots.push(Pivot { time: lo_t, price: lo });
                    mode = Mode::Up;
                    (hi, hi_t) = (b.high, b.time);
                } else {
                    pivots.push(Pivot { time: hi_t, price: hi });
                    mode = Mode::Down;
                    (lo, lo_t) = (b.low, b.time);
                }
            }
            Mode::Up => {
                if b.high >= hi {
                    (hi, hi_t) = (b.high, b.time);
                }
                if hi - b.low >= dev {
                    pivots.push(Pivot { time: hi_t, price: hi });
                    mode = Mode::Down;
                    (lo, lo_t) = (b.low, b.time);
                }
            }
            Mode::Down => {
                if b.low <= lo {
                    (lo, lo_t) = (b.low, b.time);
                }
                if b.high - lo >= dev {
                    pivots.push(Pivot { time: lo_t, price: lo });
                    mode = Mode::Up;
                    (hi, hi_t) = (b.high, b.time);
                }
            }
        }
    }
    match mode {
        Mode::Up => pivots.push(Pivot { time: hi_t, price: hi }),
        Mode::Down => pivots.push(Pivot { time: lo_t, price: lo }),
        Mode::None => {}
    }
    pivots
}

/// The span's wave legs: pivots at a reversal of 20% of the span's range, widened by 1.3x
/// until there are at most 7 (up to 45%), or 12% when 20% finds fewer than 3. Fewer than two
/// legs is no waves at all.
pub fn day_waves(bars: &[Candle], range: f64) -> Vec<Wave> {
    if bars.len() < 2 || range <= 0.0 {
        return Vec::new();
    }
    let mut dev = range * 0.2;
    let mut pivots = swing_pivots(bars, dev);
    while pivots.len() > 7 && dev < range * 0.45 {
        dev *= 1.3;
        pivots = swing_pivots(bars, dev);
    }
    if pivots.len() < 3 {
        let finer = swing_pivots(bars, range * 0.12);
        if (3..=7).contains(&finer.len()) {
            pivots = finer;
        }
    }
    let waves: Vec<Wave> = pivots
        .windows(2)
        .filter(|w| w[1].time > w[0].time)
        .map(|w| Wave { t0: w[0].time, p0: w[0].price, t1: w[1].time, p1: w[1].price })
        .collect();
    if waves.len() >= 2 {
        waves
    } else {
        Vec::new()
    }
}

/// The fit for the candles of one span (already cut to it, the live bar applied). `None`
/// without candles.
pub fn fit_day(bars: &[Candle]) -> Option<DayFit> {
    let (first, last) = (bars.first()?, bars.last()?);
    let n = bars.len() as f64;
    let high = bars.iter().map(|b| b.high).fold(f64::NEG_INFINITY, f64::max);
    let low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let mut fit = DayFit {
        t0: first.time,
        p0: first.open,
        t1: last.time,
        p1: last.close,
        upper: 0.0,
        lower: 0.0,
        waves: Vec::new(),
        start_price: first.open,
        end_price: last.close,
        high,
        low,
        candles: bars.len(),
        avg_range: bars.iter().map(|b| b.high - b.low).sum::<f64>() / n,
    };
    if bars.len() < 2 {
        return Some(fit);
    }
    // Least squares of the midpoints against time, measured from the first candle so the
    // sums stay small.
    let x = |b: &Candle| (b.time - first.time) as f64;
    let mid = |b: &Candle| (b.high + b.low) * 0.5;
    let (sx, sy) = bars.iter().fold((0.0, 0.0), |(sx, sy), b| (sx + x(b), sy + mid(b)));
    let (sxy, sxx) = bars.iter().fold((0.0, 0.0), |(sxy, sxx), b| (sxy + x(b) * mid(b), sxx + x(b) * x(b)));
    let den = n * sxx - sx * sx;
    if den == 0.0 {
        return Some(fit);
    }
    let slope = (n * sxy - sx * sy) / den;
    let intercept = (sy - slope * sx) / n;
    let line = |b: &Candle| intercept + slope * x(b);
    let above: Vec<f64> = bars.iter().map(|b| b.high - line(b)).collect();
    let below: Vec<f64> = bars.iter().map(|b| b.low - line(b)).collect();
    fit.p0 = intercept;
    fit.p1 = line(last);
    // A high percentile, so one news spike does not blow the whole channel open.
    fit.upper = percentile(&above, 0.9);
    fit.lower = percentile(&below, 0.1);
    fit.waves = day_waves(bars, high - low);
    Some(fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A candle at minute `i` with this high and low (open at the low, close at the high).
    fn hl(i: i64, high: f64, low: f64) -> Candle {
        Candle { time: i * 60, open: low, high, low, close: high, tick_volume: 1, spread: 1 }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_avg_line_is_the_least_squares_fit_of_the_midpoints() {
        // Midpoints 1, 3, 2, 4 at minutes 0..3. By hand (x in bars): mean x 1.5, mean y 2.5,
        // Sxy = 4, Sxx = 5, so the slope is 0.8 a bar and the line runs 1.3 -> 3.7.
        let bars = [hl(0, 1.5, 0.5), hl(1, 3.5, 2.5), hl(2, 2.5, 1.5), hl(3, 4.5, 3.5)];
        let f = fit_day(&bars).unwrap();
        assert!(close(f.p0, 1.3) && close(f.p1, 3.7), "{f:?}");
        assert_eq!((f.t0, f.t1), (0, 180));
        assert_eq!((f.start_price, f.end_price, f.high, f.low, f.candles), (0.5, 4.5, 4.5, 0.5, 4));
        assert!(close(f.avg_range, 1.0));
    }

    #[test]
    fn the_channel_sits_at_the_90th_and_10th_percentile_around_the_line() {
        // Midpoints exactly on a line (1, 2, 3, 4) with half-ranges 0.5, 1.0, 0.25, 0.75: highs
        // sit 0.25..1.0 above it. Nearest rank of 4 values at 0.9 is index round(2.7) = 3, the
        // largest (1.0); at 0.1 it is index 0, the deepest low (-1.0).
        let bars = [hl(0, 1.5, 0.5), hl(1, 3.0, 1.0), hl(2, 3.25, 2.75), hl(3, 4.75, 3.25)];
        let f = fit_day(&bars).unwrap();
        assert!(close(f.p0, 1.0) && close(f.p1, 4.0), "{f:?}");
        assert!(close(f.upper, 1.0) && close(f.lower, -1.0), "{f:?}");
        assert_eq!(percentile(&[5.0, 1.0, 4.0, 2.0, 3.0], 0.5), 3.0);
        assert_eq!(percentile(&[5.0, 1.0, 4.0, 2.0, 3.0], 0.9), 5.0);
    }

    #[test]
    fn one_candle_is_a_flat_fit_from_open_to_close() {
        let f = fit_day(&[hl(0, 2.0, 1.0)]).unwrap();
        assert_eq!((f.p0, f.p1, f.upper, f.lower, f.waves.len()), (1.0, 2.0, 0.0, 0.0, 0));
        assert_eq!(fit_day(&[]), None);
    }

    /// Up to 14, down to 8, up to 15 (worked by hand in the tests below).
    fn zigzag() -> Vec<Candle> {
        vec![hl(0, 10.0, 9.0), hl(1, 12.0, 11.0), hl(2, 14.0, 13.0), hl(3, 12.0, 11.0), hl(4, 10.0, 8.0), hl(5, 13.0, 12.0), hl(6, 15.0, 14.0)]
    }

    #[test]
    fn pivots_turn_once_price_reverses_by_the_threshold() {
        // dev 3: the low 9 counts once the high reaches 12; the high 14 once a low of 11 is
        // 3 under it; the low 8 once a high of 13 is 5 over it; the last leg ends at 15.
        let p = swing_pivots(&zigzag(), 3.0);
        let got: Vec<(i64, f64)> = p.iter().map(|p| (p.time / 60, p.price)).collect();
        assert_eq!(got, vec![(0, 9.0), (2, 14.0), (4, 8.0), (6, 15.0)]);
        // dev 7 is never reached by a reversal: only the first swing and its end.
        let got: Vec<(i64, f64)> = swing_pivots(&zigzag(), 7.0).iter().map(|p| (p.time / 60, p.price)).collect();
        assert_eq!(got, vec![(4, 8.0), (6, 15.0)]);
    }

    #[test]
    fn waves_are_the_legs_between_pivots() {
        // Range 7 (8..15): 20% is 1.4, which finds the same four pivots, so three legs.
        let w = day_waves(&zigzag(), 7.0);
        let got: Vec<(i64, i64, f64)> = w.iter().map(|w| (w.t0 / 60, w.t1 / 60, w.change())).collect();
        assert_eq!(got, vec![(0, 2, 5.0), (2, 4, -6.0), (4, 6, 7.0)]);
        // A straight climb of thin candles has one leg, which is no waves.
        let climb: Vec<Candle> = (0..6).map(|i| hl(i, 10.0 + i as f64, 9.9 + i as f64)).collect();
        assert_eq!(day_waves(&climb, 5.1), vec![]);
        // As in the old app, a candle's own height counts as a reversal: tall candles that
        // climb a dollar each but span a dollar each read as small waves at the 12% fallback.
        let tall: Vec<Candle> = (0..6).map(|i| hl(i, 10.0 + i as f64, 9.0 + i as f64)).collect();
        assert_eq!(day_waves(&tall, 6.0).len(), 3);
    }
}

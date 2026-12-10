//! Market facts for the top strip, computed in the engine (design "Data and engine work"):
//! the 24h, Today and Week anchors (B1.3-B1.5), the spread's state against its recent median
//! (B1.6), and whether the MCP data server is alive (B1.11). Pure functions; the engine feeds them.

use crate::model::Candle;
use std::collections::VecDeque;

/// Price changes the top strip shows, in quote currency (dollars of gold move).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Anchors {
    /// The last M1 close minus the last close at least 24 hours before that bar, to the cent: the
    /// old app's rule (`analytics.py`), so a weekend still shows Friday's 24 hours (B1.3).
    pub change_24h: Option<f64>,
    /// Open of the first H1 bar at or after local midnight (B1.4).
    pub today_open: Option<f64>,
    /// Open of the first H1 bar at or after Monday 00:00 local (B1.5).
    pub week_open: Option<f64>,
}

#[cfg_attr(not(test), expect(dead_code, reason = "the top strip uses it in Phase 5 part C; delete this line once used"))]
impl Anchors {
    pub fn today_change(&self, price: f64) -> Option<f64> {
        self.today_open.map(|o| price - o)
    }

    pub fn week_change(&self, price: f64) -> Option<f64> {
        self.week_open.map(|o| price - o)
    }
}

/// Local midnight (UTC seconds) of the day `now_utc` falls in, at `tz_offset_mins`.
pub fn local_day_start(now_utc: i64, tz_offset_mins: i32) -> i64 {
    let off = tz_offset_mins as i64 * 60;
    (now_utc + off).div_euclid(86_400) * 86_400 - off
}

/// Local Monday 00:00 (UTC seconds) of the week `now_utc` falls in.
pub fn local_week_start(now_utc: i64, tz_offset_mins: i32) -> i64 {
    let off = tz_offset_mins as i64 * 60;
    let day = (now_utc + off).div_euclid(86_400);
    // 1970-01-01 was a Thursday: day 0 is weekday 3 counting Monday as 0.
    let weekday = (day + 3).rem_euclid(7);
    (day - weekday) * 86_400 - off
}

/// The open of the first bar at or after `from`.
fn open_at(bars: &[Candle], from: i64) -> Option<f64> {
    let i = bars.partition_point(|b| b.time < from);
    bars.get(i).map(|b| b.open)
}

/// The anchors at `now_utc`. Bars are in time order, as the candle store keeps them.
pub fn anchors(m1: &[Candle], h1: &[Candle], now_utc: i64, tz_offset_mins: i32) -> Anchors {
    let change_24h = m1.last().and_then(|last| {
        let old = m1.partition_point(|b| b.time <= last.time - 86_400);
        let base = m1[..old].last()?;
        Some(((last.close - base.close) * 100.0).round() / 100.0)
    });
    Anchors {
        change_24h,
        today_open: open_at(h1, local_day_start(now_utc, tz_offset_mins)),
        week_open: open_at(h1, local_week_start(now_utc, tz_offset_mins)),
    }
}

/// How the spread compares with its recent median (B1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpreadState {
    Normal,
    /// At least 1.3 times the median.
    Wider,
    /// At least 2.0 times the median.
    Wide,
}

/// The last `SPREAD_WINDOW` spreads seen since Aurum started.
#[derive(Debug, Default)]
pub struct SpreadTracker {
    seen: VecDeque<f64>,
}

pub const SPREAD_WINDOW: usize = 600;
/// Fewer spreads than this and there is no usual spread yet.
pub const SPREAD_MIN_SAMPLES: usize = 10;

impl SpreadTracker {
    pub fn push(&mut self, spread: f64) {
        if !spread.is_finite() || spread < 0.0 {
            return;
        }
        if self.seen.len() == SPREAD_WINDOW {
            self.seen.pop_front();
        }
        self.seen.push_back(spread);
    }

    /// The median of the spreads seen, once there are enough of them.
    pub fn median(&self) -> Option<f64> {
        if self.seen.len() < SPREAD_MIN_SAMPLES {
            return None;
        }
        let mut v: Vec<f64> = self.seen.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
    }

    pub fn state(&self, spread: f64) -> SpreadState {
        spread_state(spread, self.median())
    }
}

/// Spreads are compared to a millionth, so a 0.13 spread computed as 3700.24 - 3700.11
/// (0.129999...) still counts as 1.3 times a 0.10 median.
pub fn spread_state(spread: f64, median: Option<f64>) -> SpreadState {
    let spread = (spread * 1e6).round() / 1e6;
    match median.filter(|m| *m > 0.0) {
        Some(m) if spread >= 2.0 * m => SpreadState::Wide,
        Some(m) if spread >= 1.3 * m => SpreadState::Wider,
        _ => SpreadState::Normal,
    }
}

/// The spread as the top strip shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpreadView {
    pub bid: f64,
    pub ask: f64,
    pub median: Option<f64>,
    pub state: SpreadState,
}

/// The `meta` key `Aurum.exe --mcp` refreshes every `MCP_HEARTBEAT_SECS`.
pub const MCP_HEARTBEAT_KEY: &str = "mcp.heartbeat";
pub const MCP_HEARTBEAT_SECS: u64 = 15;

/// The MCP data server counts as connected while its heartbeat is at most 45 s old (B1.11).
#[cfg_attr(not(test), expect(dead_code, reason = "the top strip uses it in Phase 5 part C; delete this line once used"))]
pub fn mcp_connected(heartbeat_utc: Option<i64>, now_utc: i64) -> bool {
    heartbeat_utc.is_some_and(|t| now_utc - t <= 45)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, open: f64, close: f64) -> Candle {
        Candle { time, open, high: open.max(close), low: open.min(close), close, tick_volume: 1, spread: 0 }
    }

    // Wednesday 2026-12-09 12:00 UTC. At UTC+7 that is 19:00 local, Wednesday.
    const NOW: i64 = 1_796_817_600;

    #[test]
    fn local_day_and_week_starts() {
        // Local midnight at UTC+7 is 17:00 UTC the day before: 2026-12-08 17:00 UTC.
        assert_eq!(local_day_start(NOW, 420), 1_796_749_200);
        // At UTC it is 2026-12-09 00:00.
        assert_eq!(local_day_start(NOW, 0), 1_796_774_400);
        // Monday 2026-12-07 00:00 local at UTC+7 is 2026-12-06 17:00 UTC.
        assert_eq!(local_week_start(NOW, 420), 1_796_576_400);
        // West of UTC: at UTC-5, NOW is 07:00 Wednesday; Monday 00:00 local is 2026-12-07 05:00 UTC.
        assert_eq!(local_week_start(NOW, -300), 1_796_619_600);
        // A Monday itself starts its own week.
        assert_eq!(local_week_start(1_796_576_400 + 3600, 420), 1_796_576_400);
    }

    #[test]
    fn today_and_week_open_at_the_first_h1_bar_from_their_start() {
        let day = local_day_start(NOW, 420);
        let week = local_week_start(NOW, 420);
        // A gap: no bar exactly at Monday 00:00 local; the first one after it counts.
        let h1 = vec![bar(week - 3600, 3700.0, 3701.0), bar(week + 7200, 3710.0, 3712.0), bar(day, 3760.0, 3761.0), bar(day + 3600, 3765.0, 3768.0)];
        let a = anchors(&[], &h1, NOW, 420);
        assert_eq!(a.week_open, Some(3710.0));
        assert_eq!(a.today_open, Some(3760.0));
        assert!((a.today_change(3773.46).unwrap() - 13.46).abs() < 1e-9);
        assert!((a.week_change(3773.46).unwrap() - 63.46).abs() < 1e-9);
        // No bar yet today: no Today figure.
        assert_eq!(anchors(&[], &h1[..2], NOW, 420).today_open, None);
    }

    #[test]
    fn the_24h_change_is_against_the_last_close_a_day_before_the_last_bar() {
        // The last bar opens at NOW - 60; a day before it is NOW - 86_460. The bar opening exactly
        // then counts, the one after it does not (the old app compared bar times).
        let last = NOW - 60;
        let m1 = vec![bar(last - 86_520, 3700.0, 3701.0), bar(last - 86_400, 3701.0, 3702.5), bar(last - 86_340, 3702.5, 3703.0), bar(last, 3770.0, 3771.004)];
        // 3771.004 - 3702.5 = 68.504, to the cent 68.5.
        assert_eq!(anchors(&m1, &[], NOW, 420).change_24h, Some(68.5));
        // A weekend: the feed stopped two days ago, and the change is still Friday's 24 hours.
        assert_eq!(anchors(&m1, &[], NOW + 2 * 86_400, 420).change_24h, Some(68.5));
        // History shorter than a day: unknown.
        assert_eq!(anchors(&m1[2..], &[], NOW, 420).change_24h, None);
        assert_eq!(anchors(&[], &[], NOW, 420).change_24h, None);
    }

    #[test]
    fn spread_states_at_their_thresholds() {
        let m = Some(0.10);
        assert_eq!(spread_state(0.129, m), SpreadState::Normal);
        assert_eq!(spread_state(0.13, m), SpreadState::Wider);
        assert_eq!(spread_state(0.199, m), SpreadState::Wider);
        assert_eq!(spread_state(0.20, m), SpreadState::Wide);
        assert_eq!(spread_state(5.0, None), SpreadState::Normal, "no usual spread yet");
        // A real spread is a difference of two prices: 3700.24 - 3700.11 is 0.1299999999996544.
        assert!(3700.24 - 3700.11 < 0.13);
        assert_eq!(spread_state(3700.24 - 3700.11, m), SpreadState::Wider);
    }

    #[test]
    fn the_tracker_keeps_the_last_600_and_takes_their_median() {
        let mut t = SpreadTracker::default();
        for s in [0.10; 9] {
            t.push(s);
        }
        assert_eq!(t.median(), None, "nine spreads are not enough");
        t.push(0.30);
        // Ten: 0.10 x 9 and 0.30, an even count: (0.10 + 0.10) / 2.
        assert_eq!(t.median(), Some(0.10));
        assert_eq!(t.state(0.25), SpreadState::Wide);
        // After 600 spreads of 0.14 the old ones are gone.
        for _ in 0..600 {
            t.push(0.14);
        }
        assert_eq!(t.median(), Some(0.14));
        t.push(f64::NAN);
        t.push(-1.0);
        assert_eq!(t.median(), Some(0.14), "bad spreads are ignored");
        // An even count with two middles: 1, 2, 3, 4 ... 10 has median (5 + 6) / 2.
        let mut u = SpreadTracker::default();
        for s in 1..=10 {
            u.push(s as f64);
        }
        assert_eq!(u.median(), Some(5.5));
    }

    #[test]
    fn mcp_counts_as_connected_for_45_seconds() {
        assert!(mcp_connected(Some(NOW - 45), NOW));
        assert!(!mcp_connected(Some(NOW - 46), NOW));
        assert!(!mcp_connected(None, NOW));
    }
}

//! Axis ticks and labels: nice price steps (1 / 2 / 2.5 / 5 x 10^n) and time labels that follow
//! the zoom (year, month, day, HH:MM) in the configured time zone offset. Pure functions.

use chrono::{DateTime, Datelike, NaiveDateTime};

/// The smallest step of 1, 2, 2.5 or 5 x 10^n that is at least `raw`.
pub fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    let pow = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * pow)
        .find(|s| *s >= raw * (1.0 - 1e-9))
        .unwrap_or(10.0 * pow)
}

/// Gold's price step: grid lines never go finer than a cent.
const MIN_PRICE_STEP: f64 = 0.01;

/// Grid prices between `lo` and `hi`: multiples of a nice step, at least `min_px` apart on a
/// plot `height` pixels tall.
pub fn price_ticks(lo: f64, hi: f64, height: f32, min_px: f32) -> Vec<f64> {
    let lines = (height / min_px).max(1.0) as f64;
    let step = nice_step((hi - lo) / lines).max(MIN_PRICE_STEP);
    let (first, last) = ((lo / step - 1e-9).ceil() as i64, (hi / step + 1e-9).floor() as i64);
    (first..=last).map(|k| k as f64 * step).collect()
}

/// A labelled bar on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeTick {
    /// Index into the `times` slice given to `time_ticks`.
    pub index: usize,
    pub text: String,
}

/// The calendar steps time labels can fall on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TimeStep {
    Secs(i64),
    /// Days of the month 1, 1 + k, 1 + 2k, ...
    Days(u32),
    Months(u32),
    Years(i32),
}

const TIME_STEPS: [TimeStep; 23] = [
    TimeStep::Secs(60),
    TimeStep::Secs(120),
    TimeStep::Secs(300),
    TimeStep::Secs(600),
    TimeStep::Secs(900),
    TimeStep::Secs(1800),
    TimeStep::Secs(3600),
    TimeStep::Secs(7200),
    TimeStep::Secs(10_800),
    TimeStep::Secs(14_400),
    TimeStep::Secs(21_600),
    TimeStep::Secs(28_800),
    TimeStep::Secs(43_200),
    TimeStep::Days(1),
    TimeStep::Days(7),
    TimeStep::Days(15),
    TimeStep::Months(1),
    TimeStep::Months(3),
    TimeStep::Months(6),
    TimeStep::Years(1),
    TimeStep::Years(2),
    TimeStep::Years(5),
    TimeStep::Years(10),
];

impl TimeStep {
    fn approx_secs(self) -> f64 {
        match self {
            Self::Secs(s) => s as f64,
            Self::Days(d) => d as f64 * 86_400.0,
            Self::Months(m) => m as f64 * 30.44 * 86_400.0,
            Self::Years(y) => y as f64 * 365.25 * 86_400.0,
        }
    }

    /// Sub-day steps must be whole multiples of the bar, so labels fall evenly.
    fn fits(self, bar_secs: i64) -> bool {
        match self {
            Self::Secs(s) => bar_secs < 86_400 && s % bar_secs == 0,
            _ => true,
        }
    }

    /// Which step-sized bucket a local time falls in; a label goes where the bucket changes.
    fn bucket(self, local: &NaiveDateTime) -> i64 {
        let (y, m0, d0) = (local.year() as i64, local.month0() as i64, local.day0() as i64);
        match self {
            Self::Secs(s) => local.and_utc().timestamp().div_euclid(s),
            Self::Days(k) => (y * 12 + m0) * 100 + d0 / k as i64,
            Self::Months(k) => y * 100 + m0 / k as i64,
            Self::Years(k) => y.div_euclid(k as i64),
        }
    }
}

fn local(t: i64, offset_secs: i64) -> NaiveDateTime {
    DateTime::from_timestamp(t + offset_secs, 0).unwrap_or_default().naive_utc()
}

/// Time labels for consecutive slots at `times` (bar open times, UTC seconds), `spacing` px
/// apart, at least `min_px` apart, in local time `offset_secs` from UTC. A label sits on the
/// first slot of each calendar step chosen for the zoom and names the largest unit that changed
/// there: the year ("2027"), the month ("Feb"), the day ("10") or else the time ("14:30").
/// Slot 0 is never labelled (it has no predecessor); pass one slot before the view.
pub fn time_ticks(times: &[i64], offset_secs: i64, bar_secs: i64, spacing: f32, min_px: f32) -> Vec<TimeTick> {
    let step = TIME_STEPS
        .into_iter()
        .filter(|s| s.fits(bar_secs))
        .find(|s| s.approx_secs() / bar_secs as f64 * spacing as f64 >= min_px as f64)
        .unwrap_or(TimeStep::Years(10));
    let locals: Vec<NaiveDateTime> = times.iter().map(|&t| local(t, offset_secs)).collect();
    // (index, weight, text) for every slot where the step's bucket changes.
    let mut marks: Vec<(usize, u8, String)> = Vec::new();
    for i in 1..locals.len() {
        let (prev, cur) = (&locals[i - 1], &locals[i]);
        if step.bucket(prev) == step.bucket(cur) {
            continue;
        }
        let (weight, text) = if cur.year() != prev.year() {
            (4, cur.format("%Y").to_string())
        } else if cur.month() != prev.month() {
            (3, cur.format("%b").to_string())
        } else if cur.day() != prev.day() {
            (2, cur.format("%-d").to_string())
        } else {
            (1, cur.format("%H:%M").to_string())
        };
        marks.push((i, weight, text));
    }
    // Where two labels crowd each other (gaps such as weekends), the larger unit wins.
    let mut order: Vec<usize> = (0..marks.len()).collect();
    order.sort_by_key(|&k| (std::cmp::Reverse(marks[k].1), marks[k].0));
    let mut kept: Vec<usize> = Vec::new();
    for k in order {
        let i = marks[k].0;
        if kept.iter().all(|&j| (marks[j].0 as f32 - i as f32).abs() * spacing >= min_px) {
            kept.push(k);
        }
    }
    kept.sort_unstable();
    kept.into_iter().map(|k| TimeTick { index: marks[k].0, text: std::mem::take(&mut marks[k].2) }).collect()
}

/// "00:42" or "01:02:05": time left until the bar that opened at `bar_open` closes, or `None`
/// once it has closed (or the clock is behind the bar).
pub fn bar_countdown(bar_open: i64, bar_secs: i64, now: i64) -> Option<String> {
    let left = bar_open + bar_secs - now;
    if left <= 0 || left > bar_secs {
        return None;
    }
    let (h, m, s) = (left / 3600, left % 3600 / 60, left % 60);
    Some(if h > 0 { format!("{h:02}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") })
}

/// The crosshair's time tag: "Wed 09 Dec 14:30", or "Wed 09 Dec 2026" on daily bars.
pub fn crosshair_label(t: i64, offset_secs: i64, bar_secs: i64) -> String {
    let fmt = if bar_secs >= 86_400 { "%a %d %b %Y" } else { "%a %d %b %H:%M" };
    local(t, offset_secs).format(fmt).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    fn labels(ticks: &[TimeTick]) -> Vec<(usize, &str)> {
        ticks.iter().map(|t| (t.index, t.text.as_str())).collect()
    }

    #[test]
    fn nice_steps_are_1_2_2_5_or_5_times_a_power_of_ten() {
        let cases = [(0.7, 1.0), (1.0, 1.0), (1.2, 2.0), (2.1, 2.5), (3.0, 5.0), (7.0, 10.0), (0.013, 0.02), (0.24, 0.25), (26.0, 50.0), (180.0, 200.0)];
        for (raw, want) in cases {
            assert!((nice_step(raw) - want).abs() < 1e-12, "nice_step({raw}) = {}, want {want}", nice_step(raw));
        }
    }

    #[test]
    fn price_ticks_fall_on_multiples_of_the_step() {
        // 30 dollars over 600 px with labels at least 40 px apart: 15 gaps, raw 2, step 2.
        let ticks = price_ticks(3760.0, 3790.0, 600.0, 40.0);
        assert_eq!(ticks.len(), 16);
        assert!((ticks[0] - 3760.0).abs() < 1e-9 && (ticks[15] - 3790.0).abs() < 1e-9);
        // 3.3 dollars over 600 px: raw 0.22, step 0.25, first 3770.25.
        let ticks = price_ticks(3770.1, 3773.4, 600.0, 40.0);
        assert!((ticks[0] - 3770.25).abs() < 1e-9 && (ticks[1] - 3770.5).abs() < 1e-9, "{ticks:?}");
        // Never finer than a cent.
        let ticks = price_ticks(3770.0, 3770.05, 600.0, 40.0);
        assert_eq!(ticks.len(), 6, "{ticks:?}");
    }

    #[test]
    fn time_labels_follow_the_zoom() {
        // Minute bars from 23:00 local (offset 0): at 9 px a 10-minute step, and the day number
        // at midnight.
        let times: Vec<i64> = (0..120).map(|i| utc(2026, 12, 9, 23, 0) + i * 60).collect();
        let ticks = time_ticks(&times, 0, 60, 9.0, 80.0);
        assert_eq!(labels(&ticks)[..7], [(10, "23:10"), (20, "23:20"), (30, "23:30"), (40, "23:40"), (50, "23:50"), (60, "10"), (70, "00:10")]);
        // Zoomed out to 3 px: 30-minute steps.
        let ticks = time_ticks(&times, 0, 60, 3.0, 80.0);
        assert_eq!(labels(&ticks), [(30, "23:30"), (60, "10"), (90, "00:30")]);
        // Daily bars over the new year at 4 px: monthly steps, the year at January.
        let days: Vec<i64> = (0..60).map(|i| utc(2026, 12, 20, 0, 0) + i * 86_400).collect();
        let ticks = time_ticks(&days, 0, 86_400, 4.0, 80.0);
        assert_eq!(labels(&ticks), [(12, "2027"), (43, "Feb")]);
        // Daily bars at 20 px: weekly day numbers, the month name on the 1st.
        // The 29th gives way to the year three bars later.
        let ticks = time_ticks(&days, 0, 86_400, 20.0, 80.0);
        assert_eq!(labels(&ticks)[..4], [(2, "22"), (12, "2027"), (19, "8"), (26, "15")]);
    }

    #[test]
    fn time_labels_use_the_configured_offset() {
        // 17:00 UTC is midnight on the 10th at UTC+7.
        let times = [utc(2026, 12, 9, 16, 59), utc(2026, 12, 9, 17, 0), utc(2026, 12, 9, 17, 1)];
        let ticks = time_ticks(&times, 7 * 3600, 60, 90.0, 80.0);
        assert_eq!(labels(&ticks), [(1, "10"), (2, "00:01")]);
        let ticks = time_ticks(&times, 0, 60, 90.0, 80.0);
        assert_eq!(labels(&ticks), [(1, "17:00"), (2, "17:01")]);
    }

    #[test]
    fn a_day_label_wins_over_a_crowding_hour_label() {
        // Friday's last bars, then Monday: the hour label one bar before Monday gives way.
        let times = [utc(2026, 12, 11, 22, 55), utc(2026, 12, 11, 23, 0), utc(2026, 12, 14, 0, 0), utc(2026, 12, 14, 0, 5)];
        let ticks = time_ticks(&times, 0, 300, 9.0, 80.0);
        assert_eq!(labels(&ticks), [(2, "14")]);
    }

    #[test]
    fn bar_countdown_counts_to_the_close() {
        assert_eq!(bar_countdown(1_000, 60, 1_018).as_deref(), Some("00:42"));
        assert_eq!(bar_countdown(0, 3600, 1).as_deref(), Some("59:59"));
        assert_eq!(bar_countdown(0, 14_400, 14_400 - 3725).as_deref(), Some("01:02:05"));
        assert_eq!(bar_countdown(0, 60, 60), None, "closed");
        assert_eq!(bar_countdown(100, 60, 30), None, "clock behind the bar");
    }

    #[test]
    fn crosshair_label_names_the_day_and_time() {
        let t = utc(2026, 12, 9, 14, 30);
        assert_eq!(crosshair_label(t, 0, 60), "Wed 09 Dec 14:30");
        assert_eq!(crosshair_label(t, 7 * 3600, 60), "Wed 09 Dec 21:30");
        assert_eq!(crosshair_label(t, 0, 86_400), "Wed 09 Dec 2026");
    }
}

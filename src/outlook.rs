//! The Outlook (F5.1-F5.9), ported in full from the old app at `e0467b1`:
//! `analytics.estimate_swing_range` (the maths) and `explain.outlook` (the texts). Pure: the
//! caller reads the candles, the releases with their reaction statistics and the headline tones
//! from the database and passes them in (`estimate`), so the golden test runs the same function
//! on the old code's sample.
//!
//! pandas semantics kept: the sample standard deviation (`std`, ddof 1) with numpy's pairwise
//! sums, `quantile` with numpy's linear interpolation, `ewm(span, adjust=False)`, NaN windows
//! dropped.

use crate::model::Candle;
use crate::reactions::{np_sum, round_dp, Dist};
use serde::{Deserialize, Serialize};

/// The horizons the Market tab offers (F5.1).
pub const HORIZONS: [f64; 3] = [1.0, 4.0, 12.0];

/// The timeframe the forward moves are measured on, and its bar length: M5 up to 6 hours, H1
/// beyond.
pub fn horizon_tf(horizon_hours: f64) -> (&'static str, i64) {
    if horizon_hours <= 6.0 { ("M5", 300) } else { ("H1", 3600) }
}

/// A scheduled release in the window, with its past 1-hour reactions (all releases).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    /// The release's value id (0 in the golden sample, which has none).
    #[serde(default)]
    pub value_id: i64,
    pub time_utc: i64,
    pub importance: i32,
    pub name: String,
    pub currency: String,
    pub ret_1h: Option<Dist>,
}

/// Everything the estimate reads.
pub struct Inputs<'a> {
    pub horizon_hours: f64,
    pub now: i64,
    /// The price the band is drawn around (the old app: the last M1 close).
    pub price: f64,
    /// Bars of `horizon_tf` from `now` minus 60 days on, oldest first.
    pub bars: &'a [Candle],
    /// The last 300 H1 and 200 H4 bars, for the lean's trends.
    pub h1: &'a [Candle],
    pub h4: &'a [Candle],
    /// Releases of importance 2 and up in the window, not yet published, in time order.
    pub releases: &'a [Release],
    /// The gold tone of the last 24 hours' headlines.
    pub tones: &'a [f64],
    pub tz_offset_mins: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trend {
    Up,
    Down,
    Mixed,
}

/// One row of the watch list (F5.7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    pub time_utc: i64,
    pub time_local: String,
    pub plain_name: String,
    pub name: String,
    pub importance: i32,
    pub text: String,
    /// Every release in the window at this time, for the Release desk (J9.9).
    #[serde(default)]
    pub value_ids: Vec<i64>,
}

/// The Outlook for one horizon. The first fields are the ones the MCP tool always had.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwingEstimate {
    pub horizon_hours: f64,
    pub price: f64,
    pub likely_low: f64,
    pub likely_high: f64,
    pub typical_swing: f64,
    pub big_swing: f64,
    /// "Slightly Up", "Slightly Down" or "Neutral" (the MCP tool's field).
    pub bias_label: String,
    pub events_in_window: usize,
    // The old app's further figures and texts.
    /// p10, p25, median, p75, p90 of the expected change, in dollars.
    pub change_band: [f64; 5],
    pub event_multiplier: f64,
    pub method: String,
    pub bias_score: f64,
    pub h1_trend: Option<Trend>,
    pub h4_trend: Option<Trend>,
    pub headline_tone: Option<f64>,
    /// "slightly up", "slightly down" or "no clear direction".
    pub lean: String,
    pub headline: String,
    pub explain_range: String,
    pub explain_swing: String,
    pub explain_lean: String,
    pub events_note: String,
    pub watch: Vec<Watch>,
}

/// The sample standard deviation (pandas `Series.std()`), or `None` below two values.
fn std_dev(v: &[f64]) -> Option<f64> {
    if v.len() < 2 {
        return None;
    }
    let n = v.len() as f64;
    let mean = np_sum(v.iter().copied()) / n;
    let sq = np_sum(v.iter().map(|x| (mean - x) * (mean - x)));
    Some((sq / (n - 1.0)).sqrt())
}

/// numpy's linear quantile of sorted values, with its `_lerp`.
fn quantile(sorted: &[f64], p: f64) -> f64 {
    let idx = (sorted.len() - 1) as f64 * p;
    let lo = idx.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    let (a, b, t) = (sorted[lo], sorted[hi], idx - lo as f64);
    let diff = b - a;
    if t >= 0.5 { b - diff * (1.0 - t) } else { a + diff * t }
}

/// Python's `round(x, 2)`: exact ties go to the even neighbour.
fn round2(x: f64) -> f64 {
    round_dp(x, 2)
}

/// `max(1, int(round(h * 3600 / step)))`: Python's `round` sends a half to the even neighbour.
fn bar_count(h: f64, step: i64) -> usize {
    (round_dp(h * 3600.0 / step as f64, 0) as usize).max(1)
}

/// pandas `ewm(span, adjust=False).mean()`.
fn ewm(values: &[f64], span: usize) -> Vec<f64> {
    let alpha = 2.0 / (span as f64 + 1.0);
    let mut out = Vec::with_capacity(values.len());
    let mut cur = match values.first() {
        Some(v) => *v,
        None => return out,
    };
    out.push(cur);
    for &x in &values[1..] {
        // pandas: (old_wt * cur + new_wt * x) / (old_wt + new_wt), old_wt = 1 - alpha, new_wt = alpha,
        // skipped when x equals the mean ("avoid numerical errors on constant series").
        if cur != x {
            cur = ((1.0 - alpha) * cur + alpha * x) / ((1.0 - alpha) + alpha);
        }
        out.push(cur);
    }
    out
}

/// The old `market_snapshot` trend: up when EMA20 is above EMA50 and rose over the last 5 bars,
/// down when below and falling, else mixed; nothing under 60 bars.
pub fn trend(bars: &[Candle]) -> Option<Trend> {
    if bars.len() < 60 {
        return None;
    }
    let closes: Vec<f64> = bars.iter().map(|c| c.close).collect();
    let (e20, e50) = (ewm(&closes, 20), ewm(&closes, 50));
    let last = closes.len() - 1;
    let slope = e20[last] - e20[last - 5];
    Some(if e20[last] > e50[last] && slope > 0.0 {
        Trend::Up
    } else if e20[last] < e50[last] && slope < 0.0 {
        Trend::Down
    } else {
        Trend::Mixed
    })
}

fn weekend(utc: i64) -> bool {
    // 1970-01-01 was a Thursday: day 0 -> Thursday (3 with Monday 0).
    let dow = (utc.div_euclid(86_400) + 3).rem_euclid(7);
    dow >= 5
}

/// Python's `f"{h:g}"` for horizons (0.25-72): six significant digits, no trailing zeros.
fn g(h: f64) -> String {
    let decimals = (5 - h.abs().log10().floor() as i32).max(0) as usize;
    let s = format!("{h:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn clock(utc: i64, tz_offset_mins: i32) -> String {
    let local = utc + tz_offset_mins as i64 * 60;
    format!("{:02}:{:02}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60)
}

/// `estimate_swing_range` and `outlook` together; `None` with too little candle data.
pub fn estimate(inp: &Inputs) -> Option<SwingEstimate> {
    let h = inp.horizon_hours.clamp(0.25, 72.0);
    let (tf, step) = horizon_tf(h);
    let bars = inp.bars;
    if bars.is_empty() || inp.h1.is_empty() {
        return None;
    }
    let n = bar_count(h, step);
    let len = bars.len();
    // Forward change over n bars, and the high-low range of the n bars after each one.
    let changes: Vec<(usize, f64)> = (0..len.saturating_sub(n)).map(|i| (i, bars[i + n].close - bars[i].close)).collect();
    let ranges: Vec<(usize, f64)> = (0..len.saturating_sub(n))
        .map(|i| {
            let w = &bars[i + 1..=i + n];
            let hi = w.iter().map(|c| c.high).fold(f64::NEG_INFINITY, f64::max);
            let lo = w.iter().map(|c| c.low).fold(f64::INFINITY, f64::min);
            (i, hi - lo)
        })
        .collect();
    // Weekend bars move at a fraction of weekday ones; compare like with like when there are
    // enough of the same kind.
    let now_weekend = weekend(inp.now);
    let same = |i: &usize| weekend(bars[*i].time) == now_weekend;
    let reg_change: Vec<f64> = changes.iter().filter(|(i, _)| same(i)).map(|c| c.1).collect();
    let reg_range: Vec<f64> = ranges.iter().filter(|(i, _)| same(i)).map(|r| r.1).collect();
    let (change, range): (Vec<f64>, Vec<f64>) = if reg_change.len() >= 2 && !reg_range.is_empty() {
        (reg_change, reg_range)
    } else {
        (changes.iter().map(|c| c.1).collect(), ranges.iter().map(|r| r.1).collect())
    };
    if change.len() < 2 || range.is_empty() {
        return None;
    }

    let base = std_dev(&change).filter(|s| !s.is_nan()).unwrap_or(0.0);
    // Releases sharing a time move gold together: each time adds its largest sigma once.
    let mut by_time: Vec<(i64, f64)> = Vec::new();
    for r in inp.releases {
        let sigma = match r.ret_1h {
            Some(d) if d.n >= 3 => d.median_abs / 0.674,
            _ if r.importance >= 3 => base * 0.5,
            _ => 0.0,
        };
        match by_time.iter_mut().find(|(t, _)| *t == r.time_utc) {
            Some((_, s)) => *s = s.max(sigma),
            None => by_time.push((r.time_utc, sigma)),
        }
    }
    let extra: f64 = by_time.iter().map(|(_, s)| s * s).sum();
    let scale = if base > 0.0 { (1.0 + extra / (base * base)).sqrt() } else { 1.0 };

    let mut change_sorted = change.clone();
    change_sorted.sort_by(f64::total_cmp);
    let mut range_sorted = range.clone();
    range_sorted.sort_by(f64::total_cmp);
    let q = |s: &[f64], p: f64| round2(quantile(s, p) * scale);
    let band = [0.1, 0.25, 0.5, 0.75, 0.9].map(|p| q(&change_sorted, p));
    let (low, high) = (round2(inp.price + band[0]), round2(inp.price + band[4]));
    let (typical, big) = (q(&range_sorted, 0.5), q(&range_sorted, 0.8));

    let (h1t, h4t) = (trend(inp.h1), trend(inp.h4));
    let tone = (!inp.tones.is_empty()).then(|| np_sum(inp.tones.iter().copied()) / inp.tones.len() as f64);
    let tone = tone.map(|t| round_dp(t, 3));
    let unit = |t: Option<Trend>| match t {
        Some(Trend::Up) => 1.0,
        Some(Trend::Down) => -1.0,
        _ => 0.0,
    };
    let score = 0.4 * unit(h1t) + 0.4 * unit(h4t) + 0.2 * tone.unwrap_or(0.0);
    let (lean, bias_label) = if score > 0.25 {
        ("slightly up", "Slightly Up")
    } else if score < -0.25 {
        ("slightly down", "Slightly Down")
    } else {
        ("no clear direction", "Neutral")
    };

    // The texts (`explain.outlook`).
    let hours = format!("{} hour{}", g(h), if h == 1.0 { "" } else { "s" });
    let period = format!("{}-hour", g(h));
    let words = |t: Trend| match t {
        Trend::Up => "rising",
        Trend::Down => "falling",
        Trend::Mixed => "mixed",
    };
    let mut why = Vec::new();
    if let Some(t) = h4t {
        why.push(format!("the price trend over the last few days is {}", words(t)));
    }
    if let Some(t) = h1t {
        why.push(format!("the last few hours are {}", words(t)));
    }
    if let Some(t) = tone {
        let lean_word = if t > 0.15 { "positive" } else if t < -0.15 { "negative" } else { "neutral" };
        why.push(format!("today's headlines lean {lean_word} for gold"));
    }
    // The watch list: by typical move, largest first, one per release time, then by time.
    let mut by_move: Vec<&Release> = inp.releases.iter().collect();
    let moved = |r: &Release| r.ret_1h.filter(|d| d.n >= 3).map_or(0.0, |d| d.median_abs);
    by_move.sort_by(|a, b| moved(b).total_cmp(&moved(a)));
    let mut seen = Vec::new();
    let mut watch = Vec::new();
    for r in by_move {
        if seen.contains(&r.time_utc) {
            continue;
        }
        seen.push(r.time_utc);
        let plain = crate::explain::describe(&r.name, &r.currency).plain_name;
        let at = clock(r.time_utc, inp.tz_offset_mins);
        let m = moved(r);
        let text = if m != 0.0 { format!("{plain} at {at} usually moves gold about ${m:.0} within an hour.") } else { format!("{plain} at {at}.") };
        let value_ids = inp.releases.iter().filter(|x| x.time_utc == r.time_utc).map(|x| x.value_id).collect();
        watch.push(Watch { time_utc: r.time_utc, time_local: at, plain_name: plain, name: r.name.clone(), importance: r.importance, text, value_ids });
    }
    watch.sort_by_key(|w| w.time_utc);
    watch.truncate(5);
    let multiplier = round_dp(scale, 3);
    let calm = multiplier < 1.05;
    let money = |v: f64| crate::ui::theme::fmt_price(v);

    Some(SwingEstimate {
        horizon_hours: h,
        price: inp.price,
        likely_low: low,
        likely_high: high,
        typical_swing: typical,
        big_swing: big,
        bias_label: bias_label.into(),
        events_in_window: inp.releases.len(),
        change_band: band,
        event_multiplier: multiplier,
        method: format!(
            "Empirical {tf} forward moves over the last 60 days for {n} bars, scaled by x{scale:.2} for {} scheduled moderate/high-impact events at {} release times.",
            inp.releases.len(),
            by_time.len()
        ),
        bias_score: round2(score),
        h1_trend: h1t,
        h4_trend: h4t,
        headline_tone: tone,
        lean: lean.into(),
        headline: format!("In {hours}, gold will most likely be between ${} and ${}.", money(low), money(high)),
        explain_range: format!(
            "This range was right about 8 out of 10 times in similar {period} periods over the last 60 days. 1 in 10 times the price ended higher, and 1 in 10 times lower."
        ),
        explain_swing: format!(
            "Along the way, expect the price to swing about ${typical:.0} between its lowest and highest point. Bigger swings of ${big:.0} or more happen about 1 in 5 times."
        ),
        explain_lean: format!(
            "Leaning {lean}: {}. This is a weak hint, not a forecast; the range above is the more reliable part.",
            if why.is_empty() { "no strong signals".to_string() } else { why.join(", ") }
        ),
        events_note: if calm && watch.is_empty() {
            "No major scheduled news in this window, so moves may be calmer than usual.".into()
        } else {
            "Scheduled news in this window can cause sudden jumps, so the range has been widened.".into()
        },
        watch,
    })
}

/// The Outlook for `horizon_hours` from the database: 60 days of bars on the horizon's
/// timeframe, the last 300 H1 and 200 H4 bars, the unpublished releases of importance 2 and up
/// in the window with their 1-hour reaction statistics, and the last 24 hours' headline tones.
/// The band is drawn around `live_price`, or the last M1 close without one (the old app's price).
pub fn from_db(db: &crate::db::Database, horizon_hours: f64, live_price: Option<f64>, now: i64, tz_offset_mins: i32) -> Option<SwingEstimate> {
    let h = horizon_hours.clamp(0.25, 72.0);
    let (tf, _) = horizon_tf(h);
    // One read stops at 15,000 bars (oldest first) and 60 days of M5 are 17,280: two halves.
    let (start, mid) = (now - 60 * 86_400, now - 30 * 86_400);
    let mut bars = db.get_candles(tf, Some(start), Some(mid - 1), 15_000);
    bars.extend(db.get_candles(tf, Some(mid), None, 15_000));
    let h1 = db.get_candles("H1", None, None, 300);
    let h4 = db.get_candles("H4", None, None, 200);
    let price = live_price.or_else(|| db.get_candles("M1", None, None, 1).last().map(|c| c.close))?;
    let window = db.get_calendar_events(now, now + (h * 3600.0) as i64, 2);
    let mut reactions: std::collections::HashMap<i64, Vec<(Option<f64>, crate::reactions::Reaction)>> = std::collections::HashMap::new();
    if !window.is_empty() {
        for (forecast, r) in db.reactions_with_forecast() {
            reactions.entry(r.event_id).or_default().push((forecast, r));
        }
    }
    let releases: Vec<Release> = window
        .into_iter()
        .filter(|e| e.actual.is_none())
        .map(|e| {
            let rows: Vec<(Option<f64>, &crate::reactions::Reaction)> = reactions.get(&e.event_id).map_or(Vec::new(), |v| v.iter().map(|(f, r)| (*f, r)).collect());
            let ret_1h = crate::reactions::event_stats(&rows).all.ret_1h;
            Release { value_id: e.value_id, time_utc: e.time_utc, importance: e.importance, name: e.name, currency: e.currency, ret_1h }
        })
        .collect();
    let tones: Vec<f64> = db.get_headlines(500).into_iter().filter(|x| x.time_utc >= now - 86_400 && x.time_utc <= now).map(|x| x.tone).collect();
    estimate(&Inputs { horizon_hours: h, now, price, bars: &bars, h1: &h1, h4: &h4, releases: &releases, tones: &tones, tz_offset_mins })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn candles(v: &Value) -> Vec<Candle> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|b| Candle {
                time: b["time"].as_i64().unwrap(),
                open: b["open"].as_f64().unwrap(),
                high: b["high"].as_f64().unwrap(),
                low: b["low"].as_f64().unwrap(),
                close: b["close"].as_f64().unwrap(),
                tick_volume: 0,
                spread: 0,
            })
            .collect()
    }

    /// The old app's `outlook` on fixed samples (`tests/fixtures/make_outlook_golden.py`):
    /// every figure and sentence, for each horizon.
    #[test]
    fn the_outlook_matches_the_old_app() {
        let golden: Value = serde_json::from_str(include_str!("../tests/fixtures/outlook_golden.json")).unwrap();
        let samples = golden["samples"].as_array().unwrap();
        for case in golden["cases"].as_array().unwrap() {
            let s = samples.iter().find(|s| s["name"] == case["sample"]).unwrap();
            let hours = case["hours"].as_f64().unwrap();
            let now = s["now"].as_i64().unwrap();
            let (tf, _) = horizon_tf(hours);
            let (bars, h1, h4) = (candles(&s[tf]), candles(&s["H1"]), candles(&s["H4"]));
            let all: Vec<Release> = serde_json::from_value(s["releases"].clone()).unwrap();
            // The caller's window: unpublished releases from now to now + the horizon.
            let releases: Vec<Release> = all.into_iter().filter(|r| r.time_utc >= now && r.time_utc <= now + (hours * 3600.0) as i64).collect();
            let tones: Vec<f64> = serde_json::from_value(s["tones"].clone()).unwrap();
            let inp = Inputs {
                horizon_hours: hours,
                now,
                price: s["price"].as_f64().unwrap(),
                bars: &bars,
                h1: &h1,
                h4: &h4,
                releases: &releases,
                tones: &tones,
                tz_offset_mins: s["tz_offset_mins"].as_i64().unwrap() as i32,
            };
            let got = estimate(&inp).expect("an estimate");
            let want = &case["out"];
            let label = format!("{} / {hours} h", case["sample"]);
            for (field, value) in [
                ("headline", &got.headline),
                ("explain_range", &got.explain_range),
                ("explain_swing", &got.explain_swing),
                ("explain_lean", &got.explain_lean),
                ("events_note", &got.events_note),
                ("lean", &got.lean),
            ] {
                assert_eq!(value, want[field].as_str().unwrap(), "{label}: {field}");
            }
            for (field, value) in [
                ("likely_low", got.likely_low),
                ("likely_high", got.likely_high),
                ("typical_swing", got.typical_swing),
                ("big_swing", got.big_swing),
            ] {
                assert_eq!(value, want[field].as_f64().unwrap(), "{label}: {field}");
            }
            let watch: Vec<(i64, String, String, String, i64, String)> = want["watch_out"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| {
                    (
                        w["time_utc"].as_i64().unwrap(),
                        w["time_local"].as_str().unwrap().to_string(),
                        w["plain_name"].as_str().unwrap().to_string(),
                        w["name"].as_str().unwrap().to_string(),
                        w["importance"].as_i64().unwrap(),
                        w["text"].as_str().unwrap().to_string(),
                    )
                })
                .collect();
            let got_watch: Vec<(i64, String, String, String, i64, String)> =
                got.watch.iter().map(|w| (w.time_utc, w.time_local.clone(), w.plain_name.clone(), w.name.clone(), w.importance as i64, w.text.clone())).collect();
            assert_eq!(got_watch, watch, "{label}: watch list");
        }
    }

    /// Python's rounding (exact ties to even) and pandas' EMA, where the golden sample has no tie.
    #[test]
    fn ties_round_as_python_and_equal_closes_leave_the_ema_alone() {
        // 4,095.125 is exact in binary: Python's round(x, 2) gives 4095.12, round(x, 3) of 0.0625
        // gives 0.062.
        assert_eq!(round2(4095.125), 4095.12);
        assert_eq!(round2(4095.135), 4095.14);
        assert_eq!(round_dp(0.0625, 3), 0.062);
        // int(round(6.5)) = 6 and int(round(4.5)) = 4: 6.5 h on H1, 0.375 h on M5.
        assert_eq!((bar_count(6.5, 3600), bar_count(0.375, 300), bar_count(4.0, 300)), (6, 4, 48));
        // pandas skips the update when a close equals the EMA, so a flat series stays exact.
        let flat = ewm(&[1.1; 40], 20);
        assert!(flat.iter().all(|v| *v == 1.1));
        // f"{h:g}": six significant digits.
        assert_eq!((g(0.375), g(6.5), g(12.345678)), ("0.375".to_string(), "6.5".to_string(), "12.3457".to_string()));
    }

    #[test]
    fn horizons_and_their_words() {
        assert_eq!(horizon_tf(4.0), ("M5", 300));
        assert_eq!(horizon_tf(12.0), ("H1", 3600));
        assert_eq!((g(1.0), g(4.0), g(0.25)), ("1".to_string(), "4".to_string(), "0.25".to_string()));
        // 2026-12-12 was a Saturday, 2026-12-10 a Thursday.
        assert!(weekend(1_797_069_600) && !weekend(1_796_896_800));
    }
}

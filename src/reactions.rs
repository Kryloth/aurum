//! How gold moved after each calendar release, and the statistics over an event's past
//! releases (J9.8, ported from the old app's `analytics.compute_event_reactions`,
//! `event_reaction_stats` and `_dist`).
//!
//! - A reaction: the base is the close of the last bar finished before the release (M1 when
//!   its history covers the release, else M5); `ret_5m` .. `ret_4h` are the closes that many
//!   minutes later minus the base, each once that time has passed; `range_1h` is the high-low
//!   of the hour after; `surprise` is actual minus forecast (else minus previous), and
//!   `surprise_z` that surprise over the event's own spread (four surprises or more).
//! - Statistics: per horizon the count, mean, median, 10th and 90th percentiles, median size
//!   and share up, for all past releases and for those above, below and equal to the forecast.
//!
//! `refresh` keeps the `event_reactions` table up to date after each calendar ingest.

use crate::db::{CalendarEvent, Candle, Database};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reaction {
    pub value_id: i64,
    pub event_id: i64,
    pub time_utc: i64,
    pub surprise: Option<f64>,
    pub surprise_z: Option<f64>,
    pub base_price: f64,
    pub ret_5m: Option<f64>,
    pub ret_15m: Option<f64>,
    pub ret_1h: Option<f64>,
    pub ret_4h: Option<f64>,
    pub range_1h: Option<f64>,
}

/// One timeframe's bars for price lookups: `bars` holds at least the stretch asked about, and
/// `first` / `last` are the open times of the whole series' first and last bars.
pub struct Series<'a> {
    pub step: i64,
    pub bars: &'a [Candle],
    pub first: Option<i64>,
    pub last: Option<i64>,
}

impl<'a> Series<'a> {
    pub fn whole(bars: &'a [Candle], step: i64) -> Self {
        Series { step, bars, first: bars.first().map(|b| b.time), last: bars.last().map(|b| b.time) }
    }

    /// Does the whole series reach from a bar finished by `start` to `end`?
    fn covers(&self, start: i64, end: i64) -> bool {
        matches!((self.first, self.last), (Some(f), Some(l)) if f <= start - self.step && l + self.step >= end)
    }

    /// The close of the last bar finished by `ts`.
    fn close_at(&self, ts: i64) -> Option<f64> {
        let i = self.bars.partition_point(|b| b.time <= ts - self.step);
        i.checked_sub(1).map(|i| self.bars[i].close)
    }

    /// High minus low of the bars opening in `[start, end)`.
    fn range_between(&self, start: i64, end: i64) -> Option<f64> {
        let a = self.bars.partition_point(|b| b.time < start);
        let b = self.bars.partition_point(|b| b.time < end);
        let bars = self.bars.get(a..b).filter(|s| !s.is_empty())?;
        let hi = bars.iter().map(|c| c.high).fold(f64::NEG_INFINITY, f64::max);
        let lo = bars.iter().map(|c| c.low).fold(f64::INFINITY, f64::min);
        Some(hi - lo)
    }
}

/// Minutes after a release at which gold's move is measured.
pub const HORIZONS: [i64; 4] = [300, 900, 3600, 14_400];

/// Which series a release at `t` reads: M1 when it covers the first five minutes, else M5,
/// else none (`true` for M1). Only the series' bounds matter, so the caller can fetch just the
/// bars it needs afterwards.
pub fn pick_series(t: i64, m1: &Series, m5: &Series) -> Option<bool> {
    if m1.covers(t, t + 300) {
        Some(true)
    } else if m5.covers(t, t + 300) {
        Some(false)
    } else {
        None
    }
}

/// Python's `round(x, dp)`: the decimal nearest to the double, halves to even (as `format!`).
pub fn round_dp(x: f64, dp: usize) -> f64 {
    format!("{x:.dp$}").parse().unwrap_or(x)
}

/// The reaction to a release at `t` on `series` (the one `pick_series` chose; its `bars` hold
/// the last bar finished by `t` and every bar up to `t` + 4 h), as of `now`. Surprises are
/// left empty (`surprises` fills them).
pub fn react(value_id: i64, event_id: i64, t: i64, series: &Series, now: i64) -> Option<Reaction> {
    let base = series.close_at(t)?;
    let covered = |end: i64| end <= now && series.last.is_some_and(|l| l + series.step >= end);
    let ret = |secs: i64| covered(t + secs).then(|| series.close_at(t + secs)).flatten().map(|p| round_dp(p - base, 3));
    Some(Reaction {
        value_id,
        event_id,
        time_utc: t,
        surprise: None,
        surprise_z: None,
        base_price: base,
        ret_5m: ret(HORIZONS[0]),
        ret_15m: ret(HORIZONS[1]),
        ret_1h: ret(HORIZONS[2]),
        ret_4h: ret(HORIZONS[3]),
        range_1h: covered(t + 3600).then(|| series.range_between(t, t + 3600)).flatten().map(|r| round_dp(r, 3)),
    })
}

/// Each past release's surprise (actual minus forecast, else minus previous) and that surprise
/// over the standard deviation of its event's surprises (when the event has four or more), by
/// value id. `events` in time order, as the old code summed them.
pub fn surprises(events: &[&CalendarEvent]) -> HashMap<i64, (Option<f64>, Option<f64>)> {
    let surprise = |e: &CalendarEvent| match (e.actual, e.forecast, e.previous) {
        (Some(a), Some(f), _) => Some(a - f),
        (Some(a), None, Some(p)) => Some(a - p),
        _ => None,
    };
    let mut by_event: HashMap<i64, Vec<f64>> = HashMap::new();
    for e in events {
        if let Some(s) = surprise(e) {
            by_event.entry(e.event_id).or_default().push(s);
        }
    }
    let spread: HashMap<i64, f64> = by_event
        .into_iter()
        .filter(|(_, v)| v.len() >= 4)
        .map(|(id, v)| {
            let mean = np_sum(v.iter().copied()) / v.len() as f64;
            (id, (np_sum(v.iter().map(|x| (x - mean).powi(2))) / v.len() as f64).sqrt())
        })
        .collect();
    events
        .iter()
        .map(|e| {
            let s = surprise(e);
            let z = s.zip(spread.get(&e.event_id).filter(|sd| **sd > 0.0)).map(|(s, sd)| round_dp(s / sd, 3));
            (e.value_id, (s, z))
        })
        .collect()
}

/// Reactions of every release in `events` up to `now`, on the whole `m1` and `m5` series.
pub fn compute(events: &[CalendarEvent], m1: &Series, m5: &Series, now: i64) -> Vec<Reaction> {
    if m5.bars.is_empty() {
        return Vec::new();
    }
    let mut past: Vec<&CalendarEvent> = events.iter().filter(|e| e.time_utc <= now).collect();
    past.sort_by_key(|e| e.time_utc);
    let surprise = surprises(&past);
    past.iter()
        .filter_map(|e| {
            let series = if pick_series(e.time_utc, m1, m5)? { m1 } else { m5 };
            let mut r = react(e.value_id, e.event_id, e.time_utc, series, now)?;
            (r.surprise, r.surprise_z) = surprise[&e.value_id];
            Some(r)
        })
        .collect()
}

/// Brings the `event_reactions` table up to date at `now`, as the old collector did after each
/// calendar ingest, without re-reading all of history each time: a past release is read again
/// from the bars around it when its reaction is missing, not settled yet (no 4-hour move), or
/// when M1 or M5 bars were saved inside its window since the last pass (a filled hole, backfill
/// reaching it, bars that arrived after MetaTrader 5 came back; `Database::written_spans`).
/// Every surprise is recomputed (a new release changes its event's spread). Returns how many
/// rows were written; nothing is written when nothing changed.
pub fn refresh(db: &Database, now: i64) -> usize {
    let events = db.get_calendar_events(i64::MIN, now, i32::MIN);
    let bounds = |tf: &str| (db.first_candle_time(tf), db.last_candle_time(tf));
    let (m1, m5) = (bounds("M1"), bounds("M5"));
    if m5.0.is_none() {
        return 0;
    }
    let written = [("M1", db.written_spans("M1")), ("M5", db.written_spans("M5"))];
    // A release reads from the last bar finished by it (one M5 bar back at most, unless a hole
    // lies before it, which the hole's own bars then touch) to the bar closing 4 hours on.
    let touched = |t: i64| written.iter().any(|(_, (_, spans))| spans.iter().any(|(a, b)| *a <= t + HORIZONS[3] && *b >= t - 300));
    let surprise = surprises(&events.iter().collect::<Vec<_>>());
    let known: HashMap<i64, Reaction> = db.reactions().into_iter().map(|r| (r.value_id, r)).collect();
    let mut out = Vec::new();
    for e in &events {
        let (s, z) = surprise[&e.value_id];
        let old = known.get(&e.value_id);
        let fresh = match old {
            Some(r) if r.ret_4h.is_some() && r.time_utc == e.time_utc && !touched(e.time_utc) => Some(Reaction { surprise: s, surprise_z: z, ..r.clone() }),
            _ => {
                let edges = |(first, last), step| Series { step, bars: &[], first, last };
                let (e1, e5) = (edges(m1, 60), edges(m5, 300));
                pick_series(e.time_utc, &e1, &e5).and_then(|use_m1| {
                    let (tf, edge) = if use_m1 { ("M1", e1) } else { ("M5", e5) };
                    // The last bar finished by the release, then every bar to 4 hours after.
                    let from = e.time_utc - edge.step + 1;
                    let mut bars = db.candles_before(tf, from, None, 1);
                    bars.extend(db.get_candles(tf, Some(from), Some(e.time_utc + HORIZONS[3]), 15_000));
                    let series = Series { bars: &bars, ..edge };
                    react(e.value_id, e.event_id, e.time_utc, &series, now).map(|r| Reaction { surprise: s, surprise_z: z, ..r })
                })
            }
        };
        if let Some(r) = fresh.filter(|r| old != Some(r)) {
            out.push(r);
        }
    }
    let saved = db.save_reactions(&out);
    if saved == out.len() {
        for (tf, (raw, _)) in &written {
            if let Some(raw) = raw {
                db.clear_written_spans(tf, raw);
            }
        }
    }
    saved
}

/// One horizon's distribution of moves (USD).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Dist {
    pub n: usize,
    pub mean: f64,
    pub median: f64,
    pub p10: f64,
    pub p90: f64,
    pub median_abs: f64,
    pub pct_up: f64,
}

/// Distributions for each horizon and the hour's range.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DistBlock {
    pub ret_5m: Option<Dist>,
    pub ret_15m: Option<Dist>,
    pub ret_1h: Option<Dist>,
    pub ret_4h: Option<Dist>,
    pub range_1h: Option<Dist>,
}

/// An event's past reactions: all releases, and those above (`beat`), below (`missed`) and
/// equal to (`in_line`) their forecast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EventStats {
    pub samples: usize,
    pub all: DistBlock,
    pub beat: DistBlock,
    pub missed: DistBlock,
    pub in_line: DistBlock,
}

/// numpy's pairwise summation (`pairwise_sum`), which pandas' mean and std use: in order below 8
/// values, eight running sums up to 128, halves above. A plain sum can differ in the last bit,
/// which shows when a mean rounds on a half cent.
pub(crate) fn np_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    fn pairwise(a: &[f64]) -> f64 {
        let n = a.len();
        if n < 8 {
            return a.iter().fold(0.0, |s, x| s + x);
        }
        if n <= 128 {
            let mut r = [a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]];
            let mut i = 8;
            while i < n - n % 8 {
                for (j, rj) in r.iter_mut().enumerate() {
                    *rj += a[i + j];
                }
                i += 8;
            }
            let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
            for x in &a[i..] {
                res += x;
            }
            return res;
        }
        let half = n / 2 - (n / 2) % 8;
        pairwise(&a[..half]) + pairwise(&a[half..])
    }
    pairwise(&values.into_iter().collect::<Vec<_>>())
}

/// numpy's linear interpolation (`_lerp`), which `quantile` uses.
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    let diff = b - a;
    if t >= 0.5 {
        b - diff * (1.0 - t)
    } else {
        a + diff * t
    }
}

/// The `p` quantile of sorted values, as pandas' `quantile` (linear).
fn quantile(sorted: &[f64], p: f64) -> f64 {
    let idx = (sorted.len() - 1) as f64 * p;
    let lo = idx.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    lerp(sorted[lo], sorted[hi], idx - lo as f64)
}

/// The median of sorted values, as pandas' `median`: the middle one, or the mean of the middle
/// two (not `quantile(0.5)`, whose lerp can differ in the last bit).
fn median(sorted: &[f64]) -> f64 {
    let m = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[m]
    } else {
        (sorted[m - 1] + sorted[m]) / 2.0
    }
}

/// The distribution of the values that are there (`_dist`); `None` when none are.
pub fn dist(values: impl IntoIterator<Item = Option<f64>>) -> Option<Dist> {
    let v: Vec<f64> = values.into_iter().flatten().collect();
    if v.is_empty() {
        return None;
    }
    let mut sorted = v.clone();
    sorted.sort_by(f64::total_cmp);
    let mut sizes: Vec<f64> = v.iter().map(|x| x.abs()).collect();
    sizes.sort_by(f64::total_cmp);
    let n = v.len();
    Some(Dist {
        n,
        mean: round_dp(np_sum(v.iter().copied()) / n as f64, 2),
        median: round_dp(median(&sorted), 2),
        p10: round_dp(quantile(&sorted, 0.1), 2),
        p90: round_dp(quantile(&sorted, 0.9), 2),
        median_abs: round_dp(median(&sizes), 2),
        pct_up: round_dp(v.iter().filter(|x| **x > 0.0).count() as f64 / n as f64 * 100.0, 1),
    })
}

fn block<'a>(rows: impl Iterator<Item = &'a Reaction> + Clone) -> DistBlock {
    DistBlock {
        ret_5m: dist(rows.clone().map(|r| r.ret_5m)),
        ret_15m: dist(rows.clone().map(|r| r.ret_15m)),
        ret_1h: dist(rows.clone().map(|r| r.ret_1h)),
        ret_4h: dist(rows.clone().map(|r| r.ret_4h)),
        range_1h: dist(rows.map(|r| r.range_1h)),
    }
}

/// Statistics over one event's reactions, each with its release's forecast (`beat`, `missed`
/// and `in_line` count only releases that had a forecast, by the sign of their surprise).
pub fn event_stats(rows: &[(Option<f64>, &Reaction)]) -> EventStats {
    let with = |keep: fn(f64) -> bool| block(rows.iter().filter(move |(f, r)| f.is_some() && r.surprise.is_some_and(keep)).map(|(_, r)| *r));
    EventStats {
        samples: rows.len(),
        all: block(rows.iter().map(|(_, r)| *r)),
        beat: with(|s| s > 0.0),
        missed: with(|s| s < 0.0),
        in_line: with(|s| s == 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashMap;

    pub(crate) fn golden() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/reactions_golden.json")).expect("golden JSON")
    }

    pub(crate) fn bars(v: &Value) -> Vec<Candle> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|b| {
                let n = |i: usize| b[i].as_f64().unwrap();
                Candle { time: b[0].as_i64().unwrap(), open: n(1), high: n(2), low: n(3), close: n(4), tick_volume: 1, spread: 0 }
            })
            .collect()
    }

    pub(crate) fn events(v: &Value) -> Vec<CalendarEvent> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| CalendarEvent {
                value_id: e["value_id"].as_i64().unwrap(),
                event_id: e["event_id"].as_i64().unwrap(),
                time_utc: e["time_utc"].as_i64().unwrap(),
                country: "US".into(),
                currency: "USD".into(),
                name: format!("Event {}", e["event_id"]),
                importance: e["importance"].as_i64().unwrap() as i32,
                unit: "percent".into(),
                multiplier: 0,
                actual: e["actual"].as_f64(),
                forecast: e["forecast"].as_f64(),
                previous: e["previous"].as_f64(),
            })
            .collect()
    }

    pub(crate) fn reaction(r: &Value) -> Reaction {
        Reaction {
            value_id: r["value_id"].as_i64().unwrap(),
            event_id: r["event_id"].as_i64().unwrap(),
            time_utc: r["time_utc"].as_i64().unwrap(),
            surprise: r["surprise"].as_f64(),
            surprise_z: r["surprise_z"].as_f64(),
            base_price: r["base_price"].as_f64().unwrap(),
            ret_5m: r["ret_5m"].as_f64(),
            ret_15m: r["ret_15m"].as_f64(),
            ret_1h: r["ret_1h"].as_f64(),
            ret_4h: r["ret_4h"].as_f64(),
            range_1h: r["range_1h"].as_f64(),
        }
    }

    fn want_dist(v: &Value) -> Option<Dist> {
        v.as_object().map(|_| Dist {
            n: v["n"].as_u64().unwrap() as usize,
            mean: v["mean"].as_f64().unwrap(),
            median: v["median"].as_f64().unwrap(),
            p10: v["p10"].as_f64().unwrap(),
            p90: v["p90"].as_f64().unwrap(),
            median_abs: v["median_abs"].as_f64().unwrap(),
            pct_up: v["pct_up"].as_f64().unwrap(),
        })
    }

    /// A block the old code left out (no releases) reads as all empty.
    fn want_block(v: &Value) -> DistBlock {
        DistBlock {
            ret_5m: want_dist(&v["ret_5m"]),
            ret_15m: want_dist(&v["ret_15m"]),
            ret_1h: want_dist(&v["ret_1h"]),
            ret_4h: want_dist(&v["ret_4h"]),
            range_1h: want_dist(&v["range_1h"]),
        }
    }

    #[test]
    fn reactions_match_the_old_app() {
        let g = golden();
        let (m1, m5) = (bars(&g["m1"]), bars(&g["m5"]));
        let got = compute(&events(&g["events"]), &Series::whole(&m1, 60), &Series::whole(&m5, 300), g["now"].as_i64().unwrap());
        let want: Vec<Reaction> = g["reactions"].as_array().unwrap().iter().map(reaction).collect();
        assert_eq!(got.len(), want.len());
        for (a, b) in got.iter().zip(&want) {
            assert_eq!(a, b);
        }
    }

    #[test]
    fn event_statistics_match_the_old_app() {
        let g = golden();
        let evs = events(&g["events"]);
        let forecast: HashMap<i64, Option<f64>> = evs.iter().map(|e| (e.value_id, e.forecast)).collect();
        let rows: Vec<Reaction> = g["reactions"].as_array().unwrap().iter().map(reaction).collect();
        for (id, want) in g["stats"].as_object().unwrap() {
            let id: i64 = id.parse().unwrap();
            let mine: Vec<(Option<f64>, &Reaction)> = rows.iter().filter(|r| r.event_id == id).map(|r| (forecast[&r.value_id], r)).collect();
            let got = event_stats(&mine);
            assert_eq!(got.samples as u64, want["samples"].as_u64().unwrap(), "event {id}");
            assert_eq!(got.all, want_block(&want["all"]), "event {id} all");
            assert_eq!(got.beat, want_block(&want["beat_forecast"]), "event {id} beat");
            assert_eq!(got.missed, want_block(&want["missed_forecast"]), "event {id} missed");
            assert_eq!(got.in_line, want_block(&want["in_line"]), "event {id} in line");
        }
    }

    #[test]
    fn the_table_holds_the_same_reactions_read_bar_window_by_bar_window() {
        let g = golden();
        let now = g["now"].as_i64().unwrap();
        let db = crate::db::Database::open(std::path::Path::new(":memory:")).unwrap();
        db.upsert_candles_unchecked("M1", &bars(&g["m1"]));
        db.upsert_candles_unchecked("M5", &bars(&g["m5"]));
        db.upsert_calendar(&events(&g["events"]));
        let want: Vec<Reaction> = g["reactions"].as_array().unwrap().iter().map(reaction).collect();
        assert_eq!(refresh(&db, now), want.len());
        let mut got = db.reactions();
        got.sort_by_key(|r| (r.time_utc, r.value_id));
        assert_eq!(got, want);
        // Nothing changed: nothing written.
        assert_eq!(refresh(&db, now), 0);
        // Advancing the clock without new candles must NOT fabricate later horizons from stale bars.
        let _ = refresh(&db, now + 4 * 3600);
        let r18_stale = db.reactions().into_iter().find(|r| r.value_id == 18).unwrap();
        assert!(r18_stale.ret_1h.is_none() && r18_stale.ret_4h.is_none(), "stale bars must not fill ret_1h/ret_4h: {r18_stale:?}");
        // Once four hours of bars arrive, the recent ones gain their later horizons; settled ones stay.
        let extra_m1: Vec<Candle> = (0..240)
            .map(|k| Candle {
                time: now + k * 60,
                open: 3710.0,
                high: 3712.0,
                low: 3708.0,
                close: 3711.0,
                tick_volume: 1,
                spread: 0,
            })
            .collect();
        db.upsert_candles_unchecked("M1", &extra_m1);
        let later = refresh(&db, now + 4 * 3600);
        assert!(later > 0 && later < want.len(), "{later}");
        let r18 = db.reactions().into_iter().find(|r| r.value_id == 18).unwrap();
        assert!(r18.ret_1h.is_some() && r18.ret_4h.is_some(), "{r18:?}");
    }

    #[test]
    fn settled_reactions_are_read_again_when_their_bars_change() {
        // The golden M1 history has a two-hour hole; release 14 sits inside it, so its base and
        // moves come from the bars before the hole, and four hours on it is settled.
        let g = golden();
        let now = g["now"].as_i64().unwrap();
        let db = crate::db::Database::open(std::path::Path::new(":memory:")).unwrap();
        let (mut m1, m5) = (bars(&g["m1"]), bars(&g["m5"]));
        db.upsert_candles_unchecked("M1", &m1);
        db.upsert_candles_unchecked("M5", &m5);
        let evs = events(&g["events"]);
        db.upsert_calendar(&evs);
        refresh(&db, now);
        let before = db.reactions().into_iter().find(|r| r.value_id == 14).unwrap();
        assert!(before.ret_4h.is_some(), "{before:?}");
        // Gap filling brings the hole's bars (gold $30 higher meanwhile): every reaction that read
        // across the hole must now match the whole new history, as the old app's full recompute.
        let hole: Vec<Candle> = (0..120)
            .map(|k| {
                let t = now - 8 * 3600 + k * 60;
                Candle { time: t, open: 3730.0, high: 3731.0, low: 3729.0, close: 3730.5, tick_volume: 1, spread: 0 }
            })
            .collect();
        db.upsert_candles_unchecked("M1", &hole);
        m1.extend(hole);
        m1.sort_by_key(|b| b.time);
        refresh(&db, now);
        let want = compute(&evs, &Series::whole(&m1, 60), &Series::whole(&m5, 300), now);
        let mut got = db.reactions();
        got.sort_by_key(|r| (r.time_utc, r.value_id));
        let changed = |r: &&Reaction| want.iter().find(|w| w.value_id == r.value_id) != Some(*r);
        assert_eq!(got.iter().filter(changed).collect::<Vec<_>>(), Vec::<&Reaction>::new());
        assert_ne!(db.reactions().into_iter().find(|r| r.value_id == 14).unwrap(), before);
    }

    #[test]
    fn distributions_follow_pandas() {
        // By hand: 1, -2, 3, 4 sorted -2, 1, 3, 4. Median 2; p10 at 0.3 of the way from -2 to 1
        // = -1.1; p90 at 2.7, 0.7 from 3 to 4 = 3.7; mean 1.5; sizes 1, 2, 3, 4 → 2.5; 3 of 4 up.
        let d = dist([Some(1.0), None, Some(-2.0), Some(3.0), Some(4.0)]).unwrap();
        assert_eq!(d, Dist { n: 4, mean: 1.5, median: 2.0, p10: -1.1, p90: 3.7, median_abs: 2.5, pct_up: 75.0 });
        assert_eq!(dist([None, None]), None);
        // Zero is not up: 1 of 3, 33.3%.
        assert_eq!(dist([Some(0.0), Some(1.0), Some(-1.0)]).unwrap().pct_up, 33.3);
    }

    #[test]
    fn an_even_count_has_the_mean_of_the_middle_two_as_its_median() {
        // pandas' median is (a + b) / 2: -0.621 and -0.229 give -0.425, whose nearest double
        // lies just above it, so it rounds to -0.42 (sizes: 0.42 the same way). numpy's quantile
        // lerp gives -0.42500000000000004, which would round to -0.43.
        let d = dist([Some(-0.621), Some(-0.229)]).unwrap();
        assert_eq!((d.median, d.median_abs), (-0.42, 0.42));
    }
}

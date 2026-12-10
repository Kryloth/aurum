use crate::db::{CalendarEvent, Candle, Database};
use crate::indicators::ema_series;
use crate::mt5::ClosedTrade;
use crate::reactions::{event_stats, EventStats, Reaction};
use chrono::{Datelike, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpcomingItem {
    pub event: CalendarEvent,
    pub typical_1h_move: Option<f64>,
    pub samples: usize,
    pub beat_pct_up: Option<f64>,
    pub miss_pct_up: Option<f64>,
}

impl UpcomingItem {
    /// `event` with its event's statistics (`reactions::event_stats`): the typical one-hour move
    /// is the median size of all past releases', the one the banner and the release desk show.
    pub fn new(event: CalendarEvent, stats: &EventStats) -> Self {
        UpcomingItem {
            event,
            typical_1h_move: stats.all.ret_1h.map(|d| d.median_abs),
            samples: stats.samples,
            beat_pct_up: stats.beat.ret_1h.map(|d| d.pct_up),
            miss_pct_up: stats.missed.ret_1h.map(|d| d.pct_up),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwingEstimate {
    pub horizon_hours: f64,
    pub price: f64,
    pub likely_low: f64,
    pub likely_high: f64,
    pub typical_swing: f64,
    pub big_swing: f64,
    pub bias_label: String,
    pub events_in_window: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketStats {
    pub label: String,
    pub count: usize,
    pub wins: usize,
    pub losses: usize,
    pub net: f64,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryAnalytics {
    pub total: BucketStats,
    pub best: Option<f64>,
    pub worst: Option<f64>,
    pub by_hold: Vec<BucketStats>,
    pub with_m15: BucketStats,
    pub counter_m15: BucketStats,
}

fn quantile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).clamp(0.0, (sorted.len() - 1) as f64);
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        sorted[lo] + (sorted[hi] - sorted[lo]) * (idx - lo as f64)
    }
}

pub fn upcoming_with_reactions(db: &Database, hours_ahead: i64) -> Vec<UpcomingItem> {
    let now = Utc::now().timestamp();
    let upcoming = db.get_calendar_events(now - 900, now + hours_ahead * 3600, 2);
    let upcoming: Vec<CalendarEvent> = upcoming
        .into_iter()
        .filter(|e| e.actual.is_none() && (e.currency == "USD" || e.importance >= 3))
        .collect();
    if upcoming.is_empty() {
        return Vec::new();
    }
    // Each event's past reactions (`event_reactions`), as the chart's calendar window reads them.
    let mut rows: HashMap<i64, Vec<(Option<f64>, Reaction)>> = HashMap::new();
    for (forecast, r) in db.reactions_with_forecast() {
        rows.entry(r.event_id).or_default().push((forecast, r));
    }
    upcoming
        .into_iter()
        .map(|ev| {
            let stats = rows
                .get(&ev.event_id)
                .map(|rs| event_stats(&rs.iter().map(|(f, r)| (*f, r)).collect::<Vec<_>>()))
                .unwrap_or_default();
            UpcomingItem::new(ev, &stats)
        })
        .collect()
}

pub fn estimate_swing(db: &Database, horizon_hours: f64, live_price: Option<f64>) -> Option<SwingEstimate> {
    let tf = if horizon_hours <= 6.0 { "M5" } else { "H1" };
    let step: i64 = if tf == "M5" { 300 } else { 3600 };
    let now = Utc::now().timestamp();
    let candles = db.get_candles(tf, Some(now - 60 * 86400), None, 15000);
    if candles.len() < 20 {
        return None;
    }
    let price = live_price.unwrap_or_else(|| candles.last().unwrap().close);
    let n = ((horizon_hours * 3600.0 / step as f64).round() as usize).max(1);
    if candles.len() <= n + 2 {
        return None;
    }

    let now_wknd = matches!(
        Utc.timestamp_opt(now, 0).single().unwrap_or_else(Utc::now).weekday(),
        chrono::Weekday::Sat | chrono::Weekday::Sun
    );

    let mut reg_chg = Vec::new();
    let mut reg_rng = Vec::new();
    let mut all_chg = Vec::new();
    let mut all_rng = Vec::new();

    for i in 0..(candles.len() - n) {
        let chg = candles[i + n].close - candles[i].close;
        let mut hi = f64::NEG_INFINITY;
        let mut lo = f64::INFINITY;
        for c in &candles[(i + 1)..=(i + n)] {
            hi = hi.max(c.high);
            lo = lo.min(c.low);
        }
        let rng = hi - lo;
        all_chg.push(chg);
        all_rng.push(rng);
        let bar_wknd = Utc
            .timestamp_opt(candles[i].time, 0)
            .single()
            .map(|d| matches!(d.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun))
            .unwrap_or(false);
        if bar_wknd == now_wknd {
            reg_chg.push(chg);
            reg_rng.push(rng);
        }
    }

    let (mut chgs, mut rngs) = if reg_chg.len() >= 10 {
        (reg_chg, reg_rng)
    } else {
        (all_chg, all_rng)
    };
    chgs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    rngs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let events = db
        .get_calendar_events(now, now + (horizon_hours * 3600.0) as i64, 2)
        .into_iter()
        .filter(|e| e.actual.is_none() && (e.currency == "USD" || e.importance >= 3))
        .count();

    let scale = if events > 0 {
        (1.0 + 0.12 * (events.min(4) as f64)).min(1.45)
    } else {
        1.0
    };

    let p10 = quantile(&chgs, 0.10) * scale;
    let p90 = quantile(&chgs, 0.90) * scale;
    let med_rng = quantile(&rngs, 0.50) * scale;
    let p80_rng = quantile(&rngs, 0.80) * scale;

    // Simple trend bias from H1 EMA20/50
    let h1 = db.get_candles("H1", None, None, 100);
    let closes: Vec<f64> = h1.iter().map(|c| c.close).collect();
    let bias_label = if closes.len() >= 50 {
        let e20 = ema_series(&closes, 20);
        let e50 = ema_series(&closes, 50);
        let d = e20.last().unwrap() - e50.last().unwrap();
        if d > 2.0 {
            "Slightly Up".into()
        } else if d < -2.0 {
            "Slightly Down".into()
        } else {
            "Neutral".into()
        }
    } else {
        "Neutral".into()
    };

    Some(SwingEstimate {
        horizon_hours,
        price: (price * 100.0).round() / 100.0,
        likely_low: ((price + p10) * 100.0).round() / 100.0,
        likely_high: ((price + p90) * 100.0).round() / 100.0,
        typical_swing: (med_rng * 10.0).round() / 10.0,
        big_swing: (p80_rng * 10.0).round() / 10.0,
        bias_label,
        events_in_window: events,
    })
}

fn bucket_stats(label: &str, subset: &[&ClosedTrade]) -> BucketStats {
    let mut wins = 0usize;
    let mut losses = 0usize;
    let mut gross_w = 0.0;
    let mut gross_l = 0.0;
    let mut net = 0.0;
    for t in subset {
        net += t.net;
        if t.net > 0.005 {
            wins += 1;
            gross_w += t.net;
        } else if t.net < -0.005 {
            losses += 1;
            gross_l += -t.net;
        }
    }
    let count = subset.len();
    let decided = wins + losses;
    let win_rate = if decided > 0 {
        (wins as f64 / decided as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let pf = if gross_l > 0.0 {
        (gross_w / gross_l * 100.0).round() / 100.0
    } else if gross_w > 0.0 {
        99.99
    } else {
        0.0
    };
    BucketStats {
        label: label.to_string(),
        count,
        wins,
        losses,
        net: (net * 100.0).round() / 100.0,
        win_rate,
        profit_factor: pf,
        avg_win: if wins > 0 {
            (gross_w / wins as f64 * 100.0).round() / 100.0
        } else {
            0.0
        },
        avg_loss: if losses > 0 {
            (-gross_l / losses as f64 * 100.0).round() / 100.0
        } else {
            0.0
        },
    }
}

pub fn analyze_history(trades: &[ClosedTrade], m15_candles: &[Candle]) -> HistoryAnalytics {
    let refs: Vec<&ClosedTrade> = trades.iter().collect();
    let total = bucket_stats("All Trades", &refs);
    let best = trades
        .iter()
        .filter(|t| t.net > 0.005)
        .map(|t| t.net)
        .fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |a| a.max(v))));
    let worst = trades
        .iter()
        .filter(|t| t.net < -0.005)
        .map(|t| t.net)
        .fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |a| a.min(v))));

    let b_fast: Vec<&ClosedTrade> = trades
        .iter()
        .filter(|t| (t.close_utc - t.open_utc) <= 10)
        .collect();
    let b_med: Vec<&ClosedTrade> = trades
        .iter()
        .filter(|t| {
            let d = t.close_utc - t.open_utc;
            d > 10 && d <= 180
        })
        .collect();
    let b_slow: Vec<&ClosedTrade> = trades
        .iter()
        .filter(|t| (t.close_utc - t.open_utc) > 180)
        .collect();

    // Build M15 EMA20 vs EMA50 lookup by bar open time
    let mut m15_dir: HashMap<i64, bool> = HashMap::new();
    if m15_candles.len() >= 20 {
        let closes: Vec<f64> = m15_candles.iter().map(|c| c.close).collect();
        let e20 = ema_series(&closes, 20);
        let e50 = ema_series(&closes, 50);
        for (i, c) in m15_candles.iter().enumerate() {
            m15_dir.insert((c.time / 900) * 900, e20[i] >= e50[i]);
        }
    }

    let mut with_m15 = Vec::new();
    let mut counter_m15 = Vec::new();
    for t in trades {
        let bar = (t.open_utc / 900) * 900;
        if let Some(&is_up) = m15_dir.get(&bar) {
            let aligned = (t.side == "buy" && is_up) || (t.side == "sell" && !is_up);
            if aligned {
                with_m15.push(t);
            } else {
                counter_m15.push(t);
            }
        }
    }

    HistoryAnalytics {
        total,
        best,
        worst,
        by_hold: vec![
            bucket_stats("0–10s (Instant)", &b_fast),
            bucket_stats("11s–3m (Scalp)", &b_med),
            bucket_stats("3m+ (Overheld)", &b_slow),
        ],
        with_m15: bucket_stats("With 15m Trend", &with_m15),
        counter_m15: bucket_stats("Counter 15m Trend", &counter_m15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Lots, Price};

    #[test]
    fn the_upcoming_list_gives_the_typical_move_the_release_desk_uses() {
        // Payrolls (event 20) is due in an hour; its three past releases were measured (event
        // reactions) at +9, -12 and +15 in the hour after, against forecasts beaten, missed and
        // beaten. The typical move is the median size, 12, as the banner and the desk say; both
        // beats were followed by a rise (100% up), the miss by a fall (0%).
        let now = Utc::now().timestamp();
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let ev = |value_id: i64, time_utc: i64, actual: Option<f64>| CalendarEvent {
            value_id,
            event_id: 20,
            time_utc,
            country: "US".into(),
            currency: "USD".into(),
            name: "Nonfarm Payrolls".into(),
            importance: 3,
            unit: "job".into(),
            multiplier: 1,
            actual,
            forecast: Some(180.0),
            previous: Some(170.0),
        };
        db.upsert_calendar(&[ev(1, now - 30 * 86_400, Some(190.0)), ev(2, now - 20 * 86_400, Some(150.0)), ev(3, now - 10 * 86_400, Some(200.0)), ev(4, now + 3600, None)]);
        let r = |value_id: i64, ret_1h: f64, surprise: f64| crate::reactions::Reaction {
            value_id,
            event_id: 20,
            time_utc: now - (4 - value_id) * 10 * 86_400,
            surprise: Some(surprise),
            base_price: 3700.0,
            ret_1h: Some(ret_1h),
            ..Default::default()
        };
        db.save_reactions(&[r(1, 9.0, 10.0), r(2, -12.0, -30.0), r(3, 15.0, 20.0)]);
        let items = upcoming_with_reactions(&db, 72);
        assert_eq!(items.len(), 1);
        let u = &items[0];
        assert_eq!((u.event.value_id, u.typical_1h_move, u.samples, u.beat_pct_up, u.miss_pct_up), (4, Some(12.0), 3, Some(100.0), Some(0.0)));
        // The same numbers the chart's calendar window gives it.
        let book = crate::calendar::NewsBook::load(&db, None, now);
        let s = book.stats(20);
        assert_eq!((book.typical_move_1h(20), s.samples, s.beat.ret_1h.map(|d| d.pct_up)), (u.typical_1h_move, u.samples, u.beat_pct_up));
    }

    #[test]
    fn leak_scorecard_buckets_hold_and_m15_alignment() {
        let mut m15 = Vec::new();
        // Uptrending M15 candles so EMA20 >= EMA50
        let base_t = (1_700_000_000 / 900) * 900;
        for i in 0..80 {
            let px = 3000.0 + i as f64 * 1.5;
            m15.push(Candle {
                time: base_t + i * 900,
                open: px - 0.5,
                high: px + 1.0,
                low: px - 1.0,
                close: px,
                tick_volume: 100,
                spread: 120,
            });
        }
        let bar_t = m15[65].time;
        let trades = vec![
            ClosedTrade {
                position: 1,
                symbol: "XAUUSD247".into(),
                side: "buy".into(),
                volume: Lots::new(0.05),
                open_price: Price::new(3090.0),
                close_price: Price::new(3094.0),
                open_utc: bar_t + 60,
                close_utc: bar_t + 100, // 40s scalp, with 15m trend
                net: 20.0,
                costs: 0.0,
                reason: "manual".into(),
                closes: 1,
                source: "desktop".into(),
                source_name: "Aurum".into(),
            },
            ClosedTrade {
                position: 2,
                symbol: "XAUUSD247".into(),
                side: "sell".into(),
                volume: Lots::new(0.05),
                open_price: Price::new(3094.0),
                close_price: Price::new(3102.0),
                open_utc: bar_t + 120,
                close_utc: bar_t + 420, // 300s overheld, counter 15m trend
                net: -40.0,
                costs: 0.0,
                reason: "manual".into(),
                closes: 1,
                source: "desktop".into(),
                source_name: "Aurum".into(),
            },
        ];

        let stats = analyze_history(&trades, &m15);
        assert_eq!(stats.total.count, 2);
        assert_eq!(stats.with_m15.wins, 1);
        assert_eq!(stats.counter_m15.losses, 1);
        assert_eq!(stats.by_hold[1].count, 1); // 11s-3m
        assert_eq!(stats.by_hold[2].count, 1); // 3m+
    }
}

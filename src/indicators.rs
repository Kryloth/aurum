use crate::db::Candle;
use chrono::{Datelike, FixedOffset, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrendDir {
    Up,
    Down,
    Flat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TfRead {
    pub tf: String,
    pub dir: TrendDir,
    pub ema20: f64,
    pub ema50: f64,
    pub rsi14: Option<f64>,
    pub atr14: Option<f64>,
    pub slope_5: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionQuality {
    Prime,
    Normal,
    Caution,
    Danger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub local_hour: u32,
    pub label: String,
    pub active_markets: Vec<String>,
    pub quality: SessionQuality,
    pub note: String,
}

/// How the market's conditions read right now; it sets the radar card's tint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RadarAlert {
    Clear,
    Caution,
    Danger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupRadar {
    pub alert: RadarAlert,
    /// The plain 15m trend (EMA20 against EMA50), for the ticket's counter-trend line.
    pub trend_15m: Option<TrendDir>,
    pub headline: String,
    /// The usual high-to-low range of gold over the next 15 minutes and the next hour, in
    /// dollars (`expected_ranges`); None on weekends or with too little 15m history.
    pub expected_range_15m: Option<f64>,
    pub expected_range_1h: Option<f64>,
    pub mtf: Vec<TfRead>,
    pub vwap: Option<f64>,
    pub stretch_atr: Option<f64>,
    pub session: SessionInfo,
    pub suggested_lot: f64,
    pub cautions: Vec<String>,
    pub yesterday_high: Option<f64>,
    pub yesterday_low: Option<f64>,
    pub today_high: Option<f64>,
    pub today_low: Option<f64>,
}

pub fn ema_series(values: &[f64], period: usize) -> Vec<f64> {
    if values.is_empty() || period == 0 {
        return Vec::new();
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut out = Vec::with_capacity(values.len());
    let mut cur = values[0];
    out.push(cur);
    for &v in &values[1..] {
        cur = v * k + cur * (1.0 - k);
        out.push(cur);
    }
    out
}

pub fn rsi_last(closes: &[f64], period: usize) -> Option<f64> {
    if closes.len() <= period || period == 0 {
        return None;
    }
    let mut avg_gain = 0.0;
    let mut avg_loss = 0.0;
    for i in 1..=period {
        let d = closes[i] - closes[i - 1];
        if d > 0.0 {
            avg_gain += d;
        } else {
            avg_loss += -d;
        }
    }
    avg_gain /= period as f64;
    avg_loss /= period as f64;
    for i in (period + 1)..closes.len() {
        let d = closes[i] - closes[i - 1];
        let g = d.max(0.0);
        let l = (-d).max(0.0);
        avg_gain = (avg_gain * (period as f64 - 1.0) + g) / period as f64;
        avg_loss = (avg_loss * (period as f64 - 1.0) + l) / period as f64;
    }
    if avg_loss < 1e-12 {
        return Some(if avg_gain < 1e-12 { 50.0 } else { 100.0 });
    }
    let rs = avg_gain / avg_loss;
    Some(((100.0 - 100.0 / (1.0 + rs)) * 10.0).round() / 10.0)
}

pub fn atr_last(candles: &[Candle], period: usize) -> Option<f64> {
    if candles.len() <= period || period == 0 {
        return None;
    }
    let alpha = 1.0 / period as f64;
    let mut val = candles[0].high - candles[0].low;
    for i in 1..candles.len() {
        let prev_c = candles[i - 1].close;
        let tr = (candles[i].high - candles[i].low)
            .max((candles[i].high - prev_c).abs())
            .max((candles[i].low - prev_c).abs());
        val = tr * alpha + val * (1.0 - alpha);
    }
    Some((val * 1000.0).round() / 1000.0)
}

pub fn compute_vwap(candles: &[Candle], day_start_utc: i64) -> Option<f64> {
    let mut pv = 0.0;
    let mut vol = 0.0;
    for c in candles {
        if c.time < day_start_utc {
            continue;
        }
        let typical = (c.high + c.low + c.close) / 3.0;
        let v = (c.tick_volume.max(1)) as f64;
        pv += typical * v;
        vol += v;
    }
    if vol <= 0.0 {
        None
    } else {
        Some((pv / vol * 100.0).round() / 100.0)
    }
}

pub fn analyze_tf(tf: &str, candles: &[Candle], live_bid: Option<f64>) -> Option<TfRead> {
    if candles.len() < 20 {
        return None;
    }
    let mut closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    if let Some(bid) = live_bid {
        if let Some(last) = closes.last_mut() {
            *last = bid;
        }
    }
    let e20 = ema_series(&closes, 20);
    let e50 = ema_series(&closes, 50);
    let last20 = *e20.last()?;
    let last50 = *e50.last()?;
    let slope_5 = if e20.len() >= 6 {
        last20 - e20[e20.len() - 6]
    } else {
        0.0
    };
    let atr = atr_last(candles, 14);
    let flat_band = atr.unwrap_or(1.0) * 0.08;
    let diff = last20 - last50;
    let dir = if diff.abs() < flat_band {
        TrendDir::Flat
    } else if diff > 0.0 {
        TrendDir::Up
    } else {
        TrendDir::Down
    };

    Some(TfRead {
        tf: tf.to_string(),
        dir,
        ema20: (last20 * 100.0).round() / 100.0,
        ema50: (last50 * 100.0).round() / 100.0,
        rsi14: rsi_last(&closes, 14),
        atr14: atr,
        slope_5: (slope_5 * 100.0).round() / 100.0,
    })
}

pub fn classify_session(now_utc: i64, tz_offset_mins: i32) -> SessionInfo {
    let offset = FixedOffset::east_opt(tz_offset_mins * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
    let local = offset
        .timestamp_opt(now_utc, 0)
        .single()
        .unwrap_or_else(|| Utc::now().with_timezone(&offset));
    let ny = chrono_tz::America::New_York
        .timestamp_opt(now_utc, 0)
        .single()
        .unwrap_or_else(|| Utc::now().with_timezone(&chrono_tz::America::New_York));
    let hr_local = local.hour();
    let ny_wd = ny.weekday();
    let ny_hr = ny.hour();

    // Global forex/spot gold weekend: Friday 17:00 NY through Sunday 17:00 NY (DST-aware).
    let weekend = matches!(ny_wd, chrono::Weekday::Sat)
        || (ny_wd == chrono::Weekday::Fri && ny_hr >= 17)
        || (ny_wd == chrono::Weekday::Sun && ny_hr < 17);

    if weekend {
        return SessionInfo {
            local_hour: hr_local,
            label: "Weekend CFD".into(),
            active_markets: vec!["24/7 Synthetic".into()],
            quality: SessionQuality::Caution,
            note: "Main gold markets are closed. Thin weekend drift — expect chop and low follow-through.".into(),
        };
    }

    // Read open cities from the exact same DST-aware session schedule the chart draws.
    let open: Vec<crate::sessions::City> = crate::sessions::bands(now_utc - 86_400, now_utc + 86_400)
        .into_iter()
        .filter(|b| b.start <= now_utc && now_utc < b.end)
        .map(|b| b.city)
        .collect();
    let active: Vec<String> = open.iter().map(|c| c.name().to_string()).collect();

    // Daily rollover: 17:00–18:59 NY (22:00–23:59 UTC in winter EST; 21:00–22:59 UTC in summer EDT).
    if (17..19).contains(&ny_hr) {
        return SessionInfo {
            local_hour: hr_local,
            label: "Daily Rollover".into(),
            active_markets: active,
            quality: SessionQuality::Danger,
            note: "Spreads widen sharply during daily rollover. Avoid opening trades.".into(),
        };
    }

    let has_london = open.contains(&crate::sessions::City::London);
    let has_ny = open.contains(&crate::sessions::City::NewYork);

    if has_london && has_ny {
        return SessionInfo {
            local_hour: hr_local,
            label: "London–NY Overlap".into(),
            active_markets: active,
            quality: SessionQuality::Prime,
            note: "Peak liquidity and cleanest directional follow-through for gold scalping.".into(),
        };
    }
    if has_london {
        return SessionInfo {
            local_hour: hr_local,
            label: "London Session".into(),
            active_markets: active,
            quality: SessionQuality::Prime,
            note: "Strong London momentum — your historically highest-EV session.".into(),
        };
    }
    if has_ny {
        return SessionInfo {
            local_hour: hr_local,
            label: "Late NY / Chop".into(),
            active_markets: active,
            quality: SessionQuality::Caution,
            note: "Late session chop & fakeouts — stay selective and size down.".into(),
        };
    }

    SessionInfo {
        local_hour: hr_local,
        label: "Asia Session".into(),
        active_markets: active,
        quality: SessionQuality::Normal,
        note: "Moderate Asia liquidity — watch for range chop around Tokyo mid-day.".into(),
    }
}

/// Scales recommended lot size proportionally to equity (~0.05L per $200, clamped to 0.01..0.10).
pub fn suggested_lot_for_equity(equity: Option<f64>) -> f64 {
    let Some(eq) = equity else {
        return 0.01;
    };
    if !eq.is_finite() || eq <= 0.0 {
        return 0.01;
    }
    let raw = (eq / 4000.0).clamp(0.01, 0.10);
    (raw * 100.0).floor() / 100.0
}

/// The usual high-to-low range over the next 15 minutes and the next hour at `now`, in dollars.
///
/// The current 15m ATR, scaled by how lively the coming quarter-hours usually are against an
/// average quarter-hour (the clock, learned from the weekday bars given), times one constant
/// per horizon fitted on the same history (the median of what happened over what this would
/// have said). Replayed on 8 weeks of Aurum's own bars, it beat the plain ATR: log correlation
/// 0.68 against 0.45 for the next 15 minutes, 0.63 against 0.36 for the next hour
/// (docs/radar-research.md). None on weekends (the broker's synthetic market) and with fewer
/// than `MIN_CLOCK_WEEKDAYS` weekdays of bars.
pub fn expected_ranges(m15: &[Candle], now: i64) -> Option<(f64, f64)> {
    if !is_weekday(now) {
        return None;
    }
    let weekdays: std::collections::HashSet<i64> =
        m15.iter().filter(|c| is_weekday(c.time)).map(|c| c.time.div_euclid(86_400)).collect();
    if weekdays.len() < MIN_CLOCK_WEEKDAYS {
        return None;
    }
    // The clock: each quarter-hour's mean range against the mean of all, weekdays only.
    let (mut sum, mut count) = ([0.0_f64; 96], [0_u32; 96]);
    let (mut total, mut n) = (0.0, 0_u32);
    for c in m15.iter().filter(|c| is_weekday(c.time)) {
        let s = quarter(c.time);
        sum[s] += c.high - c.low;
        count[s] += 1;
        total += c.high - c.low;
        n += 1;
    }
    let base = total / f64::from(n);
    if base <= 0.0 {
        return None;
    }
    let factor = |t: i64| {
        let s = quarter(t);
        if count[s] >= 3 { sum[s] / f64::from(count[s]) / base } else { 1.0 }
    };
    let hour_factor = |t: i64| (0..4).map(|k| factor(t + k * 900)).sum::<f64>() / 4.0;
    // Wilder's ATR(14) along the bars, as `atr_last` takes it.
    let mut atr = Vec::with_capacity(m15.len());
    let mut v = m15[0].high - m15[0].low;
    for (i, c) in m15.iter().enumerate() {
        if i > 0 {
            let pc = m15[i - 1].close;
            let tr = (c.high - c.low).max((c.high - pc).abs()).max((c.low - pc).abs());
            v = tr / 14.0 + v * (1.0 - 1.0 / 14.0);
        }
        atr.push(v);
    }
    // The constants: what happened next over what the ATR and the clock would have said.
    let (mut k15, mut k1h) = (Vec::new(), Vec::new());
    for i in 0..m15.len().saturating_sub(4) {
        let next = &m15[i + 1..=i + 4];
        let joined = next.iter().enumerate().all(|(k, c)| c.time == m15[i].time + 900 * (k as i64 + 1));
        let f15 = factor(next[0].time);
        let f1h = hour_factor(next[0].time);
        if !is_weekday(m15[i].time) || !joined || atr[i] <= 0.0 || f15 <= 0.0 || f1h <= 0.0 {
            continue;
        }
        k15.push((next[0].high - next[0].low) / (atr[i] * f15));
        let hi = next.iter().map(|c| c.high).fold(f64::MIN, f64::max);
        let lo = next.iter().map(|c| c.low).fold(f64::MAX, f64::min);
        k1h.push((hi - lo) / (atr[i] * f1h));
    }
    if k15.len() < 96 {
        return None;
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    let now_atr = *atr.last()?;
    if !now_atr.is_finite() || now_atr <= 0.0 {
        return None;
    }
    // The next 15 minutes centre on now + 7.5 minutes.
    let mid = now + 450;
    let round = |x: f64| (x * 100.0).round() / 100.0;
    Some((round(median(k15) * now_atr * factor(mid)), round(median(k1h) * now_atr * hour_factor(mid))))
}

/// Weekdays of bar history the usual range needs before it shows.
pub const MIN_CLOCK_WEEKDAYS: usize = 10;

/// Monday to Friday in UTC (the Unix epoch fell on a Thursday).
fn is_weekday(t: i64) -> bool {
    (t.div_euclid(86_400) + 3) % 7 < 5
}

/// The quarter-hour of the UTC day, 0..96.
fn quarter(t: i64) -> usize {
    (t.rem_euclid(86_400) / 900) as usize
}

/// The radar's headline: the 15m trend, then what the 1m is doing against it ("15m Up, 1m
/// Pulling Back"). A description only, never a call to buy or sell.
fn describe(t15: &TrendDir, t1: &TrendDir) -> String {
    let word = |d: &TrendDir| match d {
        TrendDir::Up => "Up",
        TrendDir::Down => "Down",
        TrendDir::Flat => "Flat",
    };
    let m1 = match (t15, t1) {
        (TrendDir::Up, TrendDir::Down) => "Pulling Back".to_string(),
        (TrendDir::Down, TrendDir::Up) => "Bouncing".to_string(),
        (_, d) => word(d).to_string(),
    };
    format!("15m {}, 1m {m1}", word(t15))
}

pub fn build_setup_radar(
    m1: &[Candle],
    m5: &[Candle],
    m15: &[Candle],
    h1: &[Candle],
    h4: &[Candle],
    live_bid: Option<f64>,
    live_spread: Option<f64>,
    max_spread_warn: f64,
    equity: Option<f64>,
    now_utc: i64,
    tz_offset_mins: i32,
    day_start_utc: i64,
    upcoming_high_mins: Option<i64>,
    recent_high_mins: Option<i64>,
) -> SetupRadar {
    let r1 = analyze_tf("M1", m1, live_bid);
    let r5 = analyze_tf("M5", m5, live_bid);
    let r15 = analyze_tf("M15", m15, live_bid);
    let rh1 = analyze_tf("H1", h1, live_bid);
    let rh4 = analyze_tf("H4", h4, live_bid);

    let mtf: Vec<TfRead> = [r1.clone(), r5, r15.clone(), rh1, rh4]
        .into_iter()
        .flatten()
        .collect();

    let vwap = compute_vwap(m1, day_start_utc);
    let session = classify_session(now_utc, tz_offset_mins);
    let price = live_bid.or_else(|| m1.last().map(|c| c.close));

    let stretch_atr = match (price, r1.as_ref()) {
        (Some(p), Some(t1)) => t1.atr14.and_then(|a| {
            if a > 0.01 {
                Some(((p - t1.ema20) / a * 100.0).round() / 100.0)
            } else {
                None
            }
        }),
        _ => None,
    };

    let mut cautions = Vec::new();
    if let Some(sp) = live_spread {
        if sp > max_spread_warn {
            cautions.push(format!("Wide spread (${sp:.3}) — fills will eat your scalp."));
        }
    }
    // News: from 15 minutes before a big USD release to 30 minutes after it, when the swings
    // are widest. A release under a minute old reads "just out" only, not also "in 0m".
    let just_out = recent_high_mins == Some(0);
    if let Some(mins) = upcoming_high_mins {
        if (0..=15).contains(&mins) && !(mins == 0 && just_out) {
            cautions.push(format!("High-impact USD news in {mins}m — expect violent spikes."));
        }
    }
    if let Some(mins) = recent_high_mins {
        if (0..=crate::calendar::AFTER_SHOCK_SECS / 60).contains(&mins) {
            cautions.push(if mins == 0 {
                "High-impact USD news just out — swings run hardest for 30m.".to_string()
            } else {
                format!("High-impact USD news {mins}m ago — swings run hardest for 30m.")
            });
        }
    }
    if session.quality == SessionQuality::Danger {
        cautions.push(session.note.clone());
    } else if session.quality == SessionQuality::Caution {
        cautions.push(session.note.clone());
    }
    if let Some(st) = stretch_atr {
        if st.abs() >= 1.8 {
            cautions.push(format!(
                "Price is {:.1}× ATR away from 1m EMA20 — extended, don't chase.",
                st.abs()
            ));
        }
    }
    if let (Some(p), Some(t15)) = (price, r15.as_ref()) {
        if t15.dir == TrendDir::Down && p > t15.ema50 {
            cautions.push("Price is already above 15m EMA50 — 15m downtrend may be reversing.".into());
        } else if t15.dir == TrendDir::Up && p < t15.ema50 {
            cautions.push("Price is already below 15m EMA50 — 15m uptrend may be reversing.".into());
        }
    }

    // Yesterday & Today High/Low from H1 candles
    let yday_start = day_start_utc - 86400;
    let mut y_hi = f64::NEG_INFINITY;
    let mut y_lo = f64::INFINITY;
    let mut t_hi = f64::NEG_INFINITY;
    let mut t_lo = f64::INFINITY;
    for c in h1 {
        if c.time >= yday_start && c.time < day_start_utc {
            y_hi = y_hi.max(c.high);
            y_lo = y_lo.min(c.low);
        } else if c.time >= day_start_utc {
            t_hi = t_hi.max(c.high);
            t_lo = t_lo.min(c.low);
        }
    }
    if let Some(p) = live_bid {
        if t_hi.is_finite() {
            t_hi = t_hi.max(p);
            t_lo = t_lo.min(p);
        }
    }

    // What the market is doing, said plainly, with no side to trade: replayed on Aurum's own bars
    // the radar's buy and sell calls did no better than random entries, and at minute scale
    // worse (docs/radar-research.md), so the radar describes and cautions only.
    let headline = if session.quality == SessionQuality::Danger {
        "Daily Rollover — Do Not Trade".to_string()
    } else {
        match (r15.as_ref(), r1.as_ref()) {
            (Some(t15), Some(t1)) => describe(&t15.dir, &t1.dir),
            _ => "Waiting for enough candle history…".to_string(),
        }
    };
    let usual = expected_ranges(m15, now_utc);
    let alert = if session.quality == SessionQuality::Danger {
        RadarAlert::Danger
    } else if cautions.is_empty() {
        RadarAlert::Clear
    } else {
        RadarAlert::Caution
    };

    SetupRadar {
        alert,
        trend_15m: r15.map(|t| t.dir),
        headline,
        expected_range_15m: usual.map(|u| u.0),
        expected_range_1h: usual.map(|u| u.1),
        mtf,
        vwap,
        stretch_atr,
        session,
        suggested_lot: suggested_lot_for_equity(equity),
        cautions,
        yesterday_high: y_hi.is_finite().then(|| (y_hi * 100.0).round() / 100.0),
        yesterday_low: y_lo.is_finite().then(|| (y_lo * 100.0).round() / 100.0),
        today_high: t_hi.is_finite().then(|| (t_hi * 100.0).round() / 100.0),
        today_low: t_lo.is_finite().then(|| (t_lo * 100.0).round() / 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_candles(start: f64, step: f64, n: usize) -> Vec<Candle> {
        (0..n)
            .map(|i| {
                let c = start + step * i as f64;
                Candle {
                    time: 1_700_000_000 + (i as i64) * 60,
                    open: c - step * 0.5,
                    high: c + 0.5,
                    low: c - 0.5,
                    close: c,
                    tick_volume: 100,
                    spread: 15,
                }
            })
            .collect()
    }

    #[test]
    fn ema_and_trend_detect_up_and_down() {
        let up = synthetic_candles(3700.0, 1.0, 60);
        let r = analyze_tf("M15", &up, None).unwrap();
        assert_eq!(r.dir, TrendDir::Up);
        assert!(r.ema20 > r.ema50);

        let dn = synthetic_candles(3800.0, -1.0, 60);
        let r2 = analyze_tf("M1", &dn, None).unwrap();
        assert_eq!(r2.dir, TrendDir::Down);
        assert!(r2.ema20 < r2.ema50);
    }

    // Wednesday 2023-11-15 13:13 UTC: the London–NY overlap (Prime), so no session penalty.
    const PRIME_NOW: i64 = 1_700_000_000 + 15 * 3600;

    /// The radar for these 15m, 1m and H1 bars, with no spread, Caution session or news in the
    /// way unless given.
    fn radar_with(m15: &[Candle], m1: &[Candle], h1: &[Candle], upcoming: Option<i64>, recent: Option<i64>) -> SetupRadar {
        let bid = m1.last().unwrap().close;
        build_setup_radar(m1, m1, m15, h1, h1, Some(bid), Some(0.1), 1.0, Some(400.0), PRIME_NOW, 0, PRIME_NOW - 3600, upcoming, recent)
    }

    fn dir(r: &SetupRadar, tf: &str) -> TrendDir {
        r.mtf.iter().find(|t| t.tf == tf).unwrap().dir.clone()
    }

    /// The radar at `now` with flat bars on every timeframe: no trend, no stretch, no cautions
    /// but the session's and the news'.
    fn flat_at(now: i64, upcoming: Option<i64>) -> SetupRadar {
        let flat = synthetic_candles(3700.0, 0.0, 60);
        build_setup_radar(&flat, &flat, &flat, &flat, &flat, Some(3700.0), Some(0.1), 1.0, Some(400.0), now, 0, now - 3600, upcoming, None)
    }

    #[test]
    fn the_radar_describes_the_trend_and_favours_no_side() {
        let up = synthetic_candles(3700.0, 1.0, 60);
        let down = synthetic_candles(3800.0, -1.0, 60);
        let flat = synthetic_candles(3700.0, 0.0, 60);
        let flat_at_3741 = synthetic_candles(3741.0, 0.0, 60);
        for (m15, m1, want, trend) in [
            (&up, &down, "15m Up, 1m Pulling Back", TrendDir::Up),
            (&down, &up, "15m Down, 1m Bouncing", TrendDir::Down),
            (&up, &up, "15m Up, 1m Up", TrendDir::Up),
            (&down, &down, "15m Down, 1m Down", TrendDir::Down),
            (&up, &flat, "15m Up, 1m Flat", TrendDir::Up),
            // Flat at the 1m's last close, since the live bid closes the forming 15m bar.
            (&flat_at_3741, &down, "15m Flat, 1m Down", TrendDir::Flat),
        ] {
            let r = radar_with(m15, m1, m15, None, None);
            assert_eq!(dir(&r, "M15"), trend, "set-up for {want}");
            assert_eq!(r.headline, want);
            assert_eq!(r.trend_15m, Some(trend));
        }
        // Nothing in the radar names a side to trade any more.
        let json = serde_json::to_string(&radar_with(&up, &down, &up, None, None)).unwrap();
        for gone in ["favored_side", "quality_score", "verdict"] {
            assert!(!json.contains(gone), "{gone} is still in {json}");
        }
    }

    #[test]
    fn the_alert_is_clear_caution_or_danger() {
        let clear = flat_at(PRIME_NOW, None);
        assert_eq!((clear.alert.clone(), clear.cautions.len()), (RadarAlert::Clear, 0), "{:?}", clear.cautions);
        assert_eq!(clear.headline, "15m Flat, 1m Flat");
        assert_eq!(flat_at(PRIME_NOW, Some(5)).alert, RadarAlert::Caution, "news in 5m");
        // 22:30 UTC on a weekday: the daily rollover.
        let roll = flat_at(PRIME_NOW + 9 * 3600 + 17 * 60, None);
        assert_eq!(roll.alert, RadarAlert::Danger);
        assert_eq!(roll.headline, "Daily Rollover — Do Not Trade");
        let empty = build_setup_radar(&[], &[], &[], &[], &[], None, None, 1.0, None, PRIME_NOW, 0, PRIME_NOW - 3600, None, None);
        assert_eq!((empty.headline.as_str(), empty.trend_15m), ("Waiting for enough candle history…", None));
    }

    #[test]
    fn news_caution_runs_from_15_minutes_before_to_30_after_a_release() {
        let up = synthetic_candles(3700.0, 1.0, 60);
        let news = |r: &SetupRadar| r.cautions.iter().filter(|c| c.contains("High-impact USD news")).cloned().collect::<Vec<_>>();
        assert_eq!(news(&radar_with(&up, &up, &up, Some(10), None)), vec!["High-impact USD news in 10m — expect violent spikes.".to_string()]);
        assert_eq!(news(&radar_with(&up, &up, &up, None, Some(0))), vec!["High-impact USD news just out — swings run hardest for 30m.".to_string()]);
        assert_eq!(news(&radar_with(&up, &up, &up, None, Some(12))), vec!["High-impact USD news 12m ago — swings run hardest for 30m.".to_string()]);
        assert_eq!(news(&radar_with(&up, &up, &up, None, Some(30))).len(), 1);
        assert!(news(&radar_with(&up, &up, &up, None, Some(31))).is_empty());
        assert!(news(&radar_with(&up, &up, &up, Some(16), None)).is_empty());
        // One release can be both just out and the next one's neighbour: each line once.
        assert_eq!(news(&radar_with(&up, &up, &up, Some(5), Some(3))).len(), 2);
        assert_eq!(news(&radar_with(&up, &up, &up, Some(0), Some(0))), vec!["High-impact USD news just out — swings run hardest for 30m.".to_string()]);
    }

    // Monday 2023-11-13 00:00 UTC.
    const MONDAY: i64 = 1_699_833_600;

    /// `days` of 15m bars from MONDAY, every bar 1.00 high-to-low, except the 13:00–13:15 UTC
    /// quarter on weekdays, which is 2.00.
    fn clock_bars(days: i64) -> Vec<Candle> {
        (0..days * 96)
            .map(|i| {
                let time = MONDAY + i * 900;
                let busy = (time % 86_400) / 900 == 52 && is_weekday(time);
                let half = if busy { 1.0 } else { 0.5 };
                Candle { time, open: 3700.0, high: 3700.0 + half, low: 3700.0 - half, close: 3700.0, tick_volume: 100, spread: 140 }
            })
            .collect()
    }

    #[test]
    fn the_usual_range_follows_the_clock() {
        let bars = clock_bars(21);
        // Thursday of week three at 12:55 and at 9:55 UTC: the next 15 minutes centre on
        // 13:02:30, in the busy quarter, and on 10:02:30, in a plain one.
        let thu = MONDAY + 17 * 86_400;
        let (busy15, busy1h) = expected_ranges(&bars, thu + 12 * 3600 + 55 * 60).expect("enough history");
        let (plain15, plain1h) = expected_ranges(&bars, thu + 9 * 3600 + 55 * 60).expect("enough history");
        assert!((busy15 / plain15 - 2.0).abs() < 0.05, "busy {busy15} vs plain {plain15}");
        // The hour holds one busy quarter in four: (2 + 1 + 1 + 1) / 4 of a plain hour.
        assert!((busy1h / plain1h - 1.25).abs() < 0.05, "busy {busy1h} vs plain {plain1h}");
        assert!(plain1h >= plain15, "an hour ranges at least as far as 15 minutes");
    }

    #[test]
    fn the_usual_range_is_blank_on_weekends_and_with_little_history() {
        let bars = clock_bars(21);
        let saturday = MONDAY + 19 * 86_400 + 12 * 3600;
        assert_eq!(expected_ranges(&bars, saturday), None, "weekend");
        let short = clock_bars(8);
        assert_eq!(expected_ranges(&short, MONDAY + 7 * 86_400 + 3 * 86_400 / 2), None, "six weekdays only");
        assert_eq!(expected_ranges(&[], MONDAY), None);
    }

    #[test]
    fn the_radar_carries_the_usual_range() {
        let bars = clock_bars(21);
        let now = MONDAY + 17 * 86_400 + 12 * 3600 + 52 * 60;
        let r = build_setup_radar(&bars, &bars, &bars, &bars, &bars, Some(3700.0), Some(0.1), 1.0, None, now, 0, now - 3600, None, None);
        assert_eq!((r.expected_range_15m, r.expected_range_1h), expected_ranges(&bars, now).map(|(a, b)| (Some(a), Some(b))).unwrap());
    }

    #[test]
    fn cautions_when_price_crosses_15m_ema50_against_15m_trend() {
        let down = synthetic_candles(3800.0, -1.0, 60); // 15m EMA20 < EMA50 (~3765)
        let up = synthetic_candles(3700.0, 1.0, 60);    // 15m EMA20 > EMA50 (~3735)
        let flat = synthetic_candles(3700.0, 0.0, 60);

        // Price below 15m EMA50 in a 15m downtrend: no reversal caution.
        let ok_dn = build_setup_radar(&down, &down, &down, &down, &down, Some(3740.0), Some(0.1), 1.0, Some(400.0), PRIME_NOW, 0, PRIME_NOW - 3600, None, None);
        assert!(!ok_dn.cautions.iter().any(|c| c.contains("15m EMA50")), "{:?}", ok_dn.cautions);

        // Price already above 15m EMA50 while 15m EMA20 is still below EMA50: must caution!
        let rev_dn = build_setup_radar(&up, &up, &down, &down, &down, Some(3780.0), Some(0.1), 1.0, Some(400.0), PRIME_NOW, 0, PRIME_NOW - 3600, None, None);
        assert_eq!(dir(&rev_dn, "M15"), TrendDir::Down);
        assert_eq!(rev_dn.alert, RadarAlert::Caution);
        assert!(rev_dn.cautions.iter().any(|c| c.contains("above 15m EMA50")), "{:?}", rev_dn.cautions);

        // Mirror: price already below 15m EMA50 while 15m EMA20 is still above EMA50.
        let rev_up = build_setup_radar(&down, &down, &up, &up, &up, Some(3718.0), Some(0.1), 1.0, Some(400.0), PRIME_NOW, 0, PRIME_NOW - 3600, None, None);
        assert_eq!(dir(&rev_up, "M15"), TrendDir::Up);
        assert_eq!(rev_up.alert, RadarAlert::Caution);
        assert!(rev_up.cautions.iter().any(|c| c.contains("below 15m EMA50")), "{:?}", rev_up.cautions);

        // Flat 15m: never fires.
        let fl = build_setup_radar(&flat, &flat, &flat, &flat, &flat, Some(3700.0), Some(0.1), 1.0, Some(400.0), PRIME_NOW, 0, PRIME_NOW - 3600, None, None);
        assert!(!fl.cautions.iter().any(|c| c.contains("15m EMA50")));
    }

    #[test]
    fn suggested_lot_scales_safely() {
        assert_eq!(suggested_lot_for_equity(Some(190.0)), 0.04);
        assert_eq!(suggested_lot_for_equity(Some(420.0)), 0.10);
        assert_eq!(suggested_lot_for_equity(Some(30.0)), 0.01);
        assert_eq!(suggested_lot_for_equity(Some(f64::NAN)), 0.01);
        assert_eq!(suggested_lot_for_equity(Some(f64::INFINITY)), 0.01);
        assert_eq!(rsi_last(&[3000.0; 20], 14), Some(50.0));
    }

    #[test]
    fn classify_session_follows_dst_and_matches_chart_sessions() {
        let ts = |y: i32, m: u32, d: u32, h: u32, min: u32| {
            chrono::NaiveDate::from_ymd_opt(y, m, d)
                .unwrap()
                .and_hms_opt(h, min, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        };
        // Winter (Dec 14, 2026): London 08-17 UTC, NY 13-22 UTC, Rollover 22-24 UTC.
        assert_eq!(classify_session(ts(2026, 12, 14, 7, 59), 420).label, "Asia Session");
        assert_eq!(classify_session(ts(2026, 12, 14, 8, 0), 420).label, "London Session");
        assert_eq!(classify_session(ts(2026, 12, 14, 12, 59), 420).label, "London Session");
        assert_eq!(classify_session(ts(2026, 12, 14, 13, 0), 420).label, "London–NY Overlap");
        assert_eq!(classify_session(ts(2026, 12, 14, 16, 59), 420).label, "London–NY Overlap");
        assert_eq!(classify_session(ts(2026, 12, 14, 17, 0), 420).label, "Late NY / Chop");
        assert_eq!(classify_session(ts(2026, 12, 14, 22, 0), 420).label, "Daily Rollover");
        // Summer (Jul 15, 2026): London 07-16 UTC, NY 12-21 UTC, Rollover 21-23 UTC.
        assert_eq!(classify_session(ts(2026, 7, 15, 7, 0), 420).label, "London Session");
        assert_eq!(classify_session(ts(2026, 7, 15, 12, 0), 420).label, "London–NY Overlap");
        assert_eq!(classify_session(ts(2026, 7, 15, 16, 0), 420).label, "Late NY / Chop");
        assert_eq!(classify_session(ts(2026, 7, 15, 21, 0), 420).label, "Daily Rollover");
        // Weekend ends Sunday 17:00 NY (22:00 UTC in Dec -> Mon 05:00 WIB).
        assert_eq!(classify_session(ts(2026, 12, 13, 21, 59), 420).label, "Weekend CFD");
        assert_eq!(classify_session(ts(2026, 12, 13, 22, 0), 420).label, "Daily Rollover");
    }
}

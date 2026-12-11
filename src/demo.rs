//! `--demo`: a generated, deterministic sample `LiveSnapshot` so every tab and guard state can be
//! rendered (`--dump-frame`) and tested without MetaTrader 5. Nothing here touches the bridge,
//! the user's database or config: the guard state comes from the real Iron Guard functions run on
//! an in-memory database.
//!
//! `snapshot(state, now)` is a pure function of its arguments: the same inputs give the same
//! snapshot. Times are laid out relative to `now`, so ages and countdowns read naturally.

use crate::analytics::{analyze_history, UpcomingItem};
use crate::outlook::SwingEstimate;
use crate::calendar::NewsBook;
use crate::reactions::{self, Reaction, Series};
use crate::config::AppConfig;
use crate::db::{CalendarEvent, Candle, Database, Headline};
use crate::discipline::{local_day_bounds, update_and_snapshot};
use crate::candles::{tf_seconds, CandleStore};
use crate::engine::{Engine, LiveSnapshot, TIMEFRAMES};
use crate::indicators::build_setup_radar;
use crate::model::{Dollars, Lots, Price};
use crate::mt5::{AccountInfo, AccountTrade, ClosedTrade, DeskPayload, IntradayPoint, SymbolSpec, Tick, TickFlow};
use crate::news::RetailSentiment;
use std::sync::Arc;

pub const BID: f64 = 3773.46;
pub const ASK: f64 = 3773.60;
const VALUE_PER_LOT: f64 = 100.0;
/// Bars generated per timeframe.
pub const BARS_PER_TIMEFRAME: usize = 3000;

/// The Iron Guard state the demo shows (`--demo-state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoState {
    Normal,
    Cooldown,
    Locked,
}

impl DemoState {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "cooldown" => Some(Self::Cooldown),
            "locked" => Some(Self::Locked),
            _ => None,
        }
    }
}

/// A small deterministic generator (64-bit LCG), so the sample never changes between runs.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Roughly normal, mean 0, sd 1 (sum of uniforms).
    fn gauss(&mut self) -> f64 {
        (0..6).map(|_| self.next()).sum::<f64>() - 3.0
    }
}

/// The spread of one bar's move: $0.32 a minute, growing with the square root of its length.
fn sigma(step: i64) -> f64 {
    0.32 * ((step / 60) as f64).sqrt()
}

/// A bar's tick volume: 40-180 a minute.
fn volume(rng: &mut Lcg, step: i64) -> i64 {
    (40.0 + 140.0 * rng.next()) as i64 * (step / 60).max(1)
}

/// `BARS_PER_TIMEFRAME` one-minute bars ending with the one that contains `now`, whose close is
/// `BID`. Every other timeframe is built from these (`coarser`).
fn minute_bars(now: i64) -> Vec<Candle> {
    let step = 60;
    let sigma = sigma(step);
    let mut rng = Lcg(1000);
    let last_t = now / step * step;
    let first_t = last_t - step * (BARS_PER_TIMEFRAME as i64 - 1);
    let mut price = 0.0;
    let mut bars: Vec<Candle> = (0..BARS_PER_TIMEFRAME)
        .map(|i| {
            let cycle = (i as f64 / 140.0).sin() * 0.25 + (i as f64 / 37.0).cos() * 0.12;
            let open = price;
            let close = open + sigma * (cycle + rng.gauss());
            let high = open.max(close) + sigma * 0.6 * rng.next();
            let low = open.min(close) - sigma * 0.6 * rng.next();
            price = close;
            Candle { time: first_t + step * i as i64, open, high, low, close, tick_volume: volume(&mut rng, step), spread: 14 }
        })
        .collect();
    let shift = BID - price;
    for b in &mut bars {
        b.open += shift;
        b.high += shift;
        b.low += shift;
        b.close += shift;
    }
    // The newest minute jumps $2.80 on the report at the last quarter hour: the spike note.
    let last = bars.last_mut().expect("bars");
    (last.open, last.low, last.high) = (BID - 2.80, BID - 3.15, BID + 0.25);
    bars
}

/// `BARS_PER_TIMEFRAME` bars of `tf` ending with the one that contains `now`, telling the same
/// story as the finer bars `fine` (so the demo's timeframes never contradict each other): where
/// `fine` covers a bar, the bar is made of them; the bar holding `fine`'s first bar starts a
/// little before it; older bars walk on backwards from there.
fn coarser(fine: &[Candle], tf: &str, seed: u64) -> Vec<Candle> {
    let step = tf_seconds(tf);
    let sigma = sigma(step);
    let mut rng = Lcg(seed);
    let mut made: Vec<Candle> = Vec::new();
    for b in fine {
        let t = b.time.div_euclid(step) * step;
        match made.last_mut() {
            Some(c) if c.time == t => {
                c.high = c.high.max(b.high);
                c.low = c.low.min(b.low);
                c.close = b.close;
                c.tick_volume += b.tick_volume;
            }
            _ => made.push(Candle { time: t, ..*b }),
        }
    }
    if let Some(c) = made.first_mut().filter(|c| c.time < fine[0].time) {
        let part = (fine[0].time - c.time) as f64 / step as f64;
        c.open -= sigma * part.sqrt() * rng.gauss();
        c.high = c.high.max(c.open);
        c.low = c.low.min(c.open);
    }
    let older = BARS_PER_TIMEFRAME.saturating_sub(made.len());
    let mut price = made[0].open;
    let mut out: Vec<Candle> = (1..=older)
        .map(|k| {
            let cycle = (k as f64 / 140.0).sin() * 0.25 + (k as f64 / 37.0).cos() * 0.12;
            let close = price;
            let open = close - sigma * (cycle + rng.gauss());
            price = open;
            let high = open.max(close) + sigma * 0.6 * rng.next();
            let low = open.min(close) - sigma * 0.6 * rng.next();
            Candle { time: made[0].time - k as i64 * step, open, high, low, close, tick_volume: volume(&mut rng, step), spread: 14 }
        })
        .collect();
    out.reverse();
    out.extend(made);
    out.split_off(out.len().saturating_sub(BARS_PER_TIMEFRAME))
}

#[allow(clippy::too_many_arguments)]
fn trade(ticket: i64, side: &str, kind: &str, volume: f64, price: f64, sl: f64, tp: f64, opened: i64, source: &str) -> AccountTrade {
    let profit = (kind == "position").then(|| {
        let diff = if side == "sell" { price - ASK } else { BID - price };
        (diff * volume * VALUE_PER_LOT * 100.0).round() / 100.0
    });
    let at = |level: f64| {
        let diff = if side.starts_with("sell") { price - level } else { level - price };
        (level > 0.0).then(|| (diff * volume * VALUE_PER_LOT * 100.0).round() / 100.0)
    };
    AccountTrade {
        ticket,
        symbol: "XAUUSD247".into(),
        side: side.into(),
        kind: kind.into(),
        volume: Lots::new(volume),
        price: Price::new(price),
        sl: Price::new(sl),
        tp: Price::new(tp),
        profit,
        potential: at(tp),
        risk: at(sl),
        swap: if ticket % 2 == 0 { -0.42 } else { 0.0 },
        time_utc: opened,
        comment: if source == "aurum" { "aurum".into() } else { String::new() },
        magic: if source == "aurum" { 261_208 } else { 0 },
        source: source.into(),
        source_name: match source {
            "aurum" => "Aurum".into(),
            "phone" => "Phone".into(),
            _ => "Manual".into(),
        },
    }
}

/// Open positions and pending orders. `positions(now, 8)` gives eight positions.
pub fn positions(now: i64, count: usize) -> Vec<AccountTrade> {
    // The first two share their target and stop (as a batch from the ticket does), so the
    // chart merges them into one line each; the sell has no stop.
    let templates = [
        ("buy", 0.05, 3770.20, 3763.20, 3775.20, 7 * 60, "aurum"),
        ("buy", 0.05, 3771.00, 3763.20, 3775.20, 4 * 60, "aurum"),
        ("sell", 0.03, 3779.85, 0.0, 3769.85, 26 * 60, "phone"),
        ("buy", 0.02, 3771.40, 3764.40, 3778.40, 95, "aurum"),
    ];
    (0..count)
        .map(|i| {
            let (side, vol, px, sl, tp, age, src) = templates[i % templates.len()];
            let drift = (i / templates.len()) as f64 * 1.5;
            trade(51_000_100 + i as i64, side, "position", vol, px + drift, sl, tp, now - age - 60 * i as i64, src)
        })
        .collect()
}

fn pending_orders(now: i64) -> Vec<AccountTrade> {
    vec![
        trade(51_000_900, "buy limit", "order", 0.05, 3760.00, 3753.00, 3765.00, now - 52 * 60, "aurum"),
        trade(51_000_901, "sell stop", "order", 0.02, 3755.00, 3762.00, 0.0, now - 3 * 3600, "manual"),
    ]
}

/// Closed trades over the last 7 days, newest first, entered at the M1 close of their bar (so
/// the chart shows them on their candles).
fn history(now: i64, m1: &[Candle]) -> Vec<ClosedTrade> {
    let mut rng = Lcg(77);
    (0..14)
        .map(|i| {
            let close_utc = now - 1800 - i as i64 * 9_700;
            let held = [6, 40, 95, 150, 260, 600, 1500][i % 7] + (rng.next() * 4.0) as i64;
            let sell = i % 3 == 1;
            let volume = [0.05, 0.03, 0.02][i % 3];
            let random_price = BID - 12.0 + rng.next() * 24.0;
            let open_utc = close_utc - held;
            let open_price = m1.iter().rev().find(|b| b.time <= open_utc).map_or(random_price, |b| b.close);
            // Three of every five trades win (about 60%), with uneven sizes.
            let moved = if i % 5 == 1 || i % 5 == 3 { -(0.6 + rng.next() * 3.0) } else { 0.4 + rng.next() * 3.0 };
            let close_price = if sell { open_price - moved } else { open_price + moved };
            let costs = -0.35 * volume / 0.05;
            let net = ((moved * volume * VALUE_PER_LOT + costs) * 100.0).round() / 100.0;
            ClosedTrade {
                position: 50_900_000 + i as i64,
                symbol: "XAUUSD247".into(),
                side: if sell { "sell" } else { "buy" }.into(),
                volume: Lots::new(volume),
                open_price: Price::new(open_price),
                close_price: Price::new(close_price),
                open_utc,
                close_utc,
                net,
                costs,
                reason: if net > 0.0 { "target" } else if i == 5 { "stop out" } else { "stop" }.into(),
                closes: 1,
                source: "aurum".into(),
                source_name: "Aurum".into(),
            }
        })
        .collect()
}

/// The sample's releases: (event id, name, currency, importance, unit, multiplier, the usual
/// number (none for a speech or statement), seconds from the last quarter hour, and how many
/// earlier days it was also released at that clock time). Daily repeats are not realistic;
/// they give each report a track record within the ten days of 5-minute bars.
type Template = (i64, &'static str, &'static str, i32, &'static str, i32, Option<f64>, i64, i64);
const RELEASES: [Template; 15] = [
    // At the last quarter hour: the report behind the spike on the newest 1-minute bar.
    (90, "ADP Nonfarm Employment Change", "USD", 3, "job", 1, Some(148.0), 0, 6),
    // Due at the next quarter hour, within 15 minutes: the big-news banner.
    (10, "CPI y/y", "USD", 3, "percent", 0, Some(3.1), 900, 8),
    (100, "Core CPI m/m", "USD", 3, "percent", 0, Some(0.3), 900, 8),
    (50, "Retail Sales m/m", "USD", 2, "percent", 0, Some(0.4), 900, 8),
    (80, "Crude Oil Inventories", "USD", 1, "none", 2, Some(-1.2), -5 * 3600, 3),
    // Eight hours ago, three together: the desk's bundle.
    (20, "Nonfarm Payrolls", "USD", 3, "job", 1, Some(180.0), -8 * 3600, 8),
    (21, "Unemployment Rate", "USD", 3, "percent", 0, Some(4.2), -8 * 3600, 8),
    (22, "Average Hourly Earnings m/m", "USD", 2, "percent", 0, Some(0.3), -8 * 3600, 8),
    (40, "ECB Interest Rate Decision", "EUR", 3, "percent", 0, Some(2.0), -20 * 3600, 0),
    (70, "Trade Balance", "CNY", 2, "currency", 3, Some(92.4), -31 * 3600, 0),
    // Ahead.
    (60, "GDP m/m", "GBP", 2, "percent", 0, Some(0.1), 2 * 3600, 6),
    (110, "FOMC Statement", "USD", 3, "none", 0, None, 4 * 3600 + 2700, 0),
    (30, "Initial Jobless Claims", "USD", 2, "job", 1, Some(221.0), 6 * 3600, 8),
    (120, "BoJ Outlook Report", "JPY", 2, "none", 0, None, 26 * 3600, 0),
    (130, "Fed Chair Powell Speech", "USD", 3, "none", 0, None, 50 * 3600, 0),
];

/// Every sample release, past (with its published number) and ahead.
fn calendar_events(now: i64) -> Vec<CalendarEvent> {
    let quarter = now / 900 * 900;
    let mut rng = Lcg(31);
    let mut out = Vec::new();
    for (id, name, ccy, imp, unit, mult, usual, at, days) in RELEASES {
        for k in 0..=days {
            let time_utc = quarter + at - k * 86_400;
            let step = if unit == "job" { 9.0 } else { 0.1 };
            let forecast = usual.map(|v| v + ((rng.next() * 3.0).floor() - 1.0) * step);
            // Past ones beat, miss or meet the forecast in turn.
            let surprise = [step, -step, 0.0, step, -step][(k % 5) as usize];
            let actual = forecast.filter(|_| time_utc <= now).map(|f| ((f + surprise) * 1000.0).round() / 1000.0);
            out.push(CalendarEvent {
                value_id: id * 100 + k,
                event_id: id,
                time_utc,
                country: ccy[..2].into(),
                currency: ccy.into(),
                name: name.into(),
                importance: imp,
                unit: unit.into(),
                multiplier: mult,
                actual,
                forecast: forecast.map(|f| (f * 1000.0).round() / 1000.0),
                previous: usual,
            });
        }
    }
    out
}

/// The chart's calendar window over the sample bars, with reactions measured on them by the
/// real `reactions::compute`.
fn news_book(now: i64, store: &CandleStore) -> NewsBook {
    let events = calendar_events(now);
    let (m1, m5) = (store.bars("M1"), store.bars("M5"));
    let found = reactions::compute(&events, &Series::whole(&m1, 60), &Series::whole(&m5, 300), now);
    let forecast: std::collections::HashMap<i64, Option<f64>> = events.iter().map(|e| (e.value_id, e.forecast)).collect();
    let rows: Vec<(Option<f64>, Reaction)> = found.into_iter().map(|r| (forecast[&r.value_id], r)).collect();
    let first = TIMEFRAMES.iter().filter_map(|tf| store.bars(tf).first().map(|b| b.time)).min();
    let (from, to) = NewsBook::window(first, now);
    NewsBook::build(events, &rows, from, to)
}

/// The Iron Guard's list from the book: USD or big releases not yet out, from 15 minutes ago to
/// four days ahead (as `upcoming_with_reactions`).
fn upcoming(book: &NewsBook, now: i64) -> Vec<UpcomingItem> {
    book.between(now - 900, now + 96 * 3600)
        .iter()
        .filter(|e| e.event.actual.is_none() && e.event.importance >= 2 && (e.event.currency == "USD" || e.event.importance >= 3))
        .map(|e| UpcomingItem::new(e.event.clone(), &book.stats(e.event.event_id)))
        .collect()
}

/// The sample headline titles (cycled when more are asked for).
const TITLES: [&str; 9] = [
    "Gold holds near record as traders await US inflation data",
    "Fed officials signal patience on further rate cuts",
    "Dollar slips after weaker-than-expected retail sales",
    "Central bank gold buying stays strong in November",
    "Treasury yields climb ahead of the CPI release",
    "Gold miners rally as bullion extends weekly gain",
    "Safe-haven demand lifts gold after Middle East headlines",
    "ETF outflows weigh on gold for a third session",
    "Analysts see gold consolidating below resistance",
];

pub fn headlines(now: i64, count: usize) -> Vec<Headline> {
    (0..count)
        .map(|i| Headline {
            url: format!("https://example.invalid/demo/{i}"),
            time_utc: now - 600 - i as i64 * 2_400,
            source: ["FXStreet News", "Investing Metals", "Mining.com Gold"][i % 3].into(),
            title: format!("{}{}", TITLES[i % TITLES.len()], if i >= TITLES.len() { format!(" ({})", i / TITLES.len() + 1) } else { String::new() }),
            domain: "example.invalid".into(),
            tone: [0.3, -0.1, 0.0, 0.4, -0.3, 0.2, 0.5, -0.4, 0.0][i % 9],
        })
        .collect()
}

/// The Outlook the real code makes from the sample: its bars, the upcoming releases in the
/// window with their typical moves, and the headlines of the last 24 hours.
fn outlook(hours: f64, store: &CandleStore, upcoming: &[UpcomingItem], headlines: &[Headline], now: i64, tz: i32) -> Option<SwingEstimate> {
    let (tf, _) = crate::outlook::horizon_tf(hours);
    let releases: Vec<crate::outlook::Release> = upcoming
        .iter()
        .filter(|u| u.event.time_utc >= now && u.event.time_utc <= now + (hours * 3600.0) as i64)
        .map(|u| crate::outlook::Release {
            value_id: u.event.value_id,
            time_utc: u.event.time_utc,
            importance: u.event.importance,
            name: u.event.name.clone(),
            currency: u.event.currency.clone(),
            ret_1h: u.typical_1h_move.map(|m| crate::reactions::Dist { n: u.samples, mean: 0.0, median: 0.0, p10: 0.0, p90: 0.0, median_abs: m, pct_up: 50.0 }),
        })
        .collect();
    let tones: Vec<f64> = headlines.iter().filter(|h| h.time_utc >= now - 86_400).map(|h| h.tone).collect();
    crate::outlook::estimate(&crate::outlook::Inputs {
        horizon_hours: hours,
        now,
        price: BID,
        bars: &store.bars(tf),
        h1: &store.bars("H1"),
        h4: &store.bars("H4"),
        releases: &releases,
        tones: &tones,
        tz_offset_mins: tz,
    })
}

/// The realized P/L, last loss and loss streak that put the guard in `state`.
fn guard_inputs(state: DemoState, now: i64) -> (f64, i64, i32) {
    match state {
        DemoState::Normal => (42.10, now - 3 * 3600, 0),
        DemoState::Cooldown => (-38.50, now - 180, 1),
        DemoState::Locked => (-100.40, now - 25 * 60, 3),
    }
}

/// Every timeframe's generated bars, as the engine's store holds them (the chart starts on M1):
/// one-minute bars, each timeframe built from the one before.
pub fn candle_store(now: i64) -> CandleStore {
    let mut store = CandleStore::default();
    let mut bars = minute_bars(now);
    store.replace(TIMEFRAMES[0], bars.clone());
    for (i, tf) in TIMEFRAMES.iter().enumerate().skip(1) {
        bars = coarser(&bars, tf, 1000 + i as u64);
        store.replace(tf, bars.clone());
    }
    store
}

/// A demo engine serving the sample for `state` at `now`.
pub fn engine(state: DemoState, now: i64) -> Arc<Engine> {
    Engine::demo(snapshot(state, now), candle_store(now))
}

/// The full sample snapshot for `state` at `now` (unix seconds).
pub fn snapshot(state: DemoState, now: i64) -> LiveSnapshot {
    let mut config = AppConfig::default();
    config.discipline.allow_override = true;
    let tz = config.timezone_offset_mins;

    let store = candle_store(now);

    let (realized, last_loss, streak) = guard_inputs(state, now);
    let db = Database::open(std::path::Path::new(":memory:")).expect("in-memory DB");
    let guard = update_and_snapshot(&db, &config.discipline, now, tz, Dollars::new(realized), last_loss, streak);

    let positions = positions(now, 3);
    let floating: f64 = positions.iter().map(|p| p.profit.unwrap_or(0.0) + p.swap).sum();
    let balance = 2_500.0 + realized;
    let curve = {
        let steps = [12.4, -5.1, 8.3, realized];
        let mut cum = 0.0;
        steps
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let trade_pnl = if i == steps.len() - 1 { v - cum } else { v };
                cum += trade_pnl;
                IntradayPoint { time_utc: now - (4 - i as i64) * 2_400, cum_pnl: cum, trade_pnl }
            })
            .collect()
    };
    let account = AccountInfo {
        connected: true,
        login: 10_000_001,
        server: "Demo-Server".into(),
        currency: "USD".into(),
        trade_allowed: true,
        balance,
        equity: balance + floating,
        floating,
        margin_free: balance + floating - 61.2,
        margin_used: 61.2,
        margin_level: Some((balance + floating) / 61.2 * 100.0),
        margin_call: 100.0,
        stop_out: 50.0,
        realized_today: realized,
        moved_cash_today: 0.0,
        start_balance: 2_500.0,
        // One position held over midnight, worth +$12.40 at the close before it.
        floating_at_start: Some(12.40),
        start_equity: Some(2_512.40),
        today_pct: Some(realized / 2_512.40 * 100.0),
        stop_mode_pct: Some(true),
        closed_count_today: 4,
        wins_today: 2,
        losses_today: 2,
        last_loss_utc: last_loss,
        consecutive_losses: streak,
        intraday_curve: curve,
    };
    let spec = SymbolSpec {
        contract: 100.0,
        digits: 2,
        point: 0.01,
        tick_size: 0.01,
        volume_step: 0.01,
        volume_min: 0.01,
        volume_max: 100.0,
        stops_level_usd: 0.0,
        value_per_lot: VALUE_PER_LOT,
    };
    let desk = DeskPayload {
        connected: true,
        symbol: config.symbol.clone(),
        server_offset: 0,
        positions,
        orders: pending_orders(now),
        account: Some(account),
        spec: Some(spec),
    };

    let news = news_book(now, &store);
    let upcoming = upcoming(&news, now);
    let next_big_usd = upcoming.iter().find(|u| u.event.importance >= 3 && u.event.currency == "USD").map(|u| (u.event.time_utc - now) / 60);
    let (_, day_start) = local_day_bounds(now, tz);
    let tf = |k: &str| store.bars(k);
    let radar = build_setup_radar(
        &tf("M1"),
        &tf("M5"),
        &tf("M15"),
        &tf("H1"),
        &tf("H4"),
        Some(BID),
        Some(ASK - BID),
        config.discipline.max_spread_warn,
        Some(balance + floating),
        now,
        tz,
        day_start,
        next_big_usd,
        news.big_usd_since(now),
    );
    let heads = headlines(now, 18);
    // The Daily summary the real code makes from the sample's bars, releases and headlines.
    let day_releases: Vec<crate::digest::DayRelease> =
        news.events().iter().map(|n| crate::digest::DayRelease { event: n.event.clone(), ret_1h: n.ret_1h() }).collect();
    let day_heads: Vec<crate::digest::DayHeadline> =
        heads.iter().map(|h| crate::digest::DayHeadline { title: h.title.clone(), url: h.url.clone(), time_utc: h.time_utc, tone: h.tone }).collect();
    let digest = crate::digest::from_parts(crate::digest::DAYS, tz, now, &tf("H1"), &day_releases, &day_heads);
    let [outlook_1h, outlook_4h, outlook_12h] = [1.0, 4.0, 12.0].map(|h| outlook(h, &store, &upcoming, &heads, now, tz));
    let history_trades = history(now, &tf("M1"));
    let history_stats = Some(analyze_history(&history_trades, &tf("M15")));

    LiveSnapshot {
        tick: Some(Tick {
            symbol: config.symbol.clone(),
            time_utc: now,
            time_msc_utc: now * 1000,
            bid: BID,
            ask: ASK,
        }),
        tick_live: true,
        desk: Some(desk),
        guard: Some(guard),
        radar: Some(radar),
        flow: Some(TickFlow {
            window_s: 300,
            ticks: 412,
            up: 231,
            down: 181,
            buy_pct: 56.1,
            per_min: 82.4,
            typical_per_min: 51.5,
            activity: Some(1.6),
            moved: 1.85,
        }),
        retail: Some(RetailSentiment {
            long_pct: 71.0,
            short_pct: 29.0,
            brokers: vec![("Broker A".into(), 68.0), ("Broker B".into(), 74.0)],
            formed_utc: now - 300,
            source: "FXSSI".into(),
        }),
        chart: store.view(),
        upcoming,
        news: Arc::new(news),
        headlines: heads,
        outlook_1h,
        outlook_4h,
        outlook_12h,
        digest,
        history_days: 7,
        history_status: crate::engine::HistoryStatus::Ready,
        history_trades,
        history_stats,
        service_status: "Demo mode: MetaTrader 5 services are not checked.".into(),
        bootstrap_status: None,
        notice: None,
        busy_trade: false,
        anchors: crate::market::anchors(&tf("M1"), &tf("H1"), now, config.timezone_offset_mins),
        spread: Some(crate::market::SpreadView { bid: BID, ask: ASK, median: Some(0.12), state: crate::market::spread_state(ASK - BID, Some(0.12)) }),
        mcp_seen_utc: Some(now - 20),
        last_order: None,
        config,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discipline::GuardStateKind;


    const NOW: i64 = 1_796_800_000; // a fixed instant, 2026-12-09

    #[test]
    fn the_sample_is_deterministic_and_complete() {
        let a = snapshot(DemoState::Normal, NOW);
        let (sa, sb) = (candle_store(NOW), candle_store(NOW));
        assert_eq!((a.chart.tf.as_str(), a.chart.bars.len(), a.chart.m15.len()), ("M1", BARS_PER_TIMEFRAME, BARS_PER_TIMEFRAME));
        for tf in TIMEFRAMES {
            let (ca, cb) = (&*sa.bars(tf), &*sb.bars(tf));
            assert_eq!(ca.len(), BARS_PER_TIMEFRAME, "{tf}");
            assert_eq!(ca.iter().map(|c| c.close.to_bits()).collect::<Vec<_>>(), cb.iter().map(|c| c.close.to_bits()).collect::<Vec<_>>());
            assert!((ca.last().unwrap().close - BID).abs() < 1e-9);
            assert!(ca.iter().all(|c| c.low > 0.0 && c.low <= c.open.min(c.close) && c.high >= c.open.max(c.close)));
            assert_eq!(ca.last().unwrap().time, NOW / tf_seconds(tf) * tf_seconds(tf));
        }
        let desk = a.desk.as_ref().unwrap();
        assert_eq!((desk.positions.len(), desk.orders.len()), (3, 2));
        assert!(!a.history_trades.is_empty() && !a.upcoming.is_empty() && a.headlines.len() == 18);
    }

    #[test]
    fn the_sample_news_has_releases_behind_and_ahead_with_a_track_record() {
        let snap = snapshot(DemoState::Normal, NOW);
        let book = &snap.news;
        assert!(book.events().iter().any(|e| e.event.time_utc <= NOW && e.event.importance >= 3 && e.ret_1h().is_some()));
        assert!(book.events().iter().any(|e| e.event.time_utc > NOW && e.event.importance >= 3 && e.event.actual.is_none()));
        // The big-news banner is up: CPI at the next quarter hour.
        let soon = book.big_soon(NOW).expect("a big release within 15 minutes");
        assert!(soon.typical_move.is_some(), "{soon:?}");
        // CPI's record has beats and misses, measured on the sample bars.
        let cpi = book.stats(10);
        assert!(cpi.all.ret_1h.unwrap().n >= 6 && cpi.beat.ret_1h.is_some() && cpi.missed.ret_1h.is_some(), "{cpi:?}");
        // The Iron Guard's list comes from the same releases: only USD or big ones, none out yet.
        assert!(!snap.upcoming.is_empty());
        assert!(snap.upcoming.iter().all(|u| u.event.actual.is_none() && (u.event.currency == "USD" || u.event.importance >= 3)));
    }

    #[test]
    fn every_timeframe_tells_the_same_price_story() {
        // Each timeframe against the next finer one: a bar whose time the finer bars cover whole
        // is their open, high, low, close and volume; the bar holding the finer series' first
        // bar closes where they do and spans them.
        let store = candle_store(NOW);
        for pair in TIMEFRAMES.windows(2) {
            let (fine, coarse) = (store.bars(pair[0]), store.bars(pair[1]));
            let step = tf_seconds(pair[1]);
            let mut whole = 0;
            for c in coarse.iter() {
                let (a, b) = (fine.partition_point(|b| b.time < c.time), fine.partition_point(|b| b.time < c.time + step));
                let inside: Vec<&Candle> = fine[a..b].iter().collect();
                let Some(first) = inside.first() else { continue };
                let last = inside.last().unwrap();
                let hi = inside.iter().map(|b| b.high).fold(f64::MIN, f64::max);
                let lo = inside.iter().map(|b| b.low).fold(f64::MAX, f64::min);
                assert_eq!(c.close, last.close, "{} bar {} close", pair[1], c.time);
                if first.time == c.time {
                    whole += 1;
                    let volume: i64 = inside.iter().map(|b| b.tick_volume).sum();
                    assert_eq!((c.open, c.high, c.low, c.tick_volume), (first.open, hi, lo, volume), "{} bar {}", pair[1], c.time);
                } else {
                    assert!(c.high >= hi && c.low <= lo, "{} bar {} spans the finer bars", pair[1], c.time);
                }
            }
            assert!(whole as i64 >= BARS_PER_TIMEFRAME as i64 * tf_seconds(pair[0]) / step - 1, "{pair:?}: {whole} whole bars");
        }
    }

    #[test]
    fn the_newest_one_minute_bar_is_a_spike() {
        // At least $2 high to low and twice the median of the 42 bars before it (C2.16).
        let m1 = candle_store(NOW).bars("M1");
        let last = m1.last().unwrap();
        let mut ranges: Vec<f64> = m1[m1.len() - 43..m1.len() - 1].iter().map(|c| c.high - c.low).collect();
        ranges.sort_by(f64::total_cmp);
        let median = (ranges[20] + ranges[21]) / 2.0;
        assert!(last.high - last.low >= 2.0_f64.max(2.0 * median), "{last:?} vs median {median}");
        assert!((last.close - BID).abs() < 1e-9);
    }

    #[test]
    fn each_demo_state_comes_from_the_real_iron_guard() {
        let state = |s| snapshot(s, NOW).guard.unwrap();
        assert_eq!(state(DemoState::Normal).state, GuardStateKind::Open);
        let cooldown = state(DemoState::Cooldown);
        assert_eq!(cooldown.state, GuardStateKind::Cooldown);
        assert!(!cooldown.can_trade && cooldown.cooldown_remaining_secs > 0);
        let locked = state(DemoState::Locked);
        assert_eq!(locked.state, GuardStateKind::Locked);
        assert!(locked.lock_reason.unwrap().starts_with("Daily loss limit reached"));
    }

    #[test]
    fn demo_engine_refuses_every_action_and_never_reaches_the_bridge() {
        let engine = engine(DemoState::Normal, NOW);
        let refused = Err(crate::engine::DEMO_REFUSAL.to_string());
        assert_eq!(engine.place_orders("buy".into(), Lots::new(0.05), Some(Dollars::new(5.0)), Some(Dollars::new(35.0)), 1), refused);
        assert_eq!(engine.close_tickets(vec![51_000_100], crate::engine::CloseJob::All), refused);
        assert_eq!(engine.move_to_breakeven(51_000_100, Price::new(3768.2), "buy".into()), refused);
        assert_eq!(engine.set_positions_sltp(vec![51_000_100], Some(Price::new(3760.0)), None), refused);
        assert_eq!(engine.lock_for_today(None), refused);
        assert_eq!(engine.try_override_lock("I ACCEPT THE RISK"), refused);
        // `false`: if the demo refusal ever regressed, `true` would kill the developer's real
        // MetaTrader 5 terminal. For the same reason this test does not call
        // `launch_mt5_terminal` or `trigger_install_services`, which act on this machine directly;
        // they share the same `ensure_live()` refusal as every action above.
        assert_eq!(engine.done_for_today(false), refused);
        assert_eq!(engine.save_new_config(AppConfig::default()), refused);
        assert_eq!(engine.set_history_days(30), refused);
        assert_eq!(engine.save_ui_state(&crate::config::UiState::default()), refused);
        assert_eq!(engine.load_older("M1"), refused);
        assert_eq!(engine.ensure_range("M1", NOW - 86_400, NOW), refused);
        // Nothing changed, and the bridge itself refuses before starting any process.
        assert!(!engine.state.read().busy_trade);
        assert_eq!(engine.state.read().guard.as_ref().unwrap().state, GuardStateKind::Open);
        assert!(engine.bridge.call("tick", serde_json::json!({})).is_err());
    }
}

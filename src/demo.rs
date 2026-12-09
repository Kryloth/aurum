//! `--demo`: a generated, deterministic sample `LiveSnapshot` so every tab and guard state can be
//! rendered (`--dump-frame`) and tested without MetaTrader 5. Nothing here touches the bridge,
//! the user's database or config: the guard state comes from the real Iron Guard functions run on
//! an in-memory database.
//!
//! `snapshot(state, now)` is a pure function of its arguments: the same inputs give the same
//! snapshot. Times are laid out relative to `now`, so ages and countdowns read naturally.

use crate::analytics::{analyze_history, SwingEstimate, UpcomingItem};
use crate::config::AppConfig;
use crate::db::{CalendarEvent, Candle, Database, Headline};
use crate::discipline::{local_day_bounds, update_and_snapshot};
use crate::candles::{tf_seconds, CandleStore};
use crate::engine::{Engine, LiveSnapshot, TIMEFRAMES};
use crate::indicators::build_setup_radar;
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

/// `BARS_PER_TIMEFRAME` bars ending with the bar that contains `now`, whose close is `BID`.
fn candles(tf: &str, seed: u64, now: i64) -> Vec<Candle> {
    let step = tf_seconds(tf);
    let sigma = 0.32 * ((step / 60) as f64).sqrt();
    let mut rng = Lcg(seed);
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
            Candle {
                time: first_t + step * i as i64,
                open,
                high,
                low,
                close,
                tick_volume: (40.0 + 140.0 * rng.next()) as i64 * (step / 60).max(1).min(60),
                spread: 14,
            }
        })
        .collect();
    let shift = BID - price;
    for b in &mut bars {
        b.open += shift;
        b.high += shift;
        b.low += shift;
        b.close += shift;
    }
    bars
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
        volume,
        price,
        sl,
        tp,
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
                volume,
                open_price,
                close_price,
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

fn calendar(now: i64) -> Vec<UpcomingItem> {
    // Releases fall on the quarter hour, as real ones do.
    let quarter_hour = (now / 900 + 1) * 900;
    let ev = |id: i64, mins: i64, ccy: &str, name: &str, imp: i32, unit: &str, f: Option<f64>, p: Option<f64>, typ: Option<f64>| UpcomingItem {
        event: CalendarEvent {
            value_id: id,
            event_id: id * 10,
            time_utc: quarter_hour + mins * 60,
            country: ccy[..2].into(),
            currency: ccy.into(),
            name: name.into(),
            importance: imp,
            unit: unit.into(),
            multiplier: 0,
            actual: None,
            forecast: f,
            previous: p,
        },
        typical_1h_move: typ,
        samples: if typ.is_some() { 18 } else { 0 },
        beat_pct_up: typ.map(|_| 38.0),
        miss_pct_up: typ.map(|_| 64.0),
    };
    vec![
        ev(1, 75, "USD", "CPI y/y", 3, "%", Some(3.1), Some(3.0), Some(14.0)),
        ev(2, 75, "USD", "Core CPI m/m", 3, "%", Some(0.3), Some(0.3), Some(12.0)),
        ev(3, 210, "USD", "Initial Jobless Claims", 2, "K", Some(221.0), Some(218.0), Some(5.0)),
        ev(4, 390, "EUR", "ECB Interest Rate Decision", 3, "%", Some(2.0), Some(2.0), Some(9.0)),
        ev(5, 22 * 60, "GBP", "GDP m/m", 2, "%", Some(0.1), Some(-0.1), None),
        ev(6, 26 * 60, "JPY", "BoJ Outlook Report", 2, "", None, None, None),
        ev(7, 30 * 60, "USD", "FOMC Statement", 3, "", None, None, Some(22.0)),
        ev(8, 50 * 60, "CNY", "Trade Balance", 2, "B", Some(92.4), Some(95.3), None),
    ]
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

fn outlook(hours: f64, low: f64, high: f64, typical: f64, events: usize) -> SwingEstimate {
    SwingEstimate {
        horizon_hours: hours,
        price: BID,
        likely_low: low,
        likely_high: high,
        typical_swing: typical,
        big_swing: typical * 1.6,
        bias_label: "Slightly Up".into(),
        events_in_window: events,
    }
}

/// The realized P/L, last loss and loss streak that put the guard in `state`.
fn guard_inputs(state: DemoState, now: i64) -> (f64, i64, i32) {
    match state {
        DemoState::Normal => (42.10, now - 3 * 3600, 0),
        DemoState::Cooldown => (-38.50, now - 180, 1),
        DemoState::Locked => (-100.40, now - 25 * 60, 3),
    }
}

/// Every timeframe's generated bars, as the engine's store holds them (the chart starts on M1).
pub fn candle_store(now: i64) -> CandleStore {
    let mut store = CandleStore::default();
    for (i, tf) in TIMEFRAMES.iter().enumerate() {
        store.replace(tf, candles(tf, 1000 + i as u64, now));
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
    let guard = update_and_snapshot(&db, &config.discipline, now, tz, realized, last_loss, streak);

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
        today_pct: Some(realized / 2_500.0 * 100.0),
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

    let upcoming = calendar(now);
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
        Some(80),
    );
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
        headlines: headlines(now, 18),
        outlook_1h: Some(outlook(1.0, 3764.0, 3782.0, 7.0, 0)),
        outlook_4h: Some(outlook(4.0, 3758.0, 3791.0, 14.0, 2)),
        outlook_12h: Some(outlook(12.0, 3747.0, 3803.0, 24.0, 3)),
        history_days: 7,
        history_trades,
        history_stats,
        service_status: "Demo mode: MetaTrader 5 services are not checked.".into(),
        bootstrap_status: None,
        notice: None,
        busy_trade: false,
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
        assert_eq!(engine.place_orders("buy".into(), 0.05, Some(5.0), Some(35.0), 1), refused);
        assert_eq!(engine.close_tickets(vec![51_000_100]), refused);
        assert_eq!(engine.move_to_breakeven(51_000_100, 3768.2, "buy".into()), refused);
        assert_eq!(engine.set_positions_sltp(vec![51_000_100], Some(3760.0), None), refused);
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

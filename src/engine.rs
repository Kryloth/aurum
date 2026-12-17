use crate::analytics::{
    analyze_history, upcoming_with_reactions, HistoryAnalytics,
    UpcomingItem,
};
use crate::calendar::NewsBook;
use crate::candles::{
    backfill, fill_gaps, learn_weekend_trading, serve, sync, CandleRequest, CandleStore, ChartCandles, CHUNK_PAUSE,
};
use crate::config::{db_path, load_config, save_config, AppConfig};
use crate::db::{Database, Headline};
use crate::model::{Dollars, Lots, Price};
use crate::discipline::{
    check_order_allowed, current_day_start, load_snapshot, local_day_bounds, manual_lock_day,
    override_lock, update_and_snapshot, GuardSnapshot, GuardStateKind,
};
use crate::indicators::{build_setup_radar, SetupRadar};
use crate::market::{self, Anchors, SpreadTracker, SpreadView};
use crate::mt5::{
    install_mt5_services, ClosedTrade, DeskPayload, Mt5Bridge, Tick, TickFlow,
};
use crate::reactions;
/// The services status the engine reports when MetaTrader 5 must close first (Settings shows it).
#[cfg_attr(not(test), expect(unused_imports, reason = "read by the Settings fit test only"))]
pub use crate::mt5::RESTART_TO_INSTALL;
use crate::news::{fetch_fxssi_sentiment, ingest_mt5_calendar, poll_rss, RetailSentiment};
use crate::sound::{self, SoundKind};
use chrono::Utc;
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// How long the candle history upkeep waits after a failed run (MetaTrader 5 closed, say).
const HISTORY_RETRY: std::time::Duration = std::time::Duration::from_secs(300);

/// The rest between two history chunks of the bridge (`CHUNK_PAUSE`).
fn history_pause() {
    std::thread::sleep(CHUNK_PAUSE);
}

/// What every engine action returns in demo mode.
pub const DEMO_REFUSAL: &str = "demo";

pub const TIMEFRAMES: &[&str] = &["M1", "M5", "M15", "M30", "H1", "H4", "D1"];

#[derive(Debug, Clone)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
    pub at_utc: i64,
}

/// One order the bridge filled, as the ticket's note line reports it (D3.9).
#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    pub side: String,
    pub volume: f64,
    pub price: f64,
    pub tp: f64,
    pub sl: f64,
    pub profit: f64,
    pub loss: f64,
}

/// What the last send from the ticket came to: the fills and the error that stopped it, with what
/// was asked for. Kept until the next send, whatever other notices come and go.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderOutcome {
    pub fills: Vec<Fill>,
    pub error: Option<String>,
    pub want: usize,
    pub use_profit: bool,
    pub use_loss: bool,
    /// When it came back, in milliseconds.
    pub at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct LiveSnapshot {
    pub config: AppConfig,
    pub tick: Option<Tick>,
    pub tick_live: bool,
    pub desk: Option<DeskPayload>,
    pub guard: Option<GuardSnapshot>,
    pub radar: Option<SetupRadar>,
    pub flow: Option<TickFlow>,
    pub retail: Option<RetailSentiment>,
    /// The chart's timeframe and M15, shared with the engine's `CandleStore` (no copy per frame).
    pub chart: ChartCandles,
    /// USD and big releases ahead, for the Iron Guard's news block and the radar only.
    pub upcoming: Vec<UpcomingItem>,
    /// Every calendar currency's releases for the chart and the release desk (`calendar`).
    pub news: Arc<NewsBook>,
    pub headlines: Vec<Headline>,
    pub outlook_1h: Option<crate::outlook::SwingEstimate>,
    pub outlook_4h: Option<crate::outlook::SwingEstimate>,
    pub outlook_12h: Option<crate::outlook::SwingEstimate>,
    /// The Daily summary, today first (G6.1), refreshed with the calendar.
    pub digest: Vec<crate::digest::DayDigest>,
    pub history_days: i64,
    /// Where the History tab's data stands (E4.2).
    pub history_status: HistoryStatus,
    pub history_trades: Vec<ClosedTrade>,
    pub history_stats: Option<HistoryAnalytics>,
    pub service_status: String,
    pub bootstrap_status: Option<String>,
    pub notice: Option<Notice>,
    pub busy_trade: bool,
    /// 24h, Today and Week (top strip, B1.3-B1.5).
    pub anchors: Anchors,
    /// The live spread against its median since Aurum started (B1.6); `None` without a tick.
    pub spread: Option<SpreadView>,
    /// The MCP data server's last heartbeat (B1.11).
    pub mcp_seen_utc: Option<i64>,
    /// The last send from the ticket (D3.9).
    pub last_order: Option<OrderOutcome>,
    /// Open position tickets currently armed for automatic breakeven.
    pub auto_be_tickets: HashSet<i64>,
}

pub struct Engine {
    pub db: Arc<Database>,
    pub bridge: Arc<Mt5Bridge>,
    pub state: Arc<RwLock<LiveSnapshot>>,
    pub rt: Runtime,
    /// Every timeframe's loaded bars; the snapshot's `chart` is published from it.
    candles: Mutex<CandleStore>,
    /// Requests for more history, answered by the candle worker (`None` in demo mode).
    candle_requests: Option<UnboundedSender<CandleRequest>>,
    /// Wakes the candle sync loop immediately on bootstrap completion, TF switch, or symbol switch.
    sync_wake: Arc<tokio::sync::Notify>,
    warned_3m_tickets: parking_lot::Mutex<HashSet<i64>>,
    /// Tickets whose Auto-BE / Hillclimb stop move is currently in flight (prevents duplicate RPCs across 80ms ticks).
    auto_be_in_flight: parking_lot::Mutex<HashSet<i64>>,
    /// Per-ticket retry backoff after a transient modify_sltp failure (prevents 80ms error spam).
    auto_be_retry_after: parking_lot::Mutex<HashMap<i64, std::time::Instant>>,
    /// The spreads seen since Aurum started, and the tick time last counted.
    spreads: parking_lot::Mutex<(SpreadTracker, i64)>,
    prev_open_tickets: parking_lot::Mutex<HashMap<i64, f64>>,
    prev_guard_locked: parking_lot::Mutex<bool>,
    /// Demo mode (`--demo`): no bridge process, no engine threads, every action refused.
    demo: bool,
}

/// True when `pos`'s current broker SL is already at or past entry on the winning side.
pub fn is_at_or_past_be(pos: &crate::model::AccountTrade) -> bool {
    let buy = !pos.side.starts_with("sell");
    if buy {
        pos.sl >= pos.price
    } else {
        pos.sl > Price::ZERO && pos.sl <= pos.price
    }
}

/// Computes the next gold price that will trigger Auto-BE (or the next Hillclimb trail ratchet once
/// BE is already locked), or explains why Auto-BE cannot arm on `pos`.
pub fn auto_be_trigger_price(pos: &crate::model::AccountTrade, cfg: &crate::config::AutoBeConfig) -> Result<f64, &'static str> {
    if !pos.kind.is_empty() && pos.kind != "position" {
        return Err("Only for open positions.");
    }
    let buy = !pos.side.starts_with("sell");
    let has_tp = pos.tp > Price::ZERO;
    let tp_dist = if has_tp {
        let d = if buy { pos.tp.get() - pos.price.get() } else { pos.price.get() - pos.tp.get() };
        if d <= 0.05 {
            return Err("Take profit is too close to entry.");
        }
        Some(d)
    } else {
        None
    };
    let clean = cfg.sanitized();
    if is_at_or_past_be(pos) {
        if !clean.trail_enabled {
            return Err("Stop is already at or past entry.");
        }
        // Hillclimb stays armable while another trail step can still fit before TP (or forever with no TP).
        let next_sl = if buy {
            pos.sl.get() + clean.trail_step
        } else {
            pos.sl.get() - clean.trail_step
        };
        let can_climb = match tp_dist {
            Some(_) => if buy { next_sl < pos.tp.get() - 0.02 } else { next_sl > pos.tp.get() + 0.02 },
            None => true,
        };
        if !can_climb {
            return Err("Stop is already near target.");
        }
        let next_trig = if buy {
            next_sl + clean.trail_distance
        } else {
            next_sl - clean.trail_distance
        };
        return Ok(next_trig);
    }
    let trig_dist = match tp_dist {
        Some(d) => {
            let td = (d * (clean.trigger_pct / 100.0)).max(clean.min_move);
            if td >= d - 0.02 {
                return Err("Target is smaller than the Auto-BE minimum move.");
            }
            td
        }
        None => {
            if clean.min_move <= 0.05 {
                return Err("Set a take profit or Auto-BE min move.");
            }
            clean.min_move
        }
    };
    Ok(if buy {
        pos.price.get() + trig_dist
    } else {
        pos.price.get() - trig_dist
    })
}

/// Computes the next snapped stop-loss price to send for an armed Auto-BE / Hillclimb position on
/// `tick`. Returns `Some((new_sl, is_trail_step, keep_armed))` when a move should fire now.
pub fn next_auto_be_stop(
    pos: &crate::model::AccountTrade,
    tick: &Tick,
    cfg: &crate::config::AutoBeConfig,
    tick_size: f64,
) -> Option<(f64, bool, bool)> {
    if pos.symbol != tick.symbol {
        return None;
    }
    if !pos.kind.is_empty() && pos.kind != "position" {
        return None;
    }
    let clean = cfg.sanitized();
    let buy = !pos.side.starts_with("sell");
    let has_tp = pos.tp > Price::ZERO;
    let tp_dist = if has_tp {
        let d = if buy { pos.tp.get() - pos.price.get() } else { pos.price.get() - pos.tp.get() };
        if d <= 0.05 {
            return None;
        }
        Some(d)
    } else {
        None
    };
    let live_px = if buy { tick.bid } else { tick.ask };
    let tick_sz = if tick_size.is_finite() && tick_size > 0.0 { tick_size } else { 0.001 };
    let snap = |p: f64| crate::order_math::snap_to_tick(Price::new(p), tick_sz).get();
    let offset = 0.05_f64.max(tick_sz);
    let be_sl = snap(if buy { pos.price.get() + offset } else { pos.price.get() - offset });
    let within_tp = |sl: f64| match tp_dist {
        Some(_) => if buy { sl < pos.tp.get() - 0.02 } else { sl > pos.tp.get() + 0.02 },
        None => true,
    };

    if !is_at_or_past_be(pos) {
        let trig_dist = match tp_dist {
            Some(d) => {
                let td = (d * (clean.trigger_pct / 100.0)).max(clean.min_move);
                if td >= d - 0.02 {
                    return None;
                }
                td
            }
            None => {
                if clean.min_move <= 0.05 {
                    return None;
                }
                clean.min_move
            }
        };
        let triggered = if buy {
            live_px >= pos.price.get() + trig_dist - 1e-9
        } else {
            live_px <= pos.price.get() - trig_dist + 1e-9
        };
        if !triggered {
            return None;
        }
        // If Hillclimb is on and price already surged past entry + trail_distance, lock straight to the trail level.
        let mut target = be_sl;
        let mut is_trail = false;
        if clean.trail_enabled {
            let trail_sl = snap(if buy { live_px - clean.trail_distance } else { live_px + clean.trail_distance });
            let trail_better = within_tp(trail_sl) && if buy {
                trail_sl > be_sl + 1e-9
            } else {
                trail_sl < be_sl - 1e-9
            };
            if trail_better {
                target = trail_sl;
                is_trail = true;
            }
        }
        let safe_from_live = if buy { target <= live_px - 0.05 + 1e-9 } else { target >= live_px + 0.05 - 1e-9 };
        if !safe_from_live {
            return None;
        }
        let next_after = if buy { target + clean.trail_step } else { target - clean.trail_step };
        let keep_armed = clean.trail_enabled && within_tp(next_after);
        return Some((target, is_trail, keep_armed));
    }

    // Stage 2: Hillclimb trail — SL is already at/past entry; only ratchet forward in `trail_step` increments.
    if !clean.trail_enabled {
        return None;
    }
    let desired = snap(if buy { live_px - clean.trail_distance } else { live_px + clean.trail_distance });
    let cur_sl = pos.sl.get();
    let improved = within_tp(desired) && if buy {
        desired >= cur_sl + clean.trail_step - 1e-9 && desired <= live_px - 0.05 + 1e-9
    } else {
        desired <= cur_sl - clean.trail_step + 1e-9 && desired >= live_px + 0.05 - 1e-9
    };
    if !improved {
        return None;
    }
    let next_after = if buy { desired + clean.trail_step } else { desired - clean.trail_step };
    let keep_armed = within_tp(next_after);
    Some((desired, true, keep_armed))
}

/// True when the live quote has reached or passed `pos`'s next Auto-BE / Hillclimb trigger level.
#[cfg(test)]
pub fn should_fire_auto_be(pos: &crate::model::AccountTrade, tick: &Tick, cfg: &crate::config::AutoBeConfig) -> bool {
    next_auto_be_stop(pos, tick, cfg, 0.001).is_some()
}

impl Engine {
    pub fn start() -> Arc<Self> {
        let mut cfg = load_config();
        cfg.discipline = cfg.discipline.sanitized();
        cfg.auto_be = cfg.auto_be.sanitized();
        let db = Arc::new(Database::open(&db_path()).expect("Failed to open SQLite DB"));
        let _ = db.seed_from_legacy_db_if_empty();
        db.use_candle_symbol(&cfg.symbol);
        let now_utc = Utc::now().timestamp();
        // Load today's frozen rules on startup WITHOUT evaluating lock triggers against $0.00
        // before MetaTrader 5 reports today's actual realized P/L.
        let initial_guard = load_snapshot(&db, &cfg.discipline, now_utc, cfg.timezone_offset_mins);
        // Freeze the bridge process's hard lot ceilings to today's effective rules
        let bridge = Mt5Bridge::new(
            cfg.symbol.clone(),
            initial_guard.effective_rules.max_order_lots.get(),
            initial_guard.effective_rules.max_batch_lots.get(),
        );

        // Seed initial candles, radar, guard & headlines from local SQLite immediately (<150ms)
        let store = CandleStore::load(&db, TIMEFRAMES);
        let initial_headlines = db.get_headlines(120);
        let initial_news = NewsBook::load(&db, store.view().bars.first().map(|b| b.time), now_utc);
        let initial_upcoming = upcoming_with_reactions(&db, 72);
        let (_, day_start) = local_day_bounds(now_utc, cfg.timezone_offset_mins);
        let next_high_mins = initial_upcoming
            .iter()
            .find(|u| u.event.importance >= 3 && u.event.currency == "USD" && u.event.time_utc >= now_utc - 300)
            .map(|u| (u.event.time_utc - now_utc) / 60);
        let initial_radar = Some(build_setup_radar(
            &store.bars("M1"),
            &store.bars("M5"),
            &store.bars("M15"),
            &store.bars("H1"),
            &store.bars("H4"),
            None,
            None,
            cfg.discipline.max_spread_warn,
            None,
            now_utc,
            cfg.timezone_offset_mins,
            day_start,
            next_high_mins,
            initial_news.big_usd_since(now_utc),
        ));
        let initial_guard = Some(initial_guard);

        let state = Arc::new(RwLock::new(LiveSnapshot {
            config: cfg.clone(),
            tick: None,
            tick_live: false,
            desk: None,
            guard: initial_guard,
            radar: initial_radar,
            flow: None,
            retail: None,
            chart: store.view(),
            upcoming: initial_upcoming,
            news: Arc::new(initial_news),
            headlines: initial_headlines,
            outlook_1h: crate::outlook::from_db(&db, 1.0, None, now_utc, cfg.timezone_offset_mins),
            outlook_4h: crate::outlook::from_db(&db, 4.0, None, now_utc, cfg.timezone_offset_mins),
            anchors: Anchors::default(),
            spread: None,
            mcp_seen_utc: None,
            last_order: None,
            auto_be_tickets: HashSet::new(),
            outlook_12h: crate::outlook::from_db(&db, 12.0, None, now_utc, cfg.timezone_offset_mins),
            digest: crate::digest::digest(&db, crate::digest::DAYS, cfg.timezone_offset_mins, now_utc),
            history_days: 7,
            history_status: HistoryStatus::Loading,
            history_trades: Vec::new(),
            history_stats: None,
            service_status: "Checking MT5 services…".into(),
            bootstrap_status: Some("Checking MT5 bridge runtime…".into()),
            notice: None,
            busy_trade: false,
        }));

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("Tokio runtime failed");

        let (candle_tx, candle_rx) = unbounded_channel();
        let engine = Arc::new(Self {
            db,
            bridge,
            state,
            rt,
            candles: Mutex::new(store),
            candle_requests: Some(candle_tx),
            sync_wake: Arc::new(tokio::sync::Notify::new()),
            warned_3m_tickets: parking_lot::Mutex::new(HashSet::new()),
            auto_be_in_flight: parking_lot::Mutex::new(HashSet::new()),
            auto_be_retry_after: parking_lot::Mutex::new(HashMap::new()),
            spreads: parking_lot::Mutex::new((SpreadTracker::default(), 0)),
            prev_open_tickets: parking_lot::Mutex::new(HashMap::new()),
            prev_guard_locked: parking_lot::Mutex::new(false),
            demo: false,
        });

        engine.spawn_loops(candle_rx);
        engine
    }

    /// An engine for `--demo` and UI tests: serves `snapshot` and the bars in `candles` (so
    /// switching timeframes works), starts no threads and no bridge process (its bridge refuses
    /// every call), uses an in-memory database, and refuses every action with
    /// `Err(DEMO_REFUSAL)`.
    pub fn demo(snapshot: LiveSnapshot, candles: CandleStore) -> Arc<Self> {
        let db = Arc::new(Database::open(std::path::Path::new(":memory:")).expect("in-memory DB"));
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("Tokio runtime failed");
        Arc::new(Self {
            db,
            bridge: Mt5Bridge::disabled(snapshot.config.symbol.clone()),
            state: Arc::new(RwLock::new(snapshot)),
            rt,
            candles: Mutex::new(candles),
            candle_requests: None,
            sync_wake: Arc::new(tokio::sync::Notify::new()),
            warned_3m_tickets: parking_lot::Mutex::new(HashSet::new()),
            auto_be_in_flight: parking_lot::Mutex::new(HashSet::new()),
            auto_be_retry_after: parking_lot::Mutex::new(HashMap::new()),
            spreads: parking_lot::Mutex::new((SpreadTracker::default(), 0)),
            prev_open_tickets: parking_lot::Mutex::new(HashMap::new()),
            prev_guard_locked: parking_lot::Mutex::new(false),
            demo: true,
        })
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    /// Every action starts with this: in demo mode it does nothing and says so.
    fn ensure_live(&self) -> Result<(), String> {
        if self.demo {
            Err(DEMO_REFUSAL.into())
        } else {
            Ok(())
        }
    }

    fn spawn_loops(self: &Arc<Self>, mut candle_rx: UnboundedReceiver<CandleRequest>) {
        // 0. Automatic first-run Python/MetaTrader5 bridge setup (fast-paths in ~30ms when present)
        let me_boot = self.clone();
        self.rt.spawn(async move {
            let st_cb = me_boot.clone();
            let res = me_boot
                .bridge
                .ensure_python_runtime(move |msg| {
                    st_cb.state.write().bootstrap_status = Some(msg);
                })
                .await;
            match res {
                Ok(_) => {
                    me_boot.state.write().bootstrap_status = None;
                    me_boot.sync_wake.notify_one();
                }
                Err(err) => {
                    me_boot.state.write().bootstrap_status = None;
                    me_boot.sync_wake.notify_one();
                    me_boot.set_notice(err, true);
                }
            }
        });

        // 1. AurumTickPush TCP listener (1ms push when installed)
        let br = self.bridge.clone();
        self.rt.spawn(async move {
            br.run_tick_push_listener().await;
        });

        // 2. Service setup check (non-blocking)
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let sym = me.state.read().config.symbol.clone();
            let msg = install_mt5_services(&sym);
            me.state.write().service_status = msg;
        });

        // 3. Fast live tick & desk loop (sequential, non-overlapping!)
        let me = self.clone();
        self.rt.spawn(async move {
            let mut desk_counter: u64 = 0;
            loop {
                let m = me.clone();
                let do_desk = desk_counter % 4 == 0; // ~every 320ms
                desk_counter = desk_counter.wrapping_add(1);
                let _ = tokio::task::spawn_blocking(move || {
                    m.tick_and_desk_step(do_desk);
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
        });

        // 4. Candle sync: wakes immediately when bootstrap finishes, syncs the active timeframe
        //    first (publishing it at once), then M15 and the rest. Retries every 2s while initial
        //    sync has not succeeded (e.g. MT5 still opening), and every 5s once live (or sooner
        //    when woken by a timeframe/symbol switch or bar rollover).
        let me = self.clone();
        self.rt.spawn(async move {
            let mut kept_for: Option<String> = None;
            let mut next_try = std::time::Instant::now();
            let mut upkeep: Option<tokio::task::JoinHandle<(Option<String>, bool)>> = None;
            loop {
                // Wait for first-run Python runtime check without burning a sleep cycle.
                while me.state.read().bootstrap_status.is_some() {
                    let notified = me.sync_wake.notified();
                    if me.state.read().bootstrap_status.is_none() {
                        break;
                    }
                    let _ = tokio::time::timeout(std::time::Duration::from_millis(100), notified).await;
                }
                let m = me.clone();
                let synced = tokio::task::spawn_blocking(move || m.sync_candles_step()).await.unwrap_or(false);
                if let Some(finished) = upkeep.take_if(|h| h.is_finished()) {
                    if let Ok((symbol, done)) = finished.await {
                        if done {
                            kept_for = symbol;
                        } else if me.db.candle_symbol() == symbol {
                            next_try = std::time::Instant::now() + HISTORY_RETRY;
                        }
                    }
                }
                let symbol = me.db.candle_symbol();
                if synced && upkeep.is_none() && kept_for != symbol && std::time::Instant::now() >= next_try {
                    let m = me.clone();
                    upkeep = Some(tokio::task::spawn_blocking(move || (symbol, m.keep_history())));
                }
                let wait = if synced {
                    std::time::Duration::from_secs(5)
                } else {
                    std::time::Duration::from_secs(2)
                };
                let _ = tokio::time::timeout(wait, me.sync_wake.notified()).await;
            }
        });

        // 4b. The chart's requests for more history (scrolling left, a span to show), in order.
        let me = self.clone();
        self.rt.spawn(async move {
            while let Some(req) = candle_rx.recv().await {
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if serve(&m.candles, &m.db, m.bridge.as_ref(), &req, &history_pause) {
                        m.publish_chart();
                    }
                })
                .await;
            }
        });

        // 5. Market flow + history refresh (every 8s)
        let me = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            loop {
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if m.state.read().bootstrap_status.is_some() {
                        return;
                    }
                    if let Some(flow) = m.bridge.fetch_tick_flow() {
                        m.state.write().flow = Some(flow);
                    }
                    m.refresh_history_sync();
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        });

        // 6. Calendar + reactions + RSS + FXSSI + Outlook loop (every 3m). The chart's calendar
        //    window is rebuilt after each ingest (and when older bars load, `publish_chart`).
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    ingest_mt5_calendar(&m.db);
                    reactions::refresh(&m.db, Utc::now().timestamp());
                    m.refresh_news();
                })
                .await;
                let _ = poll_rss(&me.db).await;
                let retail = fetch_fxssi_sentiment().await;
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let upcoming = upcoming_with_reactions(&m.db, 96);
                    let headlines = m.db.get_headlines(150);
                    let live_px = m.state.read().tick.as_ref().map(|t| t.bid);
                    let tz = m.state.read().config.timezone_offset_mins;
                    let o1 = crate::outlook::from_db(&m.db, 1.0, live_px, Utc::now().timestamp(), tz);
                    let o4 = crate::outlook::from_db(&m.db, 4.0, live_px, Utc::now().timestamp(), tz);
                    let o12 = crate::outlook::from_db(&m.db, 12.0, live_px, Utc::now().timestamp(), tz);
                    let digest = crate::digest::digest(&m.db, crate::digest::DAYS, tz, Utc::now().timestamp());
                    let mut st = m.state.write();
                    if retail.is_some() {
                        st.retail = retail;
                    }
                    st.upcoming = upcoming;
                    st.headlines = headlines;
                    st.outlook_1h = o1;
                    st.outlook_4h = o4;
                    st.outlook_12h = o12;
                    st.digest = digest;
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(180)).await;
            }
        });
    }

    fn tick_and_desk_step(&self, do_desk: bool) {
        if self.state.read().bootstrap_status.is_some() {
            return;
        }
        let now = Utc::now().timestamp();
        let tick = self.bridge.poll_tick();
        let spread = tick.as_ref().map(|t| {
            let mut seen = self.spreads.lock();
            // Each new tick counts once, however often it is polled.
            if t.time_msc_utc != seen.1 {
                seen.1 = t.time_msc_utc;
                seen.0.push(t.ask - t.bid);
            }
            SpreadView { bid: t.bid, ask: t.ask, median: seen.0.median(), state: seen.0.state(t.ask - t.bid) }
        });
        {
            let mut st = self.state.write();
            st.spread = spread;
            if let Some(t) = tick.clone() {
                st.tick = Some(t);
                st.tick_live = true;
            } else {
                // Drop stale tick on disconnect so UI never drives profit/Close-losers from frozen prices!
                st.tick = None;
                st.tick_live = false;
            }
        }

        if let Some(ref t) = tick {
            self.check_auto_be_triggers(t);
        }

        if !do_desk {
            return;
        }

        let (tz_off, cfg_disc, sound_on) = {
            let st = self.state.read();
            (
                st.config.timezone_offset_mins,
                st.config.discipline.clone(),
                st.config.sound_enabled,
            )
        };
        // Today's closed trades are summed from the guard's saved day start, so a timezone
        // change cannot shrink the losses the guard counts.
        let day_start = current_day_start(&self.db, &cfg_disc, now, tz_off);

        let req_sym = self.state.read().config.symbol.clone();
        let Ok(mut desk) = self.bridge.fetch_desk(day_start) else {
            let mut st = self.state.write();
            st.tick = None;
            st.tick_live = false;
            return;
        };

        // A failed history read is no day result: the last good figures stay on screen.
        if let Some(acct) = desk.account.as_mut() {
            let st = self.state.read();
            acct.keep_last_day(st.desk.as_ref().and_then(|d| d.account.as_ref()));
        }

        // Auto-sync broker Gold symbol only if the broker resolved a different name than what
        // this request asked for AND the user did not manually switch symbols while in flight.
        if desk.connected && !desk.symbol.is_empty() && desk.symbol != req_sym {
            let current_sym = self.state.read().config.symbol.clone();
            if current_sym == req_sym {
                let resolved = desk.symbol.clone();
                self.bridge.set_symbol(resolved.clone());
                let new_cfg = {
                    let mut st = self.state.write();
                    st.config.symbol = resolved.clone();
                    st.config.clone()
                };
                let _ = save_config(&new_cfg);
                self.switch_candle_symbol(&resolved);
                let msg = install_mt5_services(&resolved);
                self.state.write().service_status = msg;
                self.set_notice(format!("Auto-detected broker Gold symbol: {resolved}"), false);
            }
        }

        // Detect newly closed positions -> play win/loss chime
        if desk.connected {
            let mut prev = self.prev_open_tickets.lock();
            let current_map: HashMap<i64, f64> = desk
                .positions
                .iter()
                .map(|p| (p.ticket, p.profit.unwrap_or(0.0) + p.swap))
                .collect();
            let mut closed_ids: HashSet<i64> = HashSet::new();
            if !prev.is_empty() {
                let mut closed_net = 0.0;
                let mut closed_any = false;
                for (tkt, last_pl) in prev.iter() {
                    if !current_map.contains_key(tkt) {
                        closed_ids.insert(*tkt);
                        closed_net += *last_pl;
                        closed_any = true;
                    }
                }
                if closed_any {
                    sound::play(
                        if closed_net >= 0.0 {
                            SoundKind::WinClose
                        } else {
                            SoundKind::LossClose
                        },
                        sound_on,
                    );
                }
            }
            *prev = current_map;

            // Check 3-minute scalp hold timer alarm on losing positions & prune closed Auto-BE tickets.
            // Only prune Auto-BE tickets that were actually observed closing (so an in-flight stale
            // fetch_desk never strips Auto-BE from a brand-new fill before it appears on desk).
            let mut warned = self.warned_3m_tickets.lock();
            let open_ids: HashSet<i64> = desk.positions.iter().map(|p| p.ticket).collect();
            warned.retain(|t| open_ids.contains(t));
            self.auto_be_in_flight.lock().retain(|t| open_ids.contains(t));
            self.auto_be_retry_after.lock().retain(|t, _| open_ids.contains(t));
            if !closed_ids.is_empty() {
                self.state.write().auto_be_tickets.retain(|t| !closed_ids.contains(t));
            }
            for p in &desk.positions {
                let held = now - p.time_utc;
                let pl = p.profit.unwrap_or(0.0) + p.swap;
                if cfg_disc.scalp_time_warn_secs > 0
                    && held >= cfg_disc.scalp_time_warn_secs
                    && pl < 0.0
                    && !warned.contains(&p.ticket)
                {
                    warned.insert(p.ticket);
                    sound::play(SoundKind::ScalpWarn, sound_on);
                }
            }
        }

        // Update Iron Guard, from a day MetaTrader 5 actually reported (never a failed read's $0.00).
        let guard = if let Some(acct) = desk.account.as_ref().filter(|a| a.realized_known) {
            let g = update_and_snapshot(
                &self.db,
                &cfg_disc,
                now,
                tz_off,
                Dollars::new(acct.realized_today),
                acct.last_loss_utc,
                acct.consecutive_losses,
            );
            let mut was_locked = self.prev_guard_locked.lock();
            if g.state == GuardStateKind::Locked && !*was_locked {
                sound::play(SoundKind::GuardLock, sound_on);
            }
            *was_locked = g.state == GuardStateKind::Locked;
            Some(g)
        } else {
            None
        };

        // Recompute Setup Radar (and the top strip's anchors from the same bars)
        let anchors;
        let radar = {
            let (m1, m5, m15, h1, h4) = {
                let store = self.candles.lock();
                (store.bars("M1"), store.bars("M5"), store.bars("M15"), store.bars("H1"), store.bars("H4"))
            };
            let (m1, m5, m15, h1, h4) = (&*m1, &*m5, &*m15, &*h1, &*h4);
            anchors = market::anchors(m1, h1, now, tz_off);
            let st = self.state.read();
            let live_bid = tick.as_ref().map(|t| t.bid);
            let live_spread = tick.as_ref().map(|t| t.ask - t.bid);
            let eq = desk.account.as_ref().map(|a| a.equity);
            let next_high_mins = st
                .upcoming
                .iter()
                .find(|u| u.event.importance >= 3 && u.event.currency == "USD" && u.event.time_utc >= now - 300)
                .map(|u| (u.event.time_utc - now) / 60);
            Some(build_setup_radar(
                m1,
                m5,
                m15,
                h1,
                h4,
                live_bid,
                live_spread,
                cfg_disc.max_spread_warn,
                eq,
                now,
                tz_off,
                day_start,
                next_high_mins,
                st.news.big_usd_since(now),
            ))
        };

        let mcp_seen_utc = self.db.get_meta(market::MCP_HEARTBEAT_KEY).and_then(|v| v.parse().ok());

        let mut st = self.state.write();
        st.desk = Some(desk);
        if guard.is_some() {
            st.guard = guard;
        }
        st.radar = radar;
        st.anchors = anchors;
        st.mcp_seen_utc = mcp_seen_utc;
    }

    /// Brings every timeframe up to now from the bridge into SQLite and the store, syncing the
    /// active chart timeframe FIRST and publishing immediately so the visible chart updates right
    /// away without waiting for all 7 timeframes. True if at least one timeframe synced.
    fn sync_candles_step(&self) -> bool {
        if self.state.read().bootstrap_status.is_some() {
            return false;
        }
        let now = Utc::now().timestamp();
        let active = self.candles.lock().active_tf();
        let mut order: Vec<&str> = Vec::with_capacity(TIMEFRAMES.len());
        if let Some(&tf) = TIMEFRAMES.iter().find(|&&t| t == active) {
            order.push(tf);
        }
        if !order.contains(&"M15") {
            order.push("M15");
        }
        for &tf in TIMEFRAMES {
            if !order.contains(&tf) {
                order.push(tf);
            }
        }
        let mut synced = false;
        for tf in order {
            let ok = sync(&self.candles, &self.db, self.bridge.as_ref(), tf, now, &history_pause).is_ok();
            synced |= ok;
            if ok && (tf == active || tf == "M15") {
                self.publish_chart();
            }
        }
        self.publish_chart();
        synced
    }

    /// The candle history upkeep for the current symbol: learns whether it trades at weekends,
    /// then per timeframe (daily first, so the long views fill soonest) backfills about two
    /// years and fills the holes no closure explains, pausing between bridge calls so ticks and
    /// orders keep the bridge. True when all of it completed; false at the first error (the
    /// bookkeeping in `meta` lets the next run resume there).
    fn keep_history(&self) -> bool {
        let now = Utc::now().timestamp();
        let source = self.bridge.as_ref();
        if learn_weekend_trading(&self.db, source, now).is_err() {
            return false;
        }
        for &tf in TIMEFRAMES.iter().rev() {
            let done = backfill(&self.db, source, tf, now, &history_pause)
                .and_then(|_| fill_gaps(&self.candles, &self.db, source, tf, &history_pause));
            self.publish_chart();
            if done.is_err() {
                return false;
            }
        }
        true
    }

    /// Puts the store's view (active timeframe and M15) into the snapshot, and widens the
    /// chart's calendar window when older bars reach past it. Reads the database: never call
    /// it on the UI thread.
    fn publish_chart(&self) {
        let (view, earliest) = {
            let store = self.candles.lock();
            (store.view(), store.earliest())
        };
        self.state.write().chart = view;
        if earliest.is_some_and(|t| t < self.state.read().news.from) {
            self.refresh_news();
        }
    }

    /// Rebuilds the chart's calendar window from the database (A0.9). It starts at the oldest
    /// bar loaded in any timeframe, not the active one's, so a timeframe switch never drops a
    /// release the book held (one the release desk may be showing).
    fn refresh_news(&self) {
        let first = self.candles.lock().earliest();
        let book = NewsBook::load(&self.db, first, Utc::now().timestamp());
        self.state.write().news = Arc::new(book);
    }

    /// Shows `tf` on the chart: the snapshot's `chart` switches at once, from memory. Not an
    /// action (it reaches neither the bridge nor the account), so demo mode allows it.
    pub fn select_timeframe(self: &Arc<Self>, tf: &str) -> ChartCandles {
        let (view, needs_sync) = {
            let mut store = self.candles.lock();
            store.select(tf);
            (store.view(), !store.is_synced(tf))
        };
        self.state.write().chart = view.clone();
        if needs_sync {
            self.sync_wake.notify_one();
        }
        view
    }

    /// Asks for about 2,000 bars of `tf` older than those loaded (scrolling left). Answered in
    /// the background: SQLite first, then the bridge; the snapshot updates when they arrive.
    pub fn load_older(&self, tf: &str) -> Result<(), String> {
        self.ensure_live()?;
        let generation = self.candles.lock().generation(tf);
        self.send_candle_request(CandleRequest::Older { tf: tf.to_string(), generation })
    }

    /// Asks for every bar of `tf` from `from` (UTC seconds) up to the loaded ones, so a span
    /// ending at `to` can be drawn (at most 20,000 bars). Answered in the background.
    pub fn ensure_range(&self, tf: &str, from: i64, to: i64) -> Result<(), String> {
        self.ensure_live()?;
        let generation = self.candles.lock().generation(tf);
        self.send_candle_request(CandleRequest::Range { tf: tf.to_string(), generation, from, to })
    }

    fn send_candle_request(&self, req: CandleRequest) -> Result<(), String> {
        let tx = self.candle_requests.as_ref().ok_or("no candle worker")?;
        tx.send(req).map_err(|_| "the candle worker has stopped".to_string())
    }

    /// After the symbol changed: empty the candle store for `symbol` and reload every
    /// timeframe (now empty; the next sync and the backfill fill them), dropping replies still
    /// in flight. Under the store's lock, so no merge lands between the two steps.
    fn switch_candle_symbol(&self, symbol: &str) {
        {
            let mut store = self.candles.lock();
            self.db.use_candle_symbol(symbol);
            store.reload(&self.db);
        }
        self.publish_chart();
        self.sync_wake.notify_one();
    }

    fn refresh_history_sync(&self) {
        let days = self.state.read().history_days;
        let now = Utc::now().timestamp();
        let tz_off = self.state.read().config.timezone_offset_mins;
        let (_, day_start) = local_day_bounds(now, tz_off);
        let from = if days <= 1 {
            day_start
        } else {
            day_start - (days - 1) * 86400
        };
        let result = self.bridge.fetch_history(from);
        // The figures are worked out first, so the status, the trades and their figures change
        // together under one lock (no frame shows one without the others).
        let stats = match &result {
            Ok(Some(trades)) => Some(analyze_history(trades, &self.db.get_candles("M15", Some(from - 100 * 900), None, 6000))),
            _ => None,
        };
        let mut st = self.state.write();
        if st.history_days != days {
            return; // The range changed while this one loaded; its own load follows.
        }
        st.history_status = HistoryStatus::after(st.history_status, &result);
        match result {
            Ok(Some(trades)) => {
                st.history_trades = trades;
                st.history_stats = stats;
            }
            Ok(None) => {
                st.history_trades.clear();
                st.history_stats = None;
            }
            Err(_) => {}
        }
    }

    pub fn set_notice(&self, text: impl Into<String>, is_error: bool) {
        self.state.write().notice = Some(Notice {
            text: text.into(),
            is_error,
            at_utc: Utc::now().timestamp(),
        });
    }

    pub fn set_history_days(self: &Arc<Self>, days: i64) -> Result<(), String> {
        self.ensure_live()?;
        {
            let mut st = self.state.write();
            st.history_days = days;
            st.history_status = HistoryStatus::Loading;
            st.history_trades.clear();
            st.history_stats = None;
        }
        let me = self.clone();
        self.rt.spawn_blocking(move || me.refresh_history_sync());
        Ok(())
    }

    pub fn save_new_config(self: &Arc<Self>, mut new_cfg: AppConfig) -> Result<(), String> {
        self.ensure_live()?;
        new_cfg.discipline = new_cfg.discipline.sanitized();
        new_cfg.auto_be = new_cfg.auto_be.sanitized();
        let (sym_changed, limits_changed) = {
            let st = self.state.read();
            let sym_c = st.config.symbol != new_cfg.symbol;
            let lim_c = st
                .guard
                .as_ref()
                .map(|g| g.effective_rules.daily_limits_differ(&new_cfg.discipline))
                .unwrap_or(false);
            (sym_c, lim_c)
        };
        if let Err(e) = save_config(&new_cfg) {
            let msg = format!("Could not save settings: {e}");
            self.set_notice(msg.clone(), true);
            return Err(msg);
        }
        if sym_changed {
            self.bridge.set_symbol(new_cfg.symbol.clone());
        }
        {
            let mut st = self.state.write();
            st.config = new_cfg.clone();
            // The guard is checked again only against a day MetaTrader 5 reported; without one
            // (no account yet, or a failed read) the next desk refresh checks it.
            let day = st
                .desk
                .as_ref()
                .and_then(|d| d.account.as_ref())
                .filter(|a| a.realized_known)
                .map(|a| (Dollars::new(a.realized_today), a.last_loss_utc, a.consecutive_losses));
            if let Some((realized, last_loss, consec)) = day {
                st.guard = Some(update_and_snapshot(
                    &self.db,
                    &new_cfg.discipline,
                    Utc::now().timestamp(),
                    new_cfg.timezone_offset_mins,
                    realized,
                    last_loss,
                    consec,
                ));
            }
        }
        if limits_changed {
            self.set_notice(
                "Saved — Iron Guard limit changes take effect next trading day (today's limits remain frozen).",
                false,
            );
        } else {
            self.set_notice("Settings saved.", false);
        }
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            if sym_changed {
                let msg = install_mt5_services(&new_cfg.symbol);
                me.state.write().service_status = msg;
                me.switch_candle_symbol(&new_cfg.symbol);
                me.sync_candles_step();
            }
            me.tick_and_desk_step(true);
        });
        Ok(())
    }

    pub fn trigger_install_services(self: &Arc<Self>) -> Result<(), String> {
        self.ensure_live()?;
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let sym = me.state.read().config.symbol.clone();
            let msg = install_mt5_services(&sym);
            me.state.write().service_status = msg.clone();
            me.set_notice(msg, false);
        });
        Ok(())
    }

    /// Toggles per-trade Auto-BE arming for an open position ticket.
    pub fn toggle_auto_be(&self, ticket: i64) -> bool {
        let mut st = self.state.write();
        if st.auto_be_tickets.contains(&ticket) {
            st.auto_be_tickets.remove(&ticket);
            false
        } else {
            st.auto_be_tickets.insert(ticket);
            true
        }
    }

    fn check_auto_be_triggers(&self, tick: &Tick) {
        if self.demo {
            return;
        }
        let now_inst = std::time::Instant::now();
        let to_fire: Vec<(i64, String, f64, bool, bool)> = {
            let st = self.state.read();
            if st.auto_be_tickets.is_empty() {
                return;
            }
            let tick_size = st
                .desk
                .as_ref()
                .and_then(|d| d.spec.as_ref())
                .map(|s| s.tick_size)
                .filter(|t| t.is_finite() && *t > 0.0)
                .unwrap_or(0.001);
            let cfg = st.config.auto_be.clone();
            let mut inflight = self.auto_be_in_flight.lock();
            let retry_map = self.auto_be_retry_after.lock();
            let mut hits = Vec::new();
            if let Some(ref desk) = st.desk {
                for pos in &desk.positions {
                    if !st.auto_be_tickets.contains(&pos.ticket) || inflight.contains(&pos.ticket) {
                        continue;
                    }
                    if retry_map.get(&pos.ticket).is_some_and(|until| now_inst < *until) {
                        continue;
                    }
                    if let Some((new_sl, is_trail, keep_armed)) = next_auto_be_stop(pos, tick, &cfg, tick_size) {
                        inflight.insert(pos.ticket);
                        hits.push((pos.ticket, pos.side.clone(), new_sl, is_trail, keep_armed));
                    }
                }
            }
            hits
        };
        for (ticket, side, new_sl, is_trail, keep_armed) in to_fire {
            let bridge = self.bridge.clone();
            match bridge.modify_sltp(ticket, Some(new_sl), None) {
                Ok(_) => {
                    self.auto_be_in_flight.lock().remove(&ticket);
                    self.auto_be_retry_after.lock().remove(&ticket);
                    {
                        let mut st = self.state.write();
                        if !keep_armed {
                            st.auto_be_tickets.remove(&ticket);
                        }
                        // Optimistically update the cached SL so the next 80ms tick sees it before the 320ms desk poll.
                        if let Some(ref mut desk) = st.desk {
                            if let Some(pos) = desk.positions.iter_mut().find(|p| p.ticket == ticket) {
                                pos.sl = Price::new(new_sl);
                            }
                        }
                    }
                    let msg = if is_trail {
                        let dir = if side.starts_with("sell") { "lowered" } else { "raised" };
                        format!("Hillclimb {dir} #{ticket} stop to {new_sl:.3}.")
                    } else {
                        format!("Auto-BE locked #{ticket} stop at breakeven ({new_sl:.3}).")
                    };
                    self.set_notice(msg, false);
                }
                Err(e) => {
                    self.auto_be_in_flight.lock().remove(&ticket);
                    self.auto_be_retry_after.lock().insert(ticket, std::time::Instant::now() + std::time::Duration::from_secs(2));
                    self.set_notice(format!("Auto-BE retry pending on #{ticket}: {e}"), true);
                }
            }
        }
    }

    pub fn place_orders(
        self: &Arc<Self>,
        side: String,
        volume: Lots,
        profit: Option<Dollars>,
        loss: Option<Dollars>,
        count: usize,
        auto_be: bool,
    ) -> Result<(), String> {
        self.ensure_live()?;
        // Atomic Iron Guard check + busy_trade claim under a single write lock (no TOCTOU bypass).
        let (check, eff_max_order, eff_max_batch) = {
            let mut st = self.state.write();
            let eff = st
                .guard
                .as_ref()
                .map(|g| g.effective_rules.clone())
                .unwrap_or_else(|| st.config.discipline.sanitized());
            let res = if st.busy_trade {
                Err("Another trade command is already in flight.".into())
            } else if let Some(ref g) = st.guard {
                let open_pos = st.desk.as_ref().map(|d| d.positions.len()).unwrap_or(0);
                let open_lots: Lots = st
                    .desk
                    .as_ref()
                    .map(|d| d.positions.iter().map(|p| p.volume).sum())
                    .unwrap_or(Lots::ZERO);
                let volume_step = st
                    .desk
                    .as_ref()
                    .and_then(|d| d.spec.as_ref())
                    .map(|s| s.volume_step)
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .map(Lots::new)
                    .unwrap_or(Lots::new(0.01));
                let now = Utc::now().timestamp();
                let window_secs = (eff.news_block_mins.max(5) * 60) + 60;
                // Read from NewsBook (retains releases even after `actual` is published) over ±news_block_mins.
                let next_high_mins = st
                    .news
                    .between(now - window_secs, now + window_secs)
                    .iter()
                    .filter(|e| e.event.importance >= 3 && e.event.currency == "USD")
                    .min_by_key(|e| (e.event.time_utc - now).abs())
                    .map(|e| (e.event.time_utc - now) / 60);
                check_order_allowed(
                    g,
                    open_pos,
                    open_lots,
                    volume,
                    count,
                    loss.is_some(),
                    next_high_mins,
                    volume_step,
                )
            } else {
                Ok(())
            };
            if res.is_ok() {
                st.busy_trade = true;
            }
            (res, eff.max_order_lots, eff.max_batch_lots)
        };
        if let Err(msg) = check {
            self.set_notice(msg.clone(), true);
            return Err(msg);
        }

        let me = self.clone();
        self.rt.spawn_blocking(move || {
            struct BusyGuard(Arc<Engine>);
            impl Drop for BusyGuard {
                fn drop(&mut self) {
                    self.0.state.write().busy_trade = false;
                }
            }
            let _busy = BusyGuard(me.clone());
            // The bridge speaks plain numbers.
            let res = me.bridge.place_orders(
                &side,
                volume.get(),
                profit.map(Dollars::get),
                loss.map(Dollars::get),
                count,
                eff_max_order.get(),
                eff_max_batch.get(),
            );
            let (use_profit, use_loss) = (profit.is_some(), loss.is_some());
            let outcome = |fills: Vec<Fill>, error: Option<String>| OrderOutcome { fills, error, want: count, use_profit, use_loss, at_ms: Utc::now().timestamp_millis() };
            {
                let mut st = me.state.write();
                let ab_min_move = st.config.auto_be.sanitized().min_move;
                if auto_be && (use_profit || ab_min_move > 0.05) {
                    if let Ok(ref done) = res {
                        for f in &done.filled {
                            if f.ticket > 0 && (f.tp > 0.0 || ab_min_move > 0.05) {
                                st.auto_be_tickets.insert(f.ticket);
                            }
                        }
                    }
                }
                st.last_order = Some(match &res {
                    Ok(done) => outcome(
                        done.filled
                            .iter()
                            .map(|f| Fill { side: f.side.clone(), volume: f.volume, price: f.price, tp: f.tp, sl: f.sl, profit: f.profit, loss: f.loss })
                            .collect(),
                        done.error.clone(),
                    ),
                    Err(e) => outcome(Vec::new(), Some(e.clone())),
                });
            }
            match res {
                Ok(done) => {
                    if let Some(err) = done.error {
                        me.set_notice(
                            format!("{} of {} filled — {}", done.filled.len(), count, err),
                            true,
                        );
                    } else if let Some(last) = done.filled.last() {
                        me.set_notice(
                            format!(
                                "Filled {}× {} {:.2}L @ {:.3}",
                                done.filled.len(),
                                last.side.to_uppercase(),
                                last.volume,
                                last.price
                            ),
                            false,
                        );
                    }
                    // Refresh desk & Iron Guard BEFORE releasing busy_trade!
                    me.tick_and_desk_step(true);
                }
                Err(e) => me.set_notice(e, true),
            }
        });
        Ok(())
    }

    /// Closes these positions and cancels these pending orders in the background (one job at a
    /// time; a request while one runs is dropped), and reports the result as a notice worded for
    /// `job`.
    pub fn close_tickets(self: &Arc<Self>, tickets: Vec<i64>, job: CloseJob) -> Result<(), String> {
        self.ensure_live()?;
        if tickets.is_empty() {
            return Ok(());
        }
        {
            let mut st = self.state.write();
            if st.busy_trade {
                return Ok(());
            }
            st.busy_trade = true;
        }
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            struct BusyGuard(Arc<Engine>);
            impl Drop for BusyGuard {
                fn drop(&mut self) {
                    self.0.state.write().busy_trade = false;
                }
            }
            let _busy = BusyGuard(me.clone());
            let n_want = tickets.len();
            let res = me.bridge.close_trades(&tickets);
            match res {
                Ok(done) => {
                    let (text, failed) = close_notice(&job, n_want, &done);
                    me.set_notice(text, failed);
                    // Refresh desk & Iron Guard BEFORE releasing busy_trade (so daily loss / cooldown applies immediately)!
                    me.tick_and_desk_step(true);
                    me.refresh_history_sync();
                }
                Err(e) => me.set_notice(e, true),
            }
        });
        Ok(())
    }

    pub fn move_to_breakeven(self: &Arc<Self>, ticket: i64, entry: Price, side: String) -> Result<(), String> {
        self.ensure_live()?;
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let tick_size = me
                .state
                .read()
                .desk
                .as_ref()
                .and_then(|d| d.spec.as_ref())
                .map(|s| s.tick_size)
                .filter(|t| t.is_finite() && *t > 0.0)
                .unwrap_or(0.001);
            let offset = 0.05_f64.max(tick_size);
            let raw_sl = if side.starts_with("sell") {
                entry.get() - offset
            } else {
                entry.get() + offset
            };
            let be_sl = crate::order_math::snap_to_tick(crate::model::Price::new(raw_sl), tick_size).get();
            match me.bridge.modify_sltp(ticket, Some(be_sl), None) {
                Ok(_) => {
                    me.set_notice(format!("#{ticket} stop moved to breakeven ({be_sl:.3})."), false);
                    me.tick_and_desk_step(true);
                }
                Err(e) => me.set_notice(format!("Breakeven failed: {e}"), true),
            }
        });
        Ok(())
    }

    /// Moves the stop (`sl`) and/or target (`tp`) of these positions to one price (`None`
    /// keeps that level), one request after another in the background, and reports them all
    /// in one notice that names every failure.
    pub fn set_positions_sltp(self: &Arc<Self>, tickets: Vec<i64>, sl: Option<Price>, tp: Option<Price>) -> Result<(), String> {
        self.ensure_live()?;
        let (sl, tp) = (sl.map(Price::get), tp.map(Price::get));
        if tickets.is_empty() {
            return Ok(());
        }
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let results: Vec<(i64, Result<(), String>)> =
                tickets.into_iter().map(|ticket| (ticket, me.bridge.modify_sltp(ticket, sl, tp).map(|_| ()))).collect();
            let (text, is_error) = sltp_notice(sl, tp, &results);
            me.set_notice(text, is_error);
            if results.iter().any(|(_, r)| r.is_ok()) {
                me.tick_and_desk_step(true);
            }
        });
        Ok(())
    }

    pub fn lock_for_today(self: &Arc<Self>, reason: Option<String>) -> Result<(), String> {
        self.ensure_live()?;
        let (cfg_disc, tz_off, realized, sound_on) = {
            let st = self.state.read();
            (
                st.config.discipline.clone(),
                st.config.timezone_offset_mins,
                st.desk
                    .as_ref()
                    .and_then(|d| d.account.as_ref())
                    .map(|a| Dollars::new(a.realized_today))
                    .unwrap_or(Dollars::ZERO),
                st.config.sound_enabled,
            )
        };
        let g = manual_lock_day(&self.db, &cfg_disc, Utc::now().timestamp(), tz_off, realized, reason);
        self.state.write().guard = Some(g);
        sound::play(SoundKind::GuardLock, sound_on);
        self.set_notice("Iron Guard locked for the rest of today.", false);
        Ok(())
    }

    pub fn try_override_lock(self: &Arc<Self>, phrase: &str) -> Result<(), String> {
        self.ensure_live()?;
        let (cfg_disc, tz_off, realized) = {
            let st = self.state.read();
            (
                st.config.discipline.clone(),
                st.config.timezone_offset_mins,
                st.desk
                    .as_ref()
                    .and_then(|d| d.account.as_ref())
                    .map(|a| Dollars::new(a.realized_today))
                    .unwrap_or(Dollars::ZERO),
            )
        };
        let g = override_lock(&self.db, &cfg_disc, Utc::now().timestamp(), tz_off, realized, phrase)?;
        self.state.write().guard = Some(g);
        self.set_notice("Lock overridden. Trade carefully — override has been logged.", true);
        Ok(())
    }

    /// Starts the MetaTrader 5 terminal (top strip "Open MT5").
    pub fn launch_mt5_terminal(&self) -> Result<(), String> {
        self.ensure_live()?;
        crate::mt5::launch_mt5_terminal();
        Ok(())
    }

    /// Saves the UI's layout and view choices (config.json `ui_state`); never the guard rules.
    pub fn save_ui_state(&self, ui_state: &crate::config::UiState) -> Result<(), String> {
        self.ensure_live()?;
        crate::config::save_ui_state(ui_state)
    }

    pub fn clear_notice(&self) {
        self.state.write().notice = None;
    }
}

/// The one notice for moving the stop or target of several positions: every failure is named.
/// "Moved TP on 2 positions." / "Moved TP on 1 of 2 — #51000101: Invalid stops" (an error).
fn sltp_notice(sl: Option<f64>, tp: Option<f64>, results: &[(i64, Result<(), String>)]) -> (String, bool) {
    let what = match (sl.is_some(), tp.is_some()) {
        (true, false) => "SL",
        (false, true) => "TP",
        _ => "SL/TP",
    };
    let failures: Vec<String> = results.iter().filter_map(|(t, r)| r.as_ref().err().map(|e| format!("#{t}: {e}"))).collect();
    let n = results.len();
    match (n, failures.is_empty()) {
        (1, true) => (format!("Moved {what} on #{}.", results[0].0), false),
        (_, true) => (format!("Moved {what} on {n} positions."), false),
        (1, false) => (format!("Could not move {what} on {}", failures[0]), true),
        (_, false) => (format!("Moved {what} on {} of {n} \u{2014} {}", n - failures.len(), failures.join("; ")), true),
    }
}

/// Where the History tab's data stands (E4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStatus {
    /// Nothing loaded for this range yet ("Loading...").
    Loading,
    Ready,
    /// A refresh failed after data was shown: the last trades stay, marked as stale.
    Stale,
    /// "MetaTrader 5 is not connected."
    NotConnected,
    /// "Could not load the trade history."
    Failed,
}

impl HistoryStatus {
    /// The status after a load: a failed refresh keeps trades already shown but marks them
    /// stale (the next refresh tries again); a failure before any data says so.
    pub fn after<T>(prev: HistoryStatus, result: &Result<Option<T>, String>) -> HistoryStatus {
        match result {
            Ok(Some(_)) => HistoryStatus::Ready,
            Ok(None) => HistoryStatus::NotConnected,
            Err(_) if matches!(prev, HistoryStatus::Ready | HistoryStatus::Stale) => HistoryStatus::Stale,
            Err(_) => HistoryStatus::Failed,
        }
    }
}

/// What a close request was for: it shapes the notice that reports it (D3.13, D3.21). The
/// call to the bridge is the same for all of them.
#[derive(Debug, Clone, PartialEq)]
pub enum CloseJob {
    /// The losing positions.
    Losers,
    /// The winning positions.
    Winners,
    /// Every position and pending order.
    All,
    /// One row: `title` is its side and lots as the row shows them ("Sell 0.01",
    /// "Buy Limit 0.10"); `pending` when it is a waiting order (cancelled, not closed).
    One { ticket: i64, title: String, pending: bool },
}

/// The notice for a close request of `wanted` tickets, as the old app worded it: "Closed 3
/// losing positions." / "Closed 2 of 5 winning positions. {error}" / "Closed all 4." / "Closed 3
/// of 4. {error}" / "Closed Sell 0.01 at 4,123.456." / "Cancelled Buy Limit 0.10.". A partial
/// close's warning from the bridge makes it an error notice: for one row it is the whole notice,
/// for a bulk close it follows the count.
pub fn close_notice(job: &CloseJob, wanted: usize, done: &crate::mt5::CloseTradesResult) -> (String, bool) {
    let closed = done.closed.len();
    let warnings: Vec<&str> = done.closed.iter().filter_map(|c| c.warning.as_deref()).collect();
    let error = done.error.as_deref();
    let positions = |n: usize| if n == 1 { "position" } else { "positions" };
    let text = match job {
        CloseJob::One { title, pending, .. } => match (done.closed.first(), error) {
            (Some(c), _) if *pending || c.kind == "order" => format!("Cancelled {title}."),
            (Some(c), _) => format!("Closed {title} at {}.", crate::ui::theme::fmt_level(c.price)),
            (None, Some(e)) => e.to_string(),
            (None, None) => "That order is already closed.".to_string(),
        },
        CloseJob::Losers | CloseJob::Winners => {
            let word = if *job == CloseJob::Losers { "losing" } else { "winning" };
            match error {
                Some(e) => format!("Closed {closed} of {wanted} {word} {}. {e}", positions(wanted)),
                None => format!("Closed {closed} {word} {}.", positions(closed)),
            }
        }
        CloseJob::All => match error {
            Some(e) => format!("Closed {closed} of {wanted}. {e}"),
            None => format!("Closed all {closed}."),
        },
    };
    let failed = error.is_some() || !warnings.is_empty();
    // One row's partial close: only the warning, which says what did close.
    let lead = if matches!(job, CloseJob::One { .. }) && !warnings.is_empty() { None } else { Some(text.as_str()) };
    let text = lead.into_iter().chain(warnings).collect::<Vec<_>>().join(" ");
    (text, failed)
}

#[cfg(test)]
mod tests {
    use super::{auto_be_trigger_price, close_notice, next_auto_be_stop, should_fire_auto_be, sltp_notice, CloseJob, Engine, HistoryStatus};
    use crate::model::{Lots, Price};
    use crate::mt5::{CloseTradesResult, ClosedOrderResult, Tick};

    #[test]
    fn a_failed_refresh_keeps_the_history_shown_but_a_first_failure_says_so() {
        let ok: Result<Option<()>, String> = Ok(Some(()));
        let off: Result<Option<()>, String> = Ok(None);
        let err: Result<Option<()>, String> = Err("timeout".into());
        assert_eq!(HistoryStatus::after(HistoryStatus::Loading, &ok), HistoryStatus::Ready);
        assert_eq!(HistoryStatus::after(HistoryStatus::Ready, &off), HistoryStatus::NotConnected);
        // A failed refresh after data keeps the trades but says they are stale; the next good
        // load clears it.
        assert_eq!(HistoryStatus::after(HistoryStatus::Ready, &err), HistoryStatus::Stale);
        assert_eq!(HistoryStatus::after(HistoryStatus::Stale, &err), HistoryStatus::Stale);
        assert_eq!(HistoryStatus::after(HistoryStatus::Stale, &ok), HistoryStatus::Ready);
        assert_eq!(HistoryStatus::after(HistoryStatus::Loading, &err), HistoryStatus::Failed);
        assert_eq!(HistoryStatus::after(HistoryStatus::NotConnected, &err), HistoryStatus::Failed);
    }

    fn done(n: usize, error: Option<&str>, warning: Option<&str>) -> CloseTradesResult {
        let one = |i: usize| ClosedOrderResult {
            ticket: i as i64,
            kind: "position".into(),
            price: 4123.456,
            volume: 0.01,
            partial: warning.is_some(),
            warning: if i == 0 { warning.map(str::to_string) } else { None },
        };
        CloseTradesResult { closed: (0..n).map(one).collect(), error: error.map(str::to_string) }
    }

    #[test]
    fn close_notices_use_the_old_apps_words() {
        let n = |job: &CloseJob, wanted, d: &CloseTradesResult| close_notice(job, wanted, d);
        assert_eq!(n(&CloseJob::Losers, 3, &done(3, None, None)), ("Closed 3 losing positions.".into(), false));
        assert_eq!(n(&CloseJob::Winners, 1, &done(1, None, None)), ("Closed 1 winning position.".into(), false));
        assert_eq!(
            n(&CloseJob::Winners, 5, &done(2, Some("Algo Trading is off."), None)),
            ("Closed 2 of 5 winning positions. Algo Trading is off.".into(), true)
        );
        assert_eq!(n(&CloseJob::All, 4, &done(4, None, None)), ("Closed all 4.".into(), false));
        assert_eq!(n(&CloseJob::All, 4, &done(3, Some("Requote."), None)), ("Closed 3 of 4. Requote.".into(), true));
        let one = CloseJob::One { ticket: 0, title: "Sell 0.01".into(), pending: false };
        assert_eq!(n(&one, 1, &done(1, None, None)), ("Closed Sell 0.01 at 4,123.456.".into(), false));
        let order = CloseJob::One { ticket: 0, title: "Buy Limit 0.10".into(), pending: true };
        assert_eq!(n(&order, 1, &done(1, None, None)), ("Cancelled Buy Limit 0.10.".into(), false));
        assert_eq!(n(&one, 1, &done(0, Some("That order is already closed."), None)), ("That order is already closed.".into(), true));
        // A single partial close says only the warning (the old app's way): "Closed Sell 0.02"
        // would be untrue. A bulk close adds it to its count, as an error notice.
        let partial = "Position #0 only partially closed (0.01 of 0.02 lots). Check MT5.";
        let one_02 = CloseJob::One { ticket: 0, title: "Sell 0.02".into(), pending: false };
        assert_eq!(n(&one_02, 1, &done(1, None, Some(partial))), (partial.to_string(), true));
        assert_eq!(n(&CloseJob::All, 2, &done(2, None, Some(partial))), (format!("Closed all 2. {partial}"), true));
    }

    #[test]
    fn a_timeframe_switch_keeps_the_releases_the_book_holds() {
        // A release only the daily history reaches (the 1-minute bars cover about two days).
        let now = 1_796_800_000;
        let engine = crate::demo::engine(crate::demo::DemoState::Normal, now);
        let t = engine.candles.lock().bars("D1")[10].time + 13 * 3600;
        let release = crate::db::CalendarEvent {
            value_id: 777,
            event_id: 77,
            time_utc: t,
            country: "US".into(),
            currency: "USD".into(),
            name: "Nonfarm Payrolls".into(),
            importance: 3,
            unit: "job".into(),
            multiplier: 1,
            actual: Some(190.0),
            forecast: Some(180.0),
            previous: Some(170.0),
        };
        engine.db.upsert_calendar(&[release]);
        engine.select_timeframe("D1");
        engine.refresh_news();
        assert!(engine.state.read().news.get(777).is_some(), "opened from the daily chart");
        // Back on 1m, the next calendar pass rebuilds the book: the release is still in it.
        engine.select_timeframe("M1");
        engine.refresh_news();
        assert!(engine.state.read().news.get(777).is_some(), "dropped after the switch");
    }

    fn ok(t: i64) -> (i64, Result<(), String>) {
        (t, Ok(()))
    }

    #[test]
    fn moving_several_positions_gives_one_notice_naming_every_failure() {
        let tp = Some(3778.0);
        assert_eq!(sltp_notice(None, tp, &[ok(51_000_100), ok(51_000_101)]), ("Moved TP on 2 positions.".to_string(), false));
        assert_eq!(sltp_notice(Some(3760.0), None, &[ok(51_000_100)]), ("Moved SL on #51000100.".to_string(), false));
        // A failure is reported whatever order the answers came in.
        let failed = (51_000_101, Err("Invalid stops".to_string()));
        assert_eq!(
            sltp_notice(None, tp, &[failed.clone(), ok(51_000_100)]),
            ("Moved TP on 1 of 2 \u{2014} #51000101: Invalid stops".to_string(), true)
        );
        assert_eq!(
            sltp_notice(None, tp, &[ok(51_000_100), (51_000_102, Err("Market closed".into())), failed.clone()]),
            ("Moved TP on 1 of 3 \u{2014} #51000102: Market closed; #51000101: Invalid stops".to_string(), true)
        );
        assert_eq!(sltp_notice(Some(3760.0), tp, &[failed]), ("Could not move SL/TP on #51000101: Invalid stops".to_string(), true));
    }

    #[test]
    fn auto_be_trigger_respects_percent_min_move_and_direction() {
        let cfg = crate::config::AutoBeConfig { default_on: false, trigger_pct: 80.0, min_move: 0.60, trail_enabled: false, trail_distance: 1.50, trail_step: 0.25 };
        let make_pos = |side: &str, entry: f64, tp: f64, sl: f64| crate::model::AccountTrade {
            ticket: 42,
            symbol: "XAUUSD247".into(),
            side: side.into(),
            kind: "position".into(),
            volume: Lots::new(0.05),
            price: Price::new(entry),
            sl: Price::new(sl),
            tp: Price::new(tp),
            profit: Some(0.0),
            potential: None,
            risk: None,
            swap: 0.0,
            time_utc: 1_796_000_000,
            comment: String::new(),
            magic: 0,
            source: "aurum".into(),
            source_name: "Aurum".into(),
        };
        let tk = |bid: f64, ask: f64| Tick { symbol: "XAUUSD247".into(), time_utc: 1_796_000_010, time_msc_utc: 1_796_000_010_000, bid, ask };

        // BUY with $1.00 TP -> 80% = $0.80 (>= $0.60 min_move) -> triggers at bid >= 3770.80
        let buy = make_pos("buy", 3770.0, 3771.0, 3760.0);
        assert!((auto_be_trigger_price(&buy, &cfg).unwrap() - 3770.80).abs() < 1e-6);
        assert!(!should_fire_auto_be(&buy, &tk(3770.79, 3770.95), &cfg));
        assert!(should_fire_auto_be(&buy, &tk(3770.80, 3770.95), &cfg));

        // SELL with $1.00 TP -> triggers at ask <= 3769.20
        let sell = make_pos("sell", 3770.0, 3769.0, 3780.0);
        assert!((auto_be_trigger_price(&sell, &cfg).unwrap() - 3769.20).abs() < 1e-6);
        assert!(!should_fire_auto_be(&sell, &tk(3769.05, 3769.21), &cfg));
        assert!(should_fire_auto_be(&sell, &tk(3769.05, 3769.20), &cfg));

        // Tiny $0.50 TP (< $0.60 min_move floor) -> refused so small scalps never scratch
        let tiny = make_pos("buy", 3770.0, 3770.50, 3760.0);
        assert!(auto_be_trigger_price(&tiny, &cfg).is_err());

        // Already at or past breakeven with trail off -> refused
        let already = make_pos("buy", 3770.0, 3771.0, 3770.05);
        assert!(auto_be_trigger_price(&already, &cfg).is_err());

        // Default Hillclimb config (25% BE, min $1.50, trail $1.50, step $0.25) on a $9 runner (3677 -> 3686):
        let hc = crate::config::AutoBeConfig::default();
        let mut runner = make_pos("buy", 3677.0, 3686.0, 3670.0);
        // 25% of $9 = $2.25 (>= $1.50) -> triggers at 3679.25
        assert!((auto_be_trigger_price(&runner, &hc).unwrap() - 3679.25).abs() < 1e-6);
        assert!(next_auto_be_stop(&runner, &tk(3679.20, 3679.40), &hc, 0.001).is_none());
        // At 3679.25, live - $1.50 = 3677.75 (> BE 3677.05) -> jumps straight to 3677.75 and stays armed
        let (sl1, is_trail1, keep1) = next_auto_be_stop(&runner, &tk(3679.25, 3679.45), &hc, 0.001).unwrap();
        assert!((sl1 - 3677.75).abs() < 1e-6 && is_trail1 && keep1);
        runner.sl = Price::new(sl1);
        // Small tick +$0.10 (< $0.25 step) -> does NOT spam modify
        assert!(next_auto_be_stop(&runner, &tk(3679.35, 3679.55), &hc, 0.001).is_none());
        // Pullback -> NEVER moves SL backward
        assert!(next_auto_be_stop(&runner, &tk(3678.50, 3678.70), &hc, 0.001).is_none());
        // Surge to 3682.35 -> ratchets SL up to 3680.85 (+$3.85 locked!)
        let (sl2, is_trail2, keep2) = next_auto_be_stop(&runner, &tk(3682.35, 3682.55), &hc, 0.001).unwrap();
        assert!((sl2 - 3680.85).abs() < 1e-6 && is_trail2 && keep2);
        // Medium $3.00 TP (3677 -> 3680): 25% = $0.75 < min $1.50 -> fires at +$1.50 (3678.50) -> locks BE 3677.05
        let med = make_pos("buy", 3677.0, 3680.0, 3670.0);
        let (sl_m, is_trail_m, keep_m) = next_auto_be_stop(&med, &tk(3678.50, 3678.70), &hc, 0.001).unwrap();
        assert!((sl_m - 3677.05).abs() < 1e-6 && !is_trail_m && keep_m);
        // Small $1.00 scalp (< $1.50 min_move) -> Auto-BE stays out of the way
        let scalp = make_pos("buy", 3677.0, 3678.0, 3670.0);
        assert!(auto_be_trigger_price(&scalp, &hc).is_err());

        // SELL Hillclimb mirrors BUY cleanly
        let mut s_run = make_pos("sell", 3686.0, 3677.0, 3693.0);
        let (ssl1, _, skeep1) = next_auto_be_stop(&s_run, &tk(3683.55, 3683.75), &hc, 0.001).unwrap();
        assert!((ssl1 - 3685.25).abs() < 1e-6 && skeep1);
        s_run.sl = Price::new(ssl1);
        let (ssl2, _, _) = next_auto_be_stop(&s_run, &tk(3680.45, 3680.65), &hc, 0.001).unwrap();
        assert!((ssl2 - 3682.15).abs() < 1e-6);

        // No-TP runner: Auto-BE triggers at min_move ($1.50) and Hillclimb trails indefinitely with no TP ceiling
        let mut no_tp_buy = make_pos("buy", 3678.0, 0.0, 3670.0);
        assert!((auto_be_trigger_price(&no_tp_buy, &hc).unwrap() - 3679.50).abs() < 1e-6);
        assert!(next_auto_be_stop(&no_tp_buy, &tk(3679.40, 3679.60), &hc, 0.001).is_none());
        let (nb1, nb_trail1, nb_keep1) = next_auto_be_stop(&no_tp_buy, &tk(3679.50, 3679.70), &hc, 0.001).unwrap();
        assert!((nb1 - 3678.05).abs() < 1e-6 && !nb_trail1 && nb_keep1);
        no_tp_buy.sl = Price::new(nb1);
        // Next trigger while already at BE with no TP -> cur_sl + step ($0.25) + trail_distance ($1.50) = 3679.80
        assert!((auto_be_trigger_price(&no_tp_buy, &hc).unwrap() - 3679.80).abs() < 1e-6);
        let (nb2, nb_trail2, nb_keep2) = next_auto_be_stop(&no_tp_buy, &tk(3690.00, 3690.20), &hc, 0.001).unwrap();
        assert!((nb2 - 3688.50).abs() < 1e-6 && nb_trail2 && nb_keep2);

        // No-TP SELL mirrors BUY
        let mut no_tp_sell = make_pos("sell", 3680.0, 0.0, 0.0);
        assert!((auto_be_trigger_price(&no_tp_sell, &hc).unwrap() - 3678.50).abs() < 1e-6);
        let (ns1, ns_trail1, ns_keep1) = next_auto_be_stop(&no_tp_sell, &tk(3675.80, 3676.00), &hc, 0.001).unwrap();
        assert!((ns1 - 3677.50).abs() < 1e-6 && ns_trail1 && ns_keep1);
        no_tp_sell.sl = Price::new(ns1);
        let (ns2, _, ns_keep2) = next_auto_be_stop(&no_tp_sell, &tk(3670.00, 3670.20), &hc, 0.001).unwrap();
        assert!((ns2 - 3671.70).abs() < 1e-6 && ns_keep2);

        // No-TP with min_move <= 0.05 is refused before BE
        let zero_min = crate::config::AutoBeConfig { min_move: 0.0, ..hc.clone() };
        let no_tp_unarmed = make_pos("buy", 3678.0, 0.0, 3670.0);
        assert!(auto_be_trigger_price(&no_tp_unarmed, &zero_min).is_err());

        // Toggle arms and disarms cleanly
        let engine = Engine::demo(crate::demo::snapshot(crate::demo::DemoState::Normal, 1_796_817_600), crate::demo::candle_store(1_796_817_600));
        assert!(engine.toggle_auto_be(42));
        assert!(engine.state.read().auto_be_tickets.contains(&42));
        assert!(!engine.toggle_auto_be(42));
        assert!(!engine.state.read().auto_be_tickets.contains(&42));
    }
}

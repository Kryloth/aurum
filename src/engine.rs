use crate::analytics::{
    analyze_history, estimate_swing, upcoming_with_reactions, HistoryAnalytics, SwingEstimate,
    UpcomingItem,
};
use crate::config::{db_path, load_config, save_config, AppConfig};
use crate::db::{Candle, Database, Headline};
use crate::discipline::{
    check_order_allowed, current_day_start, local_day_bounds, manual_lock_day, override_lock, update_and_snapshot,
    GuardSnapshot, GuardStateKind,
};
use crate::indicators::{build_setup_radar, SetupRadar};
use crate::mt5::{
    close_mt5_terminal, install_mt5_services, ClosedTrade, DeskPayload, Mt5Bridge, Tick, TickFlow,
};
use crate::news::{fetch_fxssi_sentiment, ingest_mt5_calendar, poll_rss, RetailSentiment};
use crate::sound::{self, SoundKind};
use chrono::Utc;
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::runtime::Runtime;

/// What every engine action returns in demo mode.
pub const DEMO_REFUSAL: &str = "demo";

pub const TIMEFRAMES: &[&str] = &["M1", "M5", "M15", "M30", "H1", "H4", "D1"];

#[derive(Debug, Clone)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
    pub at_utc: i64,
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
    pub candles: HashMap<String, Vec<Candle>>,
    pub upcoming: Vec<UpcomingItem>,
    pub headlines: Vec<Headline>,
    pub outlook_1h: Option<SwingEstimate>,
    pub outlook_4h: Option<SwingEstimate>,
    pub outlook_12h: Option<SwingEstimate>,
    pub history_days: i64,
    pub history_trades: Vec<ClosedTrade>,
    pub history_stats: Option<HistoryAnalytics>,
    pub service_status: String,
    pub bootstrap_status: Option<String>,
    pub notice: Option<Notice>,
    pub busy_trade: bool,
}

pub struct Engine {
    pub db: Arc<Database>,
    pub bridge: Arc<Mt5Bridge>,
    pub state: Arc<RwLock<LiveSnapshot>>,
    pub rt: Runtime,
    warned_3m_tickets: parking_lot::Mutex<HashSet<i64>>,
    prev_open_tickets: parking_lot::Mutex<HashMap<i64, f64>>,
    prev_guard_locked: parking_lot::Mutex<bool>,
    /// Demo mode (`--demo`): no bridge process, no engine threads, every action refused.
    demo: bool,
}

impl Engine {
    pub fn start() -> Arc<Self> {
        let mut cfg = load_config();
        cfg.discipline = cfg.discipline.sanitized();
        let db = Arc::new(Database::open(&db_path()).expect("Failed to open SQLite DB"));
        let _ = db.seed_from_legacy_db_if_empty();
        let now_utc = Utc::now().timestamp();
        let initial_guard = update_and_snapshot(
            &db,
            &cfg.discipline,
            now_utc,
            cfg.timezone_offset_mins,
            0.0,
            0,
            0,
        );
        // Freeze the bridge process's hard lot ceilings to today's effective rules
        let bridge = Mt5Bridge::new(
            cfg.symbol.clone(),
            initial_guard.effective_rules.max_order_lots,
            initial_guard.effective_rules.max_batch_lots,
        );

        // Seed initial candles, radar, guard & headlines from local SQLite immediately (<150ms)
        let mut initial_candles = HashMap::new();
        for &tf in TIMEFRAMES {
            initial_candles.insert(tf.to_string(), db.get_candles(tf, None, None, 1200));
        }
        let initial_headlines = db.get_headlines(120);
        let initial_upcoming = upcoming_with_reactions(&db, 72);
        let (_, day_start) = local_day_bounds(now_utc, cfg.timezone_offset_mins);
        let empty: Vec<Candle> = Vec::new();
        let next_high_mins = initial_upcoming
            .iter()
            .find(|u| u.event.importance >= 3 && u.event.currency == "USD" && u.event.time_utc >= now_utc - 300)
            .map(|u| (u.event.time_utc - now_utc) / 60);
        let initial_radar = Some(build_setup_radar(
            initial_candles.get("M1").unwrap_or(&empty),
            initial_candles.get("M5").unwrap_or(&empty),
            initial_candles.get("M15").unwrap_or(&empty),
            initial_candles.get("H1").unwrap_or(&empty),
            initial_candles.get("H4").unwrap_or(&empty),
            None,
            None,
            cfg.discipline.max_spread_warn,
            None,
            now_utc,
            cfg.timezone_offset_mins,
            day_start,
            next_high_mins,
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
            candles: initial_candles,
            upcoming: initial_upcoming,
            headlines: initial_headlines,
            outlook_1h: estimate_swing(&db, 1.0, None),
            outlook_4h: estimate_swing(&db, 4.0, None),
            outlook_12h: estimate_swing(&db, 12.0, None),
            history_days: 7,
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

        let engine = Arc::new(Self {
            db,
            bridge,
            state,
            rt,
            warned_3m_tickets: parking_lot::Mutex::new(HashSet::new()),
            prev_open_tickets: parking_lot::Mutex::new(HashMap::new()),
            prev_guard_locked: parking_lot::Mutex::new(false),
            demo: false,
        });

        engine.spawn_loops();
        engine
    }

    /// An engine for `--demo` and UI tests: serves `snapshot`, starts no threads and no bridge
    /// process (its bridge refuses every call), uses an in-memory database, and refuses every
    /// action with `Err(DEMO_REFUSAL)`.
    pub fn demo(snapshot: LiveSnapshot) -> Arc<Self> {
        let db = Arc::new(Database::open(std::path::Path::new(":memory:")).expect("in-memory DB"));
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("Tokio runtime failed");
        Arc::new(Self {
            db,
            bridge: Mt5Bridge::disabled(snapshot.config.symbol.clone()),
            state: Arc::new(RwLock::new(snapshot)),
            rt,
            warned_3m_tickets: parking_lot::Mutex::new(HashSet::new()),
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

    fn spawn_loops(self: &Arc<Self>) {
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
                }
                Err(err) => {
                    me_boot.state.write().bootstrap_status = None;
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

        // 4. Candle sync & radar loop (initial backfill + 15s tail sync)
        let me = self.clone();
        self.rt.spawn(async move {
            let mut first = true;
            loop {
                let m = me.clone();
                let is_first = first;
                first = false;
                let _ = tokio::task::spawn_blocking(move || {
                    m.sync_candles_step(is_first);
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
        });

        // 5. Market flow + history refresh (every 8s)
        let me = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            loop {
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(flow) = m.bridge.fetch_tick_flow() {
                        m.state.write().flow = Some(flow);
                    }
                    m.refresh_history_sync();
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        });

        // 6. Calendar + RSS + FXSSI + Outlook loop (every 3m)
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                let db = me.db.clone();
                let _ = tokio::task::spawn_blocking(move || ingest_mt5_calendar(&db)).await;
                let _ = poll_rss(&me.db).await;
                let retail = fetch_fxssi_sentiment().await;
                let m = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let upcoming = upcoming_with_reactions(&m.db, 96);
                    let headlines = m.db.get_headlines(150);
                    let live_px = m.state.read().tick.as_ref().map(|t| t.bid);
                    let o1 = estimate_swing(&m.db, 1.0, live_px);
                    let o4 = estimate_swing(&m.db, 4.0, live_px);
                    let o12 = estimate_swing(&m.db, 12.0, live_px);
                    let mut st = m.state.write();
                    if retail.is_some() {
                        st.retail = retail;
                    }
                    st.upcoming = upcoming;
                    st.headlines = headlines;
                    st.outlook_1h = o1;
                    st.outlook_4h = o4;
                    st.outlook_12h = o12;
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
        {
            let mut st = self.state.write();
            if let Some(t) = tick.clone() {
                st.tick = Some(t);
                st.tick_live = true;
            } else {
                // Drop stale tick on disconnect so UI never drives profit/Close-losers from frozen prices!
                st.tick = None;
                st.tick_live = false;
            }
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

        let Ok(desk) = self.bridge.fetch_desk(day_start) else {
            let mut st = self.state.write();
            st.tick = None;
            st.tick_live = false;
            return;
        };

        // Auto-sync broker Gold symbol if the bridge resolved a different name (e.g. XAUUSD / XAUUSDm / GOLD)
        if desk.connected && !desk.symbol.is_empty() {
            let current_sym = self.state.read().config.symbol.clone();
            if desk.symbol != current_sym {
                let resolved = desk.symbol.clone();
                self.bridge.set_symbol(resolved.clone());
                let new_cfg = {
                    let mut st = self.state.write();
                    st.config.symbol = resolved.clone();
                    st.config.clone()
                };
                let _ = save_config(&new_cfg);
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
            if !prev.is_empty() {
                let mut closed_net = 0.0;
                let mut closed_any = false;
                for (tkt, last_pl) in prev.iter() {
                    if !current_map.contains_key(tkt) {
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

            // Check 3-minute scalp hold timer alarm on losing positions
            let mut warned = self.warned_3m_tickets.lock();
            let open_ids: HashSet<i64> = desk.positions.iter().map(|p| p.ticket).collect();
            warned.retain(|t| open_ids.contains(t));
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

        // Update Iron Guard
        let guard = if let Some(ref acct) = desk.account {
            let g = update_and_snapshot(
                &self.db,
                &cfg_disc,
                now,
                tz_off,
                acct.realized_today,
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

        // Recompute Setup Radar
        let radar = {
            let st = self.state.read();
            let empty: Vec<Candle> = Vec::new();
            let m1 = st.candles.get("M1").unwrap_or(&empty);
            let m5 = st.candles.get("M5").unwrap_or(&empty);
            let m15 = st.candles.get("M15").unwrap_or(&empty);
            let h1 = st.candles.get("H1").unwrap_or(&empty);
            let h4 = st.candles.get("H4").unwrap_or(&empty);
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
            ))
        };

        let mut st = self.state.write();
        st.desk = Some(desk);
        if guard.is_some() {
            st.guard = guard;
        }
        st.radar = radar;
    }

    fn sync_candles_step(&self, initial: bool) {
        if self.state.read().bootstrap_status.is_some() {
            return;
        }
        let counts: &[(&str, usize)] = &[
            ("M1", 1500),
            ("M5", 1000),
            ("M15", 800),
            ("M30", 500),
            ("H1", 600),
            ("H4", 400),
            ("D1", 300),
        ];
        for &(tf, back_count) in counts {
            let last = self.db.last_candle_time(tf);
            let fetched = if initial || last.is_none() {
                self.bridge.fetch_rates(tf, None, back_count)
            } else {
                let step = match tf {
                    "M1" => 60,
                    "M5" => 300,
                    "M15" => 900,
                    "M30" => 1800,
                    "H1" => 3600,
                    "H4" => 14400,
                    _ => 86400,
                };
                self.bridge.fetch_rates(tf, Some(last.unwrap() - step * 3), 200)
            };
            if let Ok(rows) = fetched {
                if !rows.is_empty() {
                    self.db.upsert_candles(tf, &rows);
                    let latest = self.db.get_candles(tf, None, None, 1500);
                    self.state.write().candles.insert(tf.to_string(), latest);
                }
            }
        }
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
        if let Ok(trades) = self.bridge.fetch_history(from) {
            let m15 = self.db.get_candles("M15", Some(from - 100 * 900), None, 6000);
            let stats = analyze_history(&trades, &m15);
            let mut st = self.state.write();
            st.history_trades = trades;
            st.history_stats = Some(stats);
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
        self.state.write().history_days = days;
        let me = self.clone();
        self.rt.spawn_blocking(move || me.refresh_history_sync());
        Ok(())
    }

    pub fn save_new_config(self: &Arc<Self>, mut new_cfg: AppConfig) -> Result<(), String> {
        self.ensure_live()?;
        new_cfg.discipline = new_cfg.discipline.sanitized();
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
            let realized = st
                .desk
                .as_ref()
                .and_then(|d| d.account.as_ref())
                .map(|a| a.realized_today)
                .unwrap_or(0.0);
            let last_loss = st
                .desk
                .as_ref()
                .and_then(|d| d.account.as_ref())
                .map(|a| a.last_loss_utc)
                .unwrap_or(0);
            let consec = st
                .desk
                .as_ref()
                .and_then(|d| d.account.as_ref())
                .map(|a| a.consecutive_losses)
                .unwrap_or(0);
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
            me.tick_and_desk_step(true);
            if sym_changed {
                me.sync_candles_step(true);
            }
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

    pub fn place_orders(
        self: &Arc<Self>,
        side: String,
        volume: f64,
        profit: Option<f64>,
        loss: Option<f64>,
        count: usize,
    ) -> Result<(), String> {
        self.ensure_live()?;
        // Hard Iron Guard enforcement in Rust using TODAY'S FROZEN rules BEFORE touching MT5!
        let (check, eff_max_order, eff_max_batch) = {
            let st = self.state.read();
            let eff = st
                .guard
                .as_ref()
                .map(|g| g.effective_rules.clone())
                .unwrap_or_else(|| st.config.discipline.sanitized());
            let res = if st.busy_trade {
                Err("Another trade command is already in flight.".into())
            } else if let Some(ref g) = st.guard {
                let open_pos = st.desk.as_ref().map(|d| d.positions.len()).unwrap_or(0);
                let open_lots: f64 = st
                    .desk
                    .as_ref()
                    .map(|d| d.positions.iter().map(|p| p.volume).sum())
                    .unwrap_or(0.0);
                let now = Utc::now().timestamp();
                let next_high_mins = st
                    .upcoming
                    .iter()
                    .find(|u| {
                        u.event.importance >= 3
                            && u.event.currency == "USD"
                            && u.event.time_utc >= now - 300
                    })
                    .map(|u| (u.event.time_utc - now) / 60);
                check_order_allowed(
                    g,
                    open_pos,
                    open_lots,
                    volume,
                    count,
                    loss.is_some(),
                    next_high_mins,
                    0.01,
                )
            } else {
                Ok(())
            };
            (res, eff.max_order_lots, eff.max_batch_lots)
        };
        if let Err(msg) = check {
            self.set_notice(msg.clone(), true);
            return Err(msg);
        }

        self.state.write().busy_trade = true;
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let res = me
                .bridge
                .place_orders(&side, volume, profit, loss, count, eff_max_order, eff_max_batch);
            me.state.write().busy_trade = false;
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
                    me.tick_and_desk_step(true);
                }
                Err(e) => me.set_notice(e, true),
            }
        });
        Ok(())
    }

    pub fn close_tickets(self: &Arc<Self>, tickets: Vec<i64>) -> Result<(), String> {
        self.ensure_live()?;
        if tickets.is_empty() {
            return Ok(());
        }
        if self.state.read().busy_trade {
            return Ok(());
        }
        self.state.write().busy_trade = true;
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            let n_want = tickets.len();
            let res = me.bridge.close_trades(&tickets);
            me.state.write().busy_trade = false;
            match res {
                Ok(done) => {
                    if let Some(err) = done.error {
                        me.set_notice(
                            format!("Closed {} of {} — {}", done.closed.len(), n_want, err),
                            true,
                        );
                    } else {
                        me.set_notice(
                            format!(
                                "Closed {} {}.",
                                done.closed.len(),
                                if done.closed.len() == 1 { "order" } else { "orders" }
                            ),
                            false,
                        );
                    }
                    me.tick_and_desk_step(true);
                    me.refresh_history_sync();
                }
                Err(e) => me.set_notice(e, true),
            }
        });
        Ok(())
    }

    pub fn move_to_breakeven(self: &Arc<Self>, ticket: i64, entry: f64, side: String) -> Result<(), String> {
        self.ensure_live()?;
        let me = self.clone();
        self.rt.spawn_blocking(move || {
            // Place SL slightly on the winning side of entry (+$0.05) to cover spread/tiny slippage
            let be_sl = if side.starts_with("sell") {
                ((entry - 0.05) * 1000.0).round() / 1000.0
            } else {
                ((entry + 0.05) * 1000.0).round() / 1000.0
            };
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

    pub fn set_position_sltp(self: &Arc<Self>, ticket: i64, sl: Option<f64>, tp: Option<f64>) -> Result<(), String> {
        self.ensure_live()?;
        let me = self.clone();
        self.rt.spawn_blocking(move || match me.bridge.modify_sltp(ticket, sl, tp) {
            Ok(_) => {
                me.set_notice(format!("Updated SL/TP on #{ticket}."), false);
                me.tick_and_desk_step(true);
            }
            Err(e) => me.set_notice(format!("Modify failed: {e}"), true),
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
                    .map(|a| a.realized_today)
                    .unwrap_or(0.0),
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
                    .map(|a| a.realized_today)
                    .unwrap_or(0.0),
            )
        };
        let g = override_lock(&self.db, &cfg_disc, Utc::now().timestamp(), tz_off, realized, phrase)?;
        self.state.write().guard = Some(g);
        self.set_notice("Lock overridden. Trade carefully — override has been logged.", true);
        Ok(())
    }

    pub fn done_for_today(self: &Arc<Self>, close_mt5: bool) -> Result<(), String> {
        self.ensure_live()?;
        self.lock_for_today(Some("Done for Today — locked & closed cleanly.".into()))?;
        if close_mt5 {
            close_mt5_terminal();
        }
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

//! Candles for the chart (design "Settled after a builder's read", Architecture; parity A0.8,
//! C2.4, C2.5).
//!
//! The engine owns a `CandleStore`: per timeframe, one contiguous run of bars from SQLite, with
//! a generation number that changes whenever the run is replaced wholesale. The UI asks for
//! more history with `CandleRequest`s sent over a channel; `serve` answers one from SQLite,
//! then from the MetaTrader 5 bridge (`RatesSource`) for what SQLite lacks, and drops the reply
//! if the run was replaced in the meantime. `catch_up` keeps SQLite current up to now and
//! `backfill` walks it back to about two years. The snapshot carries the active timeframe and
//! M15 as `Arc`s (`ChartCandles`), so a frame never copies the bars; the UI forms the live bar
//! from the bid itself (`live_bar`).

use crate::db::{Candle, Database};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

/// Bars loaded per timeframe at start and after a wholesale reload (A0.8).
pub const INITIAL_BARS: usize = 3000;
/// Bars one "load older" request adds (A0.8).
pub const OLDER_BATCH: usize = 2000;
/// Most bars one "ensure range" request loads (A0.8).
pub const RANGE_MAX_BARS: usize = 20_000;
/// How far back `backfill` fills SQLite.
pub const BACKFILL_DAYS: i64 = 730;
/// Most bars one bridge call spans, so a call holds the bridge only briefly (about 5 ms of
/// bridge time for 2,000 bars, measured with the fake terminal). The bridge itself refuses
/// more than 5,000 (`MAX_RATES_BARS` in assets/mt5_bridge.py).
const CHUNK_BARS: i64 = 2_000;
/// Rest between two history chunks, so ticks, desk reads and orders get the bridge.
pub const CHUNK_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);
/// A connected terminal with no bars for this long before the oldest one: its history ends.
/// Longer than any market closure, so a weekend or holiday never ends history.
const HISTORY_END_SECS: i64 = 7 * 86_400;
/// Slack for weekends and holidays when a window of N bars is turned into a time span.
const WEEKEND_SECS: i64 = 3 * 86_400;

/// Seconds per bar of a timeframe id (`M1` .. `D1`).
pub fn tf_seconds(tf: &str) -> i64 {
    match tf {
        "M1" => 60,
        "M5" => 300,
        "M15" => 900,
        "M30" => 1800,
        "H1" => 3600,
        "H4" => 14_400,
        _ => 86_400,
    }
}

/// Bars a `RatesSource` served, and the symbol they belong to.
#[derive(Debug, Clone, PartialEq)]
pub struct Rates {
    pub symbol: String,
    pub rows: Vec<Candle>,
}

/// Where candles come from when SQLite does not have them: the bridge's `rates` command.
pub trait RatesSource {
    /// Bars of `tf` opening in `from..=to` (UTC seconds), oldest first. Empty rows mean the
    /// connected terminal has no bars there; a terminal that is not connected is an `Err`.
    fn rates_range(&self, tf: &str, from: i64, to: i64) -> Result<Rates, String>;
}

impl RatesSource for crate::mt5::Mt5Bridge {
    fn rates_range(&self, tf: &str, from: i64, to: i64) -> Result<Rates, String> {
        self.fetch_rates_range(tf, from, to)
    }
}

/// `base` and `incoming` merged by bar time, oldest first; where both hold a bar, `incoming`'s
/// wins. `incoming` need not be sorted.
pub fn merge(base: &[Candle], incoming: &[Candle]) -> Vec<Candle> {
    let mut inc: Vec<&Candle> = incoming.iter().collect();
    inc.sort_by_key(|c| c.time);
    inc.dedup_by_key(|c| c.time);
    let mut out = Vec::with_capacity(base.len() + inc.len());
    let (mut i, mut j) = (0, 0);
    while i < base.len() || j < inc.len() {
        match (base.get(i), inc.get(j)) {
            (Some(b), Some(n)) if b.time < n.time => {
                out.push(b.clone());
                i += 1;
            }
            (Some(b), Some(n)) if b.time == n.time => {
                out.push((*n).clone());
                i += 1;
                j += 1;
            }
            (_, Some(n)) => {
                out.push((*n).clone());
                j += 1;
            }
            (Some(b), None) => {
                out.push(b.clone());
                i += 1;
            }
            (None, None) => unreachable!(),
        }
    }
    out
}

/// What a tick does to the newest bar (C2.5).
#[derive(Debug, Clone, PartialEq)]
pub enum LiveBar {
    /// The tick falls inside the newest bar: this is that bar with the tick applied.
    Update(Candle),
    /// The tick opened a new bar after the newest one, at the previous close (so bars join
    /// without a gap); empty slots in between are skipped.
    Append(Candle),
}

/// The forming bar after a tick at `tick_time` with price `bid`, or `None` when there are no
/// bars or the tick is older than the newest bar. New bars keep the series' own alignment
/// (daily bars open at the broker's midnight, not UTC's).
pub fn live_bar(bars: &[Candle], bar_secs: i64, tick_time: i64, bid: f64) -> Option<LiveBar> {
    let last = bars.last()?;
    if tick_time < last.time {
        return None;
    }
    if tick_time < last.time + bar_secs {
        return Some(LiveBar::Update(Candle {
            high: last.high.max(bid),
            low: last.low.min(bid),
            close: bid,
            ..last.clone()
        }));
    }
    let open = last.close;
    Some(LiveBar::Append(Candle {
        time: last.time + (tick_time - last.time) / bar_secs * bar_secs,
        open,
        high: open.max(bid),
        low: open.min(bid),
        close: bid,
        tick_volume: 0,
        spread: last.spread,
    }))
}

/// One timeframe's bars: a contiguous run, everything from `covered_from` to the newest bar
/// loaded (there may be no bar at `covered_from` itself, e.g. a weekend).
#[derive(Debug, Clone)]
struct Series {
    bars: Arc<Vec<Candle>>,
    generation: u64,
    covered_from: i64,
    older_exhausted: bool,
    /// True once at least one live sync from MT5 has succeeded for this timeframe (or in demo mode).
    synced: bool,
}

impl Series {
    fn new(bars: Vec<Candle>, generation: u64) -> Self {
        let covered_from = bars.first().map_or(i64::MAX, |b| b.time);
        Self { bars: Arc::new(bars), generation, covered_from, older_exhausted: false, synced: true }
    }

    /// Where loading older bars would start (exclusive), or `None` when nothing is left to do:
    /// for a plain "load older", when no older bars exist; for a range down to `floor`, when
    /// the run already reaches it.
    fn missing_before(&self, floor: Option<i64>) -> Option<i64> {
        if self.bars.is_empty() {
            return None; // nothing to extend: the live sync fills an empty run
        }
        match floor {
            Some(f) if f >= self.covered_from => None,
            None if self.older_exhausted => None,
            _ => Some(self.covered_from),
        }
    }
}

/// The candles a frame draws: the active timeframe and M15 (for the 15m EMA and trend).
#[derive(Debug, Clone)]
pub struct ChartCandles {
    pub tf: String,
    /// Changes when the run is replaced wholesale; the chart resets its view when it does.
    pub generation: u64,
    pub bars: Arc<Vec<Candle>>,
    pub m15: Arc<Vec<Candle>>,
    /// No older bars exist anywhere; the chart stops asking.
    pub older_exhausted: bool,
    /// True once live bars for `tf` have been synced from MT5 (false while showing cold SQLite cache).
    pub synced: bool,
    /// True once live M15 bars have been synced from MT5 (for 15m EMA overlay and toolbar pill).
    pub m15_synced: bool,
}

impl Default for ChartCandles {
    fn default() -> Self {
        Self { tf: "M1".into(), generation: 0, bars: Arc::default(), m15: Arc::default(), older_exhausted: false, synced: true, m15_synced: true }
    }
}

/// A request from the UI for more history of `tf`, valid only while `tf`'s run still has
/// `generation`.
#[derive(Debug, Clone, PartialEq)]
pub enum CandleRequest {
    /// About `OLDER_BATCH` bars before the oldest loaded one (scrolling left).
    Older { tf: String, generation: u64 },
    /// Every bar from `from` up to the loaded run, at most `RANGE_MAX_BARS` (a shaded day or a
    /// focused trade). `to` is the end of the span the caller needs; the run stays contiguous,
    /// so everything between `from` and the run is loaded anyway.
    Range { tf: String, generation: u64, from: i64, to: i64 },
}

/// Every timeframe's run, and which one the chart shows.
#[derive(Debug)]
pub struct CandleStore {
    series: HashMap<String, Series>,
    active: String,
    last_generation: u64,
}

impl Default for CandleStore {
    fn default() -> Self {
        Self { series: HashMap::new(), active: "M1".into(), last_generation: 0 }
    }
}

impl CandleStore {
    /// The newest `INITIAL_BARS` of each timeframe in `tfs`, from SQLite (unsynced until MT5 responds).
    pub fn load(db: &Database, tfs: &[&str]) -> Self {
        let mut store = Self::default();
        for &tf in tfs {
            store.replace_unsynced(tf, db.get_candles(tf, None, None, INITIAL_BARS));
        }
        store
    }

    /// Replaces `tf`'s run wholesale (a new generation: replies to older requests are dropped).
    pub fn replace(&mut self, tf: &str, bars: Vec<Candle>) {
        self.last_generation += 1;
        self.series.insert(tf.to_string(), Series::new(bars, self.last_generation));
    }

    /// Replaces `tf`'s run from local SQLite cache, marking it unsynced until live MT5 bars land.
    fn replace_unsynced(&mut self, tf: &str, bars: Vec<Candle>) {
        self.last_generation += 1;
        let mut s = Series::new(bars, self.last_generation);
        s.synced = false;
        self.series.insert(tf.to_string(), s);
    }

    /// Reloads every run from SQLite (after `Database::use_candle_symbol` changed the symbol;
    /// replies to requests made before are dropped).
    pub fn reload(&mut self, db: &Database) {
        let tfs: Vec<String> = self.series.keys().cloned().collect();
        for tf in tfs {
            self.replace_unsynced(&tf, db.get_candles(&tf, None, None, INITIAL_BARS));
        }
    }

    pub fn active_tf(&self) -> String {
        self.active.clone()
    }

    pub fn mark_synced(&mut self, tf: &str) {
        if let Some(s) = self.series.get_mut(tf) {
            s.synced = true;
        }
    }

    pub fn is_synced(&self, tf: &str) -> bool {
        self.series.get(tf).is_some_and(|s| s.synced)
    }

    /// Merges bars from the live sync (newest end) into `tf`'s run.
    pub fn merge_newer(&mut self, tf: &str, rows: &[Candle]) {
        if rows.is_empty() {
            return;
        }
        match self.series.get_mut(tf) {
            Some(s) if !s.bars.is_empty() => s.bars = Arc::new(merge(&s.bars, rows)),
            _ => self.replace(tf, merge(&[], rows)),
        }
    }

    /// Merges bars a gap fill found into `tf`'s run where they fall inside it, unless the run
    /// was replaced since `generation`.
    pub fn merge_within(&mut self, tf: &str, generation: u64, rows: &[Candle]) {
        let Some(s) = self.series.get_mut(tf).filter(|s| s.generation == generation) else { return };
        let inside: Vec<Candle> = rows.iter().filter(|r| r.time >= s.covered_from).cloned().collect();
        if !inside.is_empty() {
            s.bars = Arc::new(merge(&s.bars, &inside));
        }
    }

    pub fn select(&mut self, tf: &str) {
        self.active = tf.to_string();
    }

    /// `tf`'s bars (empty if none).
    pub fn bars(&self, tf: &str) -> Arc<Vec<Candle>> {
        self.series.get(tf).map(|s| s.bars.clone()).unwrap_or_default()
    }

    /// The open time of the oldest bar loaded in any timeframe (the chart's calendar window
    /// starts there, so switching timeframes never narrows it).
    pub fn earliest(&self) -> Option<i64> {
        self.series.values().filter_map(|s| s.bars.first()).map(|b| b.time).min()
    }

    /// `tf`'s generation (0 if it has no run).
    pub fn generation(&self, tf: &str) -> u64 {
        self.series.get(tf).map_or(0, |s| s.generation)
    }

    /// What the chart draws now.
    pub fn view(&self) -> ChartCandles {
        let s = self.series.get(&self.active);
        ChartCandles {
            tf: self.active.clone(),
            generation: s.map_or(0, |s| s.generation),
            bars: s.map(|s| s.bars.clone()).unwrap_or_default(),
            m15: self.bars("M15"),
            older_exhausted: s.is_some_and(|s| s.older_exhausted),
            synced: s.is_some_and(|s| s.synced),
            m15_synced: self.is_synced("M15"),
        }
    }

    /// Where a request would start loading, or `None` if it is stale or has nothing to do.
    fn start_of(&self, req: &CandleRequest) -> Option<i64> {
        let (tf, generation, floor) = match req {
            CandleRequest::Older { tf, generation } => (tf, *generation, None),
            CandleRequest::Range { tf, generation, from, .. } => (tf, *generation, Some(*from)),
        };
        let s = self.series.get(tf).filter(|s| s.generation == generation)?;
        s.missing_before(floor)
    }

    /// Adds older bars loaded for a request made under `generation`; dropped (false) if the
    /// run was replaced since.
    fn extend_older(&mut self, tf: &str, generation: u64, loaded: Loaded) -> bool {
        let Some(s) = self.series.get_mut(tf).filter(|s| s.generation == generation) else {
            return false;
        };
        s.bars = Arc::new(merge(&loaded.rows, &s.bars));
        s.covered_from = s.covered_from.min(loaded.covered_from);
        s.older_exhausted |= loaded.exhausted;
        true
    }
}

/// One window of `tf` walking back: every bar from `start` up to the window's end, oldest
/// first.
struct Window {
    start: i64,
    rows: Vec<Candle>,
    origin: Origin,
}

/// Where a window's bars came from.
enum Origin {
    Sqlite,
    Bridge,
    /// The bridge failed: only what SQLite had that joins the bars above (`start` is the
    /// oldest of them).
    BridgeFailed(String),
}

/// The window of at most `CHUNK_BARS` bars ending at `end` (inclusive), not below `floor`:
/// from SQLite when SQLite holds it whole (its bars join the newest saved bar below the window
/// and `upper`, the next bar above, with no hole a closure does not explain), else from the
/// bridge (saved to SQLite). When the bridge fails, SQLite's bars that join `upper` without a
/// hole.
fn window_before(db: &Database, source: &dyn RatesSource, tf: &str, end: i64, upper: i64, floor: i64) -> Window {
    let step = tf_seconds(tf);
    let weekends = trades_weekends(db);
    let start = (end - CHUNK_BARS * step + 1).max(floor);
    let read = || db.candles_before(tf, end + 1, Some(start), CHUNK_BARS as usize);
    let mut rows = read();
    // Where the window's bars must join from: the newest saved bar below it, or (when SQLite
    // has nothing older) a bar exactly at its start.
    let below = db.candles_before(tf, start, None, 1).first().map(|c| c.time);
    let from = below.or(rows.first().map(|r| r.time).filter(|t| *t == start));
    if from.is_some_and(|from| joins(from, &rows, upper, step, weekends)) {
        return Window { start, rows, origin: Origin::Sqlite };
    }
    let fetched = source.rates_range(tf, start, end).and_then(|rates| db.upsert_candles(&rates.symbol, tf, &rates.rows));
    match fetched {
        Ok(_) => Window { start, rows: read(), origin: Origin::Bridge },
        Err(e) => {
            let mut next = upper;
            let mut keep = rows.len();
            while keep > 0 && closure_explains(rows[keep - 1].time, next, step, weekends) {
                keep -= 1;
                next = rows[keep].time;
            }
            Window { start: next, rows: rows.split_off(keep), origin: Origin::BridgeFailed(e) }
        }
    }
}

/// Whether `rows` (oldest first) lead from the bar at `from` to the bar at `upper` with no
/// hole a closure does not explain.
fn joins(from: i64, rows: &[Candle], upper: i64, step: i64, weekends: bool) -> bool {
    let mut prev = from;
    for t in rows.iter().map(|r| r.time).chain([upper]) {
        if !closure_explains(prev, t, step, weekends) {
            return false;
        }
        prev = t;
    }
    true
}

/// Consecutive empty windows walking back. Closures (weekends, holidays, a hole in the
/// terminal's history) leave windows empty too, so history counts as ended only after
/// `HISTORY_END_SECS` of them.
#[derive(Default)]
struct EmptyRun(i64);

impl EmptyRun {
    /// Counts the window `start..=end`; true once history has ended.
    fn ends_history(&mut self, start: i64, end: i64, rows: &[Candle]) -> bool {
        self.0 = if rows.is_empty() { self.0 + end - start + 1 } else { 0 };
        self.0 >= HISTORY_END_SECS
    }
}

/// Older bars found for a request.
struct Loaded {
    rows: Vec<Candle>,
    covered_from: i64,
    exhausted: bool,
}

/// At least `max_bars` bars of `tf` before `before` (fewer if `floor` or the start of the
/// broker's history comes first), walking back one window at a time (`window_before`), with
/// `pause` between bridge calls. A bridge error stops the walk with what was found so far,
/// SQLite's part of the failed window included.
fn load_before(
    db: &Database,
    source: &dyn RatesSource,
    tf: &str,
    before: i64,
    floor: Option<i64>,
    max_bars: usize,
    pause: &dyn Fn(),
) -> Loaded {
    let lowest = floor.unwrap_or(i64::MIN);
    let mut windows = Vec::new();
    let mut count = 0;
    let mut covered_from = before;
    let mut empty = EmptyRun::default();
    let mut exhausted = false;
    let mut end = before - 1;
    let mut upper = before;
    let mut after_bridge = false;
    while end >= lowest && count < max_bars && !exhausted {
        if after_bridge {
            pause();
        }
        let w = window_before(db, source, tf, end, upper, lowest);
        upper = w.rows.first().map_or(upper, |r| r.time);
        covered_from = w.start;
        count += w.rows.len();
        let failed = matches!(w.origin, Origin::BridgeFailed(_));
        after_bridge = matches!(w.origin, Origin::Bridge);
        exhausted = !failed && floor.is_none() && empty.ends_history(w.start, end, &w.rows);
        windows.push(w.rows);
        if failed {
            break;
        }
        end = w.start - 1;
    }
    let rows = windows.into_iter().rev().flatten().collect();
    Loaded { rows, covered_from, exhausted }
}

/// Answers one request against `store`, calling `pause` between bridge calls; true if the
/// store changed (publish it).
pub fn serve(store: &Mutex<CandleStore>, db: &Database, source: &dyn RatesSource, req: &CandleRequest, pause: &dyn Fn()) -> bool {
    let Some(before) = store.lock().start_of(req) else { return false };
    let (tf, generation, loaded) = match req {
        CandleRequest::Older { tf, generation } => {
            (tf, *generation, load_before(db, source, tf, before, None, OLDER_BATCH, pause))
        }
        CandleRequest::Range { tf, generation, from, .. } => {
            (tf, *generation, load_before(db, source, tf, before, Some(*from), RANGE_MAX_BARS, pause))
        }
    };
    store.lock().extend_older(tf, generation, loaded)
}

/// `from..=to` cut into windows of at most `CHUNK_BARS` bars, oldest first.
fn chunks(from: i64, to: i64, step: i64) -> Vec<(i64, i64)> {
    let span = CHUNK_BARS * step;
    let mut out = Vec::new();
    let mut start = from;
    while start <= to {
        let end = (start + span - 1).min(to);
        out.push((start, end));
        start = end + 1;
    }
    out
}

/// Brings SQLite's `tf` up to `now` from the bridge, a chunk at a time with `pause` between:
/// from just before the newest saved bar (refreshing the last ones, which may have still been
/// forming), or the newest `INITIAL_BARS` when nothing is saved. Returns the bars fetched,
/// oldest first.
pub fn catch_up(db: &Database, source: &dyn RatesSource, tf: &str, now: i64, pause: &dyn Fn()) -> Result<Vec<Candle>, String> {
    let step = tf_seconds(tf);
    let floor = now - BACKFILL_DAYS * 86_400;
    let from = match db.last_candle_time(tf) {
        Some(last) => (last - 3 * step).max(floor),
        None => (now - INITIAL_BARS as i64 * step * 3 / 2 - WEEKEND_SECS).max(floor),
    };
    let mut all = Vec::new();
    for (i, (start, end)) in chunks(from, now + step, step).into_iter().enumerate() {
        if i > 0 {
            pause();
        }
        let rates = source.rates_range(tf, start, end)?;
        db.upsert_candles(&rates.symbol, tf, &rates.rows)?;
        all.extend(rates.rows);
    }
    Ok(all)
}

/// One timeframe's live sync: `catch_up`, then its bars into `store`'s run, unless the run
/// was replaced while the bridge answered (a symbol change: the bars may be the old symbol's),
/// when they are left to SQLite alone. After a long absence (more than `INITIAL_BARS` new
/// bars) the run restarts from the newest bars rather than hold everything since.
pub fn sync(store: &Mutex<CandleStore>, db: &Database, source: &dyn RatesSource, tf: &str, now: i64, pause: &dyn Fn()) -> Result<(), String> {
    let generation = store.lock().generation(tf);
    let rows = catch_up(db, source, tf, now, pause)?;
    let mut store = store.lock();
    if store.generation(tf) != generation {
        return Ok(());
    }
    let step = tf_seconds(tf);
    let disconnected_gap = match (store.bars(tf).last(), rows.first()) {
        (Some(old_last), Some(new_first)) => new_first.time > old_last.time + 3 * step,
        _ => false,
    };
    if rows.len() > INITIAL_BARS || disconnected_gap {
        store.replace(tf, db.get_candles(tf, None, None, INITIAL_BARS));
    } else {
        store.merge_newer(tf, &rows);
        store.mark_synced(tf);
    }
    Ok(())
}

/// Missing time any symbol's daily break explains (gold's is about an hour).
const DAILY_BREAK_SECS: i64 = 90 * 60;
const WEEK_SECS: i64 = 7 * 86_400;
/// 1970-01-05 00:00 UTC, a Monday.
const A_MONDAY: i64 = 4 * 86_400;
/// The weekend closure starts by Friday 18:00 UTC (seconds after Monday 00:00) and is over by
/// Monday 02:00 UTC, 56 hours later: wide enough for every broker's session times in both DST
/// seasons.
const WEEKEND_FROM: i64 = 4 * 86_400 + 18 * 3600;
const WEEKEND_CLOSURE_SECS: i64 = 56 * 3600;
/// `meta` key: "1" if the candle symbol trades at weekends, "0" if not (`learn_weekend_trading`).
const WEEKEND_TRADING_KEY: &str = "candles.trades_weekends";

/// Whether no bars between bar opens `prev` and `next` (bars of `step` seconds) is what a
/// closure explains: the daily break, and for a symbol that does not trade at weekends, the
/// weekend. Anything else (an absence of an older Aurum, a holiday, an outage) is a hole, and
/// `fill_gaps` asks the bridge for it once.
pub fn closure_explains(prev: i64, next: i64, step: i64, trades_weekends: bool) -> bool {
    let (from, to) = (prev + step, next);
    if to - from <= DAILY_BREAK_SECS {
        return true;
    }
    if trades_weekends {
        return false;
    }
    let weekend_start = from - (from - A_MONDAY - WEEKEND_FROM).rem_euclid(WEEK_SECS);
    to <= weekend_start + WEEKEND_CLOSURE_SECS
}

/// Whether the candle symbol trades at weekends, as `learn_weekend_trading` found; true until
/// it has (a weekend without bars then counts as a hole: asked for, never missed).
fn trades_weekends(db: &Database) -> bool {
    db.get_meta(WEEKEND_TRADING_KEY).as_deref() != Some("0")
}

/// Finds out once per symbol whether it trades at weekends (the default symbol, XAUUSD247, is
/// a 24/7 CFD; most brokers' gold closes): any H1 bar on the last whole Saturday (UTC) before
/// `now`. Kept in `candles.trades_weekends`, which a symbol change clears.
pub fn learn_weekend_trading(db: &Database, source: &dyn RatesSource, now: i64) -> Result<bool, String> {
    if let Some(known) = db.get_meta(WEEKEND_TRADING_KEY) {
        return Ok(known == "1");
    }
    let symbol = db.candle_symbol().ok_or("no candle symbol")?;
    let today = now.div_euclid(86_400);
    let mut saturday = today - (today - 2).rem_euclid(7); // 1970-01-03 was a Saturday
    if (saturday + 1) * 86_400 > now {
        saturday -= 7;
    }
    let rates = source.rates_range("H1", saturday * 86_400, (saturday + 1) * 86_400 - 1)?;
    if rates.symbol != symbol {
        return Err(format!("weekend trading of {} is not {symbol}'s", rates.symbol));
    }
    let trades = !rates.rows.is_empty();
    db.set_candle_meta(&symbol, WEEKEND_TRADING_KEY, if trades { "1" } else { "0" })?;
    Ok(trades)
}

fn gaps_meta_key(tf: &str) -> String {
    format!("candles.gaps_checked.{tf}")
}

/// Fills the holes in SQLite's `tf` that no closure explains (`closure_explains`) from the
/// bridge, a chunk at a time with `pause` between bridge calls; bars that fall inside `store`'s
/// loaded run join it (unless the run was replaced meanwhile). Each hole is asked for once:
/// `candles.gaps_checked.<tf>` keeps how far the check got, so a hole the broker has no bars
/// for either (a holiday, an outage) is not asked again, and a later run checks only newer
/// bars. Returns the bars saved; an error stops it, to resume at the same hole later.
pub fn fill_gaps(store: &Mutex<CandleStore>, db: &Database, source: &dyn RatesSource, tf: &str, pause: &dyn Fn()) -> Result<usize, String> {
    let symbol = db.candle_symbol().ok_or("no candle symbol")?;
    let step = tf_seconds(tf);
    let weekends = trades_weekends(db);
    let key = gaps_meta_key(tf);
    let checked = db.get_meta(&key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(i64::MIN);
    let times = db.candle_times(tf, checked);
    let mut saved = 0;
    let mut after_bridge = false;
    for pair in times.windows(2) {
        let (prev, next) = (pair[0], pair[1]);
        if closure_explains(prev, next, step, weekends) {
            continue;
        }
        let generation = store.lock().generation(tf);
        for (from, to) in chunks(prev + step, next - 1, step) {
            if after_bridge {
                pause();
            }
            after_bridge = true;
            let rates = source.rates_range(tf, from, to)?;
            saved += db.upsert_candles(&rates.symbol, tf, &rates.rows)?;
            store.lock().merge_within(tf, generation, &rates.rows);
        }
        db.set_candle_meta(&symbol, &key, &next.to_string())?;
    }
    if let Some(last) = times.last() {
        db.set_candle_meta(&symbol, &key, &last.to_string())?;
    }
    Ok(saved)
}

fn backfill_meta_key(tf: &str) -> String {
    format!("candles.backfill_reached.{tf}")
}

/// Fills SQLite's `tf` back to `BACKFILL_DAYS` before `now`, one window at a time
/// (`window_before`, with `pause` between bridge calls so ticks and orders get the bridge).
/// Stops for good where the broker's history ends (`EmptyRun`) and remembers how far it got,
/// so a later run does not ask again. Returns the number of bars found; an error stops it, to
/// resume on a later run.
pub fn backfill(db: &Database, source: &dyn RatesSource, tf: &str, now: i64, pause: &dyn Fn()) -> Result<usize, String> {
    let symbol = db.candle_symbol().ok_or("no candle symbol")?;
    let floor = now - BACKFILL_DAYS * 86_400;
    let key = backfill_meta_key(tf);
    let mut reached = db.get_meta(&key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(i64::MAX);
    let mut empty = EmptyRun::default();
    let mut found = 0;
    let mut after_bridge = false;
    loop {
        let end = db.first_candle_time(tf).unwrap_or(now).min(reached) - 1;
        if end < floor {
            break;
        }
        if after_bridge {
            pause();
        }
        let w = window_before(db, source, tf, end, end + 1, floor);
        match w.origin {
            Origin::BridgeFailed(e) => return Err(e),
            Origin::Sqlite => after_bridge = false,
            Origin::Bridge => after_bridge = true,
        }
        found += w.rows.len();
        reached = w.start;
        db.set_candle_meta(&symbol, &key, &reached.to_string())?;
        if empty.ends_history(w.start, end, &w.rows) {
            db.set_candle_meta(&symbol, &key, &floor.to_string())?;
            break;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const NOW: i64 = 1_796_800_000; // 2026-12-09 07:06 UTC
    const SYMBOL: &str = "XAUUSD247";

    fn bar(time: i64, close: f64) -> Candle {
        Candle { time, open: close, high: close + 1.0, low: close - 1.0, close, tick_volume: 10, spread: 14 }
    }

    fn bars(from: i64, n: i64, step: i64) -> Vec<Candle> {
        (0..n).map(|i| bar(from + i * step, 100.0 + i as f64)).collect()
    }

    fn times(v: &[Candle]) -> Vec<i64> {
        v.iter().map(|c| c.time).collect()
    }

    fn memory_db() -> Database {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        db.use_candle_symbol(SYMBOL);
        db
    }

    /// A broker whose `tf` history starts at `history_from` and runs every `step` up to `NOW`,
    /// except where it was `closed` (half-open spans without bars). Like the bridge, it refuses
    /// a window wider than 5,000 bars.
    struct FakeBroker<'a> {
        history_from: i64,
        step: i64,
        fail: bool,
        closed: Vec<(i64, i64)>,
        /// The symbol it says it served.
        symbol: &'static str,
        /// Runs inside every call, before the bars are returned.
        during_call: Option<Box<dyn Fn() + 'a>>,
        calls: RefCell<Vec<(String, i64, i64)>>,
    }

    impl FakeBroker<'_> {
        fn new(history_from: i64, step: i64) -> Self {
            Self {
                history_from,
                step,
                fail: false,
                closed: Vec::new(),
                symbol: SYMBOL,
                during_call: None,
                calls: RefCell::default(),
            }
        }

        /// The most bars any one call spanned.
        fn widest_call(&self) -> i64 {
            self.calls.borrow().iter().map(|(_, from, to)| (to - from) / self.step + 1).max().unwrap_or(0)
        }
    }

    impl RatesSource for FakeBroker<'_> {
        fn rates_range(&self, tf: &str, from: i64, to: i64) -> Result<Rates, String> {
            self.calls.borrow_mut().push((tf.to_string(), from, to));
            if let Some(f) = &self.during_call {
                f();
            }
            if self.fail {
                return Err("bridge down".into());
            }
            if (to - from) / self.step + 1 > 5000 {
                return Err("rates window too wide".into());
            }
            let first = from.max(self.history_from).div_euclid(self.step) * self.step;
            let first = if first < from.max(self.history_from) { first + self.step } else { first };
            let last = to.min(NOW);
            let rows = (0..)
                .map(|i| first + i * self.step)
                .take_while(|t| *t <= last)
                .filter(|t| !self.closed.iter().any(|(a, b)| (*a..*b).contains(t)))
                .map(|t| bar(t, 3000.0 + (t % 97) as f64))
                .collect();
            Ok(Rates { symbol: self.symbol.into(), rows })
        }
    }

    #[test]
    fn merge_keeps_time_order_and_incoming_bars_win() {
        let base = vec![bar(60, 1.0), bar(120, 2.0), bar(240, 4.0)];
        let incoming = vec![bar(300, 5.0), bar(120, 20.0), bar(0, 0.0), bar(180, 3.0), bar(180, 3.0)];
        let out = merge(&base, &incoming);
        assert_eq!(times(&out), [0, 60, 120, 180, 240, 300]);
        assert_eq!(out[2].close, 20.0, "the incoming bar replaces the stored one");
        assert_eq!(merge(&[], &[]).len(), 0);
        assert_eq!(times(&merge(&base, &[])), [60, 120, 240]);
    }

    #[test]
    fn a_tick_updates_the_forming_bar_or_opens_the_next_at_the_previous_close() {
        let series = vec![bar(0, 100.0), bar(60, 101.0)]; // last: o 101 h 102 l 100 c 101
        // Inside the newest bar: high/low/close follow the bid.
        let Some(LiveBar::Update(b)) = live_bar(&series, 60, 90, 103.5) else { panic!() };
        assert_eq!((b.time, b.open, b.high, b.low, b.close), (60, 101.0, 103.5, 100.0, 103.5));
        // The next minute: a new bar opening at the previous close.
        let Some(LiveBar::Append(b)) = live_bar(&series, 60, 125, 100.5) else { panic!() };
        assert_eq!((b.time, b.open, b.high, b.low, b.close), (120, 101.0, 101.0, 100.5, 100.5));
        // Two minutes skipped: no empty bars in between.
        let Some(LiveBar::Append(b)) = live_bar(&series, 60, 250, 101.0) else { panic!() };
        assert_eq!(b.time, 240);
        // Daily bars that open at 22:00 UTC keep that alignment.
        let daily = vec![bar(22 * 3600, 100.0)];
        let Some(LiveBar::Append(b)) = live_bar(&daily, 86_400, 22 * 3600 + 86_400 + 5, 99.0) else { panic!() };
        assert_eq!(b.time, 22 * 3600 + 86_400);
        // A stale tick, or no bars: nothing.
        assert_eq!(live_bar(&series, 60, 30, 99.0), None);
        assert_eq!(live_bar(&[], 60, 30, 99.0), None);
    }

    #[test]
    fn cold_loaded_series_stays_unsynced_until_live_sync_succeeds() {
        let db = memory_db();
        db.upsert_candles(SYMBOL, "M1", &bars(NOW - 300 * 60, 100, 60)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        assert!(!store.lock().is_synced("M1"), "SQLite cold load must start unsynced");
        assert!(!store.lock().view().synced);
        let broker = FakeBroker::new(NOW - 400 * 60, 60);
        sync(&store, &db, &broker, "M1", NOW, &|| {}).unwrap();
        assert!(store.lock().is_synced("M1"), "live sync must mark timeframe synced");
        assert!(store.lock().view().synced);
        store.lock().reload(&db);
        assert!(!store.lock().is_synced("M1"), "symbol reload must reset synced to false");
    }

    #[test]
    fn a_reply_to_a_request_made_before_a_reload_is_dropped() {
        let db = memory_db();
        db.upsert_candles(SYMBOL, "M1", &bars(NOW - 5000 * 60, 5000, 60)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let req = CandleRequest::Older { tf: "M1".into(), generation };
        // The run is replaced before the request is served (e.g. the symbol changed).
        store.lock().reload(&db);
        assert_ne!(store.lock().generation("M1"), generation);
        let broker = FakeBroker::new(0, 60);
        assert!(!serve(&store, &db, &broker, &req, &|| {}));
        assert_eq!(store.lock().bars("M1").len(), INITIAL_BARS, "nothing merged");
        // The extend step on its own drops a stale reply too.
        let loaded = Loaded { rows: bars(0, 3, 60), covered_from: 0, exhausted: false };
        assert!(!store.lock().extend_older("M1", generation, loaded));
    }

    #[test]
    fn load_older_reads_sqlite_first_then_the_bridge() {
        let db = memory_db();
        // SQLite holds 5,500 bars; the store loads the newest 3,000.
        let start = NOW / 60 * 60 - 5499 * 60;
        db.upsert_candles(SYMBOL, "M1", &bars(start, 5500, 60)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let broker = FakeBroker::new(0, 60);
        let req = CandleRequest::Older { tf: "M1".into(), generation };
        // The 2,000-bar window below the run is all in SQLite: no bridge call.
        assert!(serve(&store, &db, &broker, &req, &|| {}));
        assert!(broker.calls.borrow().is_empty());
        assert_eq!(store.lock().bars("M1").len(), 5000);
        // The next window holds only SQLite's last 500 bars, so the bridge fills it.
        assert!(serve(&store, &db, &broker, &req, &|| {}));
        assert_eq!(broker.calls.borrow().clone(), [("M1".to_string(), start - 1500 * 60, start + 500 * 60 - 1)]);
        let got = store.lock().bars("M1");
        assert_eq!(got.len(), 7000);
        assert!(got.windows(2).all(|w| w[1].time - w[0].time == 60), "contiguous, oldest first");
        assert_eq!(got.last().unwrap().time, start + 5499 * 60);
    }

    #[test]
    fn range_bookkeeping_tracks_what_is_covered_and_when_history_ends() {
        let db = memory_db();
        let start = NOW / 60 * 60 - 2999 * 60;
        db.upsert_candles(SYMBOL, "M1", &bars(start, 3000, 60)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        // The broker's history begins 1000 bars before what is loaded.
        let broker = FakeBroker::new(start - 1000 * 60, 60);
        let range = |from| CandleRequest::Range { tf: "M1".into(), generation, from, to: start + 60 };
        // A range already inside the run needs nothing.
        assert_eq!(store.lock().start_of(&range(start)), None);
        assert!(!serve(&store, &db, &broker, &range(start + 600), &|| {}));
        assert!(broker.calls.borrow().is_empty());
        // A range reaching 300 bars further back loads exactly down to it, in one call.
        assert_eq!(store.lock().start_of(&range(start - 300 * 60)), Some(start));
        assert!(serve(&store, &db, &broker, &range(start - 300 * 60), &|| {}));
        assert_eq!(broker.calls.borrow().clone(), [("M1".to_string(), start - 300 * 60, start - 1)]);
        assert_eq!(store.lock().bars("M1").first().unwrap().time, start - 300 * 60);
        assert_eq!(store.lock().start_of(&range(start - 300 * 60)), None, "now covered");
        // Load older: the last 700 bars, then empty 2,000-minute windows until a week of
        // nothing (6 windows) says the broker's history ended. Older requests stop for good.
        let older = CandleRequest::Older { tf: "M1".into(), generation };
        assert!(serve(&store, &db, &broker, &older, &|| {}));
        assert_eq!(store.lock().bars("M1").first().unwrap().time, start - 1000 * 60);
        assert_eq!(broker.calls.borrow().len(), 1 + 1 + 6);
        assert!(store.lock().view().older_exhausted);
        assert_eq!(store.lock().start_of(&older), None);
        assert!(!serve(&store, &db, &broker, &older, &|| {}));
        assert_eq!(broker.calls.borrow().len(), 8);
    }

    #[test]
    fn a_bridge_error_keeps_what_sqlite_had_and_does_not_end_history() {
        let db = memory_db();
        let start = NOW / 60 * 60 - 3099 * 60;
        db.upsert_candles(SYMBOL, "M1", &bars(start, 3100, 60)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let mut broker = FakeBroker::new(0, 60);
        broker.fail = true;
        let older = CandleRequest::Older { tf: "M1".into(), generation };
        assert!(serve(&store, &db, &broker, &older, &|| {}));
        assert_eq!(store.lock().bars("M1").len(), 3100);
        assert!(!store.lock().view().older_exhausted);
        assert_eq!(store.lock().start_of(&older), Some(start), "a later request tries again");
    }

    #[test]
    fn the_view_carries_the_active_timeframe_and_m15_without_copying() {
        let mut store = CandleStore::default();
        store.replace("M1", bars(0, 5, 60));
        store.replace("M15", bars(0, 3, 900));
        store.replace("H1", bars(0, 2, 3600));
        store.select("H1");
        let v = store.view();
        assert_eq!((v.tf.as_str(), v.bars.len(), v.m15.len()), ("H1", 2, 3));
        assert!(Arc::ptr_eq(&v.bars, &store.bars("H1")));
        // The live sync merges at the newest end without a new generation.
        let g = store.generation("H1");
        store.merge_newer("H1", &[bar(3600, 7.0), bar(7200, 8.0)]);
        assert_eq!((store.generation("H1"), store.bars("H1").len()), (g, 3));
    }

    #[test]
    fn catch_up_fills_from_the_newest_saved_bar_to_now_in_chunks() {
        let db = memory_db();
        let step = 60;
        let last = NOW / step * step - 15_000 * step; // ~10 days behind
        db.upsert_candles(SYMBOL, "M1", &bars(last - 99 * step, 100, step)).unwrap();
        let broker = FakeBroker::new(0, step);
        let pauses = std::cell::Cell::new(0);
        let fetched = catch_up(&db, &broker, "M1", NOW, &|| pauses.set(pauses.get() + 1)).unwrap();
        let calls = broker.calls.borrow().clone();
        // From 3 bars before the last saved one to one bar past now: 15,005 bar slots.
        assert_eq!(calls.len(), 8, "15,005 slots in windows of 2,000: {calls:?}");
        assert_eq!(pauses.get(), 7, "a pause between chunks");
        assert_eq!(broker.widest_call(), CHUNK_BARS);
        assert_eq!(calls[0].1, last - 3 * step, "refreshes the last saved bars");
        assert_eq!(calls[7].2, NOW + step);
        assert_eq!(fetched.len(), 15_004);
        let all = db.candles_before("M1", NOW + step, None, 20_000);
        assert!(all.windows(2).all(|w| w[1].time - w[0].time == step), "no gap left");
        assert_eq!(all.last().unwrap().time, NOW / step * step);
    }

    #[test]
    fn backfill_walks_back_two_years_once_and_stops_where_the_broker_ends() {
        let step = 3600;
        let newest = NOW / step * step;
        // Full history: from the newest saved bar back to 730 days in 2,000-bar windows
        // (63,039,200 s = 8.76 windows of 7,200,000 s).
        let db = memory_db();
        db.upsert_candles(SYMBOL, "H1", &bars(newest - 9 * step, 10, step)).unwrap();
        let broker = FakeBroker::new(0, step);
        let pauses = std::cell::Cell::new(0);
        backfill(&db, &broker, "H1", NOW, &|| pauses.set(pauses.get() + 1)).unwrap();
        let floor = NOW - BACKFILL_DAYS * 86_400;
        let calls = broker.calls.borrow().clone();
        assert_eq!(calls.len(), 9, "{calls:?}");
        assert_eq!(calls[0].2, newest - 9 * step - 1);
        assert_eq!(calls[0].1, calls[0].2 - 2_000 * step + 1);
        assert_eq!(calls[8].1, floor);
        assert!(db.first_candle_time("H1").unwrap() - floor < step);
        assert_eq!(pauses.get(), 8, "a pause between chunks");
        // A second start asks for nothing.
        backfill(&db, &broker, "H1", NOW, &|| {}).unwrap();
        assert_eq!(broker.calls.borrow().len(), 9);

        // A broker with only 100 days of history: one full window (83 days), one reaching its
        // start, one empty (83 days, more than a week): history ends, and later runs do not ask.
        let db = memory_db();
        db.upsert_candles(SYMBOL, "H1", &bars(newest - 9 * step, 10, step)).unwrap();
        let short = FakeBroker::new(NOW - 100 * 86_400, step);
        backfill(&db, &short, "H1", NOW, &|| {}).unwrap();
        assert_eq!(short.calls.borrow().len(), 3);
        assert!(db.first_candle_time("H1").unwrap() >= NOW - 100 * 86_400);
        backfill(&db, &short, "H1", NOW, &|| {}).unwrap();
        assert_eq!(short.calls.borrow().len(), 3, "remembered");

        // A bridge error stops without marking anything; the next start resumes.
        let db = memory_db();
        db.upsert_candles(SYMBOL, "H1", &bars(newest - 9 * step, 10, step)).unwrap();
        let mut down = FakeBroker::new(0, step);
        down.fail = true;
        assert!(backfill(&db, &down, "H1", NOW, &|| {}).is_err());
        down.fail = false;
        backfill(&db, &down, "H1", NOW, &|| {}).unwrap();
        assert!(db.first_candle_time("H1").unwrap() - floor < step);
    }

    #[test]
    fn a_year_long_range_reaches_the_bridge_in_bounded_chunks() {
        let db = memory_db();
        let step = 60;
        let start = NOW / step * step - 2999 * step;
        db.upsert_candles(SYMBOL, "M1", &bars(start, 3000, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let broker = FakeBroker::new(0, step);
        let req = CandleRequest::Range { tf: "M1".into(), generation, from: start - 365 * 86_400, to: start };
        let pauses = std::cell::Cell::new(0);
        assert!(serve(&store, &db, &broker, &req, &|| pauses.set(pauses.get() + 1)));
        assert!(broker.widest_call() <= CHUNK_BARS, "one call spanned {} bars", broker.widest_call());
        // At most RANGE_MAX_BARS per request: 10 windows, a pause between each two.
        assert_eq!(broker.calls.borrow().len(), 10);
        assert_eq!(pauses.get(), 9);
        let got = store.lock().bars("M1");
        assert!(got.len() >= INITIAL_BARS + RANGE_MAX_BARS, "{} bars", got.len());
        assert!(got.windows(2).all(|w| w[1].time - w[0].time == step), "contiguous");
    }

    #[test]
    fn a_closure_shorter_than_a_week_does_not_end_history() {
        let db = memory_db();
        let step = 60;
        let start = NOW / step * step - 2999 * step;
        db.upsert_candles(SYMBOL, "M1", &bars(start, 3000, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        // The terminal has no bars for the six days before the loaded run, then history again.
        let mut broker = FakeBroker::new(0, step);
        broker.closed.push((start - 6 * 86_400, start));
        let older = CandleRequest::Older { tf: "M1".into(), generation };
        assert!(serve(&store, &db, &broker, &older, &|| {}));
        assert!(!store.lock().view().older_exhausted, "an empty window inside a closure is not the end");
        let got = store.lock().bars("M1");
        assert!(got.first().unwrap().time < start - 6 * 86_400, "bars from before the closure arrived");
    }

    #[test]
    fn backfill_walks_through_a_closure_shorter_than_a_week() {
        let step = 60;
        let newest = NOW / step * step;
        let db = memory_db();
        db.upsert_candles(SYMBOL, "M1", &bars(newest - 9 * step, 10, step)).unwrap();
        let mut broker = FakeBroker::new(0, step);
        broker.closed.push((newest - 9 * step - 6 * 86_400 - 23 * 3600, newest - 9 * step));
        let _ = backfill(&db, &broker, "M1", NOW, &|| {});
        assert!(
            db.first_candle_time("M1").unwrap() < newest - 7 * 86_400,
            "backfill stopped at the closure: {:?}",
            broker.calls.borrow().iter().take(3).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bars_of_another_symbol_are_never_saved_or_shown() {
        let step = 60;
        let db = memory_db();
        let newest = NOW / step * step - 10 * step;
        db.upsert_candles(SYMBOL, "M1", &bars(newest - 2999 * step, 3000, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        // The terminal serves another symbol than SQLite holds (it picked the broker's own name).
        let mut other = FakeBroker::new(0, step);
        other.symbol = "XAUUSD";
        assert!(sync(&store, &db, &other, "M1", NOW, &|| {}).is_err());
        let generation = store.lock().generation("M1");
        assert!(serve(&store, &db, &other, &CandleRequest::Older { tf: "M1".into(), generation }, &|| {}));
        assert_eq!(db.last_candle_time("M1"), Some(newest), "nothing of XAUUSD saved");
        assert_eq!(db.first_candle_time("M1"), Some(newest - 2999 * step));
        assert_eq!(store.lock().bars("M1").len(), 3000, "nothing of XAUUSD shown");
        // The symbol changes: the chart starts empty and fills with the new symbol's bars.
        assert!(db.use_candle_symbol("XAUUSD"));
        store.lock().reload(&db);
        assert!(store.lock().bars("M1").is_empty());
        sync(&store, &db, &other, "M1", NOW, &|| {}).unwrap();
        assert_eq!(store.lock().bars("M1").last().unwrap().time, NOW / step * step);
    }

    #[test]
    fn a_sync_whose_run_was_replaced_meanwhile_drops_its_bars() {
        let step = 60;
        let db = memory_db();
        let newest = NOW / step * step - 10 * step;
        db.upsert_candles(SYMBOL, "M1", &bars(newest - 99 * step, 100, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let mut broker = FakeBroker::new(0, step);
        // The run is replaced while the bridge answers (a reload, as a symbol change does).
        broker.during_call = Some(Box::new(|| store.lock().replace("M1", bars(0, 3, step))));
        sync(&store, &db, &broker, "M1", NOW, &|| {}).unwrap();
        assert_eq!(times(&store.lock().bars("M1")), [0, 60, 120], "the fetched bars were dropped");
        assert_eq!(db.last_candle_time("M1"), Some(NOW / step * step), "but saved");
    }

    /// 2026-12-04 00:00 UTC, a Friday (the last one before `NOW`).
    const FRIDAY: i64 = 1_796_342_400;
    const H: i64 = 3600;
    const D: i64 = 86_400;

    /// Closed from Friday 21:00 to Sunday 22:00 UTC, every week around `from..to`.
    fn weekend_closures(from: i64, to: i64) -> Vec<(i64, i64)> {
        let mut friday = FRIDAY - ((FRIDAY - from).div_euclid(7 * D) + 1) * 7 * D;
        let mut out = Vec::new();
        while friday < to {
            out.push((friday + 21 * H, friday + 2 * D + 22 * H));
            friday += 7 * D;
        }
        out
    }

    /// Every bar of `step` in `from..=to` outside `closed`.
    fn open_bars(closed: &[(i64, i64)], from: i64, to: i64, step: i64) -> Vec<Candle> {
        (0..)
            .map(|i| from + i * step)
            .take_while(|t| *t <= to)
            .filter(|t| !closed.iter().any(|(a, b)| (*a..*b).contains(t)))
            .map(|t| bar(t, 3000.0 + (t % 97) as f64))
            .collect()
    }

    #[test]
    fn a_closure_explains_the_daily_break_and_for_weekday_symbols_the_weekend() {
        assert_eq!((FRIDAY / D + 4) % 7, 5, "FRIDAY is a Friday");
        let m1 = 60;
        // (previous bar, next bar) around a missing span `from..to`.
        let around = |from: i64, to: i64, step: i64| (from - step, to);
        let tuesday = FRIDAY - 3 * D;
        for weekends in [true, false] {
            // The daily break (an hour) is explained for every symbol; three hours are not.
            let (p, n) = around(tuesday + 21 * H, tuesday + 22 * H, m1);
            assert!(closure_explains(p, n, m1, weekends));
            let (p, n) = around(tuesday + 9 * H, tuesday + 12 * H, m1);
            assert!(!closure_explains(p, n, m1, weekends));
        }
        // The weekend, Friday 21:00 to Sunday 22:00 UTC.
        let (p, n) = around(FRIDAY + 21 * H, FRIDAY + 2 * D + 22 * H, m1);
        assert!(closure_explains(p, n, m1, false));
        assert!(!closure_explains(p, n, m1, true), "a 24/7 symbol has weekend bars");
        // A weekend running into a Monday holiday is a hole.
        let (p, n) = around(FRIDAY + 21 * H, FRIDAY + 3 * D + 22 * H, m1);
        assert!(!closure_explains(p, n, m1, false));
        // Daily bars opening at UTC midnight (Friday, then Monday) and at the broker's midnight,
        // 22:00 UTC (Thursday, then Sunday).
        assert!(closure_explains(FRIDAY, FRIDAY + 3 * D, D, false));
        assert!(closure_explains(FRIDAY - 2 * H, FRIDAY + 2 * D + 22 * H, D, false));
        assert!(!closure_explains(FRIDAY, FRIDAY + 3 * D, D, true));
        // A missing weekday bar is a hole.
        assert!(!closure_explains(FRIDAY - 3 * D, FRIDAY - D, D, false));
    }

    #[test]
    fn weekend_trading_is_learned_once_per_symbol() {
        let db = memory_db();
        let mut weekday = FakeBroker::new(0, H);
        weekday.closed = weekend_closures(NOW - 30 * D, NOW);
        assert_eq!(learn_weekend_trading(&db, &weekday, NOW), Ok(false));
        // One call: the H1 bars of the last whole Saturday before now.
        assert_eq!(weekday.calls.borrow().clone(), [("H1".to_string(), FRIDAY + D, FRIDAY + 2 * D - 1)]);
        assert_eq!(learn_weekend_trading(&db, &FakeBroker::new(0, H), NOW), Ok(false), "remembered");
        // A new symbol is asked again.
        db.use_candle_symbol("XAUUSD");
        let mut all_week = FakeBroker::new(0, H);
        all_week.symbol = "XAUUSD";
        assert_eq!(learn_weekend_trading(&db, &all_week, NOW), Ok(true));
        // An answer about another symbol is not taken.
        db.use_candle_symbol("GOLD");
        assert!(learn_weekend_trading(&db, &all_week, NOW).is_err());
        assert!(learn_weekend_trading(&db, &FakeBroker { fail: true, ..FakeBroker::new(0, H) }, NOW).is_err());
    }

    #[test]
    fn holes_no_closure_explains_are_filled_once_from_the_bridge() {
        let step = 60;
        let db = memory_db();
        db.set_meta("candles.trades_weekends", "0");
        let from = FRIDAY - 14 * D;
        let newest = NOW / step * step;
        // The broker closes at weekends and was also closed for twelve hours on a Tuesday.
        let holiday = (FRIDAY - 10 * D, FRIDAY - 10 * D + 12 * H);
        let mut broker = FakeBroker::new(0, step);
        broker.closed = weekend_closures(from, NOW);
        broker.closed.push(holiday);
        // What an older Aurum saved: the broker's bars, less two days it was not running and
        // three hours yesterday.
        let away = (FRIDAY - 3 * D, FRIDAY - D);
        let yesterday = (NOW - D, NOW - D + 3 * H);
        let mut saved_closed = broker.closed.clone();
        saved_closed.extend([away, yesterday]);
        db.upsert_candles(SYMBOL, "M1", &open_bars(&saved_closed, from, newest, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        assert!(store.lock().bars("M1").first().unwrap().time < yesterday.0, "yesterday's hole is in the loaded run");
        let pauses = std::cell::Cell::new(0);
        let saved = fill_gaps(&store, &db, &broker, "M1", &|| pauses.set(pauses.get() + 1)).unwrap();
        // The holiday (asked, nothing there), two days (2,880 bars: two chunks), three hours.
        let calls = broker.calls.borrow().clone();
        assert_eq!(calls.len(), 4, "{calls:?}");
        assert_eq!(pauses.get(), 3);
        assert_eq!(calls[0], ("M1".to_string(), holiday.0, holiday.1 - 1));
        assert_eq!(saved, 2880 + 180);
        assert!(broker.widest_call() <= CHUNK_BARS);
        let expected = open_bars(&broker.closed, from, newest, step);
        let all = db.candles_before("M1", newest + 1, Some(from), 100_000);
        assert_eq!(times(&all), times(&expected), "SQLite now holds every bar the broker has");
        // The loaded run got yesterday's three hours too.
        let run = store.lock().bars("M1");
        assert!(run.windows(2).all(|w| closure_explains(w[0].time, w[1].time, step, false)));
        // Nothing is asked twice, the holiday included.
        fill_gaps(&store, &db, &broker, "M1", &|| {}).unwrap();
        assert_eq!(broker.calls.borrow().len(), 4);
    }

    #[test]
    fn a_24_7_symbol_gets_its_missing_weekends_filled() {
        let step = 60;
        let db = memory_db(); // weekend trading not learned yet: weekends are not explained
        let broker = FakeBroker::new(0, step);
        let weekend = (FRIDAY + 21 * H, FRIDAY + 2 * D + 22 * H);
        let from = FRIDAY - 2 * D;
        let newest = NOW / step * step;
        db.upsert_candles(SYMBOL, "M1", &open_bars(&[weekend], from, newest, step)).unwrap();
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        fill_gaps(&store, &db, &broker, "M1", &|| {}).unwrap();
        let all = db.candles_before("M1", newest + 1, Some(from), 100_000);
        assert_eq!(all.len() as i64, (newest - from) / step + 1, "no bar missing");
    }

    #[test]
    fn load_older_does_not_serve_sqlite_rows_with_a_hole() {
        let db = memory_db();
        db.set_meta("candles.trades_weekends", "1");
        // SQLite holds 5,500 bars less a 200-bar hole in the window just below the loaded run.
        let start = NOW / 60 * 60 - 5499 * 60;
        let hole = (start + 1000 * 60, start + 1200 * 60);
        db.upsert_candles(SYMBOL, "M1", &open_bars(&[hole], start, start + 5499 * 60, 60)).unwrap();
        // With the bridge down, only what joins the run without a hole is shown.
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let req = CandleRequest::Older { tf: "M1".into(), generation };
        let down = FakeBroker { fail: true, ..FakeBroker::new(0, 60) };
        assert!(serve(&store, &db, &down, &req, &|| {}));
        assert_eq!(store.lock().bars("M1").first().unwrap().time, hole.1);
        // With the bridge up, the window comes from the broker: no hole.
        let store = Mutex::new(CandleStore::load(&db, &["M1"]));
        let generation = store.lock().generation("M1");
        let req = CandleRequest::Older { tf: "M1".into(), generation };
        let broker = FakeBroker::new(0, 60);
        assert!(serve(&store, &db, &broker, &req, &|| {}));
        assert_eq!(broker.calls.borrow().len(), 1);
        let got = store.lock().bars("M1");
        assert_eq!(got.len(), 5000);
        assert!(got.windows(2).all(|w| w[1].time - w[0].time == 60), "contiguous");
    }
}

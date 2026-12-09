use crate::reactions::Reaction;
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candle {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub tick_volume: i64,
    pub spread: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub value_id: i64,
    pub event_id: i64,
    pub time_utc: i64,
    pub country: String,
    pub currency: String,
    pub name: String,
    pub importance: i32,
    pub unit: String,
    pub multiplier: i32,
    pub actual: Option<f64>,
    pub forecast: Option<f64>,
    pub previous: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Headline {
    pub url: String,
    pub time_utc: i64,
    pub source: String,
    pub title: String,
    pub domain: String,
    pub tone: f64,
}

pub struct Database {
    conn: Mutex<Connection>,
}

/// The `meta` key holding the symbol SQLite's candles belong to. Every candle bookkeeping key
/// starts with `candles.`, so a symbol change can clear them with the candles.
const CANDLE_SYMBOL_KEY: &str = "candles.symbol";
/// `candles.written.<tf>`: the spans of bars saved since a reader last took them, with a count of
/// writes (`written_spans`, `parse_written`).
const WRITTEN_PREFIX: &str = "candles.written.";
/// Written spans closer than this are kept as one, so a run of syncs or backfill chunks stays a
/// single span and the record stays a few entries long.
const WRITTEN_JOIN_SECS: i64 = 86_400;

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;

CREATE TABLE IF NOT EXISTS candles (
    tf TEXT NOT NULL,
    time_utc INTEGER NOT NULL,
    o REAL NOT NULL,
    h REAL NOT NULL,
    l REAL NOT NULL,
    c REAL NOT NULL,
    tick_volume INTEGER NOT NULL DEFAULT 0,
    spread INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (tf, time_utc)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS calendar_events (
    value_id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL,
    time_utc INTEGER NOT NULL,
    country TEXT NOT NULL DEFAULT '',
    currency TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    importance INTEGER NOT NULL DEFAULT 0,
    unit TEXT NOT NULL DEFAULT '',
    multiplier INTEGER NOT NULL DEFAULT 0,
    actual REAL,
    forecast REAL,
    previous REAL
);
CREATE INDEX IF NOT EXISTS ix_cal_time ON calendar_events(time_utc);
CREATE INDEX IF NOT EXISTS ix_cal_event ON calendar_events(event_id, time_utc);

CREATE TABLE IF NOT EXISTS headlines (
    url TEXT PRIMARY KEY,
    time_utc INTEGER NOT NULL,
    source TEXT NOT NULL,
    title TEXT NOT NULL,
    domain TEXT NOT NULL DEFAULT '',
    tone REAL NOT NULL DEFAULT 0.0
);
CREATE INDEX IF NOT EXISTS ix_head_time ON headlines(time_utc);

CREATE TABLE IF NOT EXISTS discipline_days (
    day_key TEXT PRIMARY KEY,
    peak_pnl REAL NOT NULL DEFAULT 0.0,
    locked INTEGER NOT NULL DEFAULT 0,
    lock_reason TEXT,
    locked_at_utc INTEGER,
    override_count INTEGER NOT NULL DEFAULT 0,
    cooldown_until_utc INTEGER NOT NULL DEFAULT 0,
    cooldown_reason TEXT,
    last_seen_loss_utc INTEGER NOT NULL DEFAULT 0,
    effective_rules_json TEXT
);

-- How gold moved after each past release (src/reactions.rs).
CREATE TABLE IF NOT EXISTS event_reactions (
    value_id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL,
    time_utc INTEGER NOT NULL,
    surprise REAL,
    surprise_z REAL,
    base_price REAL NOT NULL,
    ret_5m REAL,
    ret_15m REAL,
    ret_1h REAL,
    ret_4h REAL,
    range_1h REAL
);
CREATE INDEX IF NOT EXISTS ix_react_event ON event_reactions(event_id);

CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path).map_err(|e| format!("DB open failed: {e}"))?;
        conn.busy_timeout(std::time::Duration::from_secs(15))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("Schema init failed: {e}"))?;
        // Safe migration for pre-existing databases lacking effective_rules_json
        let _ = conn.execute("ALTER TABLE discipline_days ADD COLUMN effective_rules_json TEXT", []);
        let _ = conn.execute("ALTER TABLE discipline_days ADD COLUMN day_start_utc INTEGER", []);
        let _ = conn.execute("ALTER TABLE discipline_days ADD COLUMN day_end_utc INTEGER", []);
        let db = Self {
            conn: Mutex::new(conn),
        };
        Ok(db)
    }

    /// One-time read-only seed from legacy `Documents/gold-mcp/data/gold.db` when Aurum's DB is empty,
    /// so first launch immediately displays charts, Setup Radar, calendar events, and swing outlooks.
    pub fn seed_from_legacy_db_if_empty(&self) -> bool {
        let Some(home) = dirs::home_dir() else {
            return false;
        };
        let candidates = [
            home.join("Documents").join("gold-mcp").join("data").join("gold.db"),
            home.join("Projects").join("gold-mcp").join("data").join("gold.db"),
        ];
        let Some(src) = candidates.into_iter().find(|p| p.exists()) else {
            return false;
        };
        self.seed_from(&src, chrono::Utc::now().timestamp())
    }

    /// The seed itself, from the legacy database at `src`, if this one never held candles (none
    /// saved and no candle symbol recorded: a symbol change also empties it, and the legacy
    /// bars may be another symbol's): every candle of the last `BACKFILL_DAYS` (the depth the
    /// candle backfill keeps, so the bridge has little left to fetch), the whole calendar and
    /// the latest 300 headlines.
    fn seed_from(&self, src: &Path, now: i64) -> bool {
        let count: i64 = {
            let conn = self.conn.lock();
            conn.query_row("SELECT COUNT(*) FROM candles", [], |r| r.get(0))
                .unwrap_or(0)
        };
        if count > 0 || self.candle_symbol().is_some() {
            return false;
        }
        let Some(src_str) = src.to_str() else {
            return false;
        };
        let conn = self.conn.lock();
        if conn
            .execute("ATTACH DATABASE ?1 AS legacy", [src_str])
            .is_err()
        {
            return false;
        }
        let cutoff = now - crate::candles::BACKFILL_DAYS * 86_400;
        let res = conn.execute_batch(&format!(
            "BEGIN;
             INSERT OR IGNORE INTO candles(tf, time_utc, o, h, l, c, tick_volume, spread)
             SELECT tf, time_utc, o, h, l, c, COALESCE(tick_volume, 0), COALESCE(spread, 0)
             FROM legacy.candles WHERE time_utc >= {cutoff};

             INSERT OR IGNORE INTO calendar_events(
                 value_id, event_id, time_utc, country, currency, name,
                 importance, unit, multiplier, actual, forecast, previous
             )
             SELECT value_id, event_id, time_utc, COALESCE(country, ''), COALESCE(currency, ''),
                    name, COALESCE(importance, 0), COALESCE(unit, ''), COALESCE(multiplier, 0),
                    actual, forecast, previous
             FROM legacy.calendar_events;

             INSERT OR IGNORE INTO headlines(url, time_utc, source, title, domain, tone)
             SELECT url, time_utc, COALESCE(source, ''), title, COALESCE(domain, ''), COALESCE(tone, 0.0)
             FROM legacy.headlines
             ORDER BY time_utc DESC
             LIMIT 300;
             COMMIT;"
        ));
        let _ = conn.execute("DETACH DATABASE legacy", []);
        res.is_ok()
    }

    pub fn get_meta(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock();
        conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_meta(&self, key: &str, value: &str) {
        let conn = self.conn.lock();
        let _ = conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        );
    }

    /// The symbol SQLite's candles belong to (`None` before the first `use_candle_symbol`).
    pub fn candle_symbol(&self) -> Option<String> {
        self.get_meta(CANDLE_SYMBOL_KEY)
    }

    /// Makes `symbol` the one SQLite's candles belong to; true if that emptied the store. A
    /// database that never recorded a symbol keeps its candles (they were saved for the symbol
    /// Aurum was configured with). A different symbol deletes every candle and every
    /// `candles.*` meta key (backfill and gap bookkeeping), in one transaction.
    pub fn use_candle_symbol(&self, symbol: &str) -> bool {
        let mut conn = self.conn.lock();
        let current = candle_symbol_in(&conn);
        if current.as_deref() == Some(symbol) {
            return false;
        }
        let Ok(tx) = conn.transaction() else { return false };
        let clear = current.is_some();
        if clear {
            let _ = tx.execute("DELETE FROM candles", []);
            let _ = tx.execute("DELETE FROM meta WHERE key LIKE 'candles.%'", []);
        }
        let _ = tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)", params![CANDLE_SYMBOL_KEY, symbol]);
        tx.commit().is_ok() && clear
    }

    /// Saves (or updates) bars of `symbol`'s `tf`; returns how many. Refused, saving nothing,
    /// when SQLite's candles belong to another symbol (or to none yet), so bars of two symbols
    /// never mix, even when a symbol change races a fetch.
    pub fn upsert_candles(&self, symbol: &str, tf: &str, rows: &[Candle]) -> Result<usize, String> {
        let mut conn = self.conn.lock();
        match candle_symbol_in(&conn) {
            Some(current) if current == symbol => Ok(upsert_rows(&mut conn, tf, rows)),
            current => Err(format!("bars of {symbol} refused: the candle store holds {}", current.as_deref().unwrap_or("no symbol"))),
        }
    }

    /// Sets a `candles.*` bookkeeping key, only while the candles still belong to `symbol` (a
    /// run that started before a symbol change must not mark the new symbol's history).
    pub fn set_candle_meta(&self, symbol: &str, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock();
        if candle_symbol_in(&conn).as_deref() != Some(symbol) {
            return Err(format!("{key} not set: the candle store no longer holds {symbol}"));
        }
        conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    /// Every bar time of `tf` from `from` on, oldest first.
    pub fn candle_times(&self, tf: &str, from: i64) -> Vec<i64> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare("SELECT time_utc FROM candles WHERE tf = ?1 AND time_utc >= ?2 ORDER BY time_utc") else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![tf, from], |r| r.get(0));
        rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Saves bars without the symbol check, as Aurum did before symbols were recorded.
    #[cfg(test)]
    pub(crate) fn upsert_candles_unchecked(&self, tf: &str, rows: &[Candle]) -> usize {
        upsert_rows(&mut self.conn.lock(), tf, rows)
    }

    pub fn get_candles(
        &self,
        tf: &str,
        from_utc: Option<i64>,
        to_utc: Option<i64>,
        limit: usize,
    ) -> Vec<Candle> {
        let conn = self.conn.lock();
        let limit = limit.clamp(1, 15000) as i64;
        let mut sql = String::from(
            "SELECT time_utc, o, h, l, c, tick_volume, spread FROM candles WHERE tf = ?1",
        );
        let mut vals: Vec<rusqlite::types::Value> = vec![tf.to_string().into()];
        if let Some(f) = from_utc {
            vals.push(f.into());
            sql.push_str(&format!(" AND time_utc >= ?{}", vals.len()));
        }
        if let Some(t) = to_utc {
            vals.push(t.into());
            sql.push_str(&format!(" AND time_utc <= ?{}", vals.len()));
        }
        let final_sql = if from_utc.is_none() {
            vals.push(limit.into());
            format!(
                "SELECT * FROM ({sql} ORDER BY time_utc DESC LIMIT ?{}) ORDER BY time_utc ASC",
                vals.len()
            )
        } else {
            vals.push(limit.into());
            format!("{sql} ORDER BY time_utc ASC LIMIT ?{}", vals.len())
        };

        let Ok(mut stmt) = conn.prepare(&final_sql) else {
            return Vec::new();
        };
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            vals.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
        let Ok(iter) = stmt.query_map(params_refs.as_slice(), |r| {
            Ok(Candle {
                time: r.get(0)?,
                open: r.get(1)?,
                high: r.get(2)?,
                low: r.get(3)?,
                close: r.get(4)?,
                tick_volume: r.get(5)?,
                spread: r.get(6)?,
            })
        }) else {
            return Vec::new();
        };
        iter.filter_map(Result::ok).collect()
    }

    /// The newest `limit` bars of `tf` opening before `before` (and at or after `floor`, if
    /// given), oldest first.
    pub fn candles_before(&self, tf: &str, before: i64, floor: Option<i64>, limit: usize) -> Vec<Candle> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT time_utc, o, h, l, c, tick_volume, spread FROM candles
             WHERE tf = ?1 AND time_utc < ?2 AND time_utc >= ?3
             ORDER BY time_utc DESC LIMIT ?4",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![tf, before, floor.unwrap_or(i64::MIN), limit as i64], |r| {
            Ok(Candle {
                time: r.get(0)?,
                open: r.get(1)?,
                high: r.get(2)?,
                low: r.get(3)?,
                close: r.get(4)?,
                tick_volume: r.get(5)?,
                spread: r.get(6)?,
            })
        });
        let mut out: Vec<Candle> = match rows {
            Ok(iter) => iter.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        };
        out.reverse();
        out
    }

    /// The spans of `tf` bars saved (new or changed) since `clear_written_spans` last took them,
    /// as (first, last) bar open times, with the raw record to hand back to it. Event reactions
    /// read them to re-measure every release whose bars changed (a filled hole, backfill, bars
    /// that arrived after MetaTrader 5 came back).
    pub fn written_spans(&self, tf: &str) -> (Option<String>, Vec<(i64, i64)>) {
        let raw = self.get_meta(&format!("{WRITTEN_PREFIX}{tf}"));
        let spans = raw.as_deref().map(|r| parse_written(r).1).unwrap_or_default();
        (raw, spans)
    }

    /// Forgets the spans `written_spans` returned as `raw`, unless bars were written since:
    /// then nothing is forgotten, and the next reader sees those spans again with the new ones.
    pub fn clear_written_spans(&self, tf: &str, raw: &str) {
        let conn = self.conn.lock();
        let _ = conn.execute("DELETE FROM meta WHERE key = ?1 AND value = ?2", params![format!("{WRITTEN_PREFIX}{tf}"), raw]);
    }

    pub fn first_candle_time(&self, tf: &str) -> Option<i64> {
        let conn = self.conn.lock();
        conn.query_row("SELECT MIN(time_utc) FROM candles WHERE tf = ?1", [tf], |r| r.get::<_, Option<i64>>(0))
            .ok()
            .flatten()
    }

    pub fn last_candle_time(&self, tf: &str) -> Option<i64> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT MAX(time_utc) FROM candles WHERE tf = ?1",
            [tf],
            |r| r.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten()
    }

    pub fn upsert_calendar(&self, events: &[CalendarEvent]) -> usize {
        if events.is_empty() {
            return 0;
        }
        let mut conn = self.conn.lock();
        let Ok(tx) = conn.transaction() else {
            return 0;
        };
        let mut count = 0;
        {
            let Ok(mut stmt) = tx.prepare(
                "INSERT INTO calendar_events
                 (value_id, event_id, time_utc, country, currency, name, importance, unit, multiplier, actual, forecast, previous)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                 ON CONFLICT(value_id) DO UPDATE SET
                   time_utc=excluded.time_utc, actual=excluded.actual, forecast=excluded.forecast,
                   previous=excluded.previous, importance=excluded.importance",
            ) else {
                return 0;
            };
            for e in events {
                if stmt
                    .execute(params![
                        e.value_id,
                        e.event_id,
                        e.time_utc,
                        e.country,
                        e.currency,
                        e.name,
                        e.importance,
                        e.unit,
                        e.multiplier,
                        e.actual,
                        e.forecast,
                        e.previous
                    ])
                    .is_ok()
                {
                    count += 1;
                }
            }
        }
        let _ = tx.commit();
        count
    }

    pub fn get_calendar_events(
        &self,
        from_utc: i64,
        to_utc: i64,
        min_importance: i32,
    ) -> Vec<CalendarEvent> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT value_id, event_id, time_utc, country, currency, name, importance, unit, multiplier, actual, forecast, previous
             FROM calendar_events
             WHERE time_utc BETWEEN ?1 AND ?2 AND importance >= ?3
             ORDER BY time_utc ASC",
        ) else {
            return Vec::new();
        };
        let Ok(iter) = stmt.query_map(params![from_utc, to_utc, min_importance], |r| {
            Ok(CalendarEvent {
                value_id: r.get(0)?,
                event_id: r.get(1)?,
                time_utc: r.get(2)?,
                country: r.get(3)?,
                currency: r.get(4)?,
                name: r.get(5)?,
                importance: r.get(6)?,
                unit: r.get(7)?,
                multiplier: r.get(8)?,
                actual: r.get(9)?,
                forecast: r.get(10)?,
                previous: r.get(11)?,
            })
        }) else {
            return Vec::new();
        };
        iter.filter_map(Result::ok).collect()
    }

    /// Every saved reaction.
    pub fn reactions(&self) -> Vec<Reaction> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT value_id, event_id, time_utc, surprise, surprise_z, base_price, ret_5m, ret_15m, ret_1h, ret_4h, range_1h
             FROM event_reactions ORDER BY time_utc",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| {
            Ok(Reaction {
                value_id: r.get(0)?,
                event_id: r.get(1)?,
                time_utc: r.get(2)?,
                surprise: r.get(3)?,
                surprise_z: r.get(4)?,
                base_price: r.get(5)?,
                ret_5m: r.get(6)?,
                ret_15m: r.get(7)?,
                ret_1h: r.get(8)?,
                ret_4h: r.get(9)?,
                range_1h: r.get(10)?,
            })
        });
        rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Every saved reaction with its release's forecast (the statistics split on it).
    pub fn reactions_with_forecast(&self) -> Vec<(Option<f64>, Reaction)> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT e.forecast, r.value_id, r.event_id, r.time_utc, r.surprise, r.surprise_z, r.base_price,
                    r.ret_5m, r.ret_15m, r.ret_1h, r.ret_4h, r.range_1h
             FROM event_reactions r JOIN calendar_events e ON e.value_id = r.value_id ORDER BY r.time_utc",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                Reaction {
                    value_id: r.get(1)?,
                    event_id: r.get(2)?,
                    time_utc: r.get(3)?,
                    surprise: r.get(4)?,
                    surprise_z: r.get(5)?,
                    base_price: r.get(6)?,
                    ret_5m: r.get(7)?,
                    ret_15m: r.get(8)?,
                    ret_1h: r.get(9)?,
                    ret_4h: r.get(10)?,
                    range_1h: r.get(11)?,
                },
            ))
        });
        rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Writes (or replaces) reactions in one transaction; returns how many were written.
    pub fn save_reactions(&self, rows: &[Reaction]) -> usize {
        if rows.is_empty() {
            return 0;
        }
        let mut conn = self.conn.lock();
        let Ok(tx) = conn.transaction() else {
            return 0;
        };
        let mut count = 0;
        {
            let Ok(mut stmt) = tx.prepare(
                "INSERT OR REPLACE INTO event_reactions(value_id, event_id, time_utc, surprise, surprise_z, base_price,
                 ret_5m, ret_15m, ret_1h, ret_4h, range_1h) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            ) else {
                return 0;
            };
            for r in rows {
                let done = stmt.execute(params![
                    r.value_id, r.event_id, r.time_utc, r.surprise, r.surprise_z, r.base_price,
                    r.ret_5m, r.ret_15m, r.ret_1h, r.ret_4h, r.range_1h
                ]);
                count += usize::from(done.is_ok());
            }
        }
        if tx.commit().is_err() {
            return 0;
        }
        count
    }

    pub fn get_events_by_event_id(&self, event_id: i64) -> Vec<CalendarEvent> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT value_id, event_id, time_utc, country, currency, name, importance, unit, multiplier, actual, forecast, previous
             FROM calendar_events WHERE event_id = ?1 ORDER BY time_utc ASC",
        ) else {
            return Vec::new();
        };
        let Ok(iter) = stmt.query_map([event_id], |r| {
            Ok(CalendarEvent {
                value_id: r.get(0)?,
                event_id: r.get(1)?,
                time_utc: r.get(2)?,
                country: r.get(3)?,
                currency: r.get(4)?,
                name: r.get(5)?,
                importance: r.get(6)?,
                unit: r.get(7)?,
                multiplier: r.get(8)?,
                actual: r.get(9)?,
                forecast: r.get(10)?,
                previous: r.get(11)?,
            })
        }) else {
            return Vec::new();
        };
        iter.filter_map(Result::ok).collect()
    }

    pub fn insert_headlines(&self, rows: &[Headline]) -> usize {
        if rows.is_empty() {
            return 0;
        }
        let mut conn = self.conn.lock();
        let Ok(tx) = conn.transaction() else {
            return 0;
        };
        let mut inserted = 0;
        {
            let Ok(mut stmt) = tx.prepare(
                "INSERT OR IGNORE INTO headlines(url, time_utc, source, title, domain, tone)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            ) else {
                return 0;
            };
            for h in rows {
                if let Ok(n) = stmt.execute(params![
                    h.url, h.time_utc, h.source, h.title, h.domain, h.tone
                ]) {
                    inserted += n;
                }
            }
        }
        let _ = tx.commit();
        inserted
    }

    pub fn get_headlines(&self, limit: usize) -> Vec<Headline> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT url, time_utc, source, title, domain, tone FROM headlines ORDER BY time_utc DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let Ok(iter) = stmt.query_map([limit as i64], |r| {
            Ok(Headline {
                url: r.get(0)?,
                time_utc: r.get(1)?,
                source: r.get(2)?,
                title: r.get(3)?,
                domain: r.get(4)?,
                tone: r.get(5)?,
            })
        }) else {
            return Vec::new();
        };
        iter.filter_map(Result::ok).collect()
    }

    fn discipline_row(r: &rusqlite::Row) -> rusqlite::Result<DisciplineDayRow> {
        Ok(DisciplineDayRow {
            day_key: r.get(0)?,
            peak_pnl: r.get(1)?,
            locked: r.get::<_, i32>(2)? != 0,
            lock_reason: r.get(3)?,
            locked_at_utc: r.get(4)?,
            override_count: r.get(5)?,
            cooldown_until_utc: r.get(6)?,
            cooldown_reason: r.get(7)?,
            last_seen_loss_utc: r.get(8)?,
            effective_rules_json: r.get(9)?,
            day_start_utc: r.get(10)?,
            day_end_utc: r.get(11)?,
        })
    }

    pub fn load_discipline_day(&self, day_key: &str) -> Option<DisciplineDayRow> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!("SELECT {DISCIPLINE_COLS} FROM discipline_days WHERE day_key = ?1"),
            [day_key],
            Self::discipline_row,
        )
        .optional()
        .ok()
        .flatten()
    }

    /// The trading day with the latest saved window, whatever timezone it was opened under.
    pub fn latest_discipline_day(&self) -> Option<DisciplineDayRow> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!(
                "SELECT {DISCIPLINE_COLS} FROM discipline_days WHERE day_end_utc IS NOT NULL
                 ORDER BY day_end_utc DESC LIMIT 1"
            ),
            [],
            Self::discipline_row,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn save_discipline_day(&self, row: &DisciplineDayRow) {
        let conn = self.conn.lock();
        // A day's window and frozen rules are written once and never changed afterwards.
        let _ = conn.execute(
            "INSERT INTO discipline_days
             (day_key, peak_pnl, locked, lock_reason, locked_at_utc, override_count, cooldown_until_utc, cooldown_reason, last_seen_loss_utc, effective_rules_json, day_start_utc, day_end_utc)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(day_key) DO UPDATE SET
               day_start_utc=COALESCE(discipline_days.day_start_utc, excluded.day_start_utc),
               day_end_utc=COALESCE(discipline_days.day_end_utc, excluded.day_end_utc),
               peak_pnl=excluded.peak_pnl,
               locked=excluded.locked,
               lock_reason=excluded.lock_reason,
               locked_at_utc=excluded.locked_at_utc,
               override_count=excluded.override_count,
               cooldown_until_utc=excluded.cooldown_until_utc,
               cooldown_reason=excluded.cooldown_reason,
               last_seen_loss_utc=excluded.last_seen_loss_utc,
               effective_rules_json=COALESCE(discipline_days.effective_rules_json, excluded.effective_rules_json)",
            params![
                row.day_key,
                row.peak_pnl,
                if row.locked { 1 } else { 0 },
                row.lock_reason,
                row.locked_at_utc,
                row.override_count,
                row.cooldown_until_utc,
                row.cooldown_reason,
                row.last_seen_loss_utc,
                row.effective_rules_json,
                row.day_start_utc,
                row.day_end_utc,
            ],
        );
    }
}

/// The symbol recorded for the candles, read on a connection the caller has locked.
fn candle_symbol_in(conn: &Connection) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [CANDLE_SYMBOL_KEY], |r| r.get(0)).optional().ok().flatten()
}

/// Upserts `rows` of `tf` in one transaction; returns how many were written.
fn upsert_rows(conn: &mut Connection, tf: &str, rows: &[Candle]) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let Ok(tx) = conn.transaction() else {
        return 0;
    };
    let mut count = 0;
    {
        let Ok(mut stmt) = tx.prepare(
            "INSERT INTO candles(tf, time_utc, o, h, l, c, tick_volume, spread)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(tf, time_utc) DO UPDATE SET
               o=excluded.o, h=excluded.h, l=excluded.l, c=excluded.c,
               tick_volume=excluded.tick_volume, spread=excluded.spread",
        ) else {
            return 0;
        };
        for r in rows {
            if stmt
                .execute(params![tf, r.time, r.open, r.high, r.low, r.close, r.tick_volume, r.spread])
                .is_ok()
            {
                count += 1;
            }
        }
    }
    // Recorded in the same transaction as the bars, so no reader misses them.
    let first = rows.iter().map(|r| r.time).min().unwrap_or_default();
    let last = rows.iter().map(|r| r.time).max().unwrap_or_default();
    let key = format!("{WRITTEN_PREFIX}{tf}");
    let old: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = ?1", [&key], |r| r.get(0)).optional().ok().flatten();
    let (writes, spans) = old.as_deref().map(parse_written).unwrap_or_default();
    let record = format_written(writes + 1, &add_span(spans, (first, last)));
    let _ = tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)", params![key, record]);
    let _ = tx.commit();
    count
}

/// `spans` (sorted, apart) with `span` added: spans that overlap it or lie within
/// `WRITTEN_JOIN_SECS` of it become one.
fn add_span(mut spans: Vec<(i64, i64)>, span: (i64, i64)) -> Vec<(i64, i64)> {
    spans.push(span);
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a <= last.1 + WRITTEN_JOIN_SECS => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// The written record "n|a:b,c:d": how many writes it holds (so a write inside a span already
/// recorded still changes it) and the spans; a malformed entry is left out.
fn parse_written(raw: &str) -> (u64, Vec<(i64, i64)>) {
    let (writes, spans) = raw.split_once('|').unwrap_or(("0", raw));
    let spans = spans
        .split(',')
        .filter_map(|s| s.split_once(':'))
        .filter_map(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
        .collect();
    (writes.parse().unwrap_or(0), spans)
}

fn format_written(writes: u64, spans: &[(i64, i64)]) -> String {
    let spans: Vec<String> = spans.iter().map(|(a, b)| format!("{a}:{b}")).collect();
    format!("{writes}|{}", spans.join(","))
}

const DISCIPLINE_COLS: &str = "day_key, peak_pnl, locked, lock_reason, locked_at_utc, override_count, \
    cooldown_until_utc, cooldown_reason, last_seen_loss_utc, effective_rules_json, day_start_utc, day_end_utc";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisciplineDayRow {
    pub day_key: String,
    pub peak_pnl: f64,
    pub locked: bool,
    pub lock_reason: Option<String>,
    pub locked_at_utc: Option<i64>,
    pub override_count: i32,
    pub cooldown_until_utc: i64,
    pub cooldown_reason: Option<String>,
    pub last_seen_loss_utc: i64,
    pub effective_rules_json: Option<String>,
    /// The day's window in UTC, fixed when the day opens, so a later timezone change cannot move it.
    #[serde(default)]
    pub day_start_utc: Option<i64>,
    #[serde(default)]
    pub day_end_utc: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_800_000; // 2026-12-09

    fn bar(time: i64) -> Candle {
        Candle { time, open: 1.0, high: 2.0, low: 0.5, close: 1.5, tick_volume: 1, spread: 1 }
    }

    #[test]
    fn saved_bars_leave_their_spans_until_a_reader_takes_them() {
        let db = Database::open(Path::new(":memory:")).unwrap();
        db.upsert_candles_unchecked("M1", &[bar(NOW), bar(NOW + 60)]);
        // Within a day of the first: one span. Two days off: a second one.
        db.upsert_candles_unchecked("M1", &[bar(NOW + 3600)]);
        db.upsert_candles_unchecked("M1", &[bar(NOW - 3 * 86_400)]);
        let (raw, spans) = db.written_spans("M1");
        assert_eq!(spans, vec![(NOW - 3 * 86_400, NOW - 3 * 86_400), (NOW, NOW + 3600)]);
        assert_eq!(db.written_spans("M5").1, vec![]);
        // A bar written after the read, even inside a recorded span: clearing what was read
        // forgets nothing.
        db.upsert_candles_unchecked("M1", &[bar(NOW + 120)]);
        db.clear_written_spans("M1", raw.as_deref().unwrap());
        let (raw, spans) = db.written_spans("M1");
        assert_eq!(spans.len(), 2);
        db.clear_written_spans("M1", raw.as_deref().unwrap());
        assert_eq!(db.written_spans("M1"), (None, vec![]));
        // A span within a day of two others joins them.
        assert_eq!(add_span(vec![(0, 10), (100_000, 100_010)], (50_000, 60_000)), vec![(0, 100_010)]);
        assert_eq!(add_span(vec![(0, 10)], (86_411, 86_500)), vec![(0, 10), (86_411, 86_500)]);
    }

    #[test]
    fn the_legacy_seed_copies_every_candle_of_the_last_two_years() {
        let dir = std::env::temp_dir().join(format!("aurum-seed-test-{}", std::process::id()));
        let path = dir.join("gold.db");
        {
            let legacy = Database::open(&path).unwrap();
            legacy.use_candle_symbol("XAUUSD247");
            // 6,000 recent M1 bars (more than the old 5,000 cap) and 10 from three years ago.
            let recent: Vec<Candle> = (0..6000).map(|i| bar(NOW - i * 60)).collect();
            let old: Vec<Candle> = (0..10).map(|i| bar(NOW - 3 * 365 * 86_400 - i * 60)).collect();
            legacy.upsert_candles("XAUUSD247", "M1", &recent).unwrap();
            legacy.upsert_candles("XAUUSD247", "M1", &old).unwrap();
        }
        let db = Database::open(Path::new(":memory:")).unwrap();
        assert!(db.seed_from(&path, NOW));
        let count: i64 = db.conn.lock().query_row("SELECT COUNT(*) FROM candles", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 6000);
        assert!(!db.seed_from(&path, NOW), "only into an empty database");
        // Not into one a symbol change emptied: the legacy bars may be another symbol's.
        let switched = Database::open(Path::new(":memory:")).unwrap();
        switched.use_candle_symbol("XAUUSD");
        assert!(!switched.seed_from(&path, NOW));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn candles_belong_to_one_symbol_and_a_new_symbol_starts_empty() {
        let db = Database::open(Path::new(":memory:")).unwrap();
        assert!(db.upsert_candles("XAUUSD247", "M1", &[bar(NOW)]).is_err(), "no symbol claimed yet");
        // Candles saved before symbols were recorded belong to the configured symbol.
        db.upsert_candles_unchecked("M1", &[bar(NOW)]);
        assert!(!db.use_candle_symbol("XAUUSD247"));
        assert_eq!(db.candle_symbol().as_deref(), Some("XAUUSD247"));
        assert_eq!(db.last_candle_time("M1"), Some(NOW));
        // Bars of another symbol are refused.
        assert!(db.upsert_candles("XAUUSD", "M1", &[bar(NOW + 60)]).is_err());
        assert_eq!(db.last_candle_time("M1"), Some(NOW));
        assert_eq!(db.upsert_candles("XAUUSD247", "M1", &[bar(NOW + 60)]), Ok(1));
        db.set_meta("candles.backfill_reached.M1", "123");
        db.set_meta("mcp.heartbeat", "1");
        // The same symbol again keeps everything.
        assert!(!db.use_candle_symbol("XAUUSD247"));
        assert_eq!(db.last_candle_time("M1"), Some(NOW + 60));
        // A new symbol starts with no candles and no candle bookkeeping; other meta stays.
        assert!(db.use_candle_symbol("XAUUSD"));
        assert_eq!(db.candle_symbol().as_deref(), Some("XAUUSD"));
        assert_eq!(db.first_candle_time("M1"), None);
        assert_eq!(db.get_meta("candles.backfill_reached.M1"), None);
        assert_eq!(db.get_meta("mcp.heartbeat").as_deref(), Some("1"));
        assert!(db.upsert_candles("XAUUSD247", "M1", &[bar(NOW)]).is_err(), "the old symbol is refused now");
    }
}

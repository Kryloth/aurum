//! Native Rust stdio MCP server (`Aurum.exe --mcp`) reading Aurum's SQLite DB & Iron Guard state.
use crate::analytics::upcoming_with_reactions;
use crate::config::{db_path, load_config};
use crate::db::Database;
use crate::discipline::local_day_bounds;
use crate::indicators::build_setup_radar;
use chrono::Utc;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

pub fn run_stdio_mcp() {
    let cfg = load_config();
    let Ok(db) = Database::open(&db_path()) else {
        eprintln!("Failed to open Aurum DB");
        return;
    };
    // The UI shows the data server as connected while this is at most 45 s old (B1.11). The
    // thread ends with the process.
    std::thread::spawn(|| {
        let Ok(beat_db) = Database::open(&db_path()) else { return };
        loop {
            beat_db.set_meta(crate::market::MCP_HEARTBEAT_KEY, &Utc::now().timestamp().to_string());
            std::thread::sleep(std::time::Duration::from_secs(crate::market::MCP_HEARTBEAT_SECS));
        }
    });
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_none() {
            continue; // notification
        }
        let result = match method {
            "initialize" => json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "aurum", "version": "1.0.0" }
            }),
            "tools/list" => json!({
                "tools": [
                    {
                        "name": "get_setup_radar",
                        "description": "Live MTF trend (1m/5m/15m/1h/4h), conditions read with no side to trade (a plain headline such as \"15m Up, 1m Pulling Back\", an alert of clear / caution / danger, the cautions: spread, news before and after a release, session, stretch; and the usual high-to-low range for the next 15 minutes and hour), VWAP, ATR stretch, and WIB session quality.",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "get_iron_guard_status",
                        "description": "Today's Iron Guard discipline state: peak P&L, lock state, override count, and active rules.",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "get_upcoming_news",
                        "description": "Upcoming high/medium-impact calendar events with historical 1h gold moves.",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "hours_ahead": { "type": "integer", "default": 48 } }
                        }
                    },
                    {
                        "name": "get_swing_outlook",
                        "description": "Empirical gold swing range for 1h, 4h, or 12h.",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "horizon_hours": { "type": "number", "default": 4 } }
                        }
                    }
                ]
            }),
            "tools/call" => {
                let name = req
                    .pointer("/params/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let args = req
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let payload = dispatch_tool(&db, &cfg, name, &args);
                json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }]
                })
            }
            _ => json!({}),
        };

        let resp = json!({
            "jsonrpc": "2.0",
            "id": id.unwrap(),
            "result": result
        });
        let _ = writeln!(stdout, "{}", resp);
        let _ = stdout.flush();
    }
}

fn dispatch_tool(
    db: &Database,
    cfg: &crate::config::AppConfig,
    name: &str,
    args: &Value,
) -> Value {
    let now = Utc::now().timestamp();
    let (day_key, day_start) = local_day_bounds(now, cfg.timezone_offset_mins);
    match name {
        "get_setup_radar" => {
            let m1 = db.get_candles("M1", None, None, 400);
            let m5 = db.get_candles("M5", None, None, 200);
            let m15 = db.get_candles("M15", None, None, 200);
            let h1 = db.get_candles("H1", None, None, 200);
            let h4 = db.get_candles("H4", None, None, 150);
            let radar = build_setup_radar(
                &m1,
                &m5,
                &m15,
                &h1,
                &h4,
                None,
                None,
                cfg.discipline.max_spread_warn,
                None,
                now,
                cfg.timezone_offset_mins,
                day_start,
                None,
                None,
            );
            serde_json::to_value(radar).unwrap_or(Value::Null)
        }
        "get_iron_guard_status" => {
            // The day the guard is actually on, even if the timezone setting changed since.
            let row = db.latest_discipline_day().filter(|r| r.day_end_utc.is_some_and(|end| now < end));
            json!({ "day_key": day_key, "rules": cfg.discipline, "state": row })
        }
        "get_upcoming_news" => {
            let hrs = args
                .get("hours_ahead")
                .and_then(|v| v.as_i64())
                .unwrap_or(48);
            serde_json::to_value(upcoming_with_reactions(db, hrs)).unwrap_or(Value::Null)
        }
        "get_swing_outlook" => {
            let hrs = args
                .get("horizon_hours")
                .and_then(|v| v.as_f64())
                .unwrap_or(4.0);
            // The old app's outlook in full: its fields as before, plus the texts and figures.
            serde_json::to_value(crate::outlook::from_db(db, hrs, None, now, cfg.timezone_offset_mins)).unwrap_or(Value::Null)
        }
        _ => json!({ "error": format!("Unknown tool: {name}") }),
    }
}

//! The data the app shares between storage, the MetaTrader 5 bridge, the engine and the UI.
//! Storage (`db.rs`) and the bridge (`mt5.rs`) read and write these; the UI imports them from
//! here and never from those two modules (`tests/architecture_boundaries.rs`).

pub mod money;

pub use money::{Dollars, Lots, Price};
use serde::{Deserialize, Serialize};

// From storage.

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

// From the bridge.

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tick {
    pub symbol: String,
    pub time_utc: i64,
    pub time_msc_utc: i64,
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountTrade {
    pub ticket: i64,
    pub symbol: String,
    pub side: String,
    pub kind: String,
    pub volume: Lots,
    pub price: Price,
    pub sl: Price,
    pub tp: Price,
    pub profit: Option<f64>,
    pub potential: Option<f64>,
    pub risk: Option<f64>,
    pub swap: f64,
    pub time_utc: i64,
    pub comment: String,
    pub magic: i64,
    pub source: String,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntradayPoint {
    pub time_utc: i64,
    pub cum_pnl: f64,
    pub trade_pnl: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountInfo {
    pub connected: bool,
    pub login: i64,
    pub server: String,
    pub currency: String,
    pub trade_allowed: bool,
    pub balance: f64,
    pub equity: f64,
    pub floating: f64,
    pub margin_free: f64,
    pub margin_used: f64,
    pub margin_level: Option<f64>,
    pub margin_call: f64,
    pub stop_out: f64,
    pub realized_today: f64,
    pub moved_cash_today: f64,
    pub start_balance: f64,
    pub today_pct: Option<f64>,
    pub closed_count_today: i32,
    pub wins_today: i32,
    pub losses_today: i32,
    pub last_loss_utc: i64,
    pub consecutive_losses: i32,
    pub intraday_curve: Vec<IntradayPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolSpec {
    pub contract: f64,
    pub digits: i32,
    pub point: f64,
    pub tick_size: f64,
    pub volume_step: f64,
    pub volume_min: f64,
    pub volume_max: f64,
    pub stops_level_usd: f64,
    pub value_per_lot: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeskPayload {
    pub connected: bool,
    pub symbol: String,
    #[serde(default)]
    pub server_offset: i64,
    pub positions: Vec<AccountTrade>,
    pub orders: Vec<AccountTrade>,
    pub account: Option<AccountInfo>,
    pub spec: Option<SymbolSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickFlow {
    pub window_s: i64,
    pub ticks: i64,
    pub up: i64,
    pub down: i64,
    pub buy_pct: f64,
    pub per_min: f64,
    pub typical_per_min: f64,
    pub activity: Option<f64>,
    pub moved: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedTrade {
    pub position: i64,
    pub symbol: String,
    pub side: String,
    pub volume: Lots,
    pub open_price: Price,
    pub close_price: Price,
    pub open_utc: i64,
    pub close_utc: i64,
    pub net: f64,
    pub costs: f64,
    pub reason: String,
    pub closes: i32,
    pub source: String,
    pub source_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Here, not in money.rs: they need serde_json, which tests/compile_fail does not have.
    #[test]
    fn money_types_are_bare_numbers_on_the_wire() {
        assert_eq!(serde_json::to_string(&Price::new(3773.6)).unwrap(), "3773.6");
        assert_eq!(serde_json::to_string(&Dollars::new(-25.0)).unwrap(), "-25.0");
        assert_eq!(serde_json::to_string(&Lots::new(0.05)).unwrap(), "0.05");
        assert_eq!(serde_json::from_str::<Lots>("1").unwrap(), Lots::new(1.0));
        assert_eq!(serde_json::from_str::<Option<Dollars>>("null").unwrap(), None);
        assert!(serde_json::from_str::<Price>("{\"0\":1.0}").is_err());
    }
}

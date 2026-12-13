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
    /// False when MetaTrader 5's history call failed, so `realized_today` and the day's counts
    /// are not a reading; the Iron Guard skips it. A bridge from before the flag reads as true.
    #[serde(default = "read_ok")]
    pub realized_known: bool,
    pub moved_cash_today: f64,
    pub start_balance: f64,
    /// Positions held over midnight, marked to the last close before it; `None` when the bridge
    /// could not price them (or is older than this field) (B1.8d).
    #[serde(default)]
    pub floating_at_start: Option<f64>,
    /// The account's value at midnight: start balance plus `floating_at_start`.
    #[serde(default)]
    pub start_equity: Option<f64>,
    /// Today against `start_equity`, or against `start_balance` when that is unknown.
    pub today_pct: Option<f64>,
    /// The broker sets margin call and stop-out as margin-level percents (`None`: not reported).
    #[serde(default)]
    pub stop_mode_pct: Option<bool>,
    pub closed_count_today: i32,
    pub wins_today: i32,
    pub losses_today: i32,
    pub last_loss_utc: i64,
    pub consecutive_losses: i32,
    pub intraday_curve: Vec<IntradayPoint>,
}

fn read_ok() -> bool {
    true
}

impl AccountInfo {
    /// After a failed history read, the last good day figures stay on screen instead of a
    /// $0.00 day; `realized_known` stays false, so the Iron Guard still skips this reading.
    pub fn keep_last_day(&mut self, last: Option<&AccountInfo>) {
        let Some(last) = last.filter(|l| !self.realized_known && l.login == self.login && l.server == self.server) else { return };
        self.realized_today = last.realized_today;
        self.moved_cash_today = last.moved_cash_today;
        self.start_balance = last.start_balance;
        self.floating_at_start = last.floating_at_start;
        self.start_equity = last.start_equity;
        self.today_pct = last.today_pct;
        self.closed_count_today = last.closed_count_today;
        self.wins_today = last.wins_today;
        self.losses_today = last.losses_today;
        self.last_loss_utc = last.last_loss_utc;
        self.consecutive_losses = last.consecutive_losses;
        self.intraday_curve = last.intraday_curve.clone();
    }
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

    #[test]
    fn a_failed_day_read_keeps_the_last_good_day_figures() {
        let json = r#"{"connected":true,"login":1,"server":"s","currency":"USD","trade_allowed":true,
            "balance":100.0,"equity":100.0,"floating":0.0,"margin_free":100.0,"margin_used":0.0,"margin_level":null,
            "margin_call":100.0,"stop_out":50.0,"realized_today":-146.08,"moved_cash_today":0.0,"start_balance":246.08,
            "today_pct":-59.4,"closed_count_today":9,"wins_today":4,"losses_today":5,"last_loss_utc":77,
            "consecutive_losses":1,"intraday_curve":[]}"#;
        // A bridge from before the flag: its result counts as read.
        let good: AccountInfo = serde_json::from_str(json).unwrap();
        assert!(good.realized_known);
        let failed_json = json.replace("-146.08", "0.0").replace("\"today_pct\"", "\"realized_known\":false,\"today_pct\"");
        let mut failed: AccountInfo = serde_json::from_str(&failed_json).unwrap();
        assert!(!failed.realized_known);
        failed.keep_last_day(Some(&good));
        assert_eq!((failed.realized_known, failed.realized_today, failed.closed_count_today, failed.last_loss_utc), (false, -146.08, 9, 77));
        // Nothing to keep: it stays unknown, and the guard skips it.
        let mut first: AccountInfo = serde_json::from_str(&failed_json).unwrap();
        first.keep_last_day(None);
        assert_eq!((first.realized_known, first.realized_today), (false, 0.0));
        // A good read is never overwritten.
        let mut fresh = good.clone();
        fresh.realized_today = -150.0;
        fresh.keep_last_day(Some(&good));
        assert_eq!(fresh.realized_today, -150.0);
        // Switching to a different MT5 account must never inherit the previous account's day P&L.
        let mut other_acc: AccountInfo = serde_json::from_str(
            &failed_json.replace("\"login\":1", "\"login\":2").replace("\"closed_count_today\":9", "\"closed_count_today\":0"),
        )
        .unwrap();
        other_acc.keep_last_day(Some(&good));
        assert_eq!((other_acc.realized_today, other_acc.closed_count_today), (0.0, 0));
    }

    /// A bridge from before the midnight figures still parses; the figures are then unknown.
    #[test]
    fn an_account_without_the_midnight_figures_still_parses() {
        let json = r#"{"connected":true,"login":1,"server":"s","currency":"USD","trade_allowed":true,
            "balance":100.0,"equity":100.0,"floating":0.0,"margin_free":100.0,"margin_used":0.0,"margin_level":null,
            "margin_call":100.0,"stop_out":50.0,"realized_today":0.0,"moved_cash_today":0.0,"start_balance":100.0,
            "today_pct":null,"closed_count_today":0,"wins_today":0,"losses_today":0,"last_loss_utc":0,
            "consecutive_losses":0,"intraday_curve":[]}"#;
        let a: AccountInfo = serde_json::from_str(json).unwrap();
        assert_eq!((a.floating_at_start, a.start_equity), (None, None));
        let with: AccountInfo = serde_json::from_str(&json.replace("\"today_pct\"", "\"floating_at_start\":12.4,\"start_equity\":112.4,\"today_pct\"")).unwrap();
        assert_eq!((with.floating_at_start, with.start_equity), (Some(12.4), Some(112.4)));
    }
}

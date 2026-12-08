use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DisciplineConfig {
    /// Soft daily profit goal (warning banner + option to lock)
    pub daily_profit_target: f64,
    /// Hard daily profit ceiling — automatically locks order entry for the rest of the day
    pub daily_profit_ceiling: f64,
    /// Peak give-back lock arms once intraday realized P&L reaches this amount
    pub peak_lock_arm_at: f64,
    /// Once armed, dropping this much from the day's peak auto-locks trading for the day
    pub peak_giveback_limit: f64,
    /// Hard daily loss limit (positive dollar number, e.g. 100.0 means -$100 locks trading)
    pub daily_loss_limit: f64,
    /// Cooldown in seconds after a losing trade closes (0 = disabled)
    pub loss_cooldown_secs: i64,
    /// Max simultaneous open positions allowed
    pub max_open_positions: usize,
    /// Max combined open lots allowed across all positions
    pub max_total_lots: f64,
    /// Hard per-order lot cap (sanitized positive finite, default 2.0 — never disabled)
    pub max_order_lots: f64,
    /// Hard per-batch lot cap (sanitized positive finite, default 5.0 — never disabled)
    pub max_batch_lots: f64,
    /// Warn and highlight any open position held longer than this many seconds (default 180s = 3m)
    pub scalp_time_warn_secs: i64,
    /// Require an emergency stop-loss on every new order
    pub require_stop_loss: bool,
    /// Default emergency SL amount in USD (applied when ticket opens or quick-applied)
    pub default_emergency_sl: f64,
    /// Warn when clicking Buy/Sell against the 15m EMA trend or chasing extended candles
    pub warn_counter_trend: bool,
    /// Block opening trades inside +/- N minutes of high-impact USD news (0 = warn only)
    pub news_block_mins: i64,
    /// Maximum spread in USD before showing a warning
    pub max_spread_warn: f64,
    /// Allow manual override of a daily lock via deliberate confirmation phrase (default false = strict daily stop)
    pub allow_override: bool,
}

impl Default for DisciplineConfig {
    fn default() -> Self {
        Self {
            daily_profit_target: 150.0,
            daily_profit_ceiling: 400.0,
            peak_lock_arm_at: 100.0,
            peak_giveback_limit: 60.0,
            daily_loss_limit: 100.0,
            loss_cooldown_secs: 600,
            max_open_positions: 3,
            max_total_lots: 0.20,
            max_order_lots: 2.0,
            max_batch_lots: 5.0,
            scalp_time_warn_secs: 180,
            require_stop_loss: false,
            default_emergency_sl: 35.0,
            warn_counter_trend: true,
            news_block_mins: 0,
            max_spread_warn: 0.45,
            allow_override: false,
        }
    }
}

pub fn positive_finite(val: f64, default: f64) -> f64 {
    if val.is_finite() && val > 0.0 {
        val
    } else {
        default
    }
}

impl DisciplineConfig {
    /// Sanitizes caps and stop limits so zero, negative, NaN, or Inf can never silently disable protection.
    pub fn sanitized(&self) -> Self {
        let def = Self::default();
        let mut s = self.clone();
        s.daily_profit_target = positive_finite(s.daily_profit_target, def.daily_profit_target);
        s.daily_profit_ceiling = positive_finite(s.daily_profit_ceiling, def.daily_profit_ceiling);
        s.peak_lock_arm_at = positive_finite(s.peak_lock_arm_at, def.peak_lock_arm_at);
        s.peak_giveback_limit = positive_finite(s.peak_giveback_limit, def.peak_giveback_limit);
        s.daily_loss_limit = positive_finite(s.daily_loss_limit, def.daily_loss_limit);
        s.max_total_lots = positive_finite(s.max_total_lots, def.max_total_lots);
        s.max_order_lots = positive_finite(s.max_order_lots, def.max_order_lots);
        s.max_batch_lots = positive_finite(s.max_batch_lots, def.max_batch_lots);
        s.default_emergency_sl = positive_finite(s.default_emergency_sl, def.default_emergency_sl);
        s.max_spread_warn = positive_finite(s.max_spread_warn, def.max_spread_warn);
        s.loss_cooldown_secs = s.loss_cooldown_secs.max(0);
        s.scalp_time_warn_secs = s.scalp_time_warn_secs.max(0);
        s.news_block_mins = s.news_block_mins.max(0);
        s
    }

    /// True if any daily stop / lot cap setting differs from another config (used to flag pending next-day changes).
    pub fn daily_limits_differ(&self, other: &Self) -> bool {
        let a = self.sanitized();
        let b = other.sanitized();
        (a.daily_profit_target - b.daily_profit_target).abs() > 1e-6
            || (a.daily_profit_ceiling - b.daily_profit_ceiling).abs() > 1e-6
            || (a.peak_lock_arm_at - b.peak_lock_arm_at).abs() > 1e-6
            || (a.peak_giveback_limit - b.peak_giveback_limit).abs() > 1e-6
            || (a.daily_loss_limit - b.daily_loss_limit).abs() > 1e-6
            || a.loss_cooldown_secs != b.loss_cooldown_secs
            || a.max_open_positions != b.max_open_positions
            || (a.max_total_lots - b.max_total_lots).abs() > 1e-6
            || (a.max_order_lots - b.max_order_lots).abs() > 1e-6
            || (a.max_batch_lots - b.max_batch_lots).abs() > 1e-6
            || a.require_stop_loss != b.require_stop_loss
            || a.news_block_mins != b.news_block_mins
            || a.allow_override != b.allow_override
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub symbol: String,
    pub sound_enabled: bool,
    pub close_mt5_on_done: bool,
    pub timezone_offset_mins: i32,
    pub discipline: DisciplineConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            symbol: "XAUUSD247".to_string(),
            sound_enabled: true,
            close_mt5_on_done: true,
            timezone_offset_mins: 420, // UTC+7 (WIB)
            discipline: DisciplineConfig::default(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Aurum");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn db_path() -> PathBuf {
    data_dir().join("aurum.db")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => {
            let cfg = AppConfig::default();
            let _ = save_config(&cfg);
            cfg
        }
    }
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let path = config_path();
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

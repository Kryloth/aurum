use crate::model::{Dollars, Lots};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DisciplineConfig {
    /// Soft daily profit goal (warning banner + option to lock)
    pub daily_profit_target: Dollars,
    /// Hard daily profit ceiling — automatically locks order entry for the rest of the day
    pub daily_profit_ceiling: Dollars,
    /// Peak give-back lock arms once intraday realized P&L reaches this amount
    pub peak_lock_arm_at: Dollars,
    /// Once armed, dropping this much from the day's peak auto-locks trading for the day
    pub peak_giveback_limit: Dollars,
    /// Hard daily loss limit (positive dollar number, e.g. 100.0 means -$100 locks trading)
    pub daily_loss_limit: Dollars,
    /// Cooldown in seconds after a losing trade closes (0 = disabled)
    pub loss_cooldown_secs: i64,
    /// Max simultaneous open positions allowed
    pub max_open_positions: usize,
    /// Max combined open lots allowed across all positions
    pub max_total_lots: Lots,
    /// Hard per-order lot cap (sanitized positive finite, default 2.0 — never disabled)
    pub max_order_lots: Lots,
    /// Hard per-batch lot cap (sanitized positive finite, default 5.0 — never disabled)
    pub max_batch_lots: Lots,
    /// Warn and highlight any open position held longer than this many seconds (default 180s = 3m)
    pub scalp_time_warn_secs: i64,
    /// Require an emergency stop-loss on every new order
    pub require_stop_loss: bool,
    /// Default emergency SL amount in USD (applied when ticket opens or quick-applied)
    pub default_emergency_sl: Dollars,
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
            daily_profit_target: Dollars::new(150.0),
            daily_profit_ceiling: Dollars::new(400.0),
            peak_lock_arm_at: Dollars::new(100.0),
            peak_giveback_limit: Dollars::new(60.0),
            daily_loss_limit: Dollars::new(100.0),
            loss_cooldown_secs: 600,
            max_open_positions: 3,
            max_total_lots: Lots::new(0.20),
            max_order_lots: Lots::new(2.0),
            max_batch_lots: Lots::new(5.0),
            scalp_time_warn_secs: 180,
            require_stop_loss: false,
            default_emergency_sl: Dollars::new(35.0),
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
        let dollars = |v: Dollars, d: Dollars| Dollars::new(positive_finite(v.get(), d.get()));
        let lots = |v: Lots, d: Lots| Lots::new(positive_finite(v.get(), d.get()));
        s.daily_profit_target = dollars(s.daily_profit_target, def.daily_profit_target);
        s.daily_profit_ceiling = dollars(s.daily_profit_ceiling, def.daily_profit_ceiling);
        s.peak_lock_arm_at = dollars(s.peak_lock_arm_at, def.peak_lock_arm_at);
        s.peak_giveback_limit = dollars(s.peak_giveback_limit, def.peak_giveback_limit);
        s.daily_loss_limit = dollars(s.daily_loss_limit, def.daily_loss_limit);
        s.max_total_lots = lots(s.max_total_lots, def.max_total_lots);
        s.max_order_lots = lots(s.max_order_lots, def.max_order_lots);
        s.max_batch_lots = lots(s.max_batch_lots, def.max_batch_lots);
        s.default_emergency_sl = dollars(s.default_emergency_sl, def.default_emergency_sl);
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
        let differ = |x: f64, y: f64| (x - y).abs() > 1e-6;
        differ(a.daily_profit_target.get(), b.daily_profit_target.get())
            || differ(a.daily_profit_ceiling.get(), b.daily_profit_ceiling.get())
            || differ(a.peak_lock_arm_at.get(), b.peak_lock_arm_at.get())
            || differ(a.peak_giveback_limit.get(), b.peak_giveback_limit.get())
            || differ(a.daily_loss_limit.get(), b.daily_loss_limit.get())
            || a.loss_cooldown_secs != b.loss_cooldown_secs
            || a.max_open_positions != b.max_open_positions
            || differ(a.max_total_lots.get(), b.max_total_lots.get())
            || differ(a.max_order_lots.get(), b.max_order_lots.get())
            || differ(a.max_batch_lots.get(), b.max_batch_lots.get())
            || a.require_stop_loss != b.require_stop_loss
            || a.news_block_mins != b.news_block_mins
            || a.allow_override != b.allow_override
    }
}

/// Optional per-trade Auto-Breakeven & Hillclimb Trail settings:
/// 1. Moves stop to entry once price reaches `trigger_pct`% of TP distance AND at least `min_move` gold dollars.
/// 2. When `trail_enabled`, continues ratcheting stop forward `trail_distance` behind live price in `trail_step` increments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoBeConfig {
    /// Whether the ticket's per-trade Auto-BE toggle starts on for new orders (false = opt-in).
    pub default_on: bool,
    /// Percentage of the TP distance that triggers Auto-BE (default 25%).
    pub trigger_pct: f64,
    /// Minimum favourable gold price move ($) before Auto-BE can fire (default $1.50).
    pub min_move: f64,
    /// Keep ratcheting SL forward behind price after BE locks (Hillclimb trail).
    pub trail_enabled: bool,
    /// Trailing cushion behind live price in gold dollars (default $1.50).
    pub trail_distance: f64,
    /// Minimum SL improvement ($) before sending a trail modify to MT5 (default $0.25).
    pub trail_step: f64,
}

impl Default for AutoBeConfig {
    fn default() -> Self {
        Self {
            default_on: false,
            trigger_pct: 25.0,
            min_move: 1.50,
            trail_enabled: true,
            trail_distance: 1.50,
            trail_step: 0.25,
        }
    }
}

impl AutoBeConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn sanitized(&self) -> Self {
        let def = Self::default();
        Self {
            default_on: self.default_on,
            trigger_pct: if self.trigger_pct.is_finite() {
                self.trigger_pct.clamp(10.0, 95.0)
            } else {
                def.trigger_pct
            },
            min_move: if self.min_move.is_finite() && self.min_move >= 0.0 {
                self.min_move.clamp(0.0, 20.0)
            } else {
                def.min_move
            },
            trail_enabled: self.trail_enabled,
            trail_distance: if self.trail_distance.is_finite() && self.trail_distance > 0.0 {
                self.trail_distance.clamp(0.25, 25.0)
            } else {
                def.trail_distance
            },
            trail_step: if self.trail_step.is_finite() && self.trail_step > 0.0 {
                self.trail_step.clamp(0.05, 5.0)
            } else {
                def.trail_step
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub symbol: String,
    pub sound_enabled: bool,
    pub timezone_offset_mins: i32,
    pub discipline: DisciplineConfig,
    #[serde(default, skip_serializing_if = "AutoBeConfig::is_default")]
    pub auto_be: AutoBeConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            symbol: "XAUUSD247".to_string(),
            sound_enabled: true,
            timezone_offset_mins: 420, // UTC+7 (WIB)
            discipline: DisciplineConfig::default(),
            auto_be: AutoBeConfig::default(),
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
    load_config_at(&config_path())
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    save_config_at(&config_path(), cfg)
}

pub fn load_ui_state() -> UiState {
    load_ui_state_at(&config_path())
}

pub fn save_ui_state(state: &UiState) -> Result<(), String> {
    save_ui_state_at(&config_path(), state)
}

// ---------------------------------------------------------------------------------------------
// config.json holds two independent parts: the AppConfig fields at the top level (saved only
// through Engine::save_new_config and the symbol auto-detect, i.e. the guard's path) and the
// `ui_state` section (saved by the UI on change). Each writer replaces only its own part, under
// one lock, so neither can overwrite the other with stale values.
// ---------------------------------------------------------------------------------------------

const UI_STATE_KEY: &str = "ui_state";
static CONFIG_FILE_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// UI layout and view choices, remembered between runs. Never touches guard rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub timeframe: String,
    pub overlays: ChartOverlays,
    /// Right-panel tab id: trade | history | guard | market | news | settings.
    pub tab: String,
    pub dock_height: f32,
    pub panel_width: f32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            timeframe: "M1".into(),
            overlays: ChartOverlays::default(),
            tab: "trade".into(),
            dock_height: crate::ui::theme::DOCK_DEFAULT_H,
            panel_width: crate::ui::theme::PANEL_DEFAULT_W,
        }
    }
}

/// Chart overlay toggles (persisted in `ui_state`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartOverlays {
    pub show_ema: bool,
    pub show_m15_ema: bool,
    pub show_vwap: bool,
    pub show_levels: bool,
    pub show_sessions: bool,
    pub show_news: bool,
    /// The legend strip under the chart toolbar (B1.14).
    pub show_legend: bool,
}

impl Default for ChartOverlays {
    fn default() -> Self {
        Self {
            show_ema: true,
            show_m15_ema: true,
            show_vwap: true,
            show_levels: true,
            show_sessions: true,
            show_news: true,
            show_legend: true,
        }
    }
}

fn read_json(path: &Path) -> Result<Option<serde_json::Value>, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{} is not valid JSON: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Writes through a temporary file and a rename, so a crash mid-write cannot leave a
/// half-written config (which would load as defaults and reset the guard rules).
fn write_json_atomic(path: &Path, value: &serde_json::Value) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    // Flushed to disk before the rename, so a power cut cannot leave an empty file in its place.
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn load_config_at(path: &Path) -> AppConfig {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let cfg = AppConfig::default();
            let _ = save_config_at(path, &cfg);
            cfg
        }
        Err(_) => AppConfig::default(),
    }
}

fn save_config_at(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let _lock = CONFIG_FILE_LOCK.lock();
    let ui_state = read_json(path)
        .ok()
        .flatten()
        .and_then(|v| v.get(UI_STATE_KEY).cloned());
    let mut value = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    if let (Some(ui), Some(obj)) = (ui_state, value.as_object_mut()) {
        obj.insert(UI_STATE_KEY.into(), ui);
    }
    write_json_atomic(path, &value)
}

fn load_ui_state_at(path: &Path) -> UiState {
    read_json(path)
        .ok()
        .flatten()
        .and_then(|v| v.get(UI_STATE_KEY).cloned())
        .and_then(|ui| serde_json::from_value(ui).ok())
        .unwrap_or_default()
}

/// Replaces only the `ui_state` section. Refuses to touch a file that is not valid JSON, since
/// rewriting it would drop the guard rules in it.
fn save_ui_state_at(path: &Path, state: &UiState) -> Result<(), String> {
    let _lock = CONFIG_FILE_LOCK.lock();
    let mut value = read_json(path)?.unwrap_or_else(|| serde_json::json!({}));
    let obj = value
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object", path.display()))?;
    obj.insert(UI_STATE_KEY.into(), serde_json::to_value(state).map_err(|e| e.to_string())?);
    write_json_atomic(path, &value)
}

// ---------------------------------------------------------------------------------------------
// The settings draft shared by the Guard and Settings tabs (fixes aurum-before B11.2).
// ---------------------------------------------------------------------------------------------

/// An editable copy of the live config. `sync` runs every frame: a field the user has not
/// touched follows the live config (auto-detected symbol, another save), a field the user has
/// edited keeps the edit. After a save, call `saved` so the draft's base is the saved config.
#[derive(Debug, Clone)]
pub struct ConfigDraft {
    base: AppConfig,
    pub edit: AppConfig,
}

impl ConfigDraft {
    pub fn new(live: &AppConfig) -> Self {
        Self { base: live.clone(), edit: live.clone() }
    }

    pub fn sync(&mut self, live: &AppConfig) {
        if *live == self.base {
            return;
        }
        let rebased = rebase(
            &to_value(&self.base),
            &to_value(&self.edit),
            &to_value(live),
        );
        self.edit = serde_json::from_value(rebased).unwrap_or_else(|_| live.clone());
        self.base = live.clone();
    }

    /// Whether the draft holds edits not yet saved (Settings lights its Save button by this).
    pub fn changed(&self) -> bool {
        self.edit != self.base
    }

    /// The draft was just saved: the next live config is the saved one, so nothing is "edited".
    pub fn saved(&mut self) {
        self.base = self.edit.clone();
    }
}

fn to_value(cfg: &AppConfig) -> serde_json::Value {
    let mut v = serde_json::to_value(cfg).unwrap_or(serde_json::Value::Null);
    // `auto_be` uses `skip_serializing_if = "is_default"` for config.json compatibility,
    // so ensure it is always materialized during ConfigDraft::sync rebasing.
    if let (Some(obj), Ok(ab)) = (v.as_object_mut(), serde_json::to_value(&cfg.auto_be)) {
        obj.insert("auto_be".into(), ab);
    }
    v
}

/// Three-way merge per leaf: where `edit` equals `base` take `live`, else keep `edit`.
fn rebase(base: &serde_json::Value, edit: &serde_json::Value, live: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match (base, edit, live) {
        (Value::Object(b), Value::Object(e), Value::Object(l)) => Value::Object(
            l.iter()
                .map(|(k, lv)| {
                    let merged = match (b.get(k), e.get(k)) {
                        (Some(bv), Some(ev)) => rebase(bv, ev, lv),
                        _ => lv.clone(),
                    };
                    (k.clone(), merged)
                })
                .collect(),
        ),
        _ if edit == base => live.clone(),
        _ => edit.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aurum-config-test-{}-{name}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("config.json");
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn ui_state_and_guard_config_never_overwrite_each_other() {
        let path = temp_config("sections");
        let mut cfg = AppConfig::default();
        cfg.discipline.daily_loss_limit = Dollars::new(55.0);
        save_config_at(&path, &cfg).unwrap();

        let ui = UiState { timeframe: "H1".into(), tab: "news".into(), dock_height: 300.0, ..UiState::default() };
        save_ui_state_at(&path, &ui).unwrap();
        assert_eq!(load_config_at(&path), cfg, "a UI-state save keeps the guard rules");
        assert_eq!(load_ui_state_at(&path), ui);

        cfg.symbol = "XAUUSD".into();
        save_config_at(&path, &cfg).unwrap();
        assert_eq!(load_ui_state_at(&path), ui, "a config save keeps the UI state");
        assert_eq!(load_config_at(&path), cfg);
    }

    #[test]
    fn ui_state_save_refuses_a_corrupt_file() {
        let path = temp_config("corrupt");
        fs::write(&path, "{ not json").unwrap();
        assert!(save_ui_state_at(&path, &UiState::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
        assert_eq!(load_ui_state_at(&path), UiState::default());
    }

    #[test]
    fn draft_follows_live_changes_but_keeps_the_users_edits() {
        let live = AppConfig::default();
        let mut draft = ConfigDraft::new(&live);
        draft.edit.discipline.daily_loss_limit = Dollars::new(80.0); // edited by the user, not saved

        // The engine auto-detects another broker symbol.
        let mut live2 = live.clone();
        live2.symbol = "XAUUSD.r".into();
        draft.sync(&live2);
        assert_eq!(draft.edit.symbol, "XAUUSD.r", "untouched field follows the live config");
        assert_eq!(draft.edit.discipline.daily_loss_limit, Dollars::new(80.0), "the edit is kept");

        // A field both sides changed keeps the user's value.
        draft.edit.timezone_offset_mins = 0;
        let mut live3 = live2.clone();
        live3.timezone_offset_mins = 60;
        draft.sync(&live3);
        assert_eq!(draft.edit.timezone_offset_mins, 0);
    }

    #[test]
    fn draft_takes_the_sanitized_config_after_a_save() {
        let live = AppConfig::default();
        let mut draft = ConfigDraft::new(&live);
        draft.edit.discipline.max_total_lots = Lots::new(-1.0); // sanitize turns this back into 0.20
        draft.saved();
        let saved_live = AppConfig { discipline: draft.edit.discipline.sanitized(), ..draft.edit.clone() };
        draft.sync(&saved_live);
        assert_eq!(draft.edit, saved_live);
    }

    /// The config file is shared with every Aurum build that reads it, so a change to the config
    /// types must not change what is written. Each input under `tests/fixtures/config/` is loaded
    /// and saved in place; the result must equal its `.expected.json`, written by the code at
    /// b230749. On a mismatch the actual text is left in `target/fixture-actual/` to compare.
    #[test]
    fn config_files_are_written_exactly_as_before() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config");
        let mut failed = Vec::new();
        for name in ["default", "every-limit-set", "integer-limits"] {
            let input = fs::read_to_string(dir.join(format!("{name}.json"))).unwrap();
            let path = temp_config(&format!("fixture-{name}"));
            fs::write(&path, &input).unwrap();
            let cfg = load_config_at(&path);
            save_config_at(&path, &cfg).unwrap();
            let actual = fs::read_to_string(&path).unwrap();
            let expected = fs::read_to_string(dir.join(format!("{name}.expected.json")))
                .unwrap_or_default()
                .replace("\r\n", "\n");
            if actual.trim_end() != expected.trim_end() {
                let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/fixture-actual");
                let _ = fs::create_dir_all(&out);
                let _ = fs::write(out.join(format!("{name}.expected.json")), &actual);
                failed.push(name);
            }
        }
        assert!(failed.is_empty(), "config written differently for {failed:?}; see target/fixture-actual/");
    }

    #[test]
    fn draft_sync_preserves_unsaved_auto_be_edits_when_live_changes() {
        let live = AppConfig::default();
        let mut draft = ConfigDraft::new(&live);
        draft.edit.auto_be.default_on = true;
        draft.edit.auto_be.trigger_pct = 55.0;
        draft.edit.auto_be.min_move = 0.75;

        let mut live2 = live.clone();
        live2.symbol = "XAUUSD".into();
        draft.sync(&live2);

        assert_eq!(draft.edit.symbol, "XAUUSD");
        assert!(draft.edit.auto_be.default_on, "unsaved auto_be.default_on must survive sync");
        assert_eq!(draft.edit.auto_be.trigger_pct, 55.0);
        assert_eq!(draft.edit.auto_be.min_move, 0.75);
    }
}

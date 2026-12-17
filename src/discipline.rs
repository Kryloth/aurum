use crate::config::DisciplineConfig;
use crate::db::{Database, DisciplineDayRow};
use crate::model::{Dollars, Lots};
use chrono::{FixedOffset, TimeZone, Utc};
use serde::{Deserialize, Serialize};

pub const UNLOCK_PHRASE: &str = "I ACCEPT THE RISK";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuardStateKind {
    Open,
    TargetReached,
    Cooldown,
    Locked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardSnapshot {
    pub day_key: String,
    pub state: GuardStateKind,
    pub can_trade: bool,
    pub realized_today: Dollars,
    pub peak_pnl: Dollars,
    pub giveback_from_peak: Dollars,
    pub peak_lock_armed: bool,
    pub peak_lock_floor: Option<Dollars>,
    pub target_progress_pct: f64,
    pub ceiling_progress_pct: f64,
    pub loss_progress_pct: f64,
    pub lock_reason: Option<String>,
    pub locked_at_utc: Option<i64>,
    pub cooldown_remaining_secs: i64,
    pub cooldown_reason: Option<String>,
    pub override_count: i32,
    pub allow_override: bool,
    pub warnings: Vec<String>,
    /// The frozen rules active for THIS trading day (changes to config apply next trading day).
    pub effective_rules: DisciplineConfig,
    /// True when saved config differs from today's frozen rules (queued for tomorrow).
    pub has_pending_rule_changes: bool,
}

pub fn local_day_bounds(now_utc: i64, tz_offset_mins: i32) -> (String, i64) {
    let offset = FixedOffset::east_opt(tz_offset_mins * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
    let local_dt = offset
        .timestamp_opt(now_utc, 0)
        .single()
        .unwrap_or_else(|| Utc::now().with_timezone(&offset));
    let date = local_dt.date_naive();
    let day_key = date.format("%Y-%m-%d").to_string();
    let midnight_local = date.and_hms_opt(0, 0, 0).unwrap();
    let day_start_utc = offset
        .from_local_datetime(&midnight_local)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or(now_utc - (now_utc % 86400));
    (day_key, day_start_utc)
}

fn default_row(day_key: &str, frozen_json: String, start_utc: i64, end_utc: i64) -> DisciplineDayRow {
    DisciplineDayRow {
        day_key: day_key.to_string(),
        peak_pnl: 0.0,
        locked: false,
        lock_reason: None,
        locked_at_utc: None,
        override_count: 0,
        cooldown_until_utc: 0,
        cooldown_reason: None,
        last_seen_loss_utc: 0,
        effective_rules_json: Some(frozen_json),
        day_start_utc: Some(start_utc),
        day_end_utc: Some(end_utc),
    }
}

/// The row's frozen rules, or `clean_cfg` frozen into it once for a pre-migration row (dirty).
fn frozen_rules(row: &mut DisciplineDayRow, clean_cfg: &DisciplineConfig) -> (DisciplineConfig, bool) {
    if let Some(ref json) = row.effective_rules_json {
        if let Ok(frozen) = serde_json::from_str::<DisciplineConfig>(json) {
            return (frozen.sanitized(), false);
        }
    }
    row.effective_rules_json = serde_json::to_string(clean_cfg).ok();
    (clean_cfg.clone(), true)
}

/// Finds the trading day `now_utc` belongs to, with its frozen rules, opening a new day when
/// the last one has ended. Mid-session edits to `cfg` never take effect until the next day.
///
/// A day's window (start and end, UTC) is saved when it opens. Until the clock passes the end of
/// the latest day, that day is today, whatever the timezone setting says now. So changing the
/// timezone, or setting the clock back, never reaches a fresh unlocked day. A new timezone only
/// shapes the next day, which starts where the last one ended.
fn load_or_freeze_day(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
) -> (DisciplineDayRow, DisciplineConfig, bool) {
    let clean_cfg = cfg.sanitized();
    let latest = db.latest_discipline_day();
    if let Some(mut row) = latest.clone() {
        if row.day_end_utc.is_some_and(|end| now_utc < end) {
            let (eff, dirty) = frozen_rules(&mut row, &clean_cfg);
            return (row, eff, dirty);
        }
    }

    let (date_key, tz_start) = local_day_bounds(now_utc, tz_offset_mins);
    let end = tz_start + 86_400;
    let start = latest
        .and_then(|r| r.day_end_utc)
        .map_or(tz_start, |prev_end| tz_start.max(prev_end));

    // A row for this date saved before days had windows: give it this one and keep its state.
    if let Some(mut row) = db.load_discipline_day(&date_key) {
        if row.day_end_utc.is_none() {
            row.day_start_utc = Some(start);
            row.day_end_utc = Some(end);
            let (eff, _) = frozen_rules(&mut row, &clean_cfg);
            return (row, eff, true);
        }
    }

    // This date already had a day of its own (the timezone moved back across midnight): new key.
    let mut key = date_key.clone();
    let mut n = 2;
    while db.load_discipline_day(&key).is_some() {
        key = format!("{date_key} ({n})");
        n += 1;
    }
    let json = serde_json::to_string(&clean_cfg).unwrap_or_default();
    (default_row(&key, json, start, end), clean_cfg, true)
}

/// Start (UTC) of the trading day `now_utc` belongs to, opening and saving it if it is new.
/// The day's realized P&L must be summed from here, not from a midnight recomputed from the
/// timezone setting, or a timezone change would shrink the losses the guard counts.
pub fn current_day_start(db: &Database, cfg: &DisciplineConfig, now_utc: i64, tz_offset_mins: i32) -> i64 {
    let (row, _, dirty) = load_or_freeze_day(db, cfg, now_utc, tz_offset_mins);
    if dirty {
        db.save_discipline_day(&row);
    }
    row.day_start_utc
        .unwrap_or_else(|| local_day_bounds(now_utc, tz_offset_mins).1)
}

/// Loads or initializes today's frozen Iron Guard snapshot on startup WITHOUT evaluating
/// automatic daily loss / ceiling / peak give-back lock triggers against a placeholder `$0.00`
/// realized P/L before MetaTrader 5 reports today's actual trades.
pub fn load_snapshot(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
) -> GuardSnapshot {
    let (row, eff, dirty) = load_or_freeze_day(db, cfg, now_utc, tz_offset_mins);
    if dirty {
        db.save_discipline_day(&row);
    }
    build_snapshot(&row, &eff, cfg, now_utc, Dollars::new(row.peak_pnl))
}

/// Evaluates and persists the Iron Guard state machine for the current day using today's frozen limits.
pub fn update_and_snapshot(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
    realized_today: Dollars,
    last_loss_utc: i64,
    consecutive_losses: i32,
) -> GuardSnapshot {
    let (mut row, eff, mut dirty) = load_or_freeze_day(db, cfg, now_utc, tz_offset_mins);

    if realized_today > Dollars::new(row.peak_pnl) {
        row.peak_pnl = realized_today.round_cents().get();
        dirty = true;
    }

    // Trigger post-loss cooldown once per newly observed losing trade
    if eff.loss_cooldown_secs > 0
        && last_loss_utc > row.last_seen_loss_utc
        && (now_utc - last_loss_utc) <= eff.loss_cooldown_secs
    {
        row.last_seen_loss_utc = last_loss_utc;
        let until = last_loss_utc + eff.loss_cooldown_secs;
        if until > row.cooldown_until_utc {
            row.cooldown_until_utc = until;
            let dur = if eff.loss_cooldown_secs >= 60 {
                format!("{}m", eff.loss_cooldown_secs / 60)
            } else {
                format!("{}s", eff.loss_cooldown_secs)
            };
            row.cooldown_reason = Some(if consecutive_losses >= 2 {
                format!("{consecutive_losses} consecutive losses — {dur} anti-tilt cooldown active")
            } else {
                format!("Loss closed — {dur} cooldown to prevent revenge-flipping")
            });
            dirty = true;
        }
    } else if last_loss_utc > row.last_seen_loss_utc {
        row.last_seen_loss_utc = last_loss_utc;
        dirty = true;
    }

    // Check automatic daily lock triggers using TODAY'S FROZEN `eff` limits!
    if !row.locked && row.override_count == 0 {
        let peak = Dollars::new(row.peak_pnl);
        if eff.daily_profit_ceiling > Dollars::ZERO && realized_today >= eff.daily_profit_ceiling {
            row.locked = true;
            row.lock_reason = Some(ceiling_text(realized_today, eff.daily_profit_ceiling));
            row.locked_at_utc = Some(now_utc);
            dirty = true;
        } else if eff.peak_lock_arm_at > Dollars::ZERO
            && eff.peak_giveback_limit > Dollars::ZERO
            && peak >= eff.peak_lock_arm_at
            && (peak - realized_today) >= eff.peak_giveback_limit
        {
            row.locked = true;
            row.lock_reason = Some(giveback_text(peak, realized_today));
            row.locked_at_utc = Some(now_utc);
            dirty = true;
        } else if eff.daily_loss_limit > Dollars::ZERO && realized_today <= -eff.daily_loss_limit {
            row.locked = true;
            row.lock_reason = Some(loss_text(realized_today, eff.daily_loss_limit));
            row.locked_at_utc = Some(now_utc);
            dirty = true;
        }
    }

    if dirty {
        db.save_discipline_day(&row);
    }

    build_snapshot(&row, &eff, cfg, now_utc, realized_today)
}

pub fn manual_lock_day(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
    realized_today: Dollars,
    reason: Option<String>,
) -> GuardSnapshot {
    let (mut row, eff, _) = load_or_freeze_day(db, cfg, now_utc, tz_offset_mins);
    if realized_today > Dollars::new(row.peak_pnl) {
        row.peak_pnl = realized_today.round_cents().get();
    }
    row.locked = true;
    row.locked_at_utc = Some(now_utc);
    row.lock_reason = Some(
        reason.unwrap_or_else(|| "Manually locked for the rest of the day — smart move.".into()),
    );
    db.save_discipline_day(&row);
    build_snapshot(&row, &eff, cfg, now_utc, realized_today)
}

pub fn override_lock(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
    realized_today: Dollars,
    phrase: &str,
) -> Result<GuardSnapshot, String> {
    let (mut row, eff, _) = load_or_freeze_day(db, cfg, now_utc, tz_offset_mins);
    // Check TODAY'S FROZEN `allow_override` so flipping allow_override mid-session cannot bypass a lock!
    if !eff.allow_override {
        return Err("Manual override is disabled for today (changes take effect next trading day).".into());
    }
    // One override a day. After it the automatic locks stay off, so a lock now was set again by
    // hand, and that one holds until the next trading day.
    if row.override_count >= 1 {
        return Err("Already overridden once today. This lock holds until the next trading day.".into());
    }
    if phrase.trim().to_uppercase() != UNLOCK_PHRASE {
        return Err(format!("Type exact phrase: {UNLOCK_PHRASE}"));
    }
    row.locked = false;
    row.lock_reason = None;
    row.locked_at_utc = None;
    row.cooldown_until_utc = 0;
    row.cooldown_reason = None;
    row.override_count += 1;
    db.save_discipline_day(&row);
    Ok(build_snapshot(&row, &eff, cfg, now_utc, realized_today))
}

pub fn check_order_allowed(
    snap: &GuardSnapshot,
    open_positions: usize,
    open_lots: Lots,
    order_volume: Lots,
    order_count: usize,
    has_stop_loss: bool,
    high_impact_news_in_mins: Option<i64>,
    volume_step: Lots,
) -> Result<(), String> {
    let eff = &snap.effective_rules;
    if snap.state == GuardStateKind::Locked {
        return Err(snap
            .lock_reason
            .clone()
            .unwrap_or_else(|| "Trading is locked by Iron Guard for today.".into()));
    }
    if snap.state == GuardStateKind::Cooldown && snap.cooldown_remaining_secs > 0 {
        return Err(format!(
            "Cooldown active ({}s remaining): {}",
            snap.cooldown_remaining_secs,
            snap.cooldown_reason.as_deref().unwrap_or("Wait before re-entering.")
        ));
    }
    if order_count < 1 || order_count > 20 {
        return Err("Order count must be between 1 and 20.".into());
    }
    if !order_volume.is_finite() || order_volume <= Lots::ZERO {
        return Err("Order volume must be a positive finite number.".into());
    }
    // Check per-order and per-batch caps BEFORE and AFTER broker-step rounding (closes rounding gap!)
    let snapped = order_volume.snap_half_up(volume_step);
    if !snapped.is_finite() || snapped <= Lots::ZERO {
        return Err("Order volume rounds to zero or invalid lot size.".into());
    }
    if order_volume.exceeds(eff.max_order_lots, 1e-9) || snapped.exceeds(eff.max_order_lots, 1e-9) {
        return Err(format!(
            "Lot cap: {:.2}L (snapped {:.2}L) exceeds max {:.2}L per order.",
            order_volume, snapped, eff.max_order_lots
        ));
    }
    let batch_lots = snapped.times(order_count);
    if order_volume.times(order_count).exceeds(eff.max_batch_lots, 1e-9) || batch_lots.exceeds(eff.max_batch_lots, 1e-9) {
        return Err(format!(
            "Batch lot cap: {:.2}L ({}x {:.2}L) exceeds max {:.2}L per batch.",
            batch_lots, order_count, snapped, eff.max_batch_lots
        ));
    }
    if eff.max_open_positions > 0 && open_positions + order_count > eff.max_open_positions {
        return Err(format!(
            "Iron Guard: max {} open positions allowed (currently {}, adding {}).",
            eff.max_open_positions, open_positions, order_count
        ));
    }
    let new_total_lots = open_lots + batch_lots;
    if eff.max_total_lots > Lots::ZERO && new_total_lots.exceeds(eff.max_total_lots, 1e-6) {
        return Err(format!(
            "Iron Guard: max {:.2} total lots allowed (would be {:.2} lots).",
            eff.max_total_lots, new_total_lots
        ));
    }
    if eff.require_stop_loss && !has_stop_loss {
        return Err("Iron Guard: Emergency Stop-Loss is required on every order.".into());
    }
    if eff.news_block_mins > 0 {
        if let Some(mins) = high_impact_news_in_mins {
            if mins.abs() <= eff.news_block_mins {
                return Err(format!(
                    "Iron Guard: High-impact USD news is {} min away (blocked within ±{}m).",
                    mins, eff.news_block_mins
                ));
            }
        }
    }
    Ok(())
}

/// Money with its sign: "+$134.58", "\u{2212}$146.08", "$0.00".
pub fn signed(d: Dollars) -> String {
    let c = d.round_cents().get();
    if c > 0.0 {
        format!("+${c:.2}")
    } else if c < 0.0 {
        format!("\u{2212}${:.2}", -c)
    } else {
        "$0.00".into()
    }
}

const CEILING_LOCK: &str = "Daily profit ceiling reached";
const GIVEBACK_LOCK: &str = "Peak Give-Back Lock triggered";
const LOSS_LOCK: &str = "Daily loss limit reached";

fn ceiling_text(realized: Dollars, ceiling: Dollars) -> String {
    format!("{CEILING_LOCK} ({} / {}). Lock in your monster day!", signed(realized), signed(ceiling))
}

fn giveback_text(peak: Dollars, realized: Dollars) -> String {
    format!("{GIVEBACK_LOCK}: peaked at {}, dropped ${:.2} to {}. Protect your green day!", signed(peak), (peak - realized).round_cents().get(), signed(realized))
}

fn loss_text(realized: Dollars, limit: Dollars) -> String {
    format!("{LOSS_LOCK} ({} / {}). Step away and come back fresh tomorrow.", signed(realized), signed(-limit))
}

/// An automatic lock's words, said for today's result now: every trade closed after the lock
/// fired counts, winners and losers (Mulla, 2026-12-11). A lock by hand keeps its own words.
fn live_reason(saved: Option<&str>, peak: Dollars, realized: Dollars, eff: &DisciplineConfig) -> Option<String> {
    let saved = saved?;
    Some(if saved.starts_with(GIVEBACK_LOCK) {
        giveback_text(peak, realized)
    } else if saved.starts_with(LOSS_LOCK) {
        loss_text(realized, eff.daily_loss_limit)
    } else if saved.starts_with(CEILING_LOCK) {
        ceiling_text(realized, eff.daily_profit_ceiling)
    } else {
        saved.to_string()
    })
}

fn build_snapshot(
    row: &DisciplineDayRow,
    eff: &DisciplineConfig,
    saved_cfg: &DisciplineConfig,
    now_utc: i64,
    realized_today: Dollars,
) -> GuardSnapshot {
    let peak = Dollars::new(row.peak_pnl);
    let giveback = (peak - realized_today).max(Dollars::ZERO);
    let peak_armed = eff.peak_lock_arm_at > Dollars::ZERO && peak >= eff.peak_lock_arm_at;
    let peak_floor = if peak_armed && eff.peak_giveback_limit > Dollars::ZERO {
        Some((peak - eff.peak_giveback_limit).round_cents())
    } else {
        None
    };

    let cooldown_rem = (row.cooldown_until_utc - now_utc).max(0);
    let target_hit = eff.daily_profit_target > Dollars::ZERO && realized_today >= eff.daily_profit_target;

    let state = if row.locked {
        GuardStateKind::Locked
    } else if cooldown_rem > 0 {
        GuardStateKind::Cooldown
    } else if target_hit {
        GuardStateKind::TargetReached
    } else {
        GuardStateKind::Open
    };

    let mut warnings = Vec::new();
    if target_hit && !row.locked {
        warnings.push(format!(
            "Daily profit target hit ({} / {}). Consider locking your day now.",
            signed(realized_today),
            signed(eff.daily_profit_target)
        ));
    }
    if let Some(floor) = peak_floor {
        let cushion = realized_today - floor;
        if cushion > Dollars::ZERO && cushion <= eff.peak_giveback_limit.scale(0.45) && !row.locked {
            warnings.push(format!(
                "Close to Peak Give-Back Lock: only ${:.2} above your {} floor.",
                cushion.round_cents().get(),
                signed(floor)
            ));
        }
    }
    if eff.daily_loss_limit > Dollars::ZERO && realized_today < Dollars::ZERO && !row.locked {
        let used_pct = (-realized_today).ratio(eff.daily_loss_limit) * 100.0;
        if used_pct >= 60.0 {
            warnings.push(format!(
                "Used {:.0}% of your daily loss limit ({} / {}).",
                used_pct,
                signed(realized_today),
                signed(-eff.daily_loss_limit)
            ));
        }
    }

    let pct = |num: f64, den: f64| -> f64 {
        if den <= 0.0 {
            0.0
        } else {
            ((num / den) * 100.0).clamp(0.0, 100.0)
        }
    };

    GuardSnapshot {
        day_key: row.day_key.clone(),
        can_trade: matches!(state, GuardStateKind::Open | GuardStateKind::TargetReached),
        state,
        realized_today: realized_today.round_cents(),
        peak_pnl: peak,
        giveback_from_peak: giveback.round_cents(),
        peak_lock_armed: peak_armed,
        peak_lock_floor: peak_floor,
        target_progress_pct: pct(realized_today.max(Dollars::ZERO).get(), eff.daily_profit_target.get()),
        ceiling_progress_pct: pct(realized_today.max(Dollars::ZERO).get(), eff.daily_profit_ceiling.get()),
        loss_progress_pct: pct((-realized_today).max(Dollars::ZERO).get(), eff.daily_loss_limit.get()),
        lock_reason: live_reason(row.lock_reason.as_deref(), peak, realized_today, eff),
        locked_at_utc: row.locked_at_utc,
        cooldown_remaining_secs: cooldown_rem,
        cooldown_reason: if cooldown_rem > 0 {
            row.cooldown_reason.clone()
        } else {
            None
        },
        override_count: row.override_count,
        allow_override: eff.allow_override,
        warnings,
        has_pending_rule_changes: eff.daily_limits_differ(saved_cfg),
        effective_rules: eff.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> Dollars {
        Dollars::new(v)
    }
    fn lot(v: f64) -> Lots {
        Lots::new(v)
    }

    fn temp_db(name: &str) -> Database {
        let p = std::env::temp_dir().join(format!("aurum_test_{}_{}.db", name, std::process::id()));
        let _ = std::fs::remove_file(&p);
        Database::open(&p).unwrap()
    }

    // 2026-12-09 20:00 at UTC+7. That day runs from DAY_START to DAY_END (UTC+7 midnights).
    const EVENING: i64 = 1_796_821_200;
    const DAY_START: i64 = 1_796_749_200;
    const DAY_END: i64 = 1_796_835_600;

    #[test]
    fn money_reads_with_its_sign() {
        assert_eq!(signed(usd(134.58)), "+$134.58");
        assert_eq!(signed(usd(-146.08)), "\u{2212}$146.08");
        assert_eq!(signed(usd(0.0)), "$0.00");
        assert_eq!(signed(usd(-0.001)), "$0.00");
    }

    #[test]
    fn a_lock_says_where_the_day_stands_now_not_where_it_stood_when_it_fired() {
        // Mulla's day on 2026-12-11: a peak of +$134.58, a close to -$18.58 that tripped the
        // give-back lock, then more closes, winners and losers, to -$146.08.
        let db = temp_db("live_reason");
        let cfg = DisciplineConfig { peak_lock_arm_at: usd(100.0), peak_giveback_limit: usd(60.0), daily_loss_limit: usd(100.0), ..DisciplineConfig::default() };
        update_and_snapshot(&db, &cfg, EVENING - 600, 420, usd(134.58), 0, 0);
        let fired = update_and_snapshot(&db, &cfg, EVENING - 300, 420, usd(-18.58), EVENING - 300, 1);
        assert_eq!(fired.state, GuardStateKind::Locked);
        assert_eq!(fired.lock_reason.as_deref(), Some("Peak Give-Back Lock triggered: peaked at +$134.58, dropped $153.16 to \u{2212}$18.58. Protect your green day!"));
        let later = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-146.08), EVENING, 2);
        assert_eq!(later.lock_reason.as_deref(), Some("Peak Give-Back Lock triggered: peaked at +$134.58, dropped $280.66 to \u{2212}$146.08. Protect your green day!"));
        // A winner after the lock counts too.
        let won = update_and_snapshot(&db, &cfg, EVENING + 60, 420, usd(-120.0), EVENING, 0);
        assert_eq!(won.lock_reason.as_deref(), Some("Peak Give-Back Lock triggered: peaked at +$134.58, dropped $254.58 to \u{2212}$120.00. Protect your green day!"));
        // The same for the loss limit, and a lock by hand keeps its own words.
        let db = temp_db("live_reason_loss");
        update_and_snapshot(&db, &cfg, EVENING - 300, 420, usd(-104.0), 0, 0);
        let s = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-146.08), 0, 0);
        assert_eq!(s.lock_reason.as_deref(), Some("Daily loss limit reached (\u{2212}$146.08 / \u{2212}$100.00). Step away and come back fresh tomorrow."));
        let db = temp_db("live_reason_hand");
        manual_lock_day(&db, &cfg, EVENING - 300, 420, usd(10.0), None);
        let s = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-50.0), 0, 0);
        assert_eq!(s.lock_reason.as_deref(), Some("Manually locked for the rest of the day \u{2014} smart move."));
    }

    #[test]
    fn todays_saved_false_lock_reads_the_real_day() {
        // The row the false $0.00 left on 2026-12-11: its words are rebuilt from the real result.
        let db = temp_db("false_zero_row");
        let cfg = DisciplineConfig { peak_lock_arm_at: usd(100.0), peak_giveback_limit: usd(60.0), daily_loss_limit: usd(100.0), ..DisciplineConfig::default() };
        update_and_snapshot(&db, &cfg, EVENING - 600, 420, usd(134.58), 0, 0);
        update_and_snapshot(&db, &cfg, EVENING - 300, 420, usd(0.0), 0, 0);
        let s = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-146.08), 0, 0);
        assert_eq!(s.lock_reason.as_deref(), Some("Peak Give-Back Lock triggered: peaked at +$134.58, dropped $280.66 to \u{2212}$146.08. Protect your green day!"));
    }

    #[test]
    fn a_timezone_change_inside_a_locked_day_keeps_the_lock() {
        let db = temp_db("tz_inside");
        let cfg = DisciplineConfig::default(); // loss limit 100, override off
        let locked = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-150.0), 0, 0);
        assert_eq!(locked.state, GuardStateKind::Locked);

        // Settings -> UTC+14 (a new date there) and UTC-12. The day and its start do not move,
        // and even a smaller realized figure cannot open it.
        for tz in [840, -720] {
            assert_eq!(current_day_start(&db, &cfg, EVENING, tz), DAY_START);
            let moved = update_and_snapshot(&db, &cfg, EVENING, tz, usd(-20.0), 0, 0);
            assert_eq!(moved.day_key, locked.day_key);
            assert_eq!(moved.state, GuardStateKind::Locked);
            assert!(!moved.can_trade);
        }
    }

    #[test]
    fn a_new_timezone_shapes_the_next_day_starting_where_today_ended() {
        let db = temp_db("tz_next");
        let cfg = DisciplineConfig::default();
        update_and_snapshot(&db, &cfg, EVENING, 420, usd(-150.0), 0, 0);

        // One minute after today's end, now on UTC+14: tomorrow opens, starting at today's end
        // (not at the earlier UTC+14 midnight) and ending at the next UTC+14 midnight.
        let next = DAY_END + 60;
        assert_eq!(current_day_start(&db, &cfg, next, 840), DAY_END);
        let row = db.latest_discipline_day().unwrap();
        assert_eq!(row.day_end_utc, Some(1_796_896_800));
        assert!(update_and_snapshot(&db, &cfg, next, 840, usd(0.0), 0, 0).can_trade);
    }

    #[test]
    fn moving_the_timezone_back_across_midnight_opens_a_new_day_under_a_new_key() {
        let db = temp_db("tz_back");
        let cfg = DisciplineConfig::default();
        let today = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-150.0), 0, 0);

        // After today ends, UTC-12 still calls it 2026-12-09: a separate day, starting at today's end.
        let next = DAY_END + 1800;
        let s = update_and_snapshot(&db, &cfg, next, -720, usd(0.0), 0, 0);
        assert_ne!(s.day_key, today.day_key);
        assert_eq!(current_day_start(&db, &cfg, next, -720), DAY_END);
        assert!(s.can_trade);
        // And the finished day keeps its lock.
        assert!(db.load_discipline_day(&today.day_key).unwrap().locked);
    }

    #[test]
    fn setting_the_clock_back_keeps_the_lock() {
        let db = temp_db("clock_back");
        let cfg = DisciplineConfig::default();
        update_and_snapshot(&db, &cfg, EVENING, 420, usd(-150.0), 0, 0);
        let earlier = update_and_snapshot(&db, &cfg, EVENING - 3 * 86_400, 420, usd(0.0), 0, 0);
        assert_eq!(earlier.state, GuardStateKind::Locked);
    }

    #[test]
    fn a_day_saved_before_windows_existed_keeps_its_lock() {
        let db = temp_db("pre_window");
        let cfg = DisciplineConfig::default();
        let mut old = default_row("2026-12-09", serde_json::to_string(&cfg).unwrap(), 0, 0);
        old.day_start_utc = None;
        old.day_end_utc = None;
        old.locked = true;
        old.lock_reason = Some("Daily loss limit reached".into());
        db.save_discipline_day(&old);

        let s = update_and_snapshot(&db, &cfg, EVENING, 420, usd(-150.0), 0, 0);
        assert_eq!(s.state, GuardStateKind::Locked);
        assert_eq!(current_day_start(&db, &cfg, EVENING, 420), DAY_START);
        let moved = update_and_snapshot(&db, &cfg, EVENING, 840, usd(-20.0), 0, 0);
        assert_eq!(moved.state, GuardStateKind::Locked);
    }

    #[test]
    fn peak_giveback_lock_triggers_accurately() {
        let db = temp_db("peak");
        let cfg = DisciplineConfig::default(); // arm at 100, giveback 60
        let now = 1_796_700_000;

        let s1 = update_and_snapshot(&db, &cfg, now, 420, usd(140.0), 0, 0);
        assert_eq!(s1.state, GuardStateKind::Open);
        assert!(s1.peak_lock_armed);
        assert_eq!(s1.peak_lock_floor, Some(usd(80.0)));

        // Drop $65 from peak -> $75 -> MUST LOCK
        let s2 = update_and_snapshot(&db, &cfg, now + 60, 420, usd(75.0), 0, 0);
        assert_eq!(s2.state, GuardStateKind::Locked);
        assert!(!s2.can_trade);
        assert!(check_order_allowed(&s2, 0, lot(0.0), lot(0.05), 1, true, None, lot(0.01)).is_err());
    }

    #[test]
    fn daily_ceiling_and_override_respect_frozen_allow_override() {
        let db = temp_db("ceil");
        let mut cfg = DisciplineConfig::default();
        cfg.allow_override = true;
        let now = 1_796_700_000;

        let s = update_and_snapshot(&db, &cfg, now, 420, usd(405.0), 0, 0);
        assert_eq!(s.state, GuardStateKind::Locked);

        // Wrong override phrase rejected; exact phrase unlocks when allow_override was frozen true
        assert!(override_lock(&db, &cfg, now + 10, 420, usd(405.0), "please").is_err());
        let u = override_lock(&db, &cfg, now + 10, 420, usd(405.0), UNLOCK_PHRASE).unwrap();
        assert!(u.can_trade);
        assert_eq!(u.override_count, 1);
    }

    #[test]
    fn a_lock_set_again_after_an_override_holds_for_the_day() {
        let db = temp_db("relock");
        let mut cfg = DisciplineConfig::default();
        cfg.allow_override = true;
        let now = 1_796_700_000;

        // The loss limit locks the day, and the first override opens it.
        let s = update_and_snapshot(&db, &cfg, now, 420, usd(-101.0), 0, 0);
        assert_eq!(s.state, GuardStateKind::Locked);
        let u = override_lock(&db, &cfg, now + 5, 420, usd(-101.0), UNLOCK_PHRASE).unwrap();
        assert!(u.can_trade);

        // After an override the automatic locks stay off: the trader chose to go on.
        let later = update_and_snapshot(&db, &cfg, now + 600, 420, usd(-300.0), 0, 0);
        assert!(later.can_trade);

        // Locking again by hand is final for the day, even with the exact phrase.
        let relocked = manual_lock_day(&db, &cfg, now + 700, 420, usd(-300.0), None);
        assert!(!relocked.can_trade);
        assert!(override_lock(&db, &cfg, now + 710, 420, usd(-300.0), UNLOCK_PHRASE).is_err());
        let still = update_and_snapshot(&db, &cfg, now + 720, 420, usd(-300.0), 0, 0);
        assert_eq!(still.state, GuardStateKind::Locked);

        // The next trading day starts open again.
        let tomorrow = update_and_snapshot(&db, &cfg, now + 86_400, 420, usd(0.0), 0, 0);
        assert!(tomorrow.can_trade);
    }

    #[test]
    fn loss_cooldown_blocks_revenge_flipping() {
        let db = temp_db("cool");
        let cfg = DisciplineConfig::default(); // 600s cooldown
        let now = 1_796_700_000;
        let s = update_and_snapshot(&db, &cfg, now, 420, usd(-25.0), now - 10, 1);
        assert_eq!(s.state, GuardStateKind::Cooldown);
        assert!(!s.can_trade);
        assert!(s.cooldown_remaining_secs >= 589);
        assert!(check_order_allowed(&s, 0, lot(0.0), lot(0.05), 1, true, None, lot(0.01)).is_err());
    }

    #[test]
    fn mid_session_rule_loosening_does_not_apply_until_next_day() {
        let db = temp_db("freeze_next_day");
        let mut start_cfg = DisciplineConfig::default();
        start_cfg.daily_loss_limit = usd(50.0);
        start_cfg.peak_giveback_limit = usd(30.0);
        start_cfg.allow_override = false;
        let day1 = 1_796_700_000;

        // Start of day 1 freezes $50 loss limit & allow_override=false
        let s0 = update_and_snapshot(&db, &start_cfg, day1, 420, usd(0.0), 0, 0);
        assert_eq!(s0.effective_rules.daily_loss_limit, usd(50.0));
        assert!(!s0.has_pending_rule_changes);

        // Mid-session attempt to loosen loss limit to $500 and enable override!
        let mut loosened = start_cfg.clone();
        loosened.daily_loss_limit = usd(500.0);
        loosened.peak_giveback_limit = usd(500.0);
        loosened.allow_override = true;

        // Dropping -$55 STILL locks today under the frozen $50 limit!
        let s1 = update_and_snapshot(&db, &loosened, day1 + 120, 420, usd(-55.0), 0, 0);
        assert_eq!(s1.state, GuardStateKind::Locked);
        assert!(!s1.can_trade);
        assert_eq!(s1.effective_rules.daily_loss_limit, usd(50.0));
        assert!(s1.has_pending_rule_changes);
        // Flipping allow_override=true mid-session STILL cannot unlock today!
        assert!(override_lock(&db, &loosened, day1 + 130, 420, usd(-55.0), UNLOCK_PHRASE).is_err());

        // Next trading day (+86400s): new rules take effect cleanly!
        let day2 = day1 + 86_400;
        let s2 = update_and_snapshot(&db, &loosened, day2, 420, usd(-55.0), 0, 0);
        assert_eq!(s2.state, GuardStateKind::Open);
        assert!(s2.can_trade);
        assert_eq!(s2.effective_rules.daily_loss_limit, usd(500.0));
        assert!(!s2.has_pending_rule_changes);
    }

    #[test]
    fn sanitized_caps_and_post_snap_lot_cap_catch_rounding_gap() {
        let mut bad = DisciplineConfig::default();
        bad.max_order_lots = lot(0.0);
        bad.max_batch_lots = lot(f64::NAN);
        bad.daily_loss_limit = usd(-10.0);
        let clean = bad.sanitized();
        assert_eq!(clean.max_order_lots, lot(2.0));
        assert_eq!(clean.max_batch_lots, lot(5.0));
        assert_eq!(clean.daily_loss_limit, usd(100.0));

        let db = temp_db("rounding_gap");
        let mut cfg = DisciplineConfig::default();
        cfg.max_order_lots = lot(0.20);
        cfg.max_batch_lots = lot(0.30);
        cfg.max_total_lots = lot(1.0);
        let now = 1_796_700_000;
        let snap = update_and_snapshot(&db, &cfg, now, 420, usd(0.0), 0, 0);

        // Broker step 0.05: 0.199 rounds half-up to 0.20 (allowed for 1 order)
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.199), 1, true, None, lot(0.05)).is_ok());
        // With step 0.05, 0.20 * 2 = 0.40 > 0.30 batch cap; even 0.149 rounds UP to 0.15 -> 2x0.15=0.30 ok,
        // while 0.175 rounds UP to 0.20 -> 2x0.20=0.40 > 0.30 MUST BE REJECTED!
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.175), 2, true, None, lot(0.05)).is_err());
        // With cap 0.19 and step 0.05, 0.18 <= 0.19 raw, but snaps UP to 0.20 > 0.19 -> MUST BE REJECTED!
        let db2 = temp_db("rounding_gap_single");
        let mut cfg2 = cfg.clone();
        cfg2.max_order_lots = lot(0.19);
        let snap2 = update_and_snapshot(&db2, &cfg2, now, 420, usd(0.0), 0, 0);
        assert!(check_order_allowed(&snap2, 0, lot(0.0), lot(0.18), 1, true, None, lot(0.05)).is_err());
        // NaN, 0, negative rejected
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(f64::NAN), 1, true, None, lot(0.01)).is_err());
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.0), 1, true, None, lot(0.01)).is_err());
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(-0.05), 1, true, None, lot(0.01)).is_err());
    }

    /// Lot sums drift in binary: six 0.01-lot positions add up to 0.060000000000000005, and three
    /// orders of 0.05 to 0.15000000000000002. Each cap compare keeps its tolerance, so an order that
    /// lands exactly on a cap is allowed and one step over it is not.
    #[test]
    fn an_order_that_lands_exactly_on_a_cap_is_allowed() {
        let db = temp_db("exact_caps");
        let mut cfg = DisciplineConfig::default();
        cfg.max_order_lots = lot(0.06);
        cfg.max_batch_lots = lot(0.15);
        cfg.max_total_lots = lot(0.21);
        cfg.max_open_positions = 20;
        let snap = update_and_snapshot(&db, &cfg, 1_796_700_000, 420, usd(0.0), 0, 0);
        let hundredths = |n: usize| -> Lots { vec![lot(0.01); n].into_iter().sum() };
        assert!(hundredths(6) > lot(0.06) && lot(0.05).times(3) > lot(0.15), "the drift this test is about");

        // Per order: six hundredths is the 0.06 cap.
        assert!(check_order_allowed(&snap, 0, lot(0.0), hundredths(6), 1, true, None, lot(0.01)).is_ok());
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.07), 1, true, None, lot(0.01)).is_err());
        // Per batch: three orders of 0.05 are the 0.15 cap.
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.05), 3, true, None, lot(0.01)).is_ok());
        assert!(check_order_allowed(&snap, 0, lot(0.0), lot(0.06), 3, true, None, lot(0.01)).is_err());
        // Total: six open hundredths plus that batch are the 0.21 cap.
        assert!(check_order_allowed(&snap, 6, hundredths(6), lot(0.05), 3, true, None, lot(0.01)).is_ok());
        assert!(check_order_allowed(&snap, 7, hundredths(7), lot(0.05), 3, true, None, lot(0.01)).is_err());
    }

    #[test]
    fn load_snapshot_does_not_trip_peak_lock_on_restart_with_zero_pnl() {
        let db = temp_db("restart_peak_lock");
        let mut cfg = DisciplineConfig::default();
        cfg.peak_lock_arm_at = usd(30.0);
        cfg.peak_giveback_limit = usd(20.0);
        let now = 1_796_700_000;
        // Green day reaches +$50 peak (armed; lock floor is +$30).
        let live = update_and_snapshot(&db, &cfg, now, 420, usd(50.0), 0, 0);
        assert!(live.can_trade);
        assert_eq!(live.peak_pnl, usd(50.0));

        // App restarts before MT5 connects: startup calls load_snapshot without live P&L.
        // Must NOT evaluate $0.00 against peak +$50 and permanently lock the day!
        let startup = load_snapshot(&db, &cfg, now + 60, 420);
        assert!(startup.can_trade, "startup load_snapshot must not trip peak lock: {startup:?}");
        assert_eq!(startup.state, GuardStateKind::Open);
        assert_eq!(startup.peak_pnl, usd(50.0));

        // Once live P&L actually drops to +$25 (<= $30 floor), evaluate DOES trip the lock.
        let tripped = update_and_snapshot(&db, &cfg, now + 120, 420, usd(25.0), 0, 0);
        assert!(!tripped.can_trade);
        assert_eq!(tripped.state, GuardStateKind::Locked);
    }
}

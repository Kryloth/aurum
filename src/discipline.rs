use crate::config::DisciplineConfig;
use crate::db::{Database, DisciplineDayRow};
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
    pub realized_today: f64,
    pub peak_pnl: f64,
    pub giveback_from_peak: f64,
    pub peak_lock_armed: bool,
    pub peak_lock_floor: Option<f64>,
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

fn default_row(day_key: &str, frozen_json: String) -> DisciplineDayRow {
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
    }
}

/// Loads today's discipline row and its frozen daily rules.
/// Once frozen for `day_key`, mid-session edits to `cfg` NEVER take effect until the next trading day.
fn load_or_freeze_day(
    db: &Database,
    cfg: &DisciplineConfig,
    day_key: &str,
) -> (DisciplineDayRow, DisciplineConfig, bool) {
    let clean_cfg = cfg.sanitized();
    if let Some(mut row) = db.load_discipline_day(day_key) {
        if let Some(ref json) = row.effective_rules_json {
            if let Ok(frozen) = serde_json::from_str::<DisciplineConfig>(json) {
                return (row, frozen.sanitized(), false);
            }
        }
        // Backfill frozen rules once for a pre-migration row
        row.effective_rules_json = serde_json::to_string(&clean_cfg).ok();
        return (row, clean_cfg, true);
    }
    let json = serde_json::to_string(&clean_cfg).unwrap_or_default();
    (default_row(day_key, json), clean_cfg, true)
}

/// Half-up broker volume snap (mirrors mt5_bridge.py `snap_volume` so Rust catches rounding gaps too).
pub fn snap_volume_half_up(volume: f64, step: f64) -> f64 {
    if !volume.is_finite() || step <= 0.0 || !step.is_finite() {
        return volume;
    }
    let ratio = volume / step;
    let rounded = (ratio + 0.5 + 1e-12).floor();
    ((rounded * step) * 1e8).round() / 1e8
}

/// Evaluates and persists the Iron Guard state machine for the current day using today's frozen limits.
pub fn update_and_snapshot(
    db: &Database,
    cfg: &DisciplineConfig,
    now_utc: i64,
    tz_offset_mins: i32,
    realized_today: f64,
    last_loss_utc: i64,
    consecutive_losses: i32,
) -> GuardSnapshot {
    let (day_key, _) = local_day_bounds(now_utc, tz_offset_mins);
    let (mut row, eff, mut dirty) = load_or_freeze_day(db, cfg, &day_key);

    if realized_today > row.peak_pnl {
        row.peak_pnl = (realized_today * 100.0).round() / 100.0;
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
            row.cooldown_reason = Some(if consecutive_losses >= 2 {
                format!(
                    "{} consecutive losses — {}m anti-tilt cooldown active",
                    consecutive_losses,
                    eff.loss_cooldown_secs / 60
                )
            } else {
                format!(
                    "Loss closed — {}m cooldown to prevent revenge-flipping",
                    eff.loss_cooldown_secs / 60
                )
            });
            dirty = true;
        }
    } else if last_loss_utc > row.last_seen_loss_utc {
        row.last_seen_loss_utc = last_loss_utc;
        dirty = true;
    }

    // Check automatic daily lock triggers using TODAY'S FROZEN `eff` limits!
    if !row.locked && row.override_count == 0 {
        if eff.daily_profit_ceiling > 0.0 && realized_today >= eff.daily_profit_ceiling {
            row.locked = true;
            row.lock_reason = Some(format!(
                "Daily profit ceiling reached (+${:.2} / +${:.2}). Lock in your monster day!",
                realized_today, eff.daily_profit_ceiling
            ));
            row.locked_at_utc = Some(now_utc);
            dirty = true;
        } else if eff.peak_lock_arm_at > 0.0
            && eff.peak_giveback_limit > 0.0
            && row.peak_pnl >= eff.peak_lock_arm_at
            && (row.peak_pnl - realized_today) >= eff.peak_giveback_limit
        {
            row.locked = true;
            row.lock_reason = Some(format!(
                "Peak Give-Back Lock triggered: peaked at +${:.2}, dropped ${:.2} to +${:.2}. Protect your green day!",
                row.peak_pnl,
                row.peak_pnl - realized_today,
                realized_today
            ));
            row.locked_at_utc = Some(now_utc);
            dirty = true;
        } else if eff.daily_loss_limit > 0.0 && realized_today <= -eff.daily_loss_limit {
            row.locked = true;
            row.lock_reason = Some(format!(
                "Daily loss limit reached (${:.2} / -${:.2}). Step away and come back fresh tomorrow.",
                realized_today, eff.daily_loss_limit
            ));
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
    realized_today: f64,
    reason: Option<String>,
) -> GuardSnapshot {
    let (day_key, _) = local_day_bounds(now_utc, tz_offset_mins);
    let (mut row, eff, _) = load_or_freeze_day(db, cfg, &day_key);
    if realized_today > row.peak_pnl {
        row.peak_pnl = (realized_today * 100.0).round() / 100.0;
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
    realized_today: f64,
    phrase: &str,
) -> Result<GuardSnapshot, String> {
    let (day_key, _) = local_day_bounds(now_utc, tz_offset_mins);
    let (mut row, eff, _) = load_or_freeze_day(db, cfg, &day_key);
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
    open_lots: f64,
    order_volume: f64,
    order_count: usize,
    has_stop_loss: bool,
    high_impact_news_in_mins: Option<i64>,
    volume_step: f64,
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
    if !order_volume.is_finite() || order_volume <= 0.0 {
        return Err("Order volume must be a positive finite number.".into());
    }
    // Check per-order and per-batch caps BEFORE and AFTER broker-step rounding (closes rounding gap!)
    let snapped = snap_volume_half_up(order_volume, volume_step);
    if !snapped.is_finite() || snapped <= 0.0 {
        return Err("Order volume rounds to zero or invalid lot size.".into());
    }
    if order_volume > eff.max_order_lots + 1e-9 || snapped > eff.max_order_lots + 1e-9 {
        return Err(format!(
            "Lot cap: {:.2}L (snapped {:.2}L) exceeds max {:.2}L per order.",
            order_volume, snapped, eff.max_order_lots
        ));
    }
    let batch_lots = snapped * (order_count as f64);
    if order_volume * (order_count as f64) > eff.max_batch_lots + 1e-9
        || batch_lots > eff.max_batch_lots + 1e-9
    {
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
    if eff.max_total_lots > 0.0 && new_total_lots > eff.max_total_lots + 1e-6 {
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

fn build_snapshot(
    row: &DisciplineDayRow,
    eff: &DisciplineConfig,
    saved_cfg: &DisciplineConfig,
    now_utc: i64,
    realized_today: f64,
) -> GuardSnapshot {
    let giveback = (row.peak_pnl - realized_today).max(0.0);
    let peak_armed = eff.peak_lock_arm_at > 0.0 && row.peak_pnl >= eff.peak_lock_arm_at;
    let peak_floor = if peak_armed && eff.peak_giveback_limit > 0.0 {
        Some(((row.peak_pnl - eff.peak_giveback_limit) * 100.0).round() / 100.0)
    } else {
        None
    };

    let cooldown_rem = (row.cooldown_until_utc - now_utc).max(0);
    let target_hit = eff.daily_profit_target > 0.0 && realized_today >= eff.daily_profit_target;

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
            "Daily profit target hit (+${:.2} / +${:.2}). Consider locking your day now.",
            realized_today, eff.daily_profit_target
        ));
    }
    if let Some(floor) = peak_floor {
        let cushion = realized_today - floor;
        if cushion > 0.0 && cushion <= eff.peak_giveback_limit * 0.45 && !row.locked {
            warnings.push(format!(
                "Close to Peak Give-Back Lock: only ${:.2} above your +${:.2} floor.",
                cushion, floor
            ));
        }
    }
    if eff.daily_loss_limit > 0.0 && realized_today < 0.0 && !row.locked {
        let used_pct = (-realized_today / eff.daily_loss_limit) * 100.0;
        if used_pct >= 60.0 {
            warnings.push(format!(
                "Used {:.0}% of your daily loss limit (${:.2} / -${:.2}).",
                used_pct, realized_today, eff.daily_loss_limit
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
        realized_today: (realized_today * 100.0).round() / 100.0,
        peak_pnl: row.peak_pnl,
        giveback_from_peak: (giveback * 100.0).round() / 100.0,
        peak_lock_armed: peak_armed,
        peak_lock_floor: peak_floor,
        target_progress_pct: pct(realized_today.max(0.0), eff.daily_profit_target),
        ceiling_progress_pct: pct(realized_today.max(0.0), eff.daily_profit_ceiling),
        loss_progress_pct: pct((-realized_today).max(0.0), eff.daily_loss_limit),
        lock_reason: row.lock_reason.clone(),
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

    fn temp_db(name: &str) -> Database {
        let p = std::env::temp_dir().join(format!("aurum_test_{}_{}.db", name, std::process::id()));
        let _ = std::fs::remove_file(&p);
        Database::open(&p).unwrap()
    }

    #[test]
    fn peak_giveback_lock_triggers_accurately() {
        let db = temp_db("peak");
        let cfg = DisciplineConfig::default(); // arm at 100, giveback 60
        let now = 1_796_700_000;

        let s1 = update_and_snapshot(&db, &cfg, now, 420, 140.0, 0, 0);
        assert_eq!(s1.state, GuardStateKind::Open);
        assert!(s1.peak_lock_armed);
        assert_eq!(s1.peak_lock_floor, Some(80.0));

        // Drop $65 from peak -> $75 -> MUST LOCK
        let s2 = update_and_snapshot(&db, &cfg, now + 60, 420, 75.0, 0, 0);
        assert_eq!(s2.state, GuardStateKind::Locked);
        assert!(!s2.can_trade);
        assert!(check_order_allowed(&s2, 0, 0.0, 0.05, 1, true, None, 0.01).is_err());
    }

    #[test]
    fn daily_ceiling_and_override_respect_frozen_allow_override() {
        let db = temp_db("ceil");
        let mut cfg = DisciplineConfig::default();
        cfg.allow_override = true;
        let now = 1_796_700_000;

        let s = update_and_snapshot(&db, &cfg, now, 420, 405.0, 0, 0);
        assert_eq!(s.state, GuardStateKind::Locked);

        // Wrong override phrase rejected; exact phrase unlocks when allow_override was frozen true
        assert!(override_lock(&db, &cfg, now + 10, 420, 405.0, "please").is_err());
        let u = override_lock(&db, &cfg, now + 10, 420, 405.0, UNLOCK_PHRASE).unwrap();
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
        let s = update_and_snapshot(&db, &cfg, now, 420, -101.0, 0, 0);
        assert_eq!(s.state, GuardStateKind::Locked);
        let u = override_lock(&db, &cfg, now + 5, 420, -101.0, UNLOCK_PHRASE).unwrap();
        assert!(u.can_trade);

        // After an override the automatic locks stay off: the trader chose to go on.
        let later = update_and_snapshot(&db, &cfg, now + 600, 420, -300.0, 0, 0);
        assert!(later.can_trade);

        // Locking again by hand is final for the day, even with the exact phrase.
        let relocked = manual_lock_day(&db, &cfg, now + 700, 420, -300.0, None);
        assert!(!relocked.can_trade);
        assert!(override_lock(&db, &cfg, now + 710, 420, -300.0, UNLOCK_PHRASE).is_err());
        let still = update_and_snapshot(&db, &cfg, now + 720, 420, -300.0, 0, 0);
        assert_eq!(still.state, GuardStateKind::Locked);

        // The next trading day starts open again.
        let tomorrow = update_and_snapshot(&db, &cfg, now + 86_400, 420, 0.0, 0, 0);
        assert!(tomorrow.can_trade);
    }

    #[test]
    fn loss_cooldown_blocks_revenge_flipping() {
        let db = temp_db("cool");
        let cfg = DisciplineConfig::default(); // 600s cooldown
        let now = 1_796_700_000;
        let s = update_and_snapshot(&db, &cfg, now, 420, -25.0, now - 10, 1);
        assert_eq!(s.state, GuardStateKind::Cooldown);
        assert!(!s.can_trade);
        assert!(s.cooldown_remaining_secs >= 589);
        assert!(check_order_allowed(&s, 0, 0.0, 0.05, 1, true, None, 0.01).is_err());
    }

    #[test]
    fn mid_session_rule_loosening_does_not_apply_until_next_day() {
        let db = temp_db("freeze_next_day");
        let mut start_cfg = DisciplineConfig::default();
        start_cfg.daily_loss_limit = 50.0;
        start_cfg.peak_giveback_limit = 30.0;
        start_cfg.allow_override = false;
        let day1 = 1_796_700_000;

        // Start of day 1 freezes $50 loss limit & allow_override=false
        let s0 = update_and_snapshot(&db, &start_cfg, day1, 420, 0.0, 0, 0);
        assert_eq!(s0.effective_rules.daily_loss_limit, 50.0);
        assert!(!s0.has_pending_rule_changes);

        // Mid-session attempt to loosen loss limit to $500 and enable override!
        let mut loosened = start_cfg.clone();
        loosened.daily_loss_limit = 500.0;
        loosened.peak_giveback_limit = 500.0;
        loosened.allow_override = true;

        // Dropping -$55 STILL locks today under the frozen $50 limit!
        let s1 = update_and_snapshot(&db, &loosened, day1 + 120, 420, -55.0, 0, 0);
        assert_eq!(s1.state, GuardStateKind::Locked);
        assert!(!s1.can_trade);
        assert_eq!(s1.effective_rules.daily_loss_limit, 50.0);
        assert!(s1.has_pending_rule_changes);
        // Flipping allow_override=true mid-session STILL cannot unlock today!
        assert!(override_lock(&db, &loosened, day1 + 130, 420, -55.0, UNLOCK_PHRASE).is_err());

        // Next trading day (+86400s): new rules take effect cleanly!
        let day2 = day1 + 86_400;
        let s2 = update_and_snapshot(&db, &loosened, day2, 420, -55.0, 0, 0);
        assert_eq!(s2.state, GuardStateKind::Open);
        assert!(s2.can_trade);
        assert_eq!(s2.effective_rules.daily_loss_limit, 500.0);
        assert!(!s2.has_pending_rule_changes);
    }

    #[test]
    fn sanitized_caps_and_post_snap_lot_cap_catch_rounding_gap() {
        let mut bad = DisciplineConfig::default();
        bad.max_order_lots = 0.0;
        bad.max_batch_lots = f64::NAN;
        bad.daily_loss_limit = -10.0;
        let clean = bad.sanitized();
        assert_eq!(clean.max_order_lots, 2.0);
        assert_eq!(clean.max_batch_lots, 5.0);
        assert_eq!(clean.daily_loss_limit, 100.0);

        let db = temp_db("rounding_gap");
        let mut cfg = DisciplineConfig::default();
        cfg.max_order_lots = 0.20;
        cfg.max_batch_lots = 0.30;
        cfg.max_total_lots = 1.0;
        let now = 1_796_700_000;
        let snap = update_and_snapshot(&db, &cfg, now, 420, 0.0, 0, 0);

        // Broker step 0.05: 0.199 rounds half-up to 0.20 (allowed for 1 order)
        assert!(check_order_allowed(&snap, 0, 0.0, 0.199, 1, true, None, 0.05).is_ok());
        // With step 0.05, 0.20 * 2 = 0.40 > 0.30 batch cap; even 0.149 rounds UP to 0.15 -> 2x0.15=0.30 ok,
        // while 0.175 rounds UP to 0.20 -> 2x0.20=0.40 > 0.30 MUST BE REJECTED!
        assert!(check_order_allowed(&snap, 0, 0.0, 0.175, 2, true, None, 0.05).is_err());
        // With cap 0.19 and step 0.05, 0.18 <= 0.19 raw, but snaps UP to 0.20 > 0.19 -> MUST BE REJECTED!
        let db2 = temp_db("rounding_gap_single");
        let mut cfg2 = cfg.clone();
        cfg2.max_order_lots = 0.19;
        let snap2 = update_and_snapshot(&db2, &cfg2, now, 420, 0.0, 0, 0);
        assert!(check_order_allowed(&snap2, 0, 0.0, 0.18, 1, true, None, 0.05).is_err());
        // NaN, 0, negative rejected
        assert!(check_order_allowed(&snap, 0, 0.0, f64::NAN, 1, true, None, 0.01).is_err());
        assert!(check_order_allowed(&snap, 0, 0.0, 0.0, 1, true, None, 0.01).is_err());
        assert!(check_order_allowed(&snap, 0, 0.0, -0.05, 1, true, None, 0.01).is_err());
    }
}

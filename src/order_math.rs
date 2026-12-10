//! Order level maths shared by the chart and the ticket: where a dollar amount puts an order's
//! target or stop, what a level is worth, and whether the broker accepts a stop there.
//!
//! The bridge prices levels the same way (`_level_from` in `assets/mt5_bridge.py`): the
//! amounts are per order, so a level sits `dollars / (lots x value_per_lot)` from the entry,
//! snapped to the tick size. `value_per_lot` is the account-currency gain per $1 of gold move
//! per lot (100 on a 100-ounce contract).
//!
//! These are the only places a dollar amount becomes a price (`level_for_amount`) and a price
//! becomes dollars (`amount_at`). This file depends on nothing but `std` and the money types:
//! `tests/compile_fail` includes it as is.

use crate::model::money::{Dollars, Lots, Price};

/// Which protective level of an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    /// Take profit.
    Target,
    /// Stop loss.
    Stop,
}

impl Level {
    pub fn short(self) -> &'static str {
        match self {
            Level::Target => "TP",
            Level::Stop => "SL",
        }
    }
}

/// `price` rounded to the nearest multiple of `tick` (unchanged when `tick` is not positive).
pub fn snap_to_tick(price: Price, tick: f64) -> Price {
    let p = price.get();
    if tick > 0.0 {
        // Round twice: to the tick, then away the float noise of the multiplication.
        Price::new(((p / tick).round() * tick * 1e6).round() / 1e6)
    } else {
        price
    }
}

/// The price where an order of `lots` entered at `entry` gains (`Target`) or loses (`Stop`)
/// `dollars`: entry +/- dollars / (lots x value_per_lot), snapped to `tick`.
pub fn level_for_amount(buy: bool, lots: Lots, entry: Price, dollars: Dollars, level: Level, value_per_lot: f64, tick: f64) -> Price {
    let per_dollar = lots.get() * value_per_lot;
    if per_dollar <= 0.0 {
        return entry;
    }
    let toward_profit = if buy { 1.0 } else { -1.0 };
    let sign = match level {
        Level::Target => toward_profit,
        Level::Stop => -toward_profit,
    };
    snap_to_tick(Price::new(entry.get() + sign * dollars.get() / per_dollar), tick)
}

/// What the order gains (positive) or loses (negative) if price reaches `at`.
pub fn amount_at(buy: bool, lots: Lots, entry: Price, at: Price, value_per_lot: f64) -> Dollars {
    let (entry, at) = (entry.get(), at.get());
    let moved = if buy { at - entry } else { entry - at };
    Dollars::new(moved * lots.get() * value_per_lot)
}

/// Whether the broker accepts a target or stop at `price` for an open position, as MetaTrader
/// checks it: a buy closes at the bid, a sell at the ask, and the level must lie on its own
/// side of that price, at least `stops_level` away (a price distance: dollars of gold move).
pub fn check_stop_distance(buy: bool, level: Level, price: Price, bid: Price, ask: Price, stops_level: f64) -> Result<(), String> {
    let (price, close_at) = (price.get(), if buy { bid } else { ask }.get());
    // How far the level sits on its own side of the closing price (negative: wrong side).
    let room = match (level, buy) {
        (Level::Target, true) | (Level::Stop, false) => price - close_at,
        (Level::Target, false) | (Level::Stop, true) => close_at - price,
    };
    let what = match level {
        Level::Target => "target",
        Level::Stop => "stop",
    };
    if room <= 0.0 {
        return Err(format!("That {what} is on the wrong side of the price, so it was not moved."));
    }
    if room + 1e-9 < stops_level {
        return Err(format!(
            "That {what} is closer to the price than the broker allows (${stops_level:.2}), so it was not moved."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: f64) -> Price {
        Price::new(v)
    }
    fn d(v: f64) -> Dollars {
        Dollars::new(v)
    }
    fn l(v: f64) -> Lots {
        Lots::new(v)
    }

    #[test]
    fn the_preview_sits_where_the_order_target_will_be() {
        // Mulla's case: 0.05 lots, a $25 target, buy at the ask 3,773.60: 25 / (0.05 x 100) =
        // $5 above the entry.
        assert_eq!(level_for_amount(true, l(0.05), p(3773.60), d(25.0), Level::Target, 100.0, 0.01), p(3778.60));
        // The stop of the same order at $35 is $7 below.
        assert_eq!(level_for_amount(true, l(0.05), p(3773.60), d(35.0), Level::Stop, 100.0, 0.01), p(3766.60));
        // A sell enters at the bid; its target is below and its stop above.
        assert_eq!(level_for_amount(false, l(0.10), p(3773.46), d(25.0), Level::Target, 100.0, 0.01), p(3770.96));
        assert_eq!(level_for_amount(false, l(0.10), p(3773.46), d(35.0), Level::Stop, 100.0, 0.01), p(3776.96));
    }

    #[test]
    fn levels_snap_to_the_tick_size() {
        // $10 on 0.03 lots is $3.3333 away: 3,776.9333 snaps to 3,776.93 (tick 0.01) and to
        // 3,776.95 (tick 0.05).
        assert_eq!(level_for_amount(true, l(0.03), p(3773.60), d(10.0), Level::Target, 100.0, 0.01), p(3776.93));
        assert_eq!(level_for_amount(true, l(0.03), p(3773.60), d(10.0), Level::Target, 100.0, 0.05), p(3776.95));
        assert_eq!(snap_to_tick(p(3773.456), 0.001), p(3773.456));
        assert_eq!(snap_to_tick(p(3773.456), 0.0), p(3773.456));
    }

    #[test]
    fn a_level_is_worth_what_the_move_to_it_is_worth() {
        assert!((amount_at(true, l(0.05), p(3773.60), p(3778.60), 100.0).get() - 25.0).abs() < 1e-9);
        assert!((amount_at(true, l(0.05), p(3773.60), p(3766.60), 100.0).get() + 35.0).abs() < 1e-9);
        assert!((amount_at(false, l(0.03), p(3779.85), p(3769.85), 100.0).get() - 30.0).abs() < 1e-9);
        // And back: the amount of a level gives the level.
        let level = level_for_amount(false, l(0.07), p(3773.46), d(42.0), Level::Stop, 100.0, 0.01);
        assert!((amount_at(false, l(0.07), p(3773.46), level, 100.0).get() + 42.0).abs() < 0.01 * 0.07 * 100.0);
    }

    #[test]
    fn stops_must_clear_the_brokers_distance_from_the_closing_price() {
        let (bid, ask) = (p(3773.46), p(3773.60));
        // A buy closes at the bid: its target above, its stop below.
        assert!(check_stop_distance(true, Level::Target, p(3775.00), bid, ask, 0.0).is_ok());
        assert!(check_stop_distance(true, Level::Stop, p(3770.00), bid, ask, 0.0).is_ok());
        assert!(check_stop_distance(true, Level::Target, p(3773.00), bid, ask, 0.0).unwrap_err().contains("wrong side"));
        assert!(check_stop_distance(true, Level::Stop, p(3773.50), bid, ask, 0.0).unwrap_err().contains("wrong side"));
        // A sell closes at the ask: its target below, its stop above.
        assert!(check_stop_distance(false, Level::Target, p(3773.50), bid, ask, 0.0).is_ok());
        assert!(check_stop_distance(false, Level::Stop, p(3773.50), bid, ask, 0.0).unwrap_err().contains("wrong side"));
        // Stops level $0.50: 3,773.96 is 0.50 above the bid (allowed), 3,773.95 is not.
        assert!(check_stop_distance(true, Level::Target, p(3773.96), bid, ask, 0.50).is_ok());
        let err = check_stop_distance(true, Level::Target, p(3773.95), bid, ask, 0.50).unwrap_err();
        assert!(err.contains("closer to the price than the broker allows ($0.50)"), "{err}");
        // For a sell the distance counts from the ask.
        assert!(check_stop_distance(false, Level::Stop, p(3774.10), bid, ask, 0.50).is_ok());
        assert!(check_stop_distance(false, Level::Stop, p(3774.09), bid, ask, 0.50).is_err());
    }
}

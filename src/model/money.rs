//! Distinct types for the three numbers that decide or send an order, so one can never be passed
//! where another belongs: the ticket once drew a dollar amount as a price distance.
//!
//! - `Price`: a gold price in quote currency per ounce (3,773.460).
//! - `Dollars`: an amount of account money (a target, a stop, a daily limit, a P/L).
//! - `Lots`: an order size in lots (0.05).
//!
//! Every crossing to or from `f64` is a visible call: `new` in, `get` out. A dollar amount becomes
//! a price only in `order_math::level_for_amount`, and a price becomes dollars only in
//! `order_math::amount_at`. Serialized, each is a bare number (`#[serde(transparent)]`), so files
//! and bridge messages are unchanged.
//!
//! This file depends on nothing but `std` and `serde`: `tests/compile_fail` includes it as is.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

macro_rules! money_type {
    ($name:ident, $what:literal) => {
        #[doc = $what]
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(f64);

        impl $name {
            pub const ZERO: $name = $name(0.0);

            pub const fn new(value: f64) -> Self {
                $name(value)
            }

            pub const fn get(self) -> f64 {
                self.0
            }

            pub fn is_finite(self) -> bool {
                self.0.is_finite()
            }
        }

        /// Formats like the `f64` inside, so `{:.2}` keeps working.
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    };
}

/// Sums and differences of the same kind of number.
macro_rules! additive {
    ($name:ident) => {
        impl Add for $name {
            type Output = $name;
            fn add(self, rhs: $name) -> $name {
                $name(self.0 + rhs.0)
            }
        }
        impl Sub for $name {
            type Output = $name;
            fn sub(self, rhs: $name) -> $name {
                $name(self.0 - rhs.0)
            }
        }
        impl AddAssign for $name {
            fn add_assign(&mut self, rhs: $name) {
                self.0 += rhs.0;
            }
        }
        impl SubAssign for $name {
            fn sub_assign(&mut self, rhs: $name) {
                self.0 -= rhs.0;
            }
        }
        impl Sum for $name {
            fn sum<I: Iterator<Item = $name>>(iter: I) -> $name {
                $name(iter.map(|v| v.0).sum())
            }
        }
        impl<'a> Sum<&'a $name> for $name {
            fn sum<I: Iterator<Item = &'a $name>>(iter: I) -> $name {
                $name(iter.map(|v| v.0).sum())
            }
        }
    };
}

money_type!(Price, "A gold price, quote currency per ounce. It has no arithmetic: see the module docs.");
money_type!(Dollars, "An amount of account money.");
money_type!(Lots, "An order size in lots.");
additive!(Dollars);
additive!(Lots);

impl Neg for Dollars {
    type Output = Dollars;
    fn neg(self) -> Dollars {
        Dollars(-self.0)
    }
}

impl Dollars {
    pub fn abs(self) -> Dollars {
        Dollars(self.0.abs())
    }

    pub fn max(self, other: Dollars) -> Dollars {
        Dollars(self.0.max(other.0))
    }

    pub fn min(self, other: Dollars) -> Dollars {
        Dollars(self.0.min(other.0))
    }

    /// A share of this amount, such as the guard's 45% of a limit.
    pub fn scale(self, factor: f64) -> Dollars {
        Dollars(self.0 * factor)
    }

    /// Rounded to whole cents, halves away from zero (`f64::round`).
    pub fn round_cents(self) -> Dollars {
        Dollars((self.0 * 100.0).round() / 100.0)
    }

    /// How many times `other` fits in this amount.
    pub fn ratio(self, other: Dollars) -> f64 {
        self.0 / other.0
    }
}

impl Lots {
    /// The size of `count` orders of this size each.
    pub fn times(self, count: usize) -> Lots {
        Lots(self.0 * count as f64)
    }

    /// True when this size is over `cap` by more than `eps` (each cap keeps its own tolerance).
    pub fn exceeds(self, cap: Lots, eps: f64) -> bool {
        self.0 > cap.0 + eps
    }

    /// Snapped half-up to the broker's volume `step` (mirrors `snap_volume` in
    /// `assets/mt5_bridge.py`); a non-finite size or step, or a step that is not positive, leaves
    /// the size as it is.
    pub fn snap_half_up(self, step: Lots) -> Lots {
        let (volume, step) = (self.0, step.0);
        if !volume.is_finite() || step <= 0.0 || !step.is_finite() {
            return self;
        }
        let rounded = (volume / step + 0.5 + 1e-12).floor();
        Lots(((rounded * step) * 1e8).round() / 1e8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_in_and_out_unchanged() {
        assert_eq!(Price::new(3773.46).get(), 3773.46);
        assert_eq!(Dollars::new(-12.5).get(), -12.5);
        assert_eq!(Lots::new(0.05).get(), 0.05);
        assert_eq!(Dollars::ZERO.get(), 0.0);
        assert!(!Price::new(f64::NAN).is_finite());
    }

    #[test]
    fn display_follows_the_number_inside() {
        assert_eq!(format!("{:.2}", Dollars::new(46.0)), "46.00");
        assert_eq!(format!("{:.3}", Price::new(3775.2)), "3775.200");
        assert_eq!(Lots::new(0.1).to_string(), "0.1");
    }

    #[test]
    fn dollars_add_subtract_negate_and_sum() {
        let (a, b) = (Dollars::new(30.0), Dollars::new(12.5));
        assert_eq!(a + b, Dollars::new(42.5));
        assert_eq!(a - b, Dollars::new(17.5));
        assert_eq!(-a, Dollars::new(-30.0));
        let mut c = a;
        c += b;
        c -= Dollars::new(2.5);
        assert_eq!(c, Dollars::new(40.0));
        assert_eq!([a, b].iter().sum::<Dollars>(), Dollars::new(42.5));
        assert_eq!([a, b].into_iter().sum::<Dollars>(), Dollars::new(42.5));
    }

    #[test]
    fn dollars_compare_scale_round_and_divide() {
        assert!(Dollars::new(-5.0) < Dollars::ZERO);
        assert_eq!(Dollars::new(-7.25).abs(), Dollars::new(7.25));
        assert_eq!(Dollars::new(3.0).max(Dollars::new(4.0)), Dollars::new(4.0));
        assert_eq!(Dollars::new(3.0).min(Dollars::new(4.0)), Dollars::new(3.0));
        // The guard's warning share: 45% of a $100 limit is $45.
        assert_eq!(Dollars::new(100.0).scale(0.45), Dollars::new(45.0));
        assert_eq!(Dollars::new(1.005 + 1e-9).round_cents(), Dollars::new(1.01));
        assert_eq!(Dollars::new(-2.346).round_cents(), Dollars::new(-2.35));
        assert_eq!(Dollars::new(30.0).ratio(Dollars::new(12.0)), 2.5);
    }

    #[test]
    fn lots_add_batch_and_compare_with_a_tolerance() {
        let five_hundredths: Lots = vec![Lots::new(0.01); 5].into_iter().sum();
        assert!(!five_hundredths.exceeds(Lots::new(0.05), 1e-9), "0.01 x 5 lands on a 0.05 cap");
        assert!(Lots::new(0.06).exceeds(Lots::new(0.05), 1e-9));
        assert_eq!(Lots::new(0.05).times(3).get(), 0.05 * 3.0);
        assert_eq!(Lots::new(0.25) + Lots::new(0.5) - Lots::new(0.5), Lots::new(0.25));
    }

    #[test]
    fn lots_snap_half_up_to_the_volume_step() {
        let step = Lots::new(0.01);
        assert_eq!(Lots::new(0.057).snap_half_up(step), Lots::new(0.06));
        assert_eq!(Lots::new(0.055).snap_half_up(step), Lots::new(0.06), "a half goes up");
        assert_eq!(Lots::new(0.054).snap_half_up(step), Lots::new(0.05));
        // 0.145 / 0.01 is 14.499999999999998 in f64: a half still goes up, as in the bridge.
        assert_eq!(Lots::new(0.145).snap_half_up(step), Lots::new(0.15));
        assert_eq!(Lots::new(0.05).snap_half_up(Lots::ZERO), Lots::new(0.05), "no step, no snap");
        assert!(Lots::new(f64::NAN).snap_half_up(step).get().is_nan());
    }
}

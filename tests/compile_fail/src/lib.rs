//! Aurum's money types and order maths, compiled as they are, with the ticket preview's old
//! mistake written against them behind a feature: it must not compile.
//! `tests/architecture_boundaries.rs` keeps both files free of anything this crate lacks.

pub mod model {
    #[path = "../../../../src/model/money.rs"]
    pub mod money;
}

#[path = "../../../src/order_math.rs"]
pub mod order_math;

use model::money::{Dollars, Lots, Price};
use order_math::{level_for_amount, Level};

/// The right way: a $25 target on 0.05 lots bought at the entry.
pub fn target_for(entry: Price, amount: Dollars) -> Price {
    level_for_amount(true, Lots::new(0.05), entry, amount, Level::Target, 100.0, 0.01)
}

/// The amount where the entry belongs, and the entry where the amount belongs. Expected: E0308.
#[cfg(feature = "bad")]
pub fn swapped(entry: Price, amount: Dollars) -> Price {
    level_for_amount(true, Lots::new(0.05), amount, entry, Level::Target, 100.0, 0.01)
}

/// The preview's mistake itself: a dollar amount drawn as a price distance. Expected: E0369.
#[cfg(feature = "bad-add")]
pub fn dollars_as_distance(entry: Price, amount: Dollars) -> Price {
    entry + amount
}

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::decimal::Decimal;

/// Why a balance could not be moved.
///
/// Every one of these is reachable from an ordinary trading strategy asking for more than it has,
/// so they are errors to be reported back through the broker rather than reasons to abort a run.
#[derive(Debug, Error, PartialEq)]
pub enum HoldingError {
    #[error("insufficient free collateral: needed {needed}, have {available}")]
    InsufficientFree { needed: Decimal, available: Decimal },

    #[error("insufficient frozen collateral: needed {needed}, have {available}")]
    InsufficientFrozen { needed: Decimal, available: Decimal },

    #[error("amount is not a usable quantity: {0}")]
    InvalidAmount(Decimal),
}

/// What an account holds of one asset.
///
/// Both figures are exact. A balance is what the next sale is sized from, and a balance that is a hair under what the fills add up to
/// sells one step less than the account holds.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct Holding {
    /// The amount of the asset currently held, which is not reserved for any open orders and can
    /// be used for new trades.
    free_collateral: Decimal,

    /// The amount of the asset currently reserved for open orders and cannot be used for new
    /// trades.
    frozen_collateral: Decimal,
}

impl std::ops::Add for Holding {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            free_collateral: self.free_collateral + other.free_collateral,
            frozen_collateral: self.frozen_collateral + other.frozen_collateral,
        }
    }
}

/// An amount that may be moved: not negative.
fn checked(amount: Decimal) -> Result<Decimal, HoldingError> {
    if amount.is_negative() {
        return Err(HoldingError::InvalidAmount(amount));
    }
    Ok(amount)
}

impl Holding {
    pub fn new(free_collateral: Decimal) -> Self {
        Self {
            free_collateral,
            frozen_collateral: Decimal::ZERO,
        }
    }

    pub fn free(&self) -> Decimal {
        self.free_collateral
    }

    pub fn frozen(&self) -> Decimal {
        self.frozen_collateral
    }

    pub fn sum(&self) -> Decimal {
        self.free_collateral + self.frozen_collateral
    }

    /// Moves collateral out of the free balance and reserves it.
    pub fn freeze(&mut self, amount: Decimal) -> Result<(), HoldingError> {
        let amount = checked(amount)?;
        if amount > self.free_collateral {
            return Err(HoldingError::InsufficientFree {
                needed: amount,
                available: self.free_collateral,
            });
        }
        self.free_collateral -= amount;
        self.frozen_collateral += amount;
        Ok(())
    }

    /// Returns reserved collateral to the free balance.
    pub fn unfreeze(&mut self, amount: Decimal) -> Result<(), HoldingError> {
        let amount = checked(amount)?;
        if amount > self.frozen_collateral {
            return Err(HoldingError::InsufficientFrozen {
                needed: amount,
                available: self.frozen_collateral,
            });
        }
        self.free_collateral += amount;
        self.frozen_collateral -= amount;
        Ok(())
    }

    pub fn decrease(&mut self, amount: Decimal) -> Result<(), HoldingError> {
        let amount = checked(amount)?;
        if amount > self.free_collateral {
            return Err(HoldingError::InsufficientFree {
                needed: amount,
                available: self.free_collateral,
            });
        }
        self.free_collateral -= amount;
        Ok(())
    }

    pub fn increase(&mut self, amount: Decimal) -> Result<(), HoldingError> {
        self.free_collateral += checked(amount)?;
        Ok(())
    }

    pub fn change(&mut self, amount: Decimal) -> Result<(), HoldingError> {
        if amount.is_negative() {
            self.decrease(-amount)
        } else {
            self.increase(amount)
        }
    }

    /// Whether this holding could give up `amount` of free collateral.
    pub fn covers(&self, amount: Decimal) -> bool {
        !amount.is_negative() && self.free_collateral >= amount
    }

    /// The holding valued at `price`: both balances times it, exactly.
    pub fn quote(&self, price: Decimal) -> Holding {
        Holding {
            free_collateral: self.free_collateral * price,
            frozen_collateral: self.frozen_collateral * price,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// Ten purchases of 0.00002 and a sale of what they add up to leave nothing, where `f64` leaves a remainder or comes up short.
    #[test]
    fn a_balance_is_exactly_what_its_movements_add_up_to() {
        let mut holding = Holding::default();
        for _ in 0..10 {
            holding.increase(d("0.00002")).unwrap();
        }
        assert_eq!(holding.free(), d("0.0002"));
        holding.freeze(d("0.0002")).unwrap();
        assert_eq!((holding.free(), holding.frozen()), (Decimal::ZERO, d("0.0002")));
        holding.unfreeze(d("0.0002")).unwrap();
        holding.decrease(d("0.0002")).unwrap();
        assert_eq!(holding, Holding::default());
        assert_eq!(
            holding.decrease(d("0.00001")),
            Err(HoldingError::InsufficientFree {
                needed: d("0.00001"),
                available: Decimal::ZERO
            })
        );
        assert_eq!(holding.increase(d("-1")), Err(HoldingError::InvalidAmount(d("-1"))));
    }

    #[test]
    fn a_holding_is_written_with_its_amounts_as_text() {
        let mut holding = Holding::new(d("1.50000000"));
        holding.freeze(d("0.5")).unwrap();
        let json = serde_json::to_string(&holding).unwrap();
        assert_eq!(json, r#"{"free_collateral":"1.00000000","frozen_collateral":"0.5"}"#);
        assert_eq!(serde_json::from_str::<Holding>(&json).unwrap(), holding);
    }
}

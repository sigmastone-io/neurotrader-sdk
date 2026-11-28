// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Why a balance could not be moved.
///
/// Every one of these is reachable from an ordinary trading strategy asking for more than it has,
/// so they are errors to be reported back through the broker rather than reasons to abort a run.
#[derive(Debug, Error, PartialEq)]
pub enum HoldingError {
    #[error("insufficient free collateral: needed {needed}, have {available}")]
    InsufficientFree { needed: f64, available: f64 },

    #[error("insufficient frozen collateral: needed {needed}, have {available}")]
    InsufficientFrozen { needed: f64, available: f64 },

    #[error("amount is not a usable quantity: {0}")]
    InvalidAmount(f64),
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct Holding {
    /// The amount of the asset currently held, which is not reserved for any open orders and can
    /// be used for new trades.
    free_collateral: f64,

    /// The amount of the asset currently reserved for open orders and cannot be used for new
    /// trades.
    frozen_collateral: f64,
}

impl Default for Holding {
    fn default() -> Self {
        Self {
            free_collateral: 0.0,
            frozen_collateral: 0.0,
        }
    }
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

/// An amount that may be moved: finite and not negative. A NaN slipping into a balance is
/// unrecoverable — every later comparison against it silently answers `false` — so it is rejected
/// at the boundary.
fn checked(amount: f64) -> Result<f64, HoldingError> {
    if !amount.is_finite() || amount < 0.0 {
        return Err(HoldingError::InvalidAmount(amount));
    }
    Ok(amount)
}

impl Holding {
    pub fn new(free_collateral: f64) -> Self {
        Self {
            free_collateral,
            frozen_collateral: 0.0,
        }
    }

    pub fn free(&self) -> f64 {
        self.free_collateral
    }

    pub fn frozen(&self) -> f64 {
        self.frozen_collateral
    }

    pub fn sum(&self) -> f64 {
        self.free_collateral + self.frozen_collateral
    }

    /// Moves collateral out of the free balance and reserves it.
    pub fn freeze(&mut self, amount: f64) -> Result<(), HoldingError> {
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
    pub fn unfreeze(&mut self, amount: f64) -> Result<(), HoldingError> {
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

    pub fn decrease(&mut self, amount: f64) -> Result<(), HoldingError> {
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

    pub fn increase(&mut self, amount: f64) -> Result<(), HoldingError> {
        self.free_collateral += checked(amount)?;
        Ok(())
    }

    pub fn change(&mut self, amount: f64) -> Result<(), HoldingError> {
        if !amount.is_finite() {
            return Err(HoldingError::InvalidAmount(amount));
        }
        if amount < 0.0 { self.decrease(-amount) } else { self.increase(amount) }
    }

    /// Whether this holding could give up `amount` of free collateral.
    pub fn covers(&self, amount: f64) -> bool {
        amount.is_finite() && amount >= 0.0 && self.free_collateral >= amount
    }

    pub fn quote(&self, price: f64) -> Holding {
        Holding {
            free_collateral: self.free_collateral * price,
            frozen_collateral: self.frozen_collateral * price,
        }
    }
}

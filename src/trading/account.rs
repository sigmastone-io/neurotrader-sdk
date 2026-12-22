// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What an algorithm is shown of its account beyond the balances: what it owes, what it is worth
//! net of that, how close it is to being liquidated, and what leverage the simulation offers.
//!
//! The balances alone describe a spot account completely, because a spot account can only spend
//! what it holds. A margin account cannot be read off them: the same balances with a loan behind
//! them are a different position, and a strategy that cannot see the loan cannot size a trade, cannot
//! manage its risk, and will be liquidated by a constraint it was never told about. This is the view
//! that closes that gap, handed to [`Adapter::step`](crate::quant::algorithm::Adapter::step) beside
//! the holdings on every candle.
//!
//! **It is a view, not a handle.** Nothing here borrows, repays or changes leverage. Borrowing rides
//! on the order ([`Order::with_leverage`](crate::trading::Order::with_leverage)), repayment is
//! automatic, and the levels on offer are the simulation's configuration.
//!
//! **It is derived, not stored.** Every figure is one the broker already computes to value the
//! account at this candle, in the run's reporting asset and at this candle's prices. A strategy that
//! recomputes them from the holdings will get the same numbers; one that keeps its own copy will
//! eventually disagree with the broker's, and the broker's is the one that liquidates.
//!
//! **The money is exact and the ratios are not.** Assets, liabilities, equity, what is owed and the settled cash are amounts an
//! algorithm sizes a loan from and the broker checks an order against, so both sides hold the same [`Decimal`]. The margin level, the
//! three bars and the leverage levels are ratios and stay `f64`.

use std::collections::HashMap;

use neurotrader_market_data::AssetId;
use serde::{Deserialize, Serialize};

use crate::decimal::Decimal;

/// What the account owes in one asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Liability {
    /// Principal owed, in the asset.
    pub borrowed: Decimal,
    /// Interest accrued on it and not yet paid, in the same asset. Repayment settles this first.
    pub interest: Decimal,
}

impl Liability {
    /// Principal and interest together, in the asset.
    pub fn total(&self) -> Decimal {
        self.borrowed + self.interest
    }

    /// Whether anything at all is owed.
    pub fn is_zero(&self) -> bool {
        !self.total().is_positive()
    }
}

/// The margin rules a simulation runs under, as far as an algorithm needs to know them.
///
/// Absent from the view on a spot account, where none of this applies. Thresholds are **margin
/// levels**: the account's total assets divided by its total liabilities, both in the reporting
/// asset, the way the venue the model is drawn from states them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarginTerms {
    /// The leverage an order may ask for, above the spot level of `1.0`, in ascending order. An
    /// order asking for a level that is not here is rejected; `1.0` is always accepted.
    pub leverage_levels: Vec<f64>,
    /// The margin level at or below which the broker raises a margin call. A call changes nothing by
    /// itself: it is this view's [`margin_call`](AccountView::margin_call) flag, a journal row and
    /// an event, and whether a strategy reacts to it is the strategy's business.
    pub margin_call_level: f64,
    /// The margin level the account has to recover past before a raised call clears, above the call
    /// level so a level oscillating around the bar does not raise a call every other candle.
    pub normal_level: f64,
    /// The margin level at or below which the broker liquidates: cancels every live order, closes
    /// the exposure at market, charges the liquidation fee and repays the loans from the proceeds.
    pub liquidation_level: f64,
}

impl MarginTerms {
    /// Whether an order at `leverage` would be accepted on these terms. `1.0` always is.
    pub fn offers(&self, leverage: f64) -> bool {
        leverage == 1.0 || self.leverage_levels.contains(&leverage)
    }

    /// The highest leverage on offer, `1.0` when the list is empty.
    pub fn max_leverage(&self) -> f64 {
        self.leverage_levels.iter().copied().fold(1.0, f64::max)
    }
}

/// The cash of an account whose sales settle later, as a stock broker's cash account does.
///
/// A sale's proceeds are part of the cash at once but cannot be spent freely until they settle (one
/// business day after the trade on US equities). Buying with unsettled proceeds and selling that
/// purchase before they settle is a good-faith violation, which the broker restricts the account
/// for, so a strategy on such an account sizes its buys from [`settled`](Self::settled), which is
/// also what the engine holds it to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settlement {
    /// Cash that may be spent, in the reporting asset.
    pub settled: Decimal,
    /// Proceeds of sales that have not settled yet, in the reporting asset.
    pub unsettled: Decimal,
}

/// The account as the broker values it at this candle, beyond the per-asset balances.
///
/// Every money figure is in the run's reporting asset, converted the way the account's net worth is
/// (direct pairs only; an asset no pair reaches contributes nothing, to assets and liabilities
/// alike). On a spot account — a simulation with no margin block — this is still coherent: no
/// liabilities, an infinite margin level, no terms, and a strategy written for margin that reads it
/// will find it cannot borrow rather than misbehave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountView {
    /// Everything held, free and frozen, valued in the reporting asset. What net worth was before
    /// the account could owe anything.
    pub assets: Decimal,
    /// Everything owed — principal and accrued interest — valued the same way.
    pub liabilities: Decimal,
    /// `assets - liabilities`: what the account is actually worth, and what a margin run reports as
    /// its net worth. May be negative between a gap and the liquidation that follows it.
    pub equity: Decimal,
    /// `assets / liabilities`, the figure the call and liquidation thresholds are stated against.
    /// Positive infinity when nothing is owed.
    pub margin_level: f64,
    /// Whether a margin call is currently raised. Edge-triggered with hysteresis: set when the level
    /// falls to the call threshold, cleared once it recovers past the normal level.
    pub margin_call: bool,
    /// Whether the account has been liquidated at least once in this run.
    pub liquidated: bool,
    /// What is owed, per asset. Empty when nothing is.
    pub borrowings: HashMap<AssetId, Liability>,
    /// The margin rules, or `None` on a spot account.
    pub terms: Option<MarginTerms>,
    /// The cash split by settlement, or `None` where trades settle at once (a crypto account, and a
    /// simulation, which does not model settlement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<Settlement>,
}

impl Default for AccountView {
    /// A spot account holding nothing: no liabilities, an infinite margin level, no terms.
    fn default() -> Self {
        Self {
            assets: Decimal::ZERO,
            liabilities: Decimal::ZERO,
            equity: Decimal::ZERO,
            margin_level: f64::INFINITY,
            margin_call: false,
            liquidated: false,
            borrowings: HashMap::new(),
            terms: None,
            settlement: None,
        }
    }
}

impl AccountView {
    /// Whether this account can borrow at all.
    pub fn is_margin_account(&self) -> bool {
        self.terms.is_some()
    }

    /// Whether an order at `leverage` would be accepted as far as the level goes. `1.0` always is;
    /// anything else needs a margin account that offers it.
    pub fn offers(&self, leverage: f64) -> bool {
        match &self.terms {
            Some(terms) => terms.offers(leverage),
            None => leverage == 1.0,
        }
    }

    /// What is owed in `asset`, zero when nothing is.
    pub fn liability(&self, asset: &AssetId) -> Liability {
        self.borrowings.get(asset).copied().unwrap_or_default()
    }

    /// How much more the account could borrow, in the reporting asset, with an order at `leverage`.
    ///
    /// The broker accepts a loan while the liabilities after it stay within `equity * (leverage -
    /// 1)`, so this is that bound less what is already owed, floored at zero. It is the capacity for
    /// the *loan*, not for the order: an order borrows only what the free balance cannot deliver, so
    /// a buy may be larger than this by the cash already held. Zero on a spot account, for a level
    /// not on offer, and whenever equity is not positive.
    ///
    /// The level is read as the decimal it was written as (`3.3` is three and three tenths), so the
    /// figure is exact and is the one the broker holds the loan to.
    pub fn borrowing_capacity(&self, leverage: f64) -> Decimal {
        if !self.offers(leverage) || leverage <= 1.0 || !self.equity.is_positive() {
            return Decimal::ZERO;
        }
        let Some(level) = Decimal::from_f64(leverage) else {
            return Decimal::ZERO;
        };
        self.equity
            .checked_mul(level - Decimal::ONE)
            .and_then(|bound| bound.checked_sub(self.liabilities))
            .map_or(Decimal::ZERO, |capacity| capacity.max(Decimal::ZERO))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn the_capacity_for_a_loan_is_exact() {
        let view = AccountView {
            assets: d("1500"),
            liabilities: d("500"),
            equity: d("1000"),
            margin_level: 3.0,
            terms: Some(MarginTerms {
                leverage_levels: vec![2.0, 3.3],
                margin_call_level: 1.3,
                normal_level: 1.5,
                liquidation_level: 1.1,
            }),
            ..AccountView::default()
        };
        assert_eq!(view.borrowing_capacity(2.0), d("500"));
        assert_eq!(
            view.borrowing_capacity(3.3),
            d("1800"),
            "3.3 - 1 is 2.3 exactly here, and 2.3000000000000003 in f64"
        );
        assert_eq!(view.borrowing_capacity(5.0), Decimal::ZERO, "a level that is not on offer");
        assert_eq!(view.borrowing_capacity(1.0), Decimal::ZERO);
        assert_eq!(
            AccountView::default().borrowing_capacity(2.0),
            Decimal::ZERO,
            "a spot account borrows nothing"
        );
        assert!(Liability::default().is_zero());
        assert_eq!(
            Liability {
                borrowed: d("0.5"),
                interest: d("0.00000001")
            }
            .total(),
            d("0.50000001")
        );
    }
}

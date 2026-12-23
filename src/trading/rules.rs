// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The rules a venue holds the orders of one instrument to, and the exact operations an algorithm decides with.
//!
//! A venue publishes a tick for prices, a step for quantities and minimums for both, and refuses an order that breaks one. It never
//! rounds for the sender. An algorithm that sizes an order without them finds out at the venue, so the host hands the rules of every
//! instrument to the algorithm before its first candle ([`Adapter::rules`](crate::quant::algorithm::Adapter::rules)), and the broker
//! applies the same rules to what the algorithm sends.
//!
//! In a live run they are the rules the venue session read when it opened. In a backtest they are the venue's published rules for the
//! instrument, so a backtest refuses what the venue would refuse.
//!
//! # An instrument without rules says so
//!
//! Not every source of data names a venue's rules. Such an instrument has no tick and no step, and an operation that needs one answers
//! [`RulesError::NoTick`] or [`RulesError::NoStep`]. Nothing here assumes a value, because an assumed step is a rule the venue never
//! made.
//!
//! # Each operation has one definition
//!
//! The operations are defined mathematically and not by an implementation, so that the SDKs of other languages give the same answer.
//! Each one is on [`InstrumentRules`], and the definitions are on the methods.

use serde::{Deserialize, Serialize};

use crate::decimal::{Decimal, Rounding, ToDecimal};

/// Why an operation on an instrument has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RulesError {
    #[error("the instrument has no price tick")]
    NoTick,

    #[error("the instrument has no quantity step")]
    NoStep,

    #[error("the value has no decimal form")]
    NotANumber,

    #[error("a price must be above zero")]
    PriceNotPositive,

    #[error("the result does not fit in a decimal")]
    Overflow,
}

/// The finer tick of a low price, where a venue's grid depends on the price.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinerTick {
    /// The price below which the finer tick applies.
    pub below: Decimal,
    pub tick: Decimal,
}

/// The rules of one instrument, as its venue publishes them. Every value a venue did not publish is `None`.
///
/// Across the plugin boundary these travel once, in the JSON of `Setup`, with every amount as decimal text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstrumentRules {
    /// The grid a price of an order must sit on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_tick: Option<Decimal>,

    /// The finer grid of a low price. US stocks move in cents from one dollar up and in hundredths of a cent under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_tick_below: Option<FinerTick>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_min: Option<Decimal>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_max: Option<Decimal>,

    /// The grid a quantity of an order must sit on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_step: Option<Decimal>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_min: Option<Decimal>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_max: Option<Decimal>,

    /// The smallest notional (price times quantity) of an order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notional_min: Option<Decimal>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notional_max: Option<Decimal>,

    /// Whether the smallest notional holds for a market order too, which has no price of its own and is judged at the last price.
    #[serde(default)]
    pub notional_applies_to_market: bool,

    /// How many decimal places a balance of the base asset has, which bounds a fee taken in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_places: Option<u32>,

    /// How many decimal places a balance of the quote asset has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote_places: Option<u32>,
}

impl InstrumentRules {
    /// The rules of an instrument whose venue published none.
    pub fn none() -> Self {
        Self::default()
    }

    /// Whether the venue published a tick or a step at all.
    pub fn is_empty(&self) -> bool {
        self.price_tick.is_none() && self.quantity_step.is_none()
    }

    /// The tick that applies at `price`: the finer one below its threshold, the ordinary one from there up.
    pub fn tick_at(&self, price: Decimal) -> Result<Decimal, RulesError> {
        match self.price_tick_below {
            Some(finer) if price < finer.below => Ok(finer.tick),
            _ => self.price_tick.ok_or(RulesError::NoTick),
        }
    }

    /// The largest multiple of the step that is not above `quantity`.
    ///
    /// A quantity is floored and never rounded up, so a buy never spends more than was meant and a sell never delivers more than is held.
    /// What is left of a sale is under one step and stays in the account.
    pub fn floor_quantity(&self, quantity: Decimal) -> Result<Decimal, RulesError> {
        let step = self.quantity_step.ok_or(RulesError::NoStep)?;
        quantity.to_multiple(step, Rounding::Down).ok_or(RulesError::Overflow)
    }

    /// The multiple of the tick that applies at `value`, in the direction given.
    ///
    /// This is how a value that came from an indicator, or from a division, becomes the price of an order. `value` is a [`Decimal`] or an
    /// `f64`. A stop computed as `50599.99999999999` is `50600` on a tick of `0.01` with [`Rounding::Nearest`].
    ///
    /// The broker never moves a price itself: a price off the grid is refused, since a moved price is a different order. The direction is
    /// therefore the algorithm's to choose, and it chooses it here.
    pub fn price(&self, value: impl ToDecimal, rounding: Rounding) -> Result<Decimal, RulesError> {
        let value = value.to_decimal().ok_or(RulesError::NotANumber)?;
        let tick = self.tick_at(value)?;
        value.to_multiple(tick, rounding).ok_or(RulesError::Overflow)
    }

    /// Whether `price` is a multiple of the tick that applies at it.
    pub fn is_on_tick(&self, price: Decimal) -> Result<bool, RulesError> {
        Ok(price.is_multiple_of(self.tick_at(price)?))
    }

    /// The exact product of a quantity and a price.
    pub fn notional(&self, quantity: Decimal, price: Decimal) -> Result<Decimal, RulesError> {
        quantity.checked_mul(price).ok_or(RulesError::Overflow)
    }

    /// What one order can sell of `balance` at `price`: the balance floored to the step and held to the largest quantity, or `None` where
    /// that is under the smallest quantity or its notional at `price` is under the smallest notional.
    ///
    /// This is the answer to "sell everything". The remainder under one step stays in the account, and `None` says that what is held is
    /// dust the venue will not take.
    pub fn sellable(&self, balance: Decimal, price: Decimal) -> Result<Option<Decimal>, RulesError> {
        let quantity = self.capped(self.floor_quantity(balance)?)?;
        self.orderable(quantity, price)
    }

    /// The largest quantity on the step grid whose notional at `price` is not above `cash`, held to the largest quantity, or `None` where
    /// that is under the smallest quantity or the smallest notional.
    ///
    /// A fee the venue takes in the quote asset is not in this figure. An algorithm that buys with everything keeps its own margin for
    /// it.
    pub fn affordable(&self, cash: Decimal, price: Decimal) -> Result<Option<Decimal>, RulesError> {
        if !price.is_positive() {
            return Err(RulesError::PriceNotPositive);
        }
        let step = self.quantity_step.ok_or(RulesError::NoStep)?;
        let mut quantity = self.floor_quantity(cash.checked_div(price).ok_or(RulesError::Overflow)?)?;
        // The quotient is rounded to 28 digits and may have reached a step the cash does not pay for.
        while quantity.is_positive() && self.notional(quantity, price)? > cash {
            quantity = quantity.checked_sub(step).ok_or(RulesError::Overflow)?;
        }
        let quantity = self.capped(quantity)?;
        self.orderable(quantity, price)
    }

    /// `quantity` held to the largest quantity of one order, on the step grid.
    fn capped(&self, quantity: Decimal) -> Result<Decimal, RulesError> {
        match self.quantity_max {
            Some(max) if quantity > max => self.floor_quantity(max),
            _ => Ok(quantity),
        }
    }

    /// `quantity` where the venue takes an order of it at `price`, and `None` where it does not.
    fn orderable(&self, quantity: Decimal, price: Decimal) -> Result<Option<Decimal>, RulesError> {
        if !quantity.is_positive() || self.quantity_min.is_some_and(|min| quantity < min) {
            return Ok(None);
        }
        if let Some(min) = self.notional_min
            && self.notional(quantity, price)? < min
        {
            return Ok(None);
        }
        Ok(Some(quantity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// BTCUSDT on Binance, as its exchange information gave the filters on 2026-10-09.
    fn btcusdt() -> InstrumentRules {
        InstrumentRules {
            price_tick: Some(d("0.01")),
            price_tick_below: None,
            price_min: Some(d("0.01")),
            price_max: Some(d("1000000")),
            quantity_step: Some(d("0.00001")),
            quantity_min: Some(d("0.00001")),
            quantity_max: Some(d("9000")),
            notional_min: Some(d("5")),
            notional_max: Some(d("9000000")),
            notional_applies_to_market: true,
            base_places: Some(8),
            quote_places: Some(8),
        }
    }

    /// Both cases of the report this module answers, as an algorithm meets them.
    #[test]
    fn the_two_cases_of_the_report_decide_as_the_venue_does() {
        let rules = btcusdt();

        // A balance of 0.00029 is 29 steps, and all of it can be sold at 50,600.
        assert_eq!(rules.floor_quantity(d("0.00029")), Ok(d("0.00029")));
        assert_eq!(rules.sellable(d("0.00029"), d("50600")), Ok(Some(d("0.00029"))));
        // A balance a hair under 0.0002 is 19 steps, and the remainder stays.
        assert_eq!(rules.floor_quantity(d("0.0001999999999")), Ok(d("0.00019")));

        // A stop computed in `f64` lands on the tick it was meant for, and a close of exactly that price reaches it.
        let computed = 55_000.0 * (1.0 - 2.0 * (1.0 - 48_000.0 / 50_000.0));
        let stop = rules.price(computed, Rounding::Nearest).unwrap();
        assert_eq!(stop, d("50600"));
        assert!(d("50600.00") <= stop);
    }

    #[test]
    fn a_price_goes_to_the_tick_in_the_direction_named() {
        let rules = btcusdt();
        assert_eq!(rules.price(d("50000.005"), Rounding::Down), Ok(d("50000")));
        assert_eq!(rules.price(d("50000.005"), Rounding::Up), Ok(d("50000.01")));
        assert_eq!(rules.price(d("50000.005"), Rounding::Nearest), Ok(d("50000.01")));
        assert_eq!(rules.price(50_000.004, Rounding::Nearest), Ok(d("50000")));
        assert_eq!(rules.price(f64::NAN, Rounding::Nearest), Err(RulesError::NotANumber));
        assert_eq!(rules.is_on_tick(d("50000.01")), Ok(true));
        assert_eq!(rules.is_on_tick(d("50000.005")), Ok(false));
    }

    #[test]
    fn a_low_price_uses_the_finer_tick() {
        let stock = InstrumentRules {
            price_tick: Some(d("0.01")),
            price_tick_below: Some(FinerTick {
                below: d("1"),
                tick: d("0.0001"),
            }),
            quantity_step: Some(d("1")),
            ..InstrumentRules::none()
        };
        assert_eq!(stock.price(d("0.12345"), Rounding::Down), Ok(d("0.1234")));
        assert_eq!(stock.price(d("1.2345"), Rounding::Down), Ok(d("1.23")));
        assert_eq!(stock.is_on_tick(d("0.9999")), Ok(true));
        assert_eq!(stock.is_on_tick(d("1.0001")), Ok(false));
        assert_eq!(
            stock.price(d("0.99996"), Rounding::Up),
            Ok(d("1")),
            "a price rounded across the threshold is on the coarser grid"
        );
        assert_eq!(stock.floor_quantity(d("12.9")), Ok(d("12")), "whole shares");
    }

    #[test]
    fn dust_is_not_sellable_and_the_reason_is_a_minimum() {
        let rules = btcusdt();
        assert_eq!(rules.sellable(d("0.000009"), d("50000")), Ok(None), "under one step");
        assert_eq!(
            rules.sellable(d("0.00009999"), d("50000")),
            Ok(None),
            "0.00009 at 50,000 is 4.5, under the notional of 5"
        );
        assert_eq!(
            rules.sellable(d("0.0001"), d("50000")),
            Ok(Some(d("0.0001"))),
            "exactly the notional of 5"
        );
        assert_eq!(
            rules.sellable(d("9500.123456789"), d("50000")),
            Ok(Some(d("9000"))),
            "one order sells the largest quantity at most"
        );
        assert_eq!(rules.sellable(Decimal::ZERO, d("50000")), Ok(None));
    }

    #[test]
    fn what_cash_affords_never_costs_more_than_the_cash() {
        let rules = btcusdt();
        assert_eq!(rules.affordable(d("1000"), d("50000")), Ok(Some(d("0.02"))));
        assert_eq!(rules.affordable(d("1000"), d("50600.01")), Ok(Some(d("0.01976"))));
        assert_eq!(rules.affordable(d("4.99"), d("50000")), Ok(None), "under the smallest notional");
        assert_eq!(rules.affordable(d("1000"), Decimal::ZERO), Err(RulesError::PriceNotPositive));

        // Wherever the quotient is rounded, the answer is still the largest quantity the cash pays for.
        let step = d("0.00001");
        for (cash, price) in [
            ("1000", "3"),
            ("0.07", "0.007"),
            ("123456.789", "0.123456789"),
            ("99999.99999999", "33333.33333333"),
        ] {
            let (cash, price) = (d(cash), d(price));
            let loose = InstrumentRules {
                quantity_step: Some(step),
                ..InstrumentRules::none()
            };
            let quantity = loose.affordable(cash, price).unwrap().unwrap();
            assert!(quantity * price <= cash, "{quantity} at {price} costs more than {cash}");
            assert!(
                (quantity + step) * price > cash,
                "{quantity} at {price} leaves a whole step of {cash} unspent"
            );
        }
    }

    #[test]
    fn an_instrument_without_rules_answers_with_an_error_and_assumes_nothing() {
        let rules = InstrumentRules::none();
        assert!(rules.is_empty());
        assert_eq!(rules.floor_quantity(d("1.5")), Err(RulesError::NoStep));
        assert_eq!(rules.sellable(d("1.5"), d("10")), Err(RulesError::NoStep));
        assert_eq!(rules.affordable(d("100"), d("10")), Err(RulesError::NoStep));
        assert_eq!(rules.price(d("10.005"), Rounding::Nearest), Err(RulesError::NoTick));
        assert_eq!(rules.is_on_tick(d("10.005")), Err(RulesError::NoTick));
        assert_eq!(rules.notional(d("1.5"), d("10")), Ok(d("15")), "a product needs no rule");
    }

    #[test]
    fn the_rules_cross_as_json_with_every_amount_as_text() {
        let json = serde_json::to_value(btcusdt()).unwrap();
        assert_eq!(json["price_tick"], "0.01");
        assert_eq!(json["quantity_step"], "0.00001");
        assert_eq!(json["base_places"], 8);
        assert_eq!(serde_json::from_value::<InstrumentRules>(json).unwrap(), btcusdt());
        assert_eq!(
            serde_json::to_string(&InstrumentRules::none()).unwrap(),
            r#"{"notional_applies_to_market":false}"#
        );
        assert_eq!(serde_json::from_str::<InstrumentRules>("{}").unwrap(), InstrumentRules::none());
    }
}

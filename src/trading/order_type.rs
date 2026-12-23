// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::decimal::Decimal;

/// The type of an order, with the prices it carries.
///
/// Every price is exact and must sit on the tick grid of its instrument where the instrument has one: a price off the grid is refused and
/// never moved, since a moved price is a different order. [`InstrumentRules::price`](crate::trading::InstrumentRules::price) puts a
/// computed level on the grid in the direction the algorithm chooses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    /// Executes immediately at market price.
    Market,

    /// Executes only at the specified limit price or better.
    Limit {
        /// The limit price for the order.
        price: Decimal,
    },

    /// A stop-market order: when the trigger is hit, executes as a Market order.
    StopMarket {
        /// The stop price for the order.
        stop_price: Decimal,
    },

    /// A stop-limit order: when the trigger is hit, places a Limit order.
    StopLimit {
        /// The stop price for the order.
        stop_price: Decimal,
        /// The limit price for the order.
        limit_price: Decimal,
    },

    /// A take-profit market order.
    TakeProfit {
        /// The take-profit price for the order.
        trigger_price: Decimal,
    },

    /// A stop-loss market order.
    StopLoss {
        /// The stop-loss trigger price for the order.
        trigger_price: Decimal,
    },
}

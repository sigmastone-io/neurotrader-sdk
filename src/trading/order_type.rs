// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    /// Executes immediately at market price.
    Market,

    /// Executes only at the specified limit price or better.
    Limit {
        /// The limit price for the order.
        price: f64,
    },

    /// A stop-market order: when the trigger is hit, executes as a Market order.
    StopMarket {
        /// The stop price for the order.
        stop_price: f64,
    },

    /// A stop-limit order: when the trigger is hit, places a Limit order.
    StopLimit {
        /// The stop price for the order.
        stop_price: f64,
        /// The limit price for the order.
        limit_price: f64,
    },

    /// A take-profit market order.
    TakeProfit {
        /// The take-profit price for the order.
        trigger_price: f64,
    },

    /// A stop-loss market order.
    StopLoss {
        /// The stop-loss trigger price for the order.
        trigger_price: f64,
    },
}

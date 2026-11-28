// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    /// Order was created and accepted for processing.
    Pending,

    /// Order is open in the market, waiting to be filled. Any required funds/assets have been reserved.
    Open,

    /// A stop or trigger order whose condition was met. It never traded itself: it has been
    /// replaced by the child order it spawned, which carries the execution. Terminal.
    Triggered,

    /// Order has been partially filled.
    PartiallyFilled,

    /// Order is fully filled; no remaining quantity.
    Filled,

    /// Order was explicitly canceled by the user or system.
    Canceled,

    /// Order was rejected (invalid params, insufficient funds, etc.)
    Rejected,

    /// Order has expired based on its time-in-force (e.g., IOC, FOK).
    Expired,
}

impl OrderStatus {
    /// Whether an order in this state could still trade.
    ///
    /// The complement is terminal in the strict sense: nothing that reaches one of those states
    /// ever leaves it, so a terminal order must never be worked again. `Triggered` is on the
    /// terminal side — the order itself never trades, it hands over to the child that carries the
    /// execution.
    pub fn is_live(&self) -> bool {
        matches!(self, OrderStatus::Pending | OrderStatus::Open | OrderStatus::PartiallyFilled)
    }
}

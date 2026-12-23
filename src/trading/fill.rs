// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use neurotrader_market_data::{AssetId, TickerId};

use crate::decimal::Decimal;
use crate::trading::order::OrderId;
use crate::trading::order_side::OrderSide;

/// One execution: a price, a quantity and the fee it cost, all exact as the broker settled them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fill {
    /// Price at which this portion of the order was executed.
    pub price: Decimal,

    /// Quantity executed (base asset).
    pub quantity: Decimal,

    /// Fee paid for this fill (in fee_asset).
    pub fee: Decimal,

    /// Asset in which the fee is denominated (UUID).
    pub fee_asset: AssetId,

    /// When the fill occurred
    pub timestamp: DateTime<Utc>,
}

impl Fill {
    /// What this fill moved in the quote asset, before the fee: the notional value of the trade.
    pub fn notional(&self) -> Decimal {
        self.price * self.quantity
    }
}

/// One execution the broker made against an order of this instance's, as it is reported to the
/// algorithm through [`Adapter::fills`](crate::quant::algorithm::Adapter::fills).
///
/// A [`Fill`] names no order, because inside an [`Order`](crate::trading::Order) it does not have
/// to. Reported on its own it does: the order is what lets an algorithm match the execution to the
/// intention it had, and the parent is what lets it match a broker-minted order — the execution a
/// triggered stop hands to a fresh child — back to the order it actually placed.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FillReport {
    /// The order that traded. For a broker-minted child it is the child's id.
    pub order: OrderId,
    /// The order the traded one was minted from, if it was minted by the broker rather than placed
    /// by the algorithm.
    pub parent: Option<OrderId>,
    pub ticker: TickerId,
    pub side: OrderSide,
    pub fill: Fill,
}

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use neurotrader_market_data::TickerId;

mod id {
    use id_type::id_type;
    id_type!(OrderId);
}
// `id_type!` brings its own imports along, so each generated id needs a module of its own.
mod oco_id {
    use id_type::id_type;
    id_type!(OcoGroupId);
}
use crate::decimal::Decimal;
use crate::trading::fill::Fill;
use crate::trading::order_side::OrderSide;
use crate::trading::order_status::OrderStatus;
use crate::trading::order_type::OrderType;
use crate::trading::time_in_force::TimeInForce;
pub use id::OrderId;
pub use oco_id::OcoGroupId;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Order {
    /// Unique identifier for the order. This should be unique across all orders placed with the
    /// broker.
    id: OrderId,

    /// Optional identifier for the parent order, if this order is a child of another order
    /// (e.g., for OCO orders or bracket orders).
    parent_id: Option<OrderId>,

    /// List of dependent order IDs that should be managed in relation to this order (e.g., OCO
    /// orders).
    dependent_orders: Vec<OrderId>,

    /// The one-cancels-other group this order belongs to, if any.
    ///
    /// Members of a group are alternatives to one another — the take profit and the stop loss
    /// protecting the same position, say. They put up collateral once between them, and the first
    /// one to trade cancels the rest.
    #[serde(default)]
    oco_group: Option<OcoGroupId>,

    /// Identifier for the ticker/asset being traded. This will be mapped internally to a trading
    /// ticker, including base and quote assets, interval and all other necessary details from the
    /// data source. It is the responsibility of the broker implementation to maintain such
    /// mapping.
    ticker: TickerId,

    /// Side of the order, either Buy or Sell.
    side: OrderSide,

    /// Type of the order, e.g., Market, Limit, Stop, etc.
    order_type: OrderType,

    /// The quantity of the asset to be traded, exact. Where the instrument has a step it must be a multiple of it by the time the
    /// broker works the order: the broker floors a quantity to the step and records what it floored to.
    quantity: Decimal,

    /// Status of the order, e.g., New, Filled, Canceled, etc.
    status: OrderStatus,

    /// Time in force for the order (e.g., GTC, IOC, FOK).
    time_in_force: TimeInForce,

    /// Timestamp when the order was created.
    created_at: DateTime<Utc>,

    /// Timestamp when the order was last updated.
    updated_at: DateTime<Utc>,

    /// Fill information for the order.
    fills: Vec<Fill>,

    /// What this order's executions add up to, when the executions themselves are not available.
    ///
    /// Only ever set on an order rebuilt by [`restore`](Self::restore) — see the reasoning there.
    /// `None` on every order the broker itself is working, which is the common case and where
    /// `fills` is the truth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    totals: Option<FillTotals>,

    /// The gearing this order asks the broker to fund it at. `1.0` is a spot order: it delivers only
    /// what the account holds, and is refused when it does not. Anything above it is a margin order
    /// — the broker borrows what the order cannot deliver from the balance, provided the level is
    /// one the simulation offers and the account's liabilities after the loan stay within
    /// `equity * (leverage - 1)`. See [`Order::with_leverage`].
    #[serde(default = "spot_leverage")]
    leverage: f64,
}

/// The leverage of an order that asks for none: what every constructor sets, and what an order
/// recorded before the field existed reads back as.
pub const SPOT_LEVERAGE: f64 = 1.0;

fn spot_leverage() -> f64 {
    SPOT_LEVERAGE
}

/// What a set of executions adds up to: enough to answer every question about an order's progress
/// without the executions themselves.
///
/// These are exactly the three numbers [`Order`]'s accessors fold the fills down to, which is why
/// they are what crosses a plugin boundary in place of a variable-length fill list.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct FillTotals {
    /// How much of the requested quantity has traded.
    pub quantity: Decimal,

    /// What that traded for, before fees.
    pub notional: Decimal,

    /// Everything the order has paid in fees.
    pub fees: Decimal,
}

impl Order {
    pub fn id(&self) -> &OrderId {
        &self.id
    }

    pub fn parent(&self) -> Option<&OrderId> {
        self.parent_id.as_ref()
    }

    pub fn set_parent(&mut self, parent_id: OrderId) {
        self.parent_id = Some(parent_id);
    }

    /// The one-cancels-other group this order is an alternative within.
    pub fn oco_group(&self) -> Option<&OcoGroupId> {
        self.oco_group.as_ref()
    }

    pub fn set_oco_group(&mut self, group: OcoGroupId) {
        self.oco_group = Some(group);
    }

    pub fn ticker(&self) -> &TickerId {
        &self.ticker
    }

    pub fn side(&self) -> &OrderSide {
        &self.side
    }

    pub fn order_type(&self) -> &OrderType {
        &self.order_type
    }

    pub fn quantity(&self) -> Decimal {
        self.quantity
    }

    pub fn time_in_force(&self) -> &TimeInForce {
        &self.time_in_force
    }

    /// The gearing this order asks for. `1.0` is a spot order; see [`Order::with_leverage`].
    pub fn leverage(&self) -> f64 {
        self.leverage
    }

    /// Asks the broker to fund this order at `leverage`.
    ///
    /// Leverage is chosen **per order**, from the levels the simulation offers — the algorithm reads
    /// them from the account view it is stepped with. The number means one thing: how far the
    /// account may be geared to fund this trade. A buy of a notional the free balance does not cover
    /// borrows the shortfall in the quote asset; a sell of more than is held borrows the shortfall in
    /// the base asset, which is how a short is opened. Either loan is refused unless the account's
    /// liabilities after it stay within `equity * (leverage - 1)`, and an order whose level the
    /// simulation does not offer is rejected outright. Nothing is repaid by asking: a borrowed asset
    /// is repaid automatically the moment the account holds a free balance of it.
    ///
    /// Leaving this at `1.0` is a spot order on every account, margin or not.
    pub fn with_leverage(mut self, leverage: f64) -> Self {
        self.leverage = leverage;
        self
    }

    /// The same order, as a venue will accept it: its quantity on the venue's step and its prices on
    /// the venue's tick grid.
    ///
    /// A venue refuses anything off its grid rather than rounding it. The broker therefore quantises
    /// before it works an order, and **what it worked is what the engine records**: the journal, the
    /// fills and the `open_orders` an algorithm is shown all carry the quantised values, or the
    /// engine's ledger and the venue's would disagree from the first fill. This is how the broker
    /// writes those values back onto the order it was asked to place, keeping its identity and
    /// everything else about it.
    ///
    /// The quantisation rule is the broker's and is not repeated here: a quantity is floored to the
    /// step, a price off the grid is refused rather than moved, so a `Limit` or stop arrives with the
    /// prices it had and only the quantity changed. An algorithm that sizes with the rules of its
    /// instrument ([`InstrumentRules`](crate::trading::InstrumentRules)) sends what the broker
    /// records.
    pub fn quantised(mut self, quantity: Decimal, order_type: OrderType) -> Self {
        self.quantity = quantity;
        self.order_type = order_type;
        self.updated_at = Utc::now();
        self
    }

    /// Status of the order.
    pub fn status(&self) -> &OrderStatus {
        &self.status
    }

    /// Reject the order
    pub fn reject(&mut self) {
        self.status = OrderStatus::Rejected;
        self.updated_at = Utc::now();
    }

    /// Record an execution against this order.
    ///
    /// The status follows the quantity: an order is `Filled` once its executions add up to the
    /// quantity asked for, and `PartiallyFilled` before that. The simulator only produces whole
    /// fills today, but nothing here assumes it.
    pub fn fill(&mut self, fill: Fill) {
        self.fills.push(fill);
        self.status = if self.filled_quantity() >= self.quantity {
            OrderStatus::Filled
        } else {
            OrderStatus::PartiallyFilled
        };
        self.updated_at = Utc::now();
    }

    /// Executions recorded against this order, in the order they happened.
    ///
    /// **Empty on an order rebuilt by [`restore`](Self::restore)**, which is what an algorithm
    /// running as a plugin is handed. The individual executions do not cross that boundary; what
    /// crosses is what they add up to, and the accessors below answer from that instead. An empty
    /// list beside a non-zero [`filled_quantity`](Self::filled_quantity) therefore means "the
    /// executions are not available here", never "nothing traded" — which is why this is the one
    /// accessor a strategy meant to run as a plugin should not reach for.
    pub fn fills(&self) -> &[Fill] {
        &self.fills
    }

    /// When the order was created.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    /// When the order last changed state.
    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }

    /// What everything that traded was worth, before fees.
    ///
    /// The companion of [`filled_quantity`](Self::filled_quantity):
    /// [`average_fill_price`](Self::average_fill_price) is one divided by the other, and the pair
    /// is what an order's executions reduce to for anyone who does not need the fills themselves.
    pub fn filled_notional(&self) -> Decimal {
        match &self.totals {
            Some(totals) => totals.notional,
            None => self.fills.iter().map(Fill::notional).sum(),
        }
    }

    /// How much of the requested quantity has actually traded.
    pub fn filled_quantity(&self) -> Decimal {
        match &self.totals {
            Some(totals) => totals.quantity,
            None => self.fills.iter().map(|fill| fill.quantity).sum(),
        }
    }

    /// The quantity still to trade.
    pub fn remaining_quantity(&self) -> Decimal {
        (self.quantity - self.filled_quantity()).max(Decimal::ZERO)
    }

    /// Quantity-weighted average price of everything that traded, or `None` if nothing did.
    ///
    /// An `f64`, because an average is a statistic: it is the result of a division and lies on no
    /// tick. The exact figures are [`filled_notional`](Self::filled_notional) and
    /// [`filled_quantity`](Self::filled_quantity).
    pub fn average_fill_price(&self) -> Option<f64> {
        let quantity = self.filled_quantity();
        if !quantity.is_positive() {
            return None;
        }
        Some(self.filled_notional().to_f64() / quantity.to_f64())
    }

    /// Everything this order paid in fees. Denominated in the fee asset of its fills, which the
    /// simulator always quotes in one currency per order.
    pub fn total_fees(&self) -> Decimal {
        match &self.totals {
            Some(totals) => totals.fees,
            None => self.fills.iter().map(|fill| fill.fee).sum(),
        }
    }

    /// Cancel the order
    pub fn cancel(&mut self) {
        self.status = OrderStatus::Canceled;
        self.updated_at = Utc::now();
    }

    /// Expire the order, because its time in force ran out before it could trade.
    pub fn expire(&mut self) {
        self.status = OrderStatus::Expired;
        self.updated_at = Utc::now();
    }

    /// Retire the order because its trigger condition was met and a child order has taken over.
    /// The order itself never traded.
    pub fn trigger(&mut self) {
        self.status = OrderStatus::Triggered;
        self.updated_at = Utc::now();
    }

    /// Pend the order
    pub fn pend(&mut self) {
        self.status = OrderStatus::Pending;
        self.updated_at = Utc::now();
    }

    /// Open the order
    pub fn open(&mut self) {
        self.status = OrderStatus::Open;
        self.updated_at = Utc::now();
    }

    /// Converts the current order into a market order
    pub fn market(&mut self) -> Self {
        let new_id = OrderId::new();
        let now = Utc::now();
        let new_order = Self {
            id: new_id,
            parent_id: Some(self.id),
            // The child starts with no dependents of its own; inheriting the parent's would make
            // the same order depend on two different parents. It does stay in the same OCO group,
            // so executing through a child still cancels the alternatives.
            dependent_orders: vec![],
            oco_group: self.oco_group,
            ticker: self.ticker,
            side: self.side.clone(),
            order_type: OrderType::Market,
            quantity: self.quantity,
            status: OrderStatus::Pending,
            time_in_force: self.time_in_force.clone(),
            created_at: now,
            updated_at: now,
            fills: vec![],
            totals: None,
            leverage: self.leverage,
        };
        // Update current order to link to the new market order
        self.dependent_orders.push(new_id);
        self.updated_at = now;
        new_order
    }

    pub fn limit(&mut self, price: Decimal) -> Self {
        let new_id = OrderId::new();
        let now = Utc::now();
        let limit_order = Self {
            id: new_id,
            parent_id: Some(self.id),
            dependent_orders: vec![],
            oco_group: self.oco_group,
            ticker: self.ticker,
            side: self.side.clone(),
            order_type: OrderType::Limit { price },
            quantity: self.quantity,
            status: OrderStatus::Pending,
            time_in_force: self.time_in_force.clone(),
            created_at: now,
            updated_at: now,
            fills: vec![],
            totals: None,
            leverage: self.leverage,
        };
        self.dependent_orders.push(new_id);
        self.updated_at = now;
        limit_order
    }

    // Create different types of orders
    pub fn new_market_order(ticker: TickerId, side: OrderSide, quantity: Decimal, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::Market, quantity, time_in_force)
    }

    pub fn new_limit_order(ticker: TickerId, side: OrderSide, quantity: Decimal, price: Decimal, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::Limit { price }, quantity, time_in_force)
    }

    pub fn new_stop_market_order(ticker: TickerId, side: OrderSide, quantity: Decimal, stop_price: Decimal, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::StopMarket { stop_price }, quantity, time_in_force)
    }

    pub fn new_stop_limit_order(
        ticker: TickerId,
        side: OrderSide,
        quantity: Decimal,
        stop_price: Decimal,
        limit_price: Decimal,
        time_in_force: TimeInForce,
    ) -> Self {
        Self::new_order(ticker, side, OrderType::StopLimit { stop_price, limit_price }, quantity, time_in_force)
    }

    pub fn new_take_profit_order(ticker: TickerId, side: OrderSide, quantity: Decimal, trigger_price: Decimal, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::TakeProfit { trigger_price }, quantity, time_in_force)
    }

    pub fn new_stop_loss_order(ticker: TickerId, side: OrderSide, quantity: Decimal, trigger_price: Decimal, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::StopLoss { trigger_price }, quantity, time_in_force)
    }

    /// A fresh top-level order: no parent, no dependents, nothing filled yet.
    fn new_order(ticker: TickerId, side: OrderSide, order_type: OrderType, quantity: Decimal, time_in_force: TimeInForce) -> Self {
        let now = Utc::now();
        Self {
            id: OrderId::new(),
            parent_id: None,
            dependent_orders: vec![],
            oco_group: None,
            ticker,
            side,
            order_type,
            quantity,
            status: OrderStatus::Pending,
            time_in_force,
            created_at: now,
            updated_at: now,
            fills: vec![],
            totals: None,
            leverage: SPOT_LEVERAGE,
        }
    }

    /// Rebuilds an order that already exists somewhere else, keeping the identity it already has.
    ///
    /// This is not a way to place an order — every other constructor here mints a fresh
    /// [`OrderId`], which is what makes it impossible to accidentally submit two orders claiming to
    /// be the same one. This one deliberately takes the id, because it is not creating anything: it
    /// is putting back an order the broker is already working, on the far side of a boundary the
    /// order itself could not cross.
    ///
    /// That boundary is the plugin ABI. An algorithm is handed its open orders every candle, and
    /// `Order` has two variable-length fields, so a fixed record carries what the executions add up
    /// to rather than the executions themselves. `totals` is that reduction and is what
    /// [`filled_quantity`](Self::filled_quantity), [`filled_notional`](Self::filled_notional),
    /// [`total_fees`](Self::total_fees) and [`average_fill_price`](Self::average_fill_price) answer
    /// from — every question about the order's progress except which individual trades made it up.
    ///
    /// [`fills`](Self::fills) is therefore empty on the result, and `dependent_orders` likewise: the
    /// dependents are the broker's own bookkeeping, and [`parent`](Self::parent) and
    /// [`oco_group`](Self::oco_group) are the links a strategy actually reads.
    #[allow(clippy::too_many_arguments)]
    pub fn restore(
        id: OrderId,
        parent_id: Option<OrderId>,
        oco_group: Option<OcoGroupId>,
        ticker: TickerId,
        side: OrderSide,
        order_type: OrderType,
        quantity: Decimal,
        status: OrderStatus,
        time_in_force: TimeInForce,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
        totals: FillTotals,
        leverage: f64,
    ) -> Self {
        Self {
            id,
            parent_id,
            dependent_orders: vec![],
            oco_group,
            ticker,
            side,
            order_type,
            quantity,
            status,
            time_in_force,
            created_at,
            updated_at,
            fills: vec![],
            totals: Some(totals),
            leverage,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use neurotrader_market_data::AssetId;

    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// Quantising writes the venue's values back onto the same order: identity, side, time in force
    /// and the fills already recorded stay, and the status still follows the quantity it now has.
    #[test]
    fn quantising_keeps_the_order_and_changes_only_what_the_venue_accepts() {
        let requested = Order::new_limit_order(
            TickerId::new(),
            OrderSide::Buy,
            d("0.123456789"),
            d("50000"),
            TimeInForce::GoodTillCanceled,
        );
        let id = *requested.id();
        let quantised = requested.quantised(d("0.12345"), OrderType::Limit { price: d("50000") });

        assert_eq!(quantised.id(), &id, "the same order, not a new one");
        assert_eq!(quantised.quantity(), d("0.12345"));
        assert_eq!(quantised.order_type(), &OrderType::Limit { price: d("50000") });
        assert_eq!(quantised.side(), &OrderSide::Buy);
        assert_eq!(quantised.status(), &OrderStatus::Pending);
        assert_eq!(
            quantised.remaining_quantity(),
            d("0.12345"),
            "what is left to trade is the quantised quantity"
        );
    }

    /// Three executions of 0.1 fill an order of 0.3 exactly. In `f64` they add up to 0.30000000000000004, and the tolerance this check
    /// used to carry was there to hide that.
    #[test]
    fn an_order_is_filled_when_its_executions_add_up_to_its_quantity_exactly() {
        let mut order = Order::new_market_order(TickerId::new(), OrderSide::Buy, d("0.3"), TimeInForce::GoodTillCanceled);
        let fill = Fill {
            price: d("50600.00"),
            quantity: d("0.1"),
            fee: d("0.0001"),
            fee_asset: AssetId::new(),
            timestamp: Utc::now(),
        };
        order.fill(fill.clone());
        order.fill(fill.clone());
        assert_eq!(order.status(), &OrderStatus::PartiallyFilled);
        assert_eq!(order.remaining_quantity(), d("0.1"));
        order.fill(fill);
        assert_eq!(order.status(), &OrderStatus::Filled);
        assert_eq!(order.filled_quantity(), d("0.3"));
        assert_eq!(order.filled_notional(), d("15180"));
        assert_eq!(order.total_fees(), d("0.0003"));
        assert_eq!(order.remaining_quantity(), Decimal::ZERO);
        assert_eq!(order.average_fill_price(), Some(50_600.0));
    }
}

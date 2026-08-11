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

    /// The quantity of the asset to be traded.
    quantity: f64,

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

    pub fn quantity(&self) -> f64 {
        self.quantity
    }

    pub fn time_in_force(&self) -> &TimeInForce {
        &self.time_in_force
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
        self.status = if self.filled_quantity() + f64::EPSILON >= self.quantity {
            OrderStatus::Filled
        } else {
            OrderStatus::PartiallyFilled
        };
        self.updated_at = Utc::now();
    }

    /// Executions recorded against this order, in the order they happened.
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
    pub fn filled_notional(&self) -> f64 {
        self.fills.iter().map(Fill::notional).sum()
    }

    /// How much of the requested quantity has actually traded.
    pub fn filled_quantity(&self) -> f64 {
        self.fills.iter().map(|fill| fill.quantity).sum()
    }

    /// The quantity still to trade.
    pub fn remaining_quantity(&self) -> f64 {
        (self.quantity - self.filled_quantity()).max(0.0)
    }

    /// Quantity-weighted average price of everything that traded, or `None` if nothing did.
    pub fn average_fill_price(&self) -> Option<f64> {
        let quantity = self.filled_quantity();
        if quantity <= 0.0 {
            return None;
        }
        Some(self.fills.iter().map(|fill| fill.notional()).sum::<f64>() / quantity)
    }

    /// Everything this order paid in fees. Denominated in the fee asset of its fills, which the
    /// simulator always quotes in one currency per order.
    pub fn total_fees(&self) -> f64 {
        self.fills.iter().map(|fill| fill.fee).sum()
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
        };
        // Update current order to link to the new market order
        self.dependent_orders.push(new_id);
        self.updated_at = now;
        new_order
    }

    pub fn limit(&mut self, price: f64) -> Self {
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
        };
        self.dependent_orders.push(new_id);
        self.updated_at = now;
        limit_order
    }

    // Create different types of orders
    pub fn new_market_order(ticker: TickerId, side: OrderSide, quantity: f64, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::Market, quantity, time_in_force)
    }

    pub fn new_limit_order(ticker: TickerId, side: OrderSide, quantity: f64, price: f64, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::Limit { price }, quantity, time_in_force)
    }

    pub fn new_stop_market_order(ticker: TickerId, side: OrderSide, quantity: f64, stop_price: f64, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::StopMarket { stop_price }, quantity, time_in_force)
    }

    pub fn new_stop_limit_order(
        ticker: TickerId,
        side: OrderSide,
        quantity: f64,
        stop_price: f64,
        limit_price: f64,
        time_in_force: TimeInForce,
    ) -> Self {
        Self::new_order(ticker, side, OrderType::StopLimit { stop_price, limit_price }, quantity, time_in_force)
    }

    pub fn new_take_profit_order(ticker: TickerId, side: OrderSide, quantity: f64, trigger_price: f64, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::TakeProfit { trigger_price }, quantity, time_in_force)
    }

    pub fn new_stop_loss_order(ticker: TickerId, side: OrderSide, quantity: f64, trigger_price: f64, time_in_force: TimeInForce) -> Self {
        Self::new_order(ticker, side, OrderType::StopLoss { trigger_price }, quantity, time_in_force)
    }

    /// A fresh top-level order: no parent, no dependents, nothing filled yet.
    fn new_order(ticker: TickerId, side: OrderSide, order_type: OrderType, quantity: f64, time_in_force: TimeInForce) -> Self {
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
        }
    }
}

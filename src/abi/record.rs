// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The fixed layouts `Step` carries.
//!
//! Seven records, all `#[repr(C)]`, all little-endian, none with implicit padding — every field is
//! either naturally aligned where it sits or preceded by an explicit `_pad`, so a record's bytes are
//! fully determined and none of them are uninitialized. Each carries a `reserved` tail, which is
//! what lets a field be added later without the layout moving.
//!
//! Times are microseconds since the Unix epoch, matching the store. An absent optional price is
//! `NaN`; an absent id is the all-zero UUID.
//!
//! # Ordering
//!
//! Every array is keyed by a UUID each record carries, and the order of every array is *also* part
//! of the contract:
//!
//! | Array | Order |
//! |---|---|
//! | [`NtHolding`] | sorted ascending by asset UUID |
//! | [`NtCandle`] | sorted ascending by ticker UUID |
//! | [`NtOrderView`] | the broker's own queue order, oldest first — **not** sorted |
//! | [`NtAction`] | the order the algorithm emitted them in — **never** reordered |
//! | [`NtFill`] | sorted ascending by order UUID, then by time |
//! | [`NtLiability`] | sorted ascending by asset UUID |
//!
//! [`NtAccount`] is a single record rather than an array, so it has no order to speak of.
//!
//! The first two are sorted because the host holds them in a `HashMap`, and handing an iteration
//! order across would make a plugin that merely sums in array order produce different results run to
//! run. The last two are not sorted because their order is information: queue position decides which
//! resting order is worked first, and a batch of actions is worked in sequence, so a cancel emitted
//! before its replacement is what releases the collateral the replacement needs.

use std::cmp::Ordering;

use neurotrader_market_data::{AssetId, TickerId};
use uuid::Uuid;

use crate::quant::{OHLC, Timestamp};
use crate::trading::{
    AccountView, Action, Fill, FillReport, FillTotals, Holding, Liability, MarginTerms, OcoGroupId, Order, OrderId, OrderSide, OrderStatus,
    OrderType, SPOT_LEVERAGE, Settlement, TimeInForce,
};

/// Why a record could not be read as the value it claims to be.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AbiError {
    #[error("unknown {field} tag {value}")]
    UnknownTag { field: &'static str, value: u8 },

    #[error("timestamp {0} is not a representable instant")]
    BadTimestamp(i64),

    #[error("a {0} order needs a price this record does not carry")]
    MissingPrice(&'static str),

    #[error("payload is {actual} bytes, but its header describes {expected}")]
    LengthMismatch { expected: usize, actual: usize },

    #[error("buffer is not 8-aligned, so its records cannot be read in place")]
    Misaligned,

    #[error("the header of a tool frame cannot be read: {0}")]
    BadHeader(String),

    #[error("a price series is on an interval this build does not know: {0}")]
    UnknownInterval(String),
}

/// The all-zero UUID, which is how every record spells "no id here".
pub const NO_ID: [u8; 16] = [0u8; 16];

fn bytes(id: &Uuid) -> [u8; 16] {
    id.into_bytes()
}

fn micros(time: Timestamp) -> i64 {
    time.timestamp_micros()
}

fn time(raw: i64) -> Result<Timestamp, AbiError> {
    Timestamp::from_timestamp_micros(raw).ok_or(AbiError::BadTimestamp(raw))
}

fn read_price(value: f64, what: &'static str) -> Result<f64, AbiError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(AbiError::MissingPrice(what))
    }
}

/// The leverage a record carries, or the spot level when it carries none.
///
/// The slot used to be part of the `reserved` tail, which every writer zeroed, so a record from a
/// plugin built before leverage existed reads `0.0` here and means exactly what it meant then: an
/// order funded from the balance alone. Anything that is not a finite level of at least one is read
/// the same way rather than refused, because the broker is the one that judges a level and refusing
/// it here would hide the refusal from the journal.
fn read_leverage(raw: f64) -> f64 {
    if raw.is_finite() && raw >= SPOT_LEVERAGE { raw } else { SPOT_LEVERAGE }
}

/// The `u8` tags the records use for the order enums.
///
/// Values are frozen: renaming is free, renumbering is an ABI break.
pub mod tag {
    pub const SIDE_BUY: u8 = 0;
    pub const SIDE_SELL: u8 = 1;

    pub const TYPE_MARKET: u8 = 0;
    pub const TYPE_LIMIT: u8 = 1;
    pub const TYPE_STOP_MARKET: u8 = 2;
    pub const TYPE_STOP_LIMIT: u8 = 3;
    pub const TYPE_TAKE_PROFIT: u8 = 4;
    pub const TYPE_STOP_LOSS: u8 = 5;

    pub const STATUS_PENDING: u8 = 0;
    pub const STATUS_OPEN: u8 = 1;
    pub const STATUS_TRIGGERED: u8 = 2;
    pub const STATUS_PARTIALLY_FILLED: u8 = 3;
    pub const STATUS_FILLED: u8 = 4;
    pub const STATUS_CANCELED: u8 = 5;
    pub const STATUS_REJECTED: u8 = 6;
    pub const STATUS_EXPIRED: u8 = 7;

    pub const TIF_GTC: u8 = 0;
    pub const TIF_IOC: u8 = 1;
    pub const TIF_FOK: u8 = 2;
    /// Good till date: the instant is in the record's `tif_expiry_us` field.
    pub const TIF_GTD: u8 = 3;
    /// Day: expires at the close of the session it was placed in. Added under version 2; a plugin
    /// built before it never places one, and is only ever shown its own orders.
    pub const TIF_DAY: u8 = 4;

    pub const ACTION_SUBMIT: u8 = 1;
    pub const ACTION_CANCEL: u8 = 2;
    pub const ACTION_CLOSE: u8 = 3;
}

fn side_tag(side: &OrderSide) -> u8 {
    match side {
        OrderSide::Buy => tag::SIDE_BUY,
        OrderSide::Sell => tag::SIDE_SELL,
    }
}

fn read_side(raw: u8) -> Result<OrderSide, AbiError> {
    match raw {
        tag::SIDE_BUY => Ok(OrderSide::Buy),
        tag::SIDE_SELL => Ok(OrderSide::Sell),
        value => Err(AbiError::UnknownTag { field: "side", value }),
    }
}

fn status_tag(status: &OrderStatus) -> u8 {
    match status {
        OrderStatus::Pending => tag::STATUS_PENDING,
        OrderStatus::Open => tag::STATUS_OPEN,
        OrderStatus::Triggered => tag::STATUS_TRIGGERED,
        OrderStatus::PartiallyFilled => tag::STATUS_PARTIALLY_FILLED,
        OrderStatus::Filled => tag::STATUS_FILLED,
        OrderStatus::Canceled => tag::STATUS_CANCELED,
        OrderStatus::Rejected => tag::STATUS_REJECTED,
        OrderStatus::Expired => tag::STATUS_EXPIRED,
    }
}

fn read_status(raw: u8) -> Result<OrderStatus, AbiError> {
    match raw {
        tag::STATUS_PENDING => Ok(OrderStatus::Pending),
        tag::STATUS_OPEN => Ok(OrderStatus::Open),
        tag::STATUS_TRIGGERED => Ok(OrderStatus::Triggered),
        tag::STATUS_PARTIALLY_FILLED => Ok(OrderStatus::PartiallyFilled),
        tag::STATUS_FILLED => Ok(OrderStatus::Filled),
        tag::STATUS_CANCELED => Ok(OrderStatus::Canceled),
        tag::STATUS_REJECTED => Ok(OrderStatus::Rejected),
        tag::STATUS_EXPIRED => Ok(OrderStatus::Expired),
        value => Err(AbiError::UnknownTag { field: "status", value }),
    }
}

/// The type tag and the two price slots that describe it.
///
/// Two slots rather than one per variant field: every order type is a trigger, a limit, or both, so
/// `trigger_price` and `limit_price` name the roles exactly and nothing is carried twice under two
/// names.
fn type_fields(order_type: &OrderType) -> (u8, f64, f64) {
    match order_type {
        OrderType::Market => (tag::TYPE_MARKET, f64::NAN, f64::NAN),
        OrderType::Limit { price } => (tag::TYPE_LIMIT, f64::NAN, *price),
        OrderType::StopMarket { stop_price } => (tag::TYPE_STOP_MARKET, *stop_price, f64::NAN),
        OrderType::StopLimit { stop_price, limit_price } => (tag::TYPE_STOP_LIMIT, *stop_price, *limit_price),
        OrderType::TakeProfit { trigger_price } => (tag::TYPE_TAKE_PROFIT, *trigger_price, f64::NAN),
        OrderType::StopLoss { trigger_price } => (tag::TYPE_STOP_LOSS, *trigger_price, f64::NAN),
    }
}

fn read_type(raw: u8, trigger_price: f64, limit_price: f64) -> Result<OrderType, AbiError> {
    match raw {
        tag::TYPE_MARKET => Ok(OrderType::Market),
        tag::TYPE_LIMIT => Ok(OrderType::Limit {
            price: read_price(limit_price, "limit")?,
        }),
        tag::TYPE_STOP_MARKET => Ok(OrderType::StopMarket {
            stop_price: read_price(trigger_price, "stop-market")?,
        }),
        tag::TYPE_STOP_LIMIT => Ok(OrderType::StopLimit {
            stop_price: read_price(trigger_price, "stop-limit")?,
            limit_price: read_price(limit_price, "stop-limit")?,
        }),
        tag::TYPE_TAKE_PROFIT => Ok(OrderType::TakeProfit {
            trigger_price: read_price(trigger_price, "take-profit")?,
        }),
        tag::TYPE_STOP_LOSS => Ok(OrderType::StopLoss {
            trigger_price: read_price(trigger_price, "stop-loss")?,
        }),
        value => Err(AbiError::UnknownTag { field: "order type", value }),
    }
}

/// The time-in-force tag and its expiry, which is only meaningful for `GoodTillDate`.
fn tif_fields(time_in_force: &TimeInForce) -> (u8, i64) {
    match time_in_force {
        TimeInForce::GoodTillCanceled => (tag::TIF_GTC, 0),
        TimeInForce::ImmediateOrCancel => (tag::TIF_IOC, 0),
        TimeInForce::FillOrKill => (tag::TIF_FOK, 0),
        TimeInForce::GoodTillDate(when) => (tag::TIF_GTD, micros(*when)),
        TimeInForce::Day => (tag::TIF_DAY, 0),
    }
}

fn read_tif(raw: u8, expiry: i64) -> Result<TimeInForce, AbiError> {
    match raw {
        tag::TIF_GTC => Ok(TimeInForce::GoodTillCanceled),
        tag::TIF_IOC => Ok(TimeInForce::ImmediateOrCancel),
        tag::TIF_FOK => Ok(TimeInForce::FillOrKill),
        tag::TIF_GTD => Ok(TimeInForce::GoodTillDate(time(expiry)?)),
        tag::TIF_DAY => Ok(TimeInForce::Day),
        value => Err(AbiError::UnknownTag {
            field: "time in force",
            value,
        }),
    }
}

/// One asset's balance. 48 bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtHolding {
    pub asset: [u8; 16],
    pub free: f64,
    pub frozen: f64,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtHolding>() == 48);

impl NtHolding {
    pub fn new(asset: &AssetId, holding: &Holding) -> Self {
        Self {
            asset: bytes(asset),
            free: holding.free(),
            frozen: holding.frozen(),
            reserved: [0; 2],
        }
    }

    pub fn asset_id(&self) -> AssetId {
        AssetId::from(Uuid::from_bytes(self.asset))
    }

    pub fn holding(&self) -> Holding {
        // `Holding` only exposes a free balance at construction, and freezing is what moves the rest
        // across — which is the honest way to build one, since a frozen balance is by definition
        // free collateral that was reserved.
        let mut holding = Holding::new(self.free + self.frozen);
        let _ = holding.freeze(self.frozen);
        holding
    }
}

/// One candle, for one ticker. 128 bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtCandle {
    pub ticker: [u8; 16],
    pub open_time_us: i64,
    pub close_time_us: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub quote_asset_volume: f64,
    pub taker_buy_base_asset_volume: f64,
    pub taker_buy_quote_asset_volume: f64,
    pub number_of_trades: u64,
    pub reserved: [u64; 3],
}

const _: () = assert!(size_of::<NtCandle>() == 128);

impl NtCandle {
    pub fn new(ticker: &TickerId, candle: &OHLC) -> Self {
        Self {
            ticker: bytes(ticker),
            open_time_us: micros(candle.open_time()),
            close_time_us: micros(candle.close_time()),
            open: candle.open(),
            high: candle.high(),
            low: candle.low(),
            close: candle.close(),
            volume: candle.volume(),
            quote_asset_volume: candle.quote_asset_volume(),
            taker_buy_base_asset_volume: candle.taker_buy_base_asset_volume(),
            taker_buy_quote_asset_volume: candle.taker_buy_quote_asset_volume(),
            number_of_trades: candle.number_of_trades(),
            reserved: [0; 3],
        }
    }

    pub fn ticker_id(&self) -> TickerId {
        TickerId::from(Uuid::from_bytes(self.ticker))
    }

    pub fn candle(&self) -> Result<OHLC, AbiError> {
        // Checked here rather than trusted, because an unrepresentable instant is exactly what a
        // mislabelled epoch unit looks like on the way in.
        time(self.open_time_us)?;
        time(self.close_time_us)?;
        Ok(OHLC::from_timestamp_micros(
            self.open_time_us,
            self.open,
            self.high,
            self.low,
            self.close,
            self.volume,
            self.close_time_us,
            self.quote_asset_volume,
            self.number_of_trades,
            self.taker_buy_base_asset_volume,
            self.taker_buy_quote_asset_volume,
        ))
    }
}

/// What an algorithm is shown of one order it still has working with the broker. 160 bytes.
///
/// A *view* of an [`Order`] and deliberately not the order itself. Two of an order's fields are
/// variable-length and neither is something a strategy reads: `dependent_orders` is broker
/// bookkeeping — `parent` and `oco_group` are the links that matter — and the fills exist so that
/// `filled_quantity`, `filled_notional` and `fees` can be computed, which are the three numbers
/// carried here.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtOrderView {
    pub id: [u8; 16],
    pub parent: [u8; 16],
    pub oco_group: [u8; 16],
    pub ticker: [u8; 16],
    pub quantity: f64,
    /// The stop or trigger price, for the types that have one. `NaN` otherwise.
    pub trigger_price: f64,
    /// The limit price, for the types that have one. `NaN` otherwise.
    pub limit_price: f64,
    pub filled_quantity: f64,
    pub filled_notional: f64,
    pub fees: f64,
    pub created_us: i64,
    pub updated_us: i64,
    /// Only meaningful when `time_in_force` is [`tag::TIF_GTD`].
    pub tif_expiry_us: i64,
    pub side: u8,
    pub order_type: u8,
    pub status: u8,
    pub time_in_force: u8,
    pub _pad: [u8; 4],
    /// The gearing the order was placed at; `1.0` for a spot order. Took one word of the reserved
    /// tail, so the layout did not move — see [`Order::with_leverage`].
    pub leverage: f64,
    pub reserved: [u64; 1],
}

const _: () = assert!(size_of::<NtOrderView>() == 160);

impl NtOrderView {
    pub fn new(order: &Order) -> Self {
        let (order_type, trigger_price, limit_price) = type_fields(order.order_type());
        let (time_in_force, tif_expiry_us) = tif_fields(order.time_in_force());
        Self {
            id: bytes(order.id()),
            parent: order.parent().map(|id| bytes(id)).unwrap_or(NO_ID),
            oco_group: order.oco_group().map(|id| bytes(id)).unwrap_or(NO_ID),
            ticker: bytes(order.ticker()),
            quantity: order.quantity(),
            trigger_price,
            limit_price,
            filled_quantity: order.filled_quantity(),
            filled_notional: order.filled_notional(),
            fees: order.total_fees(),
            created_us: micros(order.created_at()),
            updated_us: micros(order.updated_at()),
            tif_expiry_us,
            side: side_tag(order.side()),
            order_type,
            status: status_tag(order.status()),
            time_in_force,
            _pad: [0; 4],
            leverage: order.leverage(),
            reserved: [0; 1],
        }
    }

    pub fn order_id(&self) -> OrderId {
        OrderId::from(Uuid::from_bytes(self.id))
    }

    pub fn parent_id(&self) -> Option<OrderId> {
        (self.parent != NO_ID).then(|| OrderId::from(Uuid::from_bytes(self.parent)))
    }

    pub fn oco(&self) -> Option<OcoGroupId> {
        (self.oco_group != NO_ID).then(|| OcoGroupId::from(Uuid::from_bytes(self.oco_group)))
    }

    pub fn ticker_id(&self) -> TickerId {
        TickerId::from(Uuid::from_bytes(self.ticker))
    }

    pub fn side(&self) -> Result<OrderSide, AbiError> {
        read_side(self.side)
    }

    pub fn order_type(&self) -> Result<OrderType, AbiError> {
        read_type(self.order_type, self.trigger_price, self.limit_price)
    }

    pub fn status(&self) -> Result<OrderStatus, AbiError> {
        read_status(self.status)
    }

    pub fn time_in_force(&self) -> Result<TimeInForce, AbiError> {
        read_tif(self.time_in_force, self.tif_expiry_us)
    }

    /// The gearing the order was placed at, `1.0` where the record predates the field.
    pub fn leverage(&self) -> f64 {
        read_leverage(self.leverage)
    }

    /// What is left to trade.
    pub fn remaining_quantity(&self) -> f64 {
        (self.quantity - self.filled_quantity).max(0.0)
    }

    /// Quantity-weighted average price of everything that traded, or `None` if nothing did.
    pub fn average_fill_price(&self) -> Option<f64> {
        (self.filled_quantity > 0.0).then(|| self.filled_notional / self.filled_quantity)
    }

    /// The order this view describes, rebuilt with the identity it already has.
    ///
    /// What a plugin hands its algorithm: a strategy is written against [`Order`] and should not
    /// learn that it is running behind an ABI. The executions are gone and their totals are in their
    /// place — see [`Order::restore`] for why that is the honest reduction rather than a loss.
    pub fn order(&self) -> Result<Order, AbiError> {
        Ok(Order::restore(
            self.order_id(),
            self.parent_id(),
            self.oco(),
            self.ticker_id(),
            self.side()?,
            self.order_type()?,
            self.quantity,
            self.status()?,
            self.time_in_force()?,
            time(self.created_us)?,
            time(self.updated_us)?,
            FillTotals {
                quantity: self.filled_quantity,
                notional: self.filled_notional,
                fees: self.fees,
            },
            self.leverage(),
        ))
    }
}

/// One thing an algorithm wants done. 112 bytes.
///
/// An order *request* rather than an [`Order`]: a newly submitted order has no fills, no dependents
/// and no parent. `order_id` is the id being addressed, for a cancel or a close, and is
/// One execution the broker made against an order of this instance's. 120 bytes.
///
/// The record form of [`FillReport`]: the order it was against, the parent that order was minted
/// from when the broker minted it, the ticker and side, and the fill itself. Carried by
/// [`Method::Fills`](super::Method::Fills), which the host sends before a `Step` that has any.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtFill {
    pub order: [u8; 16],
    /// [`NO_ID`] for an order the algorithm placed itself.
    pub parent: [u8; 16],
    pub ticker: [u8; 16],
    pub fee_asset: [u8; 16],
    pub price: f64,
    pub quantity: f64,
    pub fee: f64,
    pub time_us: i64,
    pub side: u8,
    pub _pad: [u8; 7],
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtFill>() == 120);

impl NtFill {
    pub fn new(report: &FillReport) -> Self {
        Self {
            order: bytes(&report.order),
            parent: report.parent.as_ref().map(|id| bytes(id)).unwrap_or(NO_ID),
            ticker: bytes(&report.ticker),
            fee_asset: bytes(&report.fill.fee_asset),
            price: report.fill.price,
            quantity: report.fill.quantity,
            fee: report.fill.fee,
            time_us: micros(report.fill.timestamp),
            side: side_tag(&report.side),
            _pad: [0; 7],
            reserved: [0; 2],
        }
    }

    pub fn order_id(&self) -> OrderId {
        OrderId::from(Uuid::from_bytes(self.order))
    }

    pub fn report(&self) -> Result<FillReport, AbiError> {
        Ok(FillReport {
            order: self.order_id(),
            parent: (self.parent != NO_ID).then(|| OrderId::from(Uuid::from_bytes(self.parent))),
            ticker: TickerId::from(Uuid::from_bytes(self.ticker)),
            side: read_side(self.side)?,
            fill: Fill {
                price: self.price,
                quantity: self.quantity,
                fee: self.fee,
                fee_asset: AssetId::from(Uuid::from_bytes(self.fee_asset)),
                timestamp: time(self.time_us)?,
            },
        })
    }
}

/// [`NO_ID`] for a submit — **the host mints the id**, exactly as a real broker does, and the
/// algorithm learns it from the next candle's open orders.
///
/// `oco_group` is the algorithm's to mint, because grouping several submits in one batch is
/// something only the algorithm can express: a bracket's legs are alternatives to one another and
/// nothing else in the batch says so.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtAction {
    /// [`NO_ID`] for a submit; the order being addressed for a cancel or a close.
    pub order_id: [u8; 16],
    pub oco_group: [u8; 16],
    pub ticker: [u8; 16],
    pub quantity: f64,
    pub trigger_price: f64,
    pub limit_price: f64,
    /// Only meaningful when `time_in_force` is [`tag::TIF_GTD`].
    pub tif_expiry_us: i64,
    pub kind: u8,
    pub side: u8,
    pub order_type: u8,
    pub time_in_force: u8,
    pub _pad: [u8; 4],
    /// The gearing a submit asks for; `1.0` for a spot order and ignored on a cancel or a close.
    /// Took one word of the reserved tail, so the layout did not move.
    pub leverage: f64,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtAction>() == 112);

impl NtAction {
    /// A submission. The order's id is left unset for the host to mint.
    pub fn submit(
        ticker: &TickerId,
        side: &OrderSide,
        order_type: &OrderType,
        quantity: f64,
        time_in_force: &TimeInForce,
        oco: Option<&OcoGroupId>,
        leverage: f64,
    ) -> Self {
        let (type_tag, trigger_price, limit_price) = type_fields(order_type);
        let (tif_tag, tif_expiry_us) = tif_fields(time_in_force);
        Self {
            order_id: NO_ID,
            oco_group: oco.map(|id| bytes(id)).unwrap_or(NO_ID),
            ticker: bytes(ticker),
            quantity,
            trigger_price,
            limit_price,
            tif_expiry_us,
            kind: tag::ACTION_SUBMIT,
            side: side_tag(side),
            order_type: type_tag,
            time_in_force: tif_tag,
            _pad: [0; 4],
            leverage,
            reserved: [0; 2],
        }
    }

    /// A cancellation or a close, both of which name an order and carry nothing else.
    fn addressed(kind: u8, order_id: &OrderId) -> Self {
        Self {
            order_id: bytes(order_id),
            oco_group: NO_ID,
            ticker: NO_ID,
            quantity: 0.0,
            trigger_price: f64::NAN,
            limit_price: f64::NAN,
            tif_expiry_us: 0,
            kind,
            side: tag::SIDE_BUY,
            order_type: tag::TYPE_MARKET,
            time_in_force: tag::TIF_GTC,
            _pad: [0; 4],
            leverage: SPOT_LEVERAGE,
            reserved: [0; 2],
        }
    }

    pub fn cancel(order_id: &OrderId) -> Self {
        Self::addressed(tag::ACTION_CANCEL, order_id)
    }

    pub fn close(order_id: &OrderId) -> Self {
        Self::addressed(tag::ACTION_CLOSE, order_id)
    }

    /// The same record, built from an [`Action`] the plugin already has in hand.
    ///
    /// The initiator is dropped rather than carried: an algorithm leaves it at its default and the
    /// host stamps the real value on everything the instance returned, so sending it across would
    /// only give a plugin a field to get wrong.
    pub fn from_action(action: &Action) -> Self {
        match action {
            Action::SubmitOrder { order, .. } => Self::submit(
                order.ticker(),
                order.side(),
                order.order_type(),
                order.quantity(),
                order.time_in_force(),
                order.oco_group(),
                order.leverage(),
            ),
            Action::CancelOrder { order_id, .. } => Self::cancel(order_id),
            Action::CloseOrder { order_id, .. } => Self::close(order_id),
        }
    }

    /// The action this record asks for, with the initiator left at its default for the host to
    /// stamp.
    pub fn action(&self) -> Result<Action, AbiError> {
        match self.kind {
            tag::ACTION_SUBMIT => {
                let ticker = TickerId::from(Uuid::from_bytes(self.ticker));
                let side = read_side(self.side)?;
                let order_type = read_type(self.order_type, self.trigger_price, self.limit_price)?;
                let time_in_force = read_tif(self.time_in_force, self.tif_expiry_us)?;
                let mut order = match order_type {
                    OrderType::Market => Order::new_market_order(ticker, side, self.quantity, time_in_force),
                    OrderType::Limit { price } => Order::new_limit_order(ticker, side, self.quantity, price, time_in_force),
                    OrderType::StopMarket { stop_price } => Order::new_stop_market_order(ticker, side, self.quantity, stop_price, time_in_force),
                    OrderType::StopLimit { stop_price, limit_price } => {
                        Order::new_stop_limit_order(ticker, side, self.quantity, stop_price, limit_price, time_in_force)
                    }
                    OrderType::TakeProfit { trigger_price } => {
                        Order::new_take_profit_order(ticker, side, self.quantity, trigger_price, time_in_force)
                    }
                    OrderType::StopLoss { trigger_price } => Order::new_stop_loss_order(ticker, side, self.quantity, trigger_price, time_in_force),
                };
                if self.oco_group != NO_ID {
                    order.set_oco_group(OcoGroupId::from(Uuid::from_bytes(self.oco_group)));
                }
                let order = order.with_leverage(read_leverage(self.leverage));
                Ok(Action::SubmitOrder {
                    initiator: Default::default(),
                    order,
                })
            }
            tag::ACTION_CANCEL => Ok(Action::CancelOrder {
                initiator: Default::default(),
                order_id: OrderId::from(Uuid::from_bytes(self.order_id)),
            }),
            tag::ACTION_CLOSE => Ok(Action::CloseOrder {
                initiator: Default::default(),
                order_id: OrderId::from(Uuid::from_bytes(self.order_id)),
            }),
            value => Err(AbiError::UnknownTag { field: "action kind", value }),
        }
    }
}

/// How many leverage levels an account record can carry, which caps how many a simulation may offer.
///
/// A fixed slot count is what keeps [`NtAccount`] a fixed layout. Eight covers every ladder a venue
/// publishes (1, 2, 3, 5, 10, 20, 50, 100 is already the longest in use) and the host refuses a
/// configuration that offers more, so a plugin never meets a truncated list.
pub const MAX_LEVERAGE_LEVELS: usize = 8;

/// The account beyond its balances, as [`AccountView`] crosses the waist. 144 bytes.
///
/// One record per step, after the open orders and before the liabilities. Absent thresholds are
/// `NaN` and `margin_account` is zero on a spot account, which is also what a host built before
/// margin existed means by sending nothing at all: the frame decoder reports no record, and the
/// plugin's side builds the spot view from that.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtAccount {
    pub assets: f64,
    pub liabilities: f64,
    pub equity: f64,
    /// Positive infinity when nothing is owed, as on the view.
    pub margin_level: f64,
    pub margin_call_level: f64,
    pub normal_level: f64,
    pub liquidation_level: f64,
    /// The first `level_count` entries are the levels on offer, ascending; the rest are zero.
    pub leverage_levels: [f64; MAX_LEVERAGE_LEVELS],
    pub level_count: u32,
    pub margin_call: u8,
    /// Whether the account is a margin account at all, which is what decides whether the terms above
    /// mean anything.
    pub margin_account: u8,
    pub liquidated: u8,
    /// Whether `settled_cash` and `unsettled_cash` mean anything. Was padding before settlement, so a
    /// host built before it sends zero, which reads as an account whose trades settle at once.
    pub has_settlement: u8,
    /// Cash that may be spent, in the reporting asset. Was the first `reserved` word.
    pub settled_cash: f64,
    /// Proceeds not settled yet, in the reporting asset. Was the second `reserved` word.
    pub unsettled_cash: f64,
}

const _: () = assert!(size_of::<NtAccount>() == 144);

impl NtAccount {
    /// The record of a view. The per-asset borrowings travel separately, as [`NtLiability`] records,
    /// because their count is the account's business and this layout is fixed.
    pub fn new(view: &AccountView) -> Self {
        let mut leverage_levels = [0.0; MAX_LEVERAGE_LEVELS];
        let mut level_count = 0u32;
        let (margin_call_level, normal_level, liquidation_level) = match &view.terms {
            Some(terms) => {
                for (slot, level) in leverage_levels.iter_mut().zip(terms.leverage_levels.iter()) {
                    *slot = *level;
                    level_count += 1;
                }
                (terms.margin_call_level, terms.normal_level, terms.liquidation_level)
            }
            None => (f64::NAN, f64::NAN, f64::NAN),
        };
        Self {
            assets: view.assets,
            liabilities: view.liabilities,
            equity: view.equity,
            margin_level: view.margin_level,
            margin_call_level,
            normal_level,
            liquidation_level,
            leverage_levels,
            level_count,
            margin_call: view.margin_call as u8,
            margin_account: view.terms.is_some() as u8,
            liquidated: view.liquidated as u8,
            has_settlement: view.settlement.is_some() as u8,
            settled_cash: view.settlement.map_or(0.0, |cash| cash.settled),
            unsettled_cash: view.settlement.map_or(0.0, |cash| cash.unsettled),
        }
    }

    /// The view this record describes, with `borrowings` rebuilt from the liability records that
    /// travelled with it.
    pub fn view(&self, liabilities: &[NtLiability]) -> AccountView {
        let terms = (self.margin_account != 0).then(|| MarginTerms {
            leverage_levels: self.leverage_levels[..(self.level_count as usize).min(MAX_LEVERAGE_LEVELS)].to_vec(),
            margin_call_level: self.margin_call_level,
            normal_level: self.normal_level,
            liquidation_level: self.liquidation_level,
        });
        AccountView {
            assets: self.assets,
            liabilities: self.liabilities,
            equity: self.equity,
            margin_level: self.margin_level,
            margin_call: self.margin_call != 0,
            liquidated: self.liquidated != 0,
            borrowings: liabilities.iter().map(|record| (record.asset_id(), record.liability())).collect(),
            terms,
            settlement: (self.has_settlement != 0).then_some(Settlement {
                settled: self.settled_cash,
                unsettled: self.unsettled_cash,
            }),
        }
    }
}

/// What the account owes in one asset. 48 bytes, the same shape as [`NtHolding`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtLiability {
    pub asset: [u8; 16],
    pub borrowed: f64,
    pub interest: f64,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtLiability>() == 48);

impl NtLiability {
    pub fn new(asset: &AssetId, liability: &Liability) -> Self {
        Self {
            asset: bytes(asset),
            borrowed: liability.borrowed,
            interest: liability.interest,
            reserved: [0; 2],
        }
    }

    pub fn asset_id(&self) -> AssetId {
        AssetId::from(Uuid::from_bytes(self.asset))
    }

    pub fn liability(&self) -> Liability {
        Liability {
            borrowed: self.borrowed,
            interest: self.interest,
        }
    }
}

/// The ordering the keyed arrays are built in: ascending by the UUID each record carries.
///
/// A free function rather than an `Ord` impl, because these are foreign-looking `#[repr(C)]` records
/// whose other fields have no order at all, and a full `Ord` would suggest one.
pub fn by_uuid(left: &[u8; 16], right: &[u8; 16]) -> Ordering {
    left.cmp(right)
}

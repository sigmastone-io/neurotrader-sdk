// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The fixed layouts `Step` carries.
//!
//! Seven records, all `#[repr(C)]`, all little-endian, none with implicit padding — every field is
//! either naturally aligned where it sits or preceded by an explicit `_pad`, so a record's bytes are
//! fully determined and none of them are uninitialized. Each carries a `reserved` tail, which is
//! what lets a field be added later without the layout moving.
//!
//! Times are microseconds since the Unix epoch, matching the store. An absent id is the all-zero
//! UUID.
//!
//! # Amounts
//!
//! A price, a quantity, a balance or a fee crosses as an [`NtDecimal`]: 16 bytes holding the exact
//! number, so that the algorithm decides from the figure the broker holds and the broker works the
//! figure the algorithm sent. An absent optional price is [`NtDecimal::ABSENT`]. What is a statistic
//! or a ratio (a volume, a leverage level, a margin level) crosses as an `f64`, and a candle carries
//! each of its four prices in both forms, since an algorithm decides from the one and feeds its
//! indicators the other.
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
use std::collections::HashMap;

use neurotrader_market_data::{AssetId, TickerId};
use uuid::Uuid;

use crate::decimal::Decimal;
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

    #[error("the {0} of a record is not an amount")]
    BadAmount(&'static str),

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

/// An exact amount as it crosses the waist. 16 bytes.
///
/// ```text
/// flags   u32    bits 16 to 23 hold the scale (0 to 28), bit 31 the sign, the rest are zero
/// lo      u32    the 96-bit whole number, lowest word first
/// mid     u32
/// hi      u32
/// ```
///
/// The value is the whole number divided by ten to the power of the scale, negative where the sign
/// bit is set. This is the layout `rust_decimal` serialises to, and one a decimal type of another
/// language is built from with a coefficient and an exponent. A zero is written without a sign.
///
/// **An absent amount has every bit of `flags` set**, which no amount has, since a scale ends at 28.
/// It is what an order type that has no trigger carries in its trigger slot. A reader refuses any
/// other `flags` that is not an amount rather than guessing what was meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct NtDecimal {
    pub flags: u32,
    pub lo: u32,
    pub mid: u32,
    pub hi: u32,
}

const _: () = assert!(size_of::<NtDecimal>() == 16);

impl NtDecimal {
    /// No amount here.
    pub const ABSENT: Self = Self {
        flags: u32::MAX,
        lo: 0,
        mid: 0,
        hi: 0,
    };

    pub const ZERO: Self = Self {
        flags: 0,
        lo: 0,
        mid: 0,
        hi: 0,
    };

    const SIGN: u32 = 1 << 31;
    const SCALE_SHIFT: u32 = 16;
    const SCALE_MASK: u32 = 0xff << Self::SCALE_SHIFT;

    pub fn new(value: Decimal) -> Self {
        let mantissa = value.mantissa();
        let magnitude = mantissa.unsigned_abs();
        Self {
            flags: (value.scale() << Self::SCALE_SHIFT) | if mantissa < 0 { Self::SIGN } else { 0 },
            lo: magnitude as u32,
            mid: (magnitude >> 32) as u32,
            hi: (magnitude >> 64) as u32,
        }
    }

    /// The amount, or [`ABSENT`](Self::ABSENT) for `None`.
    pub fn optional(value: Option<Decimal>) -> Self {
        value.map_or(Self::ABSENT, Self::new)
    }

    pub fn is_absent(&self) -> bool {
        self.flags == u32::MAX
    }

    /// The amount this holds, or `None` where it holds none. `field` names what was being read, for the refusal of bytes that are
    /// neither.
    pub fn get(&self, field: &'static str) -> Result<Option<Decimal>, AbiError> {
        if self.is_absent() {
            return Ok(None);
        }
        if self.flags & !(Self::SIGN | Self::SCALE_MASK) != 0 {
            return Err(AbiError::BadAmount(field));
        }
        let scale = (self.flags & Self::SCALE_MASK) >> Self::SCALE_SHIFT;
        Decimal::from_parts(self.lo, self.mid, self.hi, self.flags & Self::SIGN != 0, scale)
            .map(Some)
            .ok_or(AbiError::BadAmount(field))
    }

    /// The amount this holds, which the record requires.
    pub fn value(&self, field: &'static str) -> Result<Decimal, AbiError> {
        self.get(field)?.ok_or(AbiError::BadAmount(field))
    }
}

impl From<Decimal> for NtDecimal {
    fn from(value: Decimal) -> Self {
        Self::new(value)
    }
}

fn read_price(slot: &NtDecimal, what: &'static str) -> Result<Decimal, AbiError> {
    slot.get("price")?.ok_or(AbiError::MissingPrice(what))
}

/// The leverage a record carries, or the spot level when it carries none.
///
/// A cancel and a close carry no level, and a writer in another language may leave the word zero.
/// Anything that is not a finite level of at least one is read as the spot level rather than
/// refused, because the broker is the one that judges a level and refusing it here would hide the
/// refusal from the journal.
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
    /// Day: expires at the close of the session it was placed in.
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
fn type_fields(order_type: &OrderType) -> (u8, NtDecimal, NtDecimal) {
    const NONE: NtDecimal = NtDecimal::ABSENT;
    match order_type {
        OrderType::Market => (tag::TYPE_MARKET, NONE, NONE),
        OrderType::Limit { price } => (tag::TYPE_LIMIT, NONE, NtDecimal::new(*price)),
        OrderType::StopMarket { stop_price } => (tag::TYPE_STOP_MARKET, NtDecimal::new(*stop_price), NONE),
        OrderType::StopLimit { stop_price, limit_price } => (tag::TYPE_STOP_LIMIT, NtDecimal::new(*stop_price), NtDecimal::new(*limit_price)),
        OrderType::TakeProfit { trigger_price } => (tag::TYPE_TAKE_PROFIT, NtDecimal::new(*trigger_price), NONE),
        OrderType::StopLoss { trigger_price } => (tag::TYPE_STOP_LOSS, NtDecimal::new(*trigger_price), NONE),
    }
}

fn read_type(raw: u8, trigger_price: &NtDecimal, limit_price: &NtDecimal) -> Result<OrderType, AbiError> {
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

/// One asset's balance. 64 bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtHolding {
    pub asset: [u8; 16],
    pub free: NtDecimal,
    pub frozen: NtDecimal,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtHolding>() == 64);

impl NtHolding {
    pub fn new(asset: &AssetId, holding: &Holding) -> Self {
        Self {
            asset: bytes(asset),
            free: NtDecimal::new(holding.free()),
            frozen: NtDecimal::new(holding.frozen()),
            reserved: [0; 2],
        }
    }

    pub fn asset_id(&self) -> AssetId {
        AssetId::from(Uuid::from_bytes(self.asset))
    }

    pub fn holding(&self) -> Result<Holding, AbiError> {
        let free = self.free.value("free balance")?;
        let frozen = self.frozen.value("frozen balance")?;
        // `Holding` only exposes a free balance at construction, and freezing is what moves the rest
        // across — which is the honest way to build one, since a frozen balance is by definition
        // free collateral that was reserved. A balance below zero is not one, and the freeze says so.
        let mut holding = Holding::new(free.checked_add(frozen).ok_or(AbiError::BadAmount("balance"))?);
        holding.freeze(frozen).map_err(|_| AbiError::BadAmount("frozen balance"))?;
        Ok(holding)
    }
}

/// One candle, for one ticker. 192 bytes.
///
/// Each price is here twice: exact, for what the algorithm decides, and as the nearest `f64`, for
/// what it feeds its indicators. The host takes the second from the first, so a reader converts
/// nothing on a path that runs once per candle.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtCandle {
    pub ticker: [u8; 16],
    pub open_time_us: i64,
    pub close_time_us: i64,
    pub open: NtDecimal,
    pub high: NtDecimal,
    pub low: NtDecimal,
    pub close: NtDecimal,
    pub open_f64: f64,
    pub high_f64: f64,
    pub low_f64: f64,
    pub close_f64: f64,
    pub volume: f64,
    pub quote_asset_volume: f64,
    pub taker_buy_base_asset_volume: f64,
    pub taker_buy_quote_asset_volume: f64,
    pub number_of_trades: u64,
    pub reserved: [u64; 3],
}

const _: () = assert!(size_of::<NtCandle>() == 192);

impl NtCandle {
    pub fn new(ticker: &TickerId, candle: &OHLC) -> Self {
        Self {
            ticker: bytes(ticker),
            open_time_us: micros(candle.open_time()),
            close_time_us: micros(candle.close_time()),
            open: NtDecimal::new(candle.open()),
            high: NtDecimal::new(candle.high()),
            low: NtDecimal::new(candle.low()),
            close: NtDecimal::new(candle.close()),
            open_f64: candle.open_f64(),
            high_f64: candle.high_f64(),
            low_f64: candle.low_f64(),
            close_f64: candle.close_f64(),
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
        // The instants are checked rather than trusted, because an unrepresentable one is exactly what
        // a mislabelled epoch unit looks like on the way in.
        Ok(OHLC::from_both(
            time(self.open_time_us)?,
            [
                self.open.value("open of a candle")?,
                self.high.value("high of a candle")?,
                self.low.value("low of a candle")?,
                self.close.value("close of a candle")?,
            ],
            [self.open_f64, self.high_f64, self.low_f64, self.close_f64],
            self.volume,
            time(self.close_time_us)?,
            self.quote_asset_volume,
            self.number_of_trades,
            self.taker_buy_base_asset_volume,
            self.taker_buy_quote_asset_volume,
        ))
    }
}

/// What an algorithm is shown of one order it still has working with the broker. 216 bytes.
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
    pub quantity: NtDecimal,
    /// The stop or trigger price, for the types that have one. [`NtDecimal::ABSENT`] otherwise.
    pub trigger_price: NtDecimal,
    /// The limit price, for the types that have one. [`NtDecimal::ABSENT`] otherwise.
    pub limit_price: NtDecimal,
    pub filled_quantity: NtDecimal,
    pub filled_notional: NtDecimal,
    pub fees: NtDecimal,
    pub created_us: i64,
    pub updated_us: i64,
    /// Only meaningful when `time_in_force` is [`tag::TIF_GTD`].
    pub tif_expiry_us: i64,
    pub side: u8,
    pub order_type: u8,
    pub status: u8,
    pub time_in_force: u8,
    pub _pad: [u8; 4],
    /// The gearing the order was placed at; `1.0` for a spot order. See [`Order::with_leverage`].
    pub leverage: f64,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtOrderView>() == 216);

impl NtOrderView {
    pub fn new(order: &Order) -> Self {
        let (order_type, trigger_price, limit_price) = type_fields(order.order_type());
        let (time_in_force, tif_expiry_us) = tif_fields(order.time_in_force());
        Self {
            id: bytes(order.id()),
            parent: order.parent().map(|id| bytes(id)).unwrap_or(NO_ID),
            oco_group: order.oco_group().map(|id| bytes(id)).unwrap_or(NO_ID),
            ticker: bytes(order.ticker()),
            quantity: NtDecimal::new(order.quantity()),
            trigger_price,
            limit_price,
            filled_quantity: NtDecimal::new(order.filled_quantity()),
            filled_notional: NtDecimal::new(order.filled_notional()),
            fees: NtDecimal::new(order.total_fees()),
            created_us: micros(order.created_at()),
            updated_us: micros(order.updated_at()),
            tif_expiry_us,
            side: side_tag(order.side()),
            order_type,
            status: status_tag(order.status()),
            time_in_force,
            _pad: [0; 4],
            leverage: order.leverage(),
            reserved: [0; 2],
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
        read_type(self.order_type, &self.trigger_price, &self.limit_price)
    }

    pub fn status(&self) -> Result<OrderStatus, AbiError> {
        read_status(self.status)
    }

    pub fn time_in_force(&self) -> Result<TimeInForce, AbiError> {
        read_tif(self.time_in_force, self.tif_expiry_us)
    }

    /// The gearing the order was placed at, `1.0` where the record carries no level.
    pub fn leverage(&self) -> f64 {
        read_leverage(self.leverage)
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
            self.quantity.value("quantity of an order")?,
            self.status()?,
            self.time_in_force()?,
            time(self.created_us)?,
            time(self.updated_us)?,
            FillTotals {
                quantity: self.filled_quantity.value("filled quantity")?,
                notional: self.filled_notional.value("filled notional")?,
                fees: self.fees.value("fees of an order")?,
            },
            self.leverage(),
        ))
    }
}

/// One execution the broker made against an order of this instance's. 144 bytes.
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
    pub price: NtDecimal,
    pub quantity: NtDecimal,
    pub fee: NtDecimal,
    pub time_us: i64,
    pub side: u8,
    pub _pad: [u8; 7],
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtFill>() == 144);

impl NtFill {
    pub fn new(report: &FillReport) -> Self {
        Self {
            order: bytes(&report.order),
            parent: report.parent.as_ref().map(|id| bytes(id)).unwrap_or(NO_ID),
            ticker: bytes(&report.ticker),
            fee_asset: bytes(&report.fill.fee_asset),
            price: NtDecimal::new(report.fill.price),
            quantity: NtDecimal::new(report.fill.quantity),
            fee: NtDecimal::new(report.fill.fee),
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
                price: self.price.value("price of a fill")?,
                quantity: self.quantity.value("quantity of a fill")?,
                fee: self.fee.value("fee of a fill")?,
                fee_asset: AssetId::from(Uuid::from_bytes(self.fee_asset)),
                timestamp: time(self.time_us)?,
            },
        })
    }
}

/// One thing an algorithm wants done. 136 bytes.
///
/// An order *request* rather than an [`Order`]: a newly submitted order has no fills, no dependents
/// and no parent. `order_id` is the id being addressed, for a cancel or a close, and is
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
    pub quantity: NtDecimal,
    pub trigger_price: NtDecimal,
    pub limit_price: NtDecimal,
    /// Only meaningful when `time_in_force` is [`tag::TIF_GTD`].
    pub tif_expiry_us: i64,
    pub kind: u8,
    pub side: u8,
    pub order_type: u8,
    pub time_in_force: u8,
    pub _pad: [u8; 4],
    /// The gearing a submit asks for; `1.0` for a spot order and ignored on a cancel or a close.
    pub leverage: f64,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtAction>() == 136);

impl NtAction {
    /// A submission. The order's id is left unset for the host to mint.
    pub fn submit(
        ticker: &TickerId,
        side: &OrderSide,
        order_type: &OrderType,
        quantity: Decimal,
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
            quantity: NtDecimal::new(quantity),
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
            quantity: NtDecimal::ZERO,
            trigger_price: NtDecimal::ABSENT,
            limit_price: NtDecimal::ABSENT,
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
                let order_type = read_type(self.order_type, &self.trigger_price, &self.limit_price)?;
                let time_in_force = read_tif(self.time_in_force, self.tif_expiry_us)?;
                let quantity = self.quantity.value("quantity of an order")?;
                let mut order = match order_type {
                    OrderType::Market => Order::new_market_order(ticker, side, quantity, time_in_force),
                    OrderType::Limit { price } => Order::new_limit_order(ticker, side, quantity, price, time_in_force),
                    OrderType::StopMarket { stop_price } => Order::new_stop_market_order(ticker, side, quantity, stop_price, time_in_force),
                    OrderType::StopLimit { stop_price, limit_price } => {
                        Order::new_stop_limit_order(ticker, side, quantity, stop_price, limit_price, time_in_force)
                    }
                    OrderType::TakeProfit { trigger_price } => Order::new_take_profit_order(ticker, side, quantity, trigger_price, time_in_force),
                    OrderType::StopLoss { trigger_price } => Order::new_stop_loss_order(ticker, side, quantity, trigger_price, time_in_force),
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

/// The account beyond its balances, as [`AccountView`] crosses the waist. 200 bytes.
///
/// One record per step, after the open orders and before the liabilities. Absent thresholds are
/// `NaN` and `margin_account` is zero on a spot account. The money is exact; the level, the bars and
/// the ladder are ratios and are `f64`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtAccount {
    pub assets: NtDecimal,
    pub liabilities: NtDecimal,
    pub equity: NtDecimal,
    /// Cash that may be spent, in the reporting asset. Zero where `has_settlement` is.
    pub settled_cash: NtDecimal,
    /// Proceeds not settled yet, in the reporting asset. Zero where `has_settlement` is.
    pub unsettled_cash: NtDecimal,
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
    /// Whether `settled_cash` and `unsettled_cash` mean anything. Zero on an account whose trades
    /// settle at once.
    pub has_settlement: u8,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtAccount>() == 200);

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
            assets: NtDecimal::new(view.assets),
            liabilities: NtDecimal::new(view.liabilities),
            equity: NtDecimal::new(view.equity),
            settled_cash: NtDecimal::new(view.settlement.map_or(Decimal::ZERO, |cash| cash.settled)),
            unsettled_cash: NtDecimal::new(view.settlement.map_or(Decimal::ZERO, |cash| cash.unsettled)),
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
            reserved: [0; 2],
        }
    }

    /// The view this record describes, with `borrowings` rebuilt from the liability records that
    /// travelled with it.
    pub fn view(&self, liabilities: &[NtLiability]) -> Result<AccountView, AbiError> {
        let terms = (self.margin_account != 0).then(|| MarginTerms {
            leverage_levels: self.leverage_levels[..(self.level_count as usize).min(MAX_LEVERAGE_LEVELS)].to_vec(),
            margin_call_level: self.margin_call_level,
            normal_level: self.normal_level,
            liquidation_level: self.liquidation_level,
        });
        let settlement = match self.has_settlement {
            0 => None,
            _ => Some(Settlement {
                settled: self.settled_cash.value("settled cash")?,
                unsettled: self.unsettled_cash.value("unsettled cash")?,
            }),
        };
        let mut borrowings = HashMap::with_capacity(liabilities.len());
        for record in liabilities {
            borrowings.insert(record.asset_id(), record.liability()?);
        }
        Ok(AccountView {
            assets: self.assets.value("assets of an account")?,
            liabilities: self.liabilities.value("liabilities of an account")?,
            equity: self.equity.value("equity of an account")?,
            margin_level: self.margin_level,
            margin_call: self.margin_call != 0,
            liquidated: self.liquidated != 0,
            borrowings,
            terms,
            settlement,
        })
    }
}

/// What the account owes in one asset. 64 bytes, the same shape as [`NtHolding`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct NtLiability {
    pub asset: [u8; 16],
    pub borrowed: NtDecimal,
    pub interest: NtDecimal,
    pub reserved: [u64; 2],
}

const _: () = assert!(size_of::<NtLiability>() == 64);

impl NtLiability {
    pub fn new(asset: &AssetId, liability: &Liability) -> Self {
        Self {
            asset: bytes(asset),
            borrowed: NtDecimal::new(liability.borrowed),
            interest: NtDecimal::new(liability.interest),
            reserved: [0; 2],
        }
    }

    pub fn asset_id(&self) -> AssetId {
        AssetId::from(Uuid::from_bytes(self.asset))
    }

    pub fn liability(&self) -> Result<Liability, AbiError> {
        Ok(Liability {
            borrowed: self.borrowed.value("borrowed amount")?,
            interest: self.interest.value("interest owed")?,
        })
    }
}

/// The ordering the keyed arrays are built in: ascending by the UUID each record carries.
///
/// A free function rather than an `Ord` impl, because these are foreign-looking `#[repr(C)]` records
/// whose other fields have no order at all, and a full `Ord` would suggest one.
pub fn by_uuid(left: &[u8; 16], right: &[u8; 16]) -> Ordering {
    left.cmp(right)
}

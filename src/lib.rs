// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The NeuroTrader plugin SDK: everything needed to write a trading algorithm, and nothing else.
//!
//! An algorithm implements [`quant::algorithm::Adapter`]. The engine hands it candles and the state
//! of its account — the balances, and on a margin account what it owes and how far it is from being
//! liquidated ([`AccountView`](trading::AccountView)) — and it hands back [`Action`](trading::Action)s. It never simulates a fill, never
//! decides a fee, and never reads a file — the host owns all of that.
//!
//! # The shape of an algorithm
//!
//! * [`validate`](quant::algorithm::Adapter::validate) — refuse a configuration this strategy cannot trade, before a run starts.
//! * [`setup`](quant::algorithm::Adapter::setup) — resolve tickers and indicator handles.
//! * [`step`](quant::algorithm::Adapter::step) — one candle set in, the actions it wants out.
//! * [`store_state`](quant::algorithm::Adapter::store_state) / [`restore_state`](quant::algorithm::Adapter::restore_state) — what only the algorithm
//!   knows, for a run that is paused and resumed.
//!
//! [`initialize`](quant::algorithm::Adapter::initialize) and
//! [`run`](quant::algorithm::Adapter::run) are *provided* and are what the engine actually calls;
//! each does one thing with the declared indicators before handing over. Overriding one of those
//! instead of implementing its required half is the way to silently lose every indicator.
//!
//! # Indicators are declared, not computed
//!
//! An algorithm returns a JSON [`Declaration`](quant::indicators::Declaration) from
//! [`indicators`](quant::algorithm::Adapter::indicators) and reads values by
//! [`Handle`](quant::indicators::Handle). Nothing in the engine learns what a moving average is;
//! the work happens on this side of the boundary, in [`IndicatorSet`](quant::indicators::IndicatorSet),
//! which the provided `initialize` builds and the provided `run` feeds. Warm-up belongs to the
//! indicator: a value is `NaN` until its window is full, never `0.0`.
//!
//! # Amounts are exact
//!
//! A price, a quantity, a balance and a fee are a [`Decimal`](decimal::Decimal): the number as the venue wrote it, with no binary
//! rounding. What an algorithm decides from and what it sends crosses the boundary in that form, so the order it sizes is the order
//! the broker works. What is a statistic stays an `f64`: a volume, an indicator, an average. A candle offers each of its prices in both
//! forms ([`close`](quant::OHLC::close) and [`close_f64`](quant::OHLC::close_f64)), since an algorithm decides from the one and
//! computes with the other.
//!
//! The rules of an instrument ([`InstrumentRules`](trading::InstrumentRules)) are the tick of its prices, the step of its quantities
//! and the minimums of an order. The host supplies them through [`Adapter::rules`](quant::algorithm::Adapter::rules) before `setup`,
//! and they put a computed figure on the venue's grid: [`sellable`](trading::InstrumentRules::sellable) is the balance an order can
//! sell, [`price`](trading::InstrumentRules::price) a level on the tick. The broker holds every order to the same rules.
//!
//! # Determinism is half the author's
//!
//! The engine promises that everything it controls is a function of the data and one `u64`. It
//! derives a seed per instance and supplies it through [`Adapter::seed`](quant::algorithm::Adapter::seed)
//! before `initialize`. An algorithm that draws from it — see [`determinism::Prng`] — makes a run
//! replayable; one that reaches for `rand::rng()` or the clock makes it not, and nothing at this
//! boundary can stop it.
//!
//! # Analysis tools are a second contract
//!
//! What is computed over a finished run is not part of an algorithm. It is a tool, described by a
//! [`ToolDefinition`](analysis::ToolDefinition) and written against the traits of [`analysis`],
//! which declare inputs and typed outputs the way an algorithm declares its indicators.

pub mod abi;
pub mod algorithm_instance;
pub mod analysis;
pub mod decimal;
pub mod determinism;
pub mod logging;
pub mod quant;
pub mod trading;
mod wide;

/// The `tracing` crate the host was built against.
///
/// Log through this rather than a direct dependency, so a plugin's events reach the engine's
/// subscriber instead of a second, unconfigured one. See [`logging::targets`].
pub use tracing;

/// What nearly every algorithm imports.
pub mod prelude {
    pub use crate::algorithm_instance::AlgorithmInstanceId;
    pub use crate::decimal::{Decimal, Rounding};
    pub use crate::determinism::Prng;
    pub use crate::logging::targets;
    pub use crate::quant::algorithm::{Adapter, AlgorithmError, AlgorithmId, Category, Definition, Requirement, Role, Slot, Slots};
    pub use crate::quant::indicators::{CURRENT_VERSION, Handle, IndicatorSet};
    pub use crate::quant::{Interval, OHLC, Period, Schedule, Timestamp};
    pub use crate::trading::{
        AccountView, Action, Holding, InstrumentRules, Liability, MarginTerms, OcoGroupId, Order, OrderId, OrderSide, OrderStatus, OrderType,
        Settlement, TimeInForce,
    };
    pub use neurotrader_market_data::{AssetId, AssetType, Ticker, TickerId};
}

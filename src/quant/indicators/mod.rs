// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Technical indicators, and the machinery that puts them in an algorithm's hands.
//!
//! An algorithm *declares* the indicators it needs and then simply reads their values. It does not
//! build them, feed them candles, or keep them across a pause, and neither does the engine: the work
//! happens on the algorithm's side of the plugin boundary, driven by
//! [`quant::algorithm::Adapter`](crate::quant::algorithm::Adapter)'s provided `initialize` and
//! `run`. What crosses the boundary is a JSON [`Declaration`], which a plugin written in another
//! language can produce as easily as this one.
//!
//! The pieces, in the order they are used:
//!
//! * [`Declaration`] — the document an algorithm returns, and what it means.
//! * [`Kind`] — the registry of indicators this build can construct, what each of them [produces](Output), and the check a declaration is validated
//!   against before a run starts.
//! * [`Instrument`] — one built indicator, dispatched by enum because the [`Indicator`] trait is generic and so cannot be held behind a trait object.
//! * [`IndicatorSet`] — the declared indicators, resolved against the algorithm's real tickers, fed every candle, and read by the strategy body and
//!   by the run's output.
//!
//! One declaration entry is one indicator and not necessarily one series. A kind may produce several
//! values from a candle — a Bollinger band is an average and two bands, computed together because
//! they are one calculation — and each becomes its own series, named `<entry>.<output>`. An entry on a
//! kind that produces a single value keeps exactly the name it was given, which is the common case
//! and every moving average.
//!
//! Warm-up belongs to the indicator, not to the engine and not to the algorithm. The assumption is
//! the live case — candles arrive one at a time and there is no history to rewind to — so an
//! indicator returns `NaN` until its window is full. `NaN` rather than `0.0` because zero is a
//! plausible value and a consumer cannot tell it apart from a real one; a strategy may either count
//! candles or test for finiteness, and a chart simply leaves the gap.
//!
//! [`Indicator`]: indicator::Indicator

pub mod atr;
pub mod bollinger;
pub mod declaration;
pub mod donchian;
pub mod ema;
pub mod error;
pub mod indicator;
pub mod instrument;
pub mod kind;
pub mod macd;
pub mod roc;
pub mod rsi;
pub mod set;
pub mod sma;

pub use atr::{ATR, ATRConfig};
pub use bollinger::{Bands, BollingerBands, BollingerConfig};
pub use declaration::{CURRENT_VERSION, Declaration, Entry, OUTPUT_SEPARATOR, Rule, SERIES_SEPARATOR, Source};
pub use donchian::{Channel, Donchian, DonchianConfig};
pub use ema::{EMA, EMAConfig};
pub use error::IndicatorError;
pub use indicator::Indicator;
pub use instrument::Instrument;
pub use kind::{Kind, Output, Placement};
pub use macd::{MACD, MACDConfig, Macd};
pub use roc::{ROC, ROCConfig};
pub use rsi::{RSI, RSIConfig};
pub use set::{Descriptor, Handle, IndicatorSet, SeriesEntry};
pub use sma::{SMA, SMAConfig};

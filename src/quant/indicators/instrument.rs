// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::quant::OHLC;
use crate::quant::indicators::indicator::Indicator as _;
use crate::quant::indicators::kind::Kind;
use crate::quant::indicators::{ATR, BollingerBands, Donchian, EMA, MACD, ROC, RSI, SMA};

/// One built indicator, ready to be fed candles.
///
/// The [`Indicator`](crate::quant::indicators::indicator::Indicator) trait is generic over its
/// output and its extra input, so it is not dyn-compatible and a heterogeneous set of indicators
/// cannot be held behind a trait object. This enum is the dispatch, the same way the engine's own
/// broker and data-source enums are: one variant per concrete indicator, forwarding every call.
///
/// The serialized form is what a paused run stores and a resumed one puts back, which is why the
/// concrete indicators derive `Serialize`/`Deserialize` — an indicator's warm-up window is exactly
/// the thing that cannot be recovered by replaying candles a resumed run will never see again.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Instrument {
    Sma(SMA),
    Ema(EMA),
    Bollinger(BollingerBands),
    Rsi(RSI),
    Roc(ROC),
    Macd(MACD),
    Donchian(Donchian),
    Atr(ATR),
}

impl Instrument {
    pub fn kind(&self) -> Kind {
        match self {
            Instrument::Sma(_) => Kind::Sma,
            Instrument::Ema(_) => Kind::Ema,
            Instrument::Bollinger(_) => Kind::Bollinger,
            Instrument::Rsi(_) => Kind::Rsi,
            Instrument::Roc(_) => Kind::Roc,
            Instrument::Macd(_) => Kind::Macd,
            Instrument::Donchian(_) => Kind::Donchian,
            Instrument::Atr(_) => Kind::Atr,
        }
    }

    /// Human-readable name of the underlying indicator, for labels and messages.
    pub fn name(&self) -> &str {
        match self {
            Instrument::Sma(sma) => sma.name(),
            Instrument::Ema(ema) => ema.name(),
            Instrument::Bollinger(bollinger) => bollinger.name(),
            Instrument::Rsi(rsi) => rsi.name(),
            Instrument::Roc(roc) => roc.name(),
            Instrument::Macd(macd) => macd.name(),
            Instrument::Donchian(donchian) => donchian.name(),
            Instrument::Atr(atr) => atr.name(),
        }
    }

    /// How many values this indicator produces from each candle, which is how long the buffer
    /// [`update`](Self::update) writes into has to be.
    pub fn outputs(&self) -> usize {
        self.kind().outputs().len()
    }

    /// Feeds one candle and writes this indicator's values into `out`, in the order
    /// [`Kind::outputs`] declares them. Each is `NaN` while the indicator is still warming up:
    /// warm-up is the indicator's own business, since it is the only thing that knows how much
    /// history it needs and a live run has none to rewind to.
    ///
    /// The values are written into a buffer the caller owns rather than returned. This runs once per
    /// indicator per candle, so a `Vec` would be an allocation on the hot path of every backtest, and
    /// a buffer held inside the indicator would be state that a pause has to serialize and a resume
    /// has to re-size. `out` must be [`outputs`](Self::outputs) long — the caller sized it from the
    /// same declaration that built this, so a shorter one is a bug and panics rather than silently
    /// dropping a series.
    pub fn update(&mut self, candle: &OHLC, out: &mut [f64]) {
        match self {
            Instrument::Sma(sma) => out[0] = sma.update(candle, &()),
            Instrument::Ema(ema) => out[0] = ema.update(candle, &()),
            Instrument::Bollinger(bollinger) => out[..3].copy_from_slice(&bollinger.update(candle, &())),
            Instrument::Rsi(rsi) => out[0] = rsi.update(candle, &()),
            Instrument::Roc(roc) => out[0] = roc.update(candle, &()),
            Instrument::Macd(macd) => out[..3].copy_from_slice(&macd.update(candle, &())),
            Instrument::Donchian(donchian) => out[..2].copy_from_slice(&donchian.update(candle, &())),
            Instrument::Atr(atr) => out[0] = atr.update(candle, &()),
        }
    }
}

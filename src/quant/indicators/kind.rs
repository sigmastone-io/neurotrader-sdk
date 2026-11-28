// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::quant::indicators::error::IndicatorError;
use crate::quant::indicators::indicator::Indicator as _;
use crate::quant::indicators::instrument::Instrument;
use crate::quant::indicators::{
    ATR, ATRConfig, BollingerBands, BollingerConfig, Donchian, DonchianConfig, EMA, EMAConfig, MACD, MACDConfig, ROC, ROCConfig, RSI, RSIConfig, SMA,
    SMAConfig,
};

/// The indicators this build knows how to construct.
///
/// This is the registry's vocabulary: the `kind` field of a declaration entry names one of these,
/// and a name that is not one of them is a validation failure rather than a series that silently
/// never appears. Adding an indicator means a variant here, its own parameter type, an arm in
/// [`Kind::build`], and a variant of [`Instrument`] — the same enum-dispatch shape the brokers and
/// data sources use.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Sma,
    Ema,
    Bollinger,
    Rsi,
    Roc,
    Macd,
    Donchian,
    Atr,
}

/// Where a series belongs on a chart.
///
/// A property of the *output* rather than of the declaration: whether a moving average shares the
/// price scale is a fact about moving averages, not a preference of the strategy that asked for one.
/// It cannot be a property of the kind either — a MACD's line and signal share one pane while its
/// histogram is a different reading of the same indicator, and a Bollinger band is an overlay
/// wherever an RSI is a pane of its own.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Drawn over the candles, on their price scale.
    Overlay,
    /// Drawn in a pane of its own, on its own scale.
    Pane,
}

/// One value an indicator produces from each candle.
///
/// Most indicators produce one and it needs no name: a declaration entry called `fast` on an `sma`
/// gives a single series called `fast`, which is what it has always been. An indicator that produces
/// several has to distinguish them, and does so with a [`suffix`](Self::suffix) that joins the
/// declared name — an entry called `bb` on a `bollinger` gives `bb.upper`, `bb.middle` and
/// `bb.lower`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// What distinguishes this output from the kind's others, or `None` for a kind that produces a
    /// single value. `None` is not the empty string: it means there is nothing to distinguish, and
    /// the series keeps exactly the name the declaration gave it.
    pub suffix: Option<&'static str>,
    /// Where this output belongs on a chart.
    pub placement: Placement,
}

impl Output {
    const fn unnamed(placement: Placement) -> Self {
        Self { suffix: None, placement }
    }

    const fn named(suffix: &'static str, placement: Placement) -> Self {
        Self {
            suffix: Some(suffix),
            placement,
        }
    }
}

/// The outputs of a kind that produces one value on the price scale. The common case, shared rather
/// than repeated so that a new moving average cannot accidentally describe itself differently.
const SINGLE_OVERLAY: &[Output] = &[Output::unnamed(Placement::Overlay)];

/// The outputs of a kind that produces one value on a scale of its own — an oscillator bounded to
/// nought and a hundred, a return in percent — which has no business being drawn against a price.
const SINGLE_PANE: &[Output] = &[Output::unnamed(Placement::Pane)];

/// Upper, middle and lower, in that order: it is the order a chart draws them in, and the middle
/// band is the moving average the other two are measured from.
const BOLLINGER: &[Output] = &[
    Output::named("upper", Placement::Overlay),
    Output::named("middle", Placement::Overlay),
    Output::named("lower", Placement::Overlay),
];

/// The parameters `sma` takes: a window length, and nothing else.
///
/// `deny_unknown_fields` is what turns a misspelt parameter into a refusal instead of a silently
/// defaulted one — the whole point of validating a declaration before the run starts. It is also
/// what refuses a parameter that belongs to another kind, so `sma` needs no hand-written branch to
/// say that it takes no multiplier.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmaParameters {
    period: usize,
}

/// The parameters `ema` takes: a window length, and optionally the smoothing factor that otherwise
/// follows from it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmaParameters {
    period: usize,
    #[serde(default)]
    multiplier: Option<f64>,
}

/// The parameters `bollinger` takes: the window of the middle band, and how many standard deviations
/// the outer two sit from it.
///
/// `multiplier` here is a band width — two standard deviations by convention — and has nothing to do
/// with the smoothing factor `ema` means by the same word. That the two can now be told apart is the
/// point of each kind owning its parameters.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BollingerParameters {
    #[serde(default = "bollinger_period")]
    period: usize,
    #[serde(default = "bollinger_multiplier")]
    multiplier: f64,
}

/// Line, signal and histogram, in that order. All three share one pane: the histogram is the gap
/// between the other two, so drawing it anywhere else would put a difference on a different scale
/// from the values it is a difference of.
const MACD_OUTPUTS: &[Output] = &[
    Output::named("macd", Placement::Pane),
    Output::named("signal", Placement::Pane),
    Output::named("histogram", Placement::Pane),
];

/// The two edges of a Donchian channel, drawn over the candles because that is what they are: prices
/// the market actually reached.
const DONCHIAN: &[Output] = &[Output::named("upper", Placement::Overlay), Output::named("lower", Placement::Overlay)];

/// The parameters `macd` takes: three windows, and no single one — which is the case a shared
/// parameter struct could not describe at all.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MacdParameters {
    #[serde(default = "macd_fast")]
    fast_period: usize,
    #[serde(default = "macd_slow")]
    slow_period: usize,
    #[serde(default = "macd_signal")]
    signal_period: usize,
}

/// The parameters `atr` takes: the window the true range is smoothed over.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AtrParameters {
    #[serde(default = "atr_period")]
    period: usize,
}

/// Fourteen, which is Wilder's own.
fn atr_period() -> usize {
    14
}

/// The parameters `donchian` takes: how many candles the channel spans.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DonchianParameters {
    #[serde(default = "donchian_period")]
    period: usize,
}

fn macd_fast() -> usize {
    12
}

fn macd_slow() -> usize {
    26
}

fn macd_signal() -> usize {
    9
}

fn donchian_period() -> usize {
    20
}

/// The parameters `rsi` takes: the window its average gain and loss are smoothed over.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RsiParameters {
    #[serde(default = "rsi_period")]
    period: usize,
}

/// The parameters `roc` takes: how far back the return is measured.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RocParameters {
    #[serde(default = "roc_period")]
    period: usize,
}

fn bollinger_period() -> usize {
    20
}

/// Fourteen, which is Wilder's own and what every chart defaults to.
fn rsi_period() -> usize {
    14
}

fn roc_period() -> usize {
    10
}

fn bollinger_multiplier() -> f64 {
    2.0
}

/// Reads one kind's own parameter type out of a declaration entry's `params` object.
///
/// Each kind owns its parameters because they have nothing in common beyond a habit of being called
/// `period`: a MACD takes three windows and no single one, a band takes a width, and a word like
/// `multiplier` means a smoothing factor to one kind and a number of standard deviations to another.
/// One shared struct could only describe them as a union of optional fields, which is exactly what
/// `deny_unknown_fields` exists to prevent.
fn parameters<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    serde_json::from_value(params.clone()).map_err(|error| error.to_string())
}

/// A window length is a count of candles, so zero is not a short window but no window at all.
fn window(period: usize) -> Result<usize, String> {
    if period == 0 {
        return Err("period must be at least 1".to_string());
    }
    Ok(period)
}

/// The smoothing factor an exponential average means by `multiplier`, given or derived.
///
/// `(0, 1]` is the range of a *smoothing factor*: the fraction of the gap to the new close that each
/// candle closes, where 1 means follow the price exactly and 0 would mean never move. It is
/// deliberately local to `ema`. A band multiplier — three standard deviations of an ATR — is the same
/// word for an unrelated quantity, and validating it against this range is how a perfectly ordinary
/// parameter came to be refused with a message about smoothing.
fn smoothing(period: usize, multiplier: Option<f64>) -> Result<f64, String> {
    match multiplier {
        Some(multiplier) if !multiplier.is_finite() || multiplier <= 0.0 || multiplier > 1.0 => {
            Err(format!("multiplier must be in (0, 1], not {}", multiplier))
        }
        Some(multiplier) => Ok(multiplier),
        None => Ok(2.0 / (period as f64 + 1.0)),
    }
}

/// How far a band sits from the average it is measured against, in standard deviations.
///
/// Any positive number is meaningful — two by convention, three for a wider stop — so the only thing
/// to refuse is a width that would put both bands on the average or make them cross.
fn band(multiplier: f64) -> Result<f64, String> {
    if !multiplier.is_finite() || multiplier <= 0.0 {
        return Err(format!("multiplier must be a positive number of standard deviations, not {}", multiplier));
    }
    Ok(multiplier)
}

impl Kind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Sma => "sma",
            Kind::Ema => "ema",
            Kind::Bollinger => "bollinger",
            Kind::Rsi => "rsi",
            Kind::Roc => "roc",
            Kind::Macd => "macd",
            Kind::Donchian => "donchian",
            Kind::Atr => "atr",
        }
    }

    /// Everything this kind produces from a candle, in the order it produces them.
    ///
    /// Fixed per kind and therefore known before a run starts, which is what lets a declaration be
    /// turned into a column layout at `initialize` and lets the values be written into a buffer the
    /// caller already owns. The index into this slice is the index into that buffer.
    pub fn outputs(&self) -> &'static [Output] {
        match self {
            Kind::Sma | Kind::Ema => SINGLE_OVERLAY,
            Kind::Bollinger => BOLLINGER,
            Kind::Rsi | Kind::Roc | Kind::Atr => SINGLE_PANE,
            Kind::Macd => MACD_OUTPUTS,
            Kind::Donchian => DONCHIAN,
        }
    }

    /// Builds one indicator from the `params` object of a declaration entry.
    ///
    /// Each arm reads its own parameter type: what is valid is decided by the kind that has an
    /// opinion about it, never by a check shared with kinds that mean something else by the same
    /// field name.
    ///
    /// The error carries no entry name — the caller knows which entry it is working on and wraps
    /// this in [`IndicatorError::Entry`], so a message never has to repeat it.
    pub fn build(&self, params: &Value) -> Result<Instrument, String> {
        Ok(match self {
            Kind::Sma => {
                let parameters: SmaParameters = parameters(params)?;
                Instrument::Sma(SMA::new(SMAConfig {
                    period: window(parameters.period)?,
                }))
            }
            Kind::Ema => {
                let parameters: EmaParameters = parameters(params)?;
                let period = window(parameters.period)?;
                Instrument::Ema(EMA::new(EMAConfig {
                    period,
                    multiplier: smoothing(period, parameters.multiplier)?,
                }))
            }
            Kind::Bollinger => {
                let parameters: BollingerParameters = parameters(params)?;
                Instrument::Bollinger(BollingerBands::new(BollingerConfig {
                    period: window(parameters.period)?,
                    multiplier: band(parameters.multiplier)?,
                }))
            }
            Kind::Rsi => {
                let parameters: RsiParameters = parameters(params)?;
                Instrument::Rsi(RSI::new(RSIConfig {
                    period: window(parameters.period)?,
                }))
            }
            Kind::Roc => {
                let parameters: RocParameters = parameters(params)?;
                Instrument::Roc(ROC::new(ROCConfig {
                    period: window(parameters.period)?,
                }))
            }
            Kind::Macd => {
                let parameters: MacdParameters = parameters(params)?;
                let fast = window(parameters.fast_period)?;
                let slow = window(parameters.slow_period)?;
                // The kind's own opinion about its own parameters: two averages of the same length
                // never converge or diverge, so their difference is the zero line for the whole run.
                if fast >= slow {
                    return Err(format!("the fast period ({}) must be shorter than the slow one ({})", fast, slow));
                }
                Instrument::Macd(MACD::new(MACDConfig {
                    fast_period: fast,
                    slow_period: slow,
                    signal_period: window(parameters.signal_period)?,
                }))
            }
            Kind::Donchian => {
                let parameters: DonchianParameters = parameters(params)?;
                Instrument::Donchian(Donchian::new(DonchianConfig {
                    period: window(parameters.period)?,
                }))
            }
            Kind::Atr => {
                let parameters: AtrParameters = parameters(params)?;
                Instrument::Atr(ATR::new(ATRConfig {
                    period: window(parameters.period)?,
                }))
            }
        })
    }

    /// Whether `params` would build, without building it. What
    /// [`Adapter::validate`](crate::quant::algorithm::Adapter::validate) checks a declaration with.
    pub fn check(&self, params: &Value) -> Result<(), IndicatorError> {
        self.build(params).map(|_| ()).map_err(|reason| IndicatorError::Entry {
            name: self.as_str().to_string(),
            reason,
        })
    }
}

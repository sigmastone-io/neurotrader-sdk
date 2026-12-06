// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What every tool is handed beside its inputs, and how it declines.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::determinism::Prng;
use crate::quant::{Interval, Timestamp};
use neurotrader_market_data::AssetId;

/// The length of a year in seconds, at 365.25 days.
///
/// One figure for every tool, so that an annualised return and the elapsed time it was annualised
/// over cannot disagree by the quarter day between two reasonable definitions.
const SECONDS_PER_YEAR: f64 = 365.25 * 86_400.0;

/// The facts of the run a tool is computing over.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunFacts {
    /// The interval of the run's bars.
    pub interval: Interval,
    /// The time of the first observation of the equity series.
    pub first: Timestamp,
    /// The time of the last.
    pub last: Timestamp,
    /// The number of bars: the length of every per-bar input and of every returned series.
    pub bars: usize,
    /// The asset equity and every amount of [`Unit::Currency`](crate::analysis::Unit::Currency) is
    /// measured in.
    pub quote: AssetId,
}

impl RunFacts {
    /// The calendar time from the first observation to the last, in years of 365.25 days.
    ///
    /// Calendar time and not a count of periods, because that is what a compound annual growth
    /// rate is defined over: a market that was closed for a weekend still took the weekend.
    pub fn years(&self) -> f64 {
        (self.last - self.first).num_milliseconds() as f64 / 1_000.0 / SECONDS_PER_YEAR
    }
}

/// The resolved conventions, the parameters and the seed of one call.
///
/// The conventions arrive as plain numbers because resolving them is the host's work: a tool is
/// told there are 365.25 periods in a year and never learns whether that came from the calendar of
/// the instrument or from a figure the user typed.
///
/// **A convention the tool did not declare is `NaN` here.** A tool that read one without listing it
/// would be left stale when the setting changed, and a `NaN` that spreads into every figure is how
/// that mistake shows itself on the first run.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    /// The number of return periods in a year, for [`Convention::Annualisation`](crate::analysis::Convention::Annualisation).
    pub periods_per_year: f64,
    /// The confidence level as a fraction, for [`Convention::Confidence`](crate::analysis::Convention::Confidence).
    pub confidence: f64,
    /// The parameter object, already checked against the tool's schema and with every default the
    /// schema states filled in. `Value::Null` for a tool that takes none.
    pub parameters: &'a Value,
    /// A seed that belongs to this step of this pipeline on this run, and to nothing else.
    pub seed: u64,
    pub run: &'a RunFacts,
}

impl Context<'_> {
    /// The numeric parameter `key`.
    ///
    /// A refusal rather than a default when it is absent or not a number: the host has filled in
    /// the schema's defaults, so an absent key means the schema and the code disagree, and a default
    /// chosen here would hide that behind a plausible figure.
    pub fn number(&self, key: &str) -> Result<f64, Refusal> {
        self.parameters
            .get(key)
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite())
            .ok_or_else(|| Refusal::new(format!("the parameter `{key}` is not a number")))
    }

    /// The whole-number parameter `key`.
    pub fn integer(&self, key: &str) -> Result<i64, Refusal> {
        self.parameters
            .get(key)
            .and_then(Value::as_i64)
            .ok_or_else(|| Refusal::new(format!("the parameter `{key}` is not a whole number")))
    }

    /// The boolean parameter `key`.
    pub fn flag(&self, key: &str) -> Result<bool, Refusal> {
        self.parameters
            .get(key)
            .and_then(Value::as_bool)
            .ok_or_else(|| Refusal::new(format!("the parameter `{key}` is not true or false")))
    }

    /// A generator at the start of this call's stream.
    ///
    /// The only source of randomness a tool may use. It starts at the same place on every call with
    /// the same context, which is what makes a stored result reproducible from the run alone.
    pub fn generator(&self) -> Prng {
        Prng::new(self.seed)
    }
}

/// A tool's statement that it cannot work with these parameters on this run.
///
/// For what makes the whole computation meaningless: a window longer than the series, a parameter
/// outside what the method allows. It is a result and not a fault, and the message is shown to the
/// user, so it says what to change. An output that merely has no value on this run is not a refusal;
/// that is [`Outputs::undefined`](crate::analysis::Outputs::undefined), and the rest of the tool's
/// outputs stand.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
#[error("{message}")]
pub struct Refusal {
    message: String,
}

impl Refusal {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

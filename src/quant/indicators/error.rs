// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use crate::quant::algorithm::AlgorithmError;

/// Everything that can go wrong between an algorithm's indicator declaration and a working set of
/// indicators.
///
/// All of these are refusals to start, never conditions to carry on from: an algorithm whose
/// declaration does not resolve would otherwise read a value that is not the one it asked for, and
/// a strategy quietly reading the wrong series is worse than a run that does not begin.
#[derive(Debug, thiserror::Error)]
pub enum IndicatorError {
    #[error("the indicator declaration is not valid JSON: {0}")]
    Malformed(String),

    #[error("indicator declaration version {found} is not supported; this build understands version {supported}")]
    UnsupportedVersion { found: u32, supported: u32 },

    #[error("indicator '{name}': {reason}")]
    Entry { name: String, reason: String },

    #[error("the indicator declaration names '{0}' more than once")]
    DuplicateName(String),

    #[error("the indicator declaration would write the series '{0}' twice")]
    DuplicateSeries(String),

    #[error("indicator '{name}' asks for ticker {ticker}, which this algorithm does not read")]
    UnknownTicker { name: String, ticker: String },

    #[error("indicator '{name}' asks for {symbol} on {market}, which is not in the catalog")]
    UnknownSymbol { name: String, symbol: String, market: String },

    #[error("indicator '{0}' asks for the first ticker, but this algorithm reads none")]
    NoTickers(String),

    #[error("this algorithm declares indicators but keeps nowhere to put them")]
    NoStorage,

    #[error("the saved indicator state does not match this declaration: {0}")]
    StateMismatch(String),
}

impl From<IndicatorError> for AlgorithmError {
    fn from(error: IndicatorError) -> Self {
        AlgorithmError::ValidationError(error.to_string())
    }
}

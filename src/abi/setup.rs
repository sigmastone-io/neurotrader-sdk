// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What `Setup` carries to an algorithm.

use std::collections::HashMap;

use neurotrader_market_data::{Ticker, TickerId};
use serde::{Deserialize, Serialize};

use crate::quant::indicators::SeriesEntry;
use crate::trading::InstrumentRules;

/// The payload of [`Method::Setup`](super::Method::Setup): the tickers the instance reads, the rules of their instruments, and the series
/// the host computes for it.
///
/// **The rules** are keyed by ticker, with every amount as decimal text. A ticker whose venue published none may be left out, and reads
/// as an instrument without rules. They cross here, once, and not with every step, since a venue changes them rarely and a host that
/// learns of a change sends them again.
///
/// **The series** are there for an algorithm whose
/// [`Definition::host_indicators`](crate::quant::algorithm::Definition::host_indicators) is set, and empty for every other. They are sent
/// because the plugin could not know their order otherwise: one declared indicator becomes several where it has several outputs or
/// several tickers. The order of the list is the order of the values in every step, so a plugin finds the position of each series here,
/// once, and reads a value by that position from then on.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SetupRequest {
    pub tickers: Vec<Ticker>,
    #[serde(default)]
    pub rules: HashMap<TickerId, InstrumentRules>,
    #[serde(default)]
    pub series: Vec<SeriesEntry>,
}

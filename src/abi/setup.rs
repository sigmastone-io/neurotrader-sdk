// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What `Setup` carries to an algorithm whose indicators the host computes.

use neurotrader_market_data::Ticker;
use serde::{Deserialize, Serialize};

use crate::quant::indicators::SeriesEntry;

/// The payload of [`Method::Setup`](super::Method::Setup) for an algorithm whose
/// [`Definition::host_indicators`](crate::quant::algorithm::Definition::host_indicators) is set. Every other algorithm is sent the bare array of
/// tickers.
///
/// The series are sent because the plugin could not know their order otherwise: one declared indicator becomes several where it has
/// several outputs or several tickers. The order of the list is the order of the values in every step, so a plugin finds the position of
/// each series here, once, and reads a value by that position from then on.
#[derive(Clone, Serialize, Deserialize)]
pub struct SetupRequest {
    pub tickers: Vec<Ticker>,
    pub series: Vec<SeriesEntry>,
}

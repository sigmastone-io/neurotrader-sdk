// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use crate::quant::timestamp::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeInForce {
    /// Good Till Canceled — stays open until filled or explicitly canceled.
    GoodTillCanceled,

    /// Immediate Or Cancel — fill what you can immediately; cancel the rest.
    ImmediateOrCancel,

    /// Fill Or Kill — must be filled entirely immediately or canceled.
    FillOrKill,

    /// Good Till Date — stays open until the specified timestamp.
    GoodTillDate(Timestamp),

    /// Day — stays open until the close of the trading session it was placed in, then expires.
    ///
    /// The default at a stock broker. It only means something where the market closes: a broker or
    /// a simulation whose market never does (a crypto exchange) refuses it by name rather than
    /// guessing a close.
    Day,
}

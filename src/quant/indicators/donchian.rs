// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// The two levels one candle produces, in the order [`Kind::outputs`] declares them.
///
/// [`Kind::outputs`]: crate::quant::indicators::Kind::outputs
pub type Channel = [f64; 2];

/// The Donchian channel: the highest high and the lowest low of the last `period` candles.
///
/// The first indicator here that reads something other than the close. Nothing in the
/// [`Indicator`](crate::quant::indicators::Indicator) trait had to change for it — `update` has
/// always been handed the whole [`OHLC`] — but `SMA` and `EMA` both reach for `close()`, so there was
/// no precedent in the directory to copy. A channel of closes would be a different and weaker
/// indicator: the extremes a breakout strategy rests its orders at are the ones the *market* reached,
/// not the ones it happened to close at.
///
/// Both levels include the candle just fed. That matters to the strategy that reads it: an entry stop
/// placed at this upper level is at or above the current candle's high, so it cannot already have
/// been passed when it reaches the book, which is what a stop order requires. A channel computed
/// over the previous `period` candles *excluding* this one can sit below the market, and an entry
/// there triggers on the next open rather than on a breakout.
///
/// There is no committed ground-truth column for this one: TA-Lib's `MAX`/`MIN` were not among the
/// generated specs, and regenerating the fixtures means re-downloading a year of minute candles and
/// re-committing tens of megabytes for a rolling maximum. Its tests are hand-written.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Donchian {
    pub period: usize,
    /// The highs and lows still inside the window, oldest first.
    ///
    /// A plain scan for the extreme, which is `O(period)` per candle rather than the `O(1)` a pair of
    /// monotonic deques would give. The windows a breakout strategy uses are tens of candles, so the
    /// scan is a handful of comparisons — and both of the alternatives are state a pause has to
    /// serialize and a resume has to trust.
    pub highs: VecDeque<f64>,
    pub lows: VecDeque<f64>,
}

pub struct DonchianConfig {
    pub period: usize,
}

impl Default for DonchianConfig {
    fn default() -> Self {
        Self { period: 20 }
    }
}

impl Indicator<Channel> for Donchian {
    type Config = DonchianConfig;

    fn name(&self) -> &str {
        "Donchian Channel"
    }

    fn description(&self) -> &str {
        "The highest high and the lowest low over a period."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> Channel {
        self.highs.push_back(data.high_f64());
        self.lows.push_back(data.low_f64());
        if self.highs.len() > self.period {
            self.highs.pop_front();
            self.lows.pop_front();
        }
        if self.highs.len() < self.period {
            return [f64::NAN; 2];
        }

        let upper = self.highs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lower = self.lows.iter().copied().fold(f64::INFINITY, f64::min);
        [upper, lower]
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            highs: VecDeque::with_capacity(config.period),
            lows: VecDeque::with_capacity(config.period),
        }
    }
}

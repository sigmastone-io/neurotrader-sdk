// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// The average true range: how far this market typically travels in one candle, in the price's own
/// units.
///
/// True range is the widest of three distances — the candle's own range, and the gap from the
/// previous close to each of its extremes — so a market that opens away from where it closed is
/// measured as having travelled that far, which is the point of the measure. Averaging it gives a
/// volatility scale a strategy can place levels with: a stop three average ranges below the price is
/// the same *statement* in a quiet market and a violent one, where three percent is not.
///
/// **Wilder-smoothed**, for the same reason [`RSI`](crate::quant::indicators::RSI) is: the seed is a
/// simple mean of the first `period` true ranges and every value after it is
/// `(previous * (period - 1) + current) / period`. That is what the `atr_14` column of the committed
/// ground truth is, and a simple rolling average of the same window tracks it closely enough to look
/// right and disagree everywhere.
///
/// Like [`Donchian`](crate::quant::indicators::Donchian) it reads more than the close, and it is the
/// only indicator here that reads the *previous* candle's close — which is why the first candle
/// produces no true range at all and the first average lands on candle `period`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ATR {
    pub period: usize,
    /// The close the next candle's gaps are measured from. `None` before the first candle.
    pub previous_close: Option<f64>,
    /// How many true ranges have been seen, up to `period`; after that it stops counting.
    pub ranges: usize,
    /// Their sum while the seed window fills, then the smoothed average itself.
    pub average: f64,
}

pub struct ATRConfig {
    pub period: usize,
}

impl Default for ATRConfig {
    fn default() -> Self {
        Self { period: 14 }
    }
}

impl Indicator<f64> for ATR {
    type Config = ATRConfig;

    fn name(&self) -> &str {
        "Average True Range"
    }

    fn description(&self) -> &str {
        "Wilder's average of the true range: the widest of the candle's range and its two gaps from the previous close."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> f64 {
        let close = data.close_f64();
        let Some(previous) = self.previous_close.replace(close) else {
            // Nothing to measure a gap against yet. A range of `high - low` would be a usable number
            // and the wrong one: it is not the true range, and TA-Lib does not report one here either.
            return f64::NAN;
        };

        let range = (data.high_f64() - data.low_f64())
            .max((data.high_f64() - previous).abs())
            .max((data.low_f64() - previous).abs());

        if self.ranges < self.period {
            self.ranges += 1;
            self.average += range;
            if self.ranges < self.period {
                return f64::NAN;
            }
            self.average /= self.period as f64;
            return self.average;
        }
        let smoothing = self.period as f64;
        self.average = (self.average * (smoothing - 1.0) + range) / smoothing;
        self.average
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            previous_close: None,
            ranges: 0,
            average: 0.0,
        }
    }
}

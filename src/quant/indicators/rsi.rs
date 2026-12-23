// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// The relative strength index: where the last `period` candles' gains sit against their losses, on
/// a scale of nought to a hundred.
///
/// **Wilder-smoothed**, which is not a detail. The averages are seeded with a simple mean of the
/// first `period` changes and then carried forward by `(previous * (period - 1) + current) / period`
/// — an exponential average with a smoothing factor of `1/period` rather than the `2/(period+1)` an
/// [`EMA`](crate::quant::indicators::EMA) uses. That is what Wilder defined, what TA-Lib computes,
/// and therefore what the `rsi_14` column of the committed ground truth is; a simple-average RSI
/// tracks it closely enough to look right and fails the comparison for a reason that has nothing to
/// do with a bug.
///
/// Two boundaries worth writing down:
///
/// * The first value lands on candle `period` — one candle later than a moving average of the same length, because the input is *changes* and `n + 1`
///   closes make `n` of them. Until then the answer is `NaN`, never `0.0`, which on this scale would read as a maximally oversold market.
/// * A window with no movement at all has no strength either way. TA-Lib reports `0.0` there rather than the 50 a midpoint reading would suggest, and
///   this follows it: agreeing with the reference everywhere except its edge cases is not agreeing with it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RSI {
    pub period: usize,
    /// The close the next change is measured from. `None` before the first candle.
    pub previous_close: Option<f64>,
    /// How many changes have been seen, up to `period`; after that it stops counting.
    pub changes: usize,
    /// Sum of gains and losses while the seed window fills, then the smoothed averages themselves.
    pub average_gain: f64,
    pub average_loss: f64,
}

pub struct RSIConfig {
    pub period: usize,
}

impl Default for RSIConfig {
    fn default() -> Self {
        Self { period: 14 }
    }
}

impl Indicator<f64> for RSI {
    type Config = RSIConfig;

    fn name(&self) -> &str {
        "Relative Strength Index"
    }

    fn description(&self) -> &str {
        "Wilder's relative strength index: the ratio of average gain to average loss over a period, scaled to 0-100."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> f64 {
        let close = data.close_f64();
        let Some(previous) = self.previous_close.replace(close) else {
            // The first candle is a level, not a change. There is nothing to measure yet.
            return f64::NAN;
        };

        let change = close - previous;
        let (gain, loss) = if change > 0.0 { (change, 0.0) } else { (0.0, -change) };

        if self.changes < self.period {
            // The seed window: a plain sum, divided once it is full. Wilder's first average is a
            // simple mean and every one after it is smoothed, which is why this arm exists at all.
            self.changes += 1;
            self.average_gain += gain;
            self.average_loss += loss;
            if self.changes < self.period {
                return f64::NAN;
            }
            self.average_gain /= self.period as f64;
            self.average_loss /= self.period as f64;
        } else {
            let smoothing = self.period as f64;
            self.average_gain = (self.average_gain * (smoothing - 1.0) + gain) / smoothing;
            self.average_loss = (self.average_loss * (smoothing - 1.0) + loss) / smoothing;
        }

        let total = self.average_gain + self.average_loss;
        if total == 0.0 { 0.0 } else { 100.0 * self.average_gain / total }
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            previous_close: None,
            changes: 0,
            average_gain: 0.0,
            average_loss: 0.0,
        }
    }
}

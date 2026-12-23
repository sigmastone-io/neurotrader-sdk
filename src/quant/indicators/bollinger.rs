// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// Bollinger bands: a simple moving average with an outer band a number of standard deviations either
/// side of it, measured over the same window.
///
/// The first indicator here that produces more than one value, and the reason [`Instrument::update`]
/// writes into a buffer instead of returning a scalar. The three come out together because they are
/// one calculation: the middle band *is* the average the deviation is measured from, so computing
/// them separately would mean keeping the same window twice.
///
/// The bands are what makes this a *volatility-scaled* threshold rather than a fixed one — the
/// distance from the average widens as the market does, which is the whole reason a strategy would
/// prefer it to a percentage.
///
/// [`Instrument::update`]: crate::quant::indicators::Instrument::update
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BollingerBands {
    pub period: usize,
    /// How many standard deviations the outer bands sit from the middle one.
    pub multiplier: f64,
    pub sum: f64,
    /// Running sum of squares, which is what keeps this O(1) per candle instead of O(period).
    pub sum_of_squares: f64,
    pub values: VecDeque<f64>,
}

pub struct BollingerConfig {
    pub period: usize,
    pub multiplier: f64,
}

impl Default for BollingerConfig {
    fn default() -> Self {
        Self { period: 20, multiplier: 2.0 }
    }
}

/// The three bands one candle produces, in the order [`Kind::outputs`] declares them.
///
/// [`Kind::outputs`]: crate::quant::indicators::Kind::outputs
pub type Bands = [f64; 3];

impl Indicator<Bands> for BollingerBands {
    type Config = BollingerConfig;

    fn name(&self) -> &str {
        "Bollinger Bands"
    }

    fn description(&self) -> &str {
        "A simple moving average with bands a number of standard deviations either side of it."
    }

    /// One candle in, the three bands out — each `NaN` while the window is still filling, the same
    /// sentinel and the same boundary as the simple average the middle band is.
    ///
    /// The deviation is the *population* one over the window, computed from the running sums the way
    /// TA-Lib computes it, so the two agree to floating-point noise rather than to a definition. That
    /// form loses precision when the mean is large and the variance small — five-figure prices moving
    /// by tens — which is why a variance that comes out negative is clamped rather than square-rooted:
    /// it means the cancellation went past zero, not that the window was volatile.
    fn update(&mut self, data: &OHLC, _: &()) -> Bands {
        let close = data.close_f64();
        self.values.push_back(close);
        self.sum += close;
        self.sum_of_squares += close * close;

        if self.values.len() > self.period {
            let removed = self.values.pop_front().unwrap();
            self.sum -= removed;
            self.sum_of_squares -= removed * removed;
        }

        if self.values.len() < self.period {
            return [f64::NAN; 3];
        }

        let count = self.period as f64;
        let mean = self.sum / count;
        let variance = self.sum_of_squares / count - mean * mean;
        let deviation = if variance > 0.0 { variance.sqrt() } else { 0.0 };
        let offset = deviation * self.multiplier;
        [mean + offset, mean, mean - offset]
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            multiplier: config.multiplier,
            sum: 0.0,
            sum_of_squares: 0.0,
            values: VecDeque::with_capacity(config.period),
        }
    }
}

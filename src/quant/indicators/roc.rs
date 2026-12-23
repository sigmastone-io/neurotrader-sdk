// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// Rate of change: the return over the last `period` candles, as a percentage.
///
/// `100 * (close - close[-period]) / close[-period]`, which is TA-Lib's `ROC` and the `roc_10`
/// column of the committed ground truth. It is deliberately the percentage form rather than the
/// difference (`MOM`) or the ratio (`ROCR`): a strategy comparing a return against zero wants a
/// number that means the same thing at every price level, which a difference of five-figure prices
/// does not.
///
/// The first value lands on candle `period` — the first candle that has a close `period` back to be
/// measured against — and everything before it is `NaN`. Zero would be a return of nothing, which is
/// a perfectly ordinary reading and exactly the one a momentum rule tests against.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ROC {
    pub period: usize,
    /// The last `period + 1` closes, oldest first. The front is what the newest is measured against.
    pub closes: VecDeque<f64>,
}

pub struct ROCConfig {
    pub period: usize,
}

impl Default for ROCConfig {
    fn default() -> Self {
        Self { period: 10 }
    }
}

impl Indicator<f64> for ROC {
    type Config = ROCConfig;

    fn name(&self) -> &str {
        "Rate of Change"
    }

    fn description(&self) -> &str {
        "The percentage return over a period: 100 * (close - close[-period]) / close[-period]."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> f64 {
        self.closes.push_back(data.close_f64());
        if self.closes.len() > self.period + 1 {
            self.closes.pop_front();
        }
        if self.closes.len() <= self.period {
            return f64::NAN;
        }

        let past = self.closes[0];
        // A zero reference makes the return undefined rather than infinite. Nothing in a validated
        // dataset reaches this, but a division that quietly produces an infinity would travel a long
        // way before anything noticed.
        if past == 0.0 {
            return f64::NAN;
        }
        100.0 * (data.close_f64() - past) / past
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            closes: VecDeque::with_capacity(config.period + 1),
        }
    }
}

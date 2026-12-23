// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SMA {
    pub period: usize,
    pub sum: f64,
    pub values: VecDeque<f64>,
}

pub struct SMAConfig {
    pub period: usize,
}

impl Default for SMAConfig {
    fn default() -> Self {
        Self { period: 14 }
    }
}

impl Indicator<f64> for SMA {
    type Config = SMAConfig;

    fn name(&self) -> &str {
        "Simple Moving Average"
    }

    fn description(&self) -> &str {
        "Calculates the Simple Moving Average (SMA) over a specified period."
    }

    /// One candle in, the current average out — or `NaN` while the window is still filling.
    ///
    /// The sentinel is `NaN` rather than `0.0` because `0.0` is a plausible average and a consumer
    /// cannot tell it apart from a real one, which matters most where these values end up: charted,
    /// where a zero draws the line down to the axis and a non-finite point is simply not drawn. It
    /// is the same rule the data store follows — a value we do not have is `NaN`, never a
    /// plausible-looking stand-in.
    fn update(&mut self, data: &OHLC, _: &()) -> f64 {
        self.values.push_back(data.close_f64());
        self.sum += data.close_f64();

        if self.values.len() > self.period {
            let removed = self.values.pop_front().unwrap();
            self.sum -= removed;
        }

        if self.values.len() == self.period {
            self.sum / self.period as f64
        } else {
            f64::NAN
        }
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            sum: 0.0,
            values: VecDeque::with_capacity(config.period),
        }
    }
}

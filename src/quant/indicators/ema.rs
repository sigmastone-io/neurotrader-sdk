// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EMA {
    pub period: usize,
    pub multiplier: f64,
    pub ema_previous: Option<f64>,
}

pub struct EMAConfig {
    pub period: usize,
    pub multiplier: f64,
}

impl Default for EMAConfig {
    fn default() -> Self {
        let p = 14.0;
        Self {
            period: p as usize,
            multiplier: 2.0 / (p + 1.0),
        }
    }
}

impl Indicator<f64> for EMA {
    type Config = EMAConfig;

    fn name(&self) -> &str {
        "Exponential Moving Average"
    }

    fn description(&self) -> &str {
        "Calculates the Exponential Moving Average (EMA) over a specified period."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> f64 {
        let close_price = data.close_f64();
        let ema_current = match self.ema_previous {
            Some(prev) => (close_price - prev) * self.multiplier + prev,
            None => close_price, // First EMA value is just the close price
        };
        self.ema_previous = Some(ema_current);
        ema_current
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            period: config.period,
            multiplier: config.multiplier,
            ema_previous: None,
        }
    }
}

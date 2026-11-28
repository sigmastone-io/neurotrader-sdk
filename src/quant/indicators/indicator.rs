// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use crate::quant::OHLC;

/// Generic interface for technical indicators
pub trait Indicator<Output, AdditionalInput = ()> {
    type Config;

    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn update(&mut self, data: &OHLC, additional: &AdditionalInput) -> Output;

    fn new(config: Self::Config) -> Self
    where
        Self: Sized;
}

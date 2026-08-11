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

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::decimal::Decimal;
use crate::quant::Timestamp;

/// One candle: the four prices of a period, its volumes, and when it opened and closed.
///
/// # A candle carries each price twice
///
/// An algorithm does two things with a close. It compares it with a level and sizes an order from it, which are decisions, and it feeds
/// it to an indicator, which is a statistic. The first needs the exact price and the second needs an `f64`, so a candle holds both and
/// neither side converts on every step.
///
/// * [`open`](Self::open), [`high`](Self::high), [`low`](Self::low) and [`close`](Self::close) are the exact prices, as the venue published them.
///   Decide with these.
/// * [`open_f64`](Self::open_f64), [`high_f64`](Self::high_f64), [`low_f64`](Self::low_f64) and [`close_f64`](Self::close_f64) are the nearest `f64`
///   of each. The indicators read these, and so does anything else that averages, divides or plots.
///
/// The volumes are `f64` only. Nothing decides from a volume to the last digit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "Row", into = "Row")]
pub struct OHLC {
    open_time: Timestamp,
    open: Decimal,
    high: Decimal,
    low: Decimal,
    close: Decimal,
    open_f64: f64,
    high_f64: f64,
    low_f64: f64,
    close_f64: f64,
    volume: f64,
    close_time: Timestamp,
    quote_asset_volume: f64,
    number_of_trades: u64,
    taker_buy_base_asset_volume: f64,
    taker_buy_quote_asset_volume: f64,
}

/// A candle as it is written: each price once, as text. The `f64` of a price is taken from it again on the way in.
#[derive(Serialize, Deserialize)]
struct Row {
    open_time: Timestamp,
    open: Decimal,
    high: Decimal,
    low: Decimal,
    close: Decimal,
    volume: f64,
    close_time: Timestamp,
    quote_asset_volume: f64,
    number_of_trades: u64,
    taker_buy_base_asset_volume: f64,
    taker_buy_quote_asset_volume: f64,
}

impl From<Row> for OHLC {
    fn from(row: Row) -> Self {
        Self::new(
            row.open_time,
            row.open,
            row.high,
            row.low,
            row.close,
            row.volume,
            row.close_time,
            row.quote_asset_volume,
            row.number_of_trades,
            row.taker_buy_base_asset_volume,
            row.taker_buy_quote_asset_volume,
        )
    }
}

impl From<OHLC> for Row {
    fn from(candle: OHLC) -> Self {
        Self {
            open_time: candle.open_time,
            open: candle.open,
            high: candle.high,
            low: candle.low,
            close: candle.close,
            volume: candle.volume,
            close_time: candle.close_time,
            quote_asset_volume: candle.quote_asset_volume,
            number_of_trades: candle.number_of_trades,
            taker_buy_base_asset_volume: candle.taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume: candle.taker_buy_quote_asset_volume,
        }
    }
}

impl OHLC {
    /// A candle from exact prices, which is what a venue's text parses to. The `f64` of each price is taken from it here, once.
    // One argument per canonical column; a builder would be a second way to spell the same row.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        open_time: Timestamp,
        open: Decimal,
        high: Decimal,
        low: Decimal,
        close: Decimal,
        volume: f64,
        close_time: Timestamp,
        quote_asset_volume: f64,
        number_of_trades: u64,
        taker_buy_base_asset_volume: f64,
        taker_buy_quote_asset_volume: f64,
    ) -> Self {
        Self {
            open_time,
            open,
            high,
            low,
            close,
            open_f64: open.to_f64(),
            high_f64: high.to_f64(),
            low_f64: low.to_f64(),
            close_f64: close.to_f64(),
            volume,
            close_time,
            quote_asset_volume,
            number_of_trades,
            taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume,
        }
    }

    /// A candle from prices that are stored as `f64`, which is how the candle files hold them. `None` where a price has no decimal: one
    /// that is not finite, or one beyond what a decimal holds.
    ///
    /// Each exact price is the shortest decimal that reads back as the stored `f64` ([`Decimal::from_f64`]). A file holds the nearest
    /// `f64` of the venue's text, so this is the venue's own number wherever that number had at most 15 significant digits.
    #[allow(clippy::too_many_arguments)]
    pub fn from_f64(
        open_time: Timestamp,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        close_time: Timestamp,
        quote_asset_volume: f64,
        number_of_trades: u64,
        taker_buy_base_asset_volume: f64,
        taker_buy_quote_asset_volume: f64,
    ) -> Option<Self> {
        Some(Self {
            open_time,
            open: Decimal::from_f64(open)?,
            high: Decimal::from_f64(high)?,
            low: Decimal::from_f64(low)?,
            close: Decimal::from_f64(close)?,
            open_f64: open,
            high_f64: high,
            low_f64: low,
            close_f64: close,
            volume,
            close_time,
            quote_asset_volume,
            number_of_trades,
            taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume,
        })
    }

    /// A candle from both forms of each price, as a record of the plugin boundary carries them. The two are the host's, which took one
    /// from the other, and are not compared here: this runs for every candle of every step.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_both(
        open_time: Timestamp,
        prices: [Decimal; 4],
        prices_f64: [f64; 4],
        volume: f64,
        close_time: Timestamp,
        quote_asset_volume: f64,
        number_of_trades: u64,
        taker_buy_base_asset_volume: f64,
        taker_buy_quote_asset_volume: f64,
    ) -> Self {
        let [open, high, low, close] = prices;
        let [open_f64, high_f64, low_f64, close_f64] = prices_f64;
        Self {
            open_time,
            open,
            high,
            low,
            close,
            open_f64,
            high_f64,
            low_f64,
            close_f64,
            volume,
            close_time,
            quote_asset_volume,
            number_of_trades,
            taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume,
        }
    }

    pub fn zero() -> Self {
        Self::zero_at(Timestamp::default())
    }

    pub fn zero_at(time: Timestamp) -> Self {
        Self::new(
            time,
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
            0.0,
            time,
            0.0,
            0,
            0.0,
            0.0,
        )
    }

    pub fn one() -> Self {
        let time = Timestamp::default();
        Self::new(time, Decimal::ONE, Decimal::ONE, Decimal::ONE, Decimal::ONE, 1.0, time, 1.0, 1, 1.0, 1.0)
    }

    pub fn one_at(time: Timestamp) -> Self {
        Self::new(time, Decimal::ONE, Decimal::ONE, Decimal::ONE, Decimal::ONE, 0.0, time, 0.0, 0, 0.0, 0.0)
    }

    pub fn open_time(&self) -> Timestamp {
        self.open_time
    }

    /// The first price of the period, exact.
    pub fn open(&self) -> Decimal {
        self.open
    }

    /// The highest price of the period, exact.
    pub fn high(&self) -> Decimal {
        self.high
    }

    /// The lowest price of the period, exact.
    pub fn low(&self) -> Decimal {
        self.low
    }

    /// The last price of the period, exact.
    pub fn close(&self) -> Decimal {
        self.close
    }

    /// The nearest `f64` of [`open`](Self::open), for a statistic.
    pub fn open_f64(&self) -> f64 {
        self.open_f64
    }

    /// The nearest `f64` of [`high`](Self::high), for a statistic.
    pub fn high_f64(&self) -> f64 {
        self.high_f64
    }

    /// The nearest `f64` of [`low`](Self::low), for a statistic.
    pub fn low_f64(&self) -> f64 {
        self.low_f64
    }

    /// The nearest `f64` of [`close`](Self::close), for a statistic.
    pub fn close_f64(&self) -> f64 {
        self.close_f64
    }

    pub fn volume(&self) -> f64 {
        self.volume
    }

    pub fn close_time(&self) -> Timestamp {
        self.close_time
    }

    pub fn quote_asset_volume(&self) -> f64 {
        self.quote_asset_volume
    }

    pub fn number_of_trades(&self) -> u64 {
        self.number_of_trades
    }

    pub fn taker_buy_base_asset_volume(&self) -> f64 {
        self.taker_buy_base_asset_volume
    }

    pub fn taker_buy_quote_asset_volume(&self) -> f64 {
        self.taker_buy_quote_asset_volume
    }
}

impl Default for OHLC {
    fn default() -> Self {
        Self::zero()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn a_candle_holds_each_price_in_both_forms_and_they_agree() {
        let time = Timestamp::default();
        let exact = OHLC::new(
            time,
            d("50599.99"),
            d("50600.01"),
            d("50000.00"),
            d("50600.00"),
            12.5,
            time,
            632_500.0,
            3,
            6.0,
            303_600.0,
        );
        assert_eq!(exact.close(), d("50600"));
        assert_eq!(exact.close().to_string(), "50600.00", "the venue's places are kept");
        assert_eq!(
            (exact.open_f64(), exact.high_f64(), exact.low_f64(), exact.close_f64()),
            (50599.99, 50600.01, 50000.0, 50600.0)
        );

        let stored = OHLC::from_f64(time, 50599.99, 50600.01, 50000.0, 50600.0, 12.5, time, 632_500.0, 3, 6.0, 303_600.0).unwrap();
        assert_eq!(stored, exact, "a stored candle is the venue's candle");
        assert!(OHLC::from_f64(time, f64::NAN, 1.0, 1.0, 1.0, 0.0, time, 0.0, 0, 0.0, 0.0).is_none());
    }

    #[test]
    fn a_candle_is_written_with_each_price_once_as_text() {
        let time = Timestamp::default();
        let candle = OHLC::new(time, d("1.10"), d("1.20"), d("1.00"), d("1.15"), 2.0, time, 2.3, 4, 1.0, 1.15);
        let json = serde_json::to_value(candle).unwrap();
        assert_eq!(json["close"], "1.15");
        assert_eq!(json["volume"], 2.0);
        assert!(json.get("close_f64").is_none());
        let back: OHLC = serde_json::from_value(json).unwrap();
        assert_eq!(back, candle);
        assert_eq!(back.close_f64(), 1.15);
    }
}

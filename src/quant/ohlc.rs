// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use crate::quant::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OHLC {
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
}

impl OHLC {
    // One argument per canonical column; a builder would be a second way to spell the same row.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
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
    ) -> Self {
        Self {
            open_time,
            open,
            high,
            low,
            close,
            volume,
            close_time,
            quote_asset_volume,
            number_of_trades,
            taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume,
        }
    }

    pub fn zero() -> Self {
        Self {
            open_time: Timestamp::default(),
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: 0.0,
            close_time: Timestamp::default(),
            quote_asset_volume: 0.0,
            number_of_trades: 0,
            taker_buy_base_asset_volume: 0.0,
            taker_buy_quote_asset_volume: 0.0,
        }
    }

    pub fn zero_at(time: Timestamp) -> Self {
        Self {
            open_time: time,
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: 0.0,
            close_time: time,
            quote_asset_volume: 0.0,
            number_of_trades: 0,
            taker_buy_base_asset_volume: 0.0,
            taker_buy_quote_asset_volume: 0.0,
        }
    }

    pub fn one() -> Self {
        Self {
            open_time: Timestamp::default(),
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
            close_time: Timestamp::default(),
            quote_asset_volume: 1.0,
            number_of_trades: 1,
            taker_buy_base_asset_volume: 1.0,
            taker_buy_quote_asset_volume: 1.0,
        }
    }

    pub fn one_at(time: Timestamp) -> Self {
        Self {
            open_time: time,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 0.0,
            close_time: time,
            quote_asset_volume: 0.0,
            number_of_trades: 0,
            taker_buy_base_asset_volume: 0.0,
            taker_buy_quote_asset_volume: 0.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_timestamp_micros(
        open_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        close_time_ms: i64,
        quote_asset_volume: f64,
        number_of_trades: u64,
        taker_buy_base_asset_volume: f64,
        taker_buy_quote_asset_volume: f64,
    ) -> Self {
        Self {
            open_time: Timestamp::from_timestamp_micros(open_time_ms).unwrap(),
            open,
            high,
            low,
            close,
            volume,
            close_time: Timestamp::from_timestamp_micros(close_time_ms).unwrap(),
            quote_asset_volume,
            number_of_trades,
            taker_buy_base_asset_volume,
            taker_buy_quote_asset_volume,
        }
    }

    pub fn open_time(&self) -> Timestamp {
        self.open_time
    }

    pub fn open(&self) -> f64 {
        self.open
    }

    pub fn high(&self) -> f64 {
        self.high
    }

    pub fn low(&self) -> f64 {
        self.low
    }

    pub fn close(&self) -> f64 {
        self.close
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
        Self {
            open_time: Timestamp::default(),
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: 0.0,
            close_time: Timestamp::default(),
            quote_asset_volume: 0.0,
            number_of_trades: 0,
            taker_buy_base_asset_volume: 0.0,
            taker_buy_quote_asset_volume: 0.0,
        }
    }
}

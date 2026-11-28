// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use chrono::Duration;
use std::fmt;
use std::str::FromStr;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Interval {
    #[serde(rename = "1s")]
    OneSecond,
    #[serde(rename = "1m")]
    OneMinute,
    #[serde(rename = "3m")]
    ThreeMinutes,
    #[serde(rename = "5m")]
    FiveMinutes,
    #[serde(rename = "15m")]
    FifteenMinutes,
    #[serde(rename = "30m")]
    ThirtyMinutes,
    #[serde(rename = "1h")]
    OneHour,
    #[serde(rename = "2h")]
    TwoHours,
    #[serde(rename = "4h")]
    FourHours,
    #[serde(rename = "6h")]
    SixHours,
    #[serde(rename = "8h")]
    EightHours,
    #[serde(rename = "12h")]
    TwelveHours,
    #[serde(rename = "1d")]
    OneDay,
    #[serde(rename = "3d")]
    ThreeDays,
    #[serde(rename = "1w")]
    OneWeek,
    #[serde(rename = "1mo")]
    OneMonth,
}

impl Interval {
    /// Returns a canonical short string used by many APIs (e.g. "1m", "1h",
    /// "1d").
    pub fn as_str(&self) -> &'static str {
        match self {
            Interval::OneSecond => "1s",
            Interval::OneMinute => "1m",
            Interval::ThreeMinutes => "3m",
            Interval::FiveMinutes => "5m",
            Interval::FifteenMinutes => "15m",
            Interval::ThirtyMinutes => "30m",
            Interval::OneHour => "1h",
            Interval::TwoHours => "2h",
            Interval::FourHours => "4h",
            Interval::SixHours => "6h",
            Interval::EightHours => "8h",
            Interval::TwelveHours => "12h",
            Interval::OneDay => "1d",
            Interval::ThreeDays => "3d",
            Interval::OneWeek => "1w",
            Interval::OneMonth => "1mo",
        }
    }

    /// Returns the interval length in seconds when well-defined.
    /// For variable-length intervals like OneMonth, returns an approximation.
    ///
    /// `OneMonth` is a flat 30 days here and `OneWeek` says nothing about which weekday a week
    /// starts on, so neither is fit for deciding where a candle's bucket begins — use
    /// [`Bucketing`](crate::quant::Bucketing), which gives those two calendar-correct boundaries.
    pub fn as_seconds(&self) -> i64 {
        match self {
            Interval::OneSecond => 1,
            Interval::OneMinute => 60,
            Interval::ThreeMinutes => 3 * 60,
            Interval::FiveMinutes => 5 * 60,
            Interval::FifteenMinutes => 15 * 60,
            Interval::ThirtyMinutes => 30 * 60,
            Interval::OneHour => 60 * 60,
            Interval::TwoHours => 2 * 60 * 60,
            Interval::FourHours => 4 * 60 * 60,
            Interval::SixHours => 6 * 60 * 60,
            Interval::EightHours => 8 * 60 * 60,
            Interval::TwelveHours => 12 * 60 * 60,
            Interval::OneDay => 24 * 60 * 60,
            Interval::ThreeDays => 3 * 24 * 60 * 60,
            Interval::OneWeek => 7 * 24 * 60 * 60,
            Interval::OneMonth => 24 * 60 * 60 * 30, // Approximation
        }
    }

    /// The interval length in milliseconds, the unit every timestamp in the store is kept in.
    ///
    /// Carries the same approximation as [`as_seconds`](Self::as_seconds) for `OneMonth`.
    pub fn as_millis(&self) -> i64 {
        self.as_seconds() * 1_000
    }
}

impl From<Interval> for Duration {
    fn from(interval: Interval) -> Duration {
        Duration::seconds(interval.as_seconds())
    }
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Interval {
    type Err = ();

    /// Accepts canonical forms like "1s", "1m", "3m", "1h", "1d", "1w", "1mo"
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "1s" | "1sec" => Ok(Interval::OneSecond),
            "1m" | "1min" => Ok(Interval::OneMinute),
            "3m" => Ok(Interval::ThreeMinutes),
            "5m" => Ok(Interval::FiveMinutes),
            "15m" => Ok(Interval::FifteenMinutes),
            "30m" => Ok(Interval::ThirtyMinutes),
            "1h" | "1hr" => Ok(Interval::OneHour),
            "2h" => Ok(Interval::TwoHours),
            "4h" => Ok(Interval::FourHours),
            "6h" => Ok(Interval::SixHours),
            "8h" => Ok(Interval::EightHours),
            "12h" => Ok(Interval::TwelveHours),
            "1d" | "1day" => Ok(Interval::OneDay),
            "3d" => Ok(Interval::ThreeDays),
            "1w" | "1week" => Ok(Interval::OneWeek),
            "1mo" | "1M" | "1month" => Ok(Interval::OneMonth),
            _ => Err(()),
        }
    }
}

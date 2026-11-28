// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Market-data and strategy primitives.

pub mod algorithm;
pub mod bucketing;
pub mod indicators;
pub mod interval;
pub mod ohlc;
pub mod schedule;
pub mod timestamp;

pub use bucketing::{Bucketing, nests_in};
pub use interval::Interval;
pub use ohlc::OHLC;
pub use schedule::{Period, Schedule};
pub use timestamp::CalendarDate;
pub use timestamp::Timestamp;

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use chrono::{DateTime, Datelike, NaiveDate};

use crate::quant::Interval;

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;
const WEEK_MS: i64 = 7 * DAY_MS;

/// Days from the epoch to the first Monday. 1970-01-01 was a Thursday, so a Monday-aligned grid is
/// the epoch grid shifted forward by four days.
const MONDAY_OFFSET_MS: i64 = 4 * DAY_MS;

/// How an interval's candles are grouped on the time axis.
///
/// [`Fixed`](Self::Fixed) is epoch-aligned, which is exactly right for every interval up to `1d`:
/// the epoch is itself a UTC midnight and all of those divide a day evenly, so their boundaries land
/// where an exchange puts them. Weeks and months are not like that — the epoch is a *Thursday*, and
/// [`Interval::as_seconds`] calls a month a flat 30 days — so folding candles on either of those two
/// with a fixed width produces bars that disagree with every chart the user has ever seen. They get
/// their own arms instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucketing {
    Fixed {
        width_ms: i64,
    },
    /// Weeks starting Monday 00:00 UTC.
    Week,
    /// Calendar months starting the 1st at 00:00 UTC.
    Month,
}

impl Bucketing {
    /// The grid `interval`'s candles fall on.
    pub fn of(interval: Interval) -> Self {
        match interval {
            Interval::OneWeek => Bucketing::Week,
            Interval::OneMonth => Bucketing::Month,
            other => Bucketing::Fixed { width_ms: other.as_millis() },
        }
    }

    /// Start of the bucket `millis` falls in.
    ///
    /// A timestamp chrono cannot represent is left where it is rather than panicking; nothing that
    /// passed the engine's acceptance check on a data file can be one.
    pub fn start_of(&self, millis: i64) -> i64 {
        match self {
            // `div_euclid` rather than `/` so pre-epoch timestamps floor into the past instead of
            // towards zero.
            Bucketing::Fixed { width_ms } => millis.div_euclid(*width_ms) * width_ms,
            Bucketing::Week => (millis - MONDAY_OFFSET_MS).div_euclid(WEEK_MS) * WEEK_MS + MONDAY_OFFSET_MS,
            Bucketing::Month => {
                let Some(instant) = DateTime::from_timestamp_millis(millis) else {
                    return millis;
                };
                let date = instant.date_naive();
                first_of_month(date.year(), date.month()).unwrap_or(millis)
            }
        }
    }

    /// The next boundary after a bucket start.
    pub fn advance(&self, bucket_start_ms: i64) -> i64 {
        match self {
            Bucketing::Fixed { width_ms } => bucket_start_ms + width_ms,
            Bucketing::Week => bucket_start_ms + WEEK_MS,
            Bucketing::Month => {
                let Some(instant) = DateTime::from_timestamp_millis(bucket_start_ms) else {
                    return bucket_start_ms + 30 * DAY_MS;
                };
                let date = instant.date_naive();
                let (year, month) = if date.month() == 12 {
                    (date.year() + 1, 1)
                } else {
                    (date.year(), date.month() + 1)
                };
                first_of_month(year, month).unwrap_or(bucket_start_ms + 30 * DAY_MS)
            }
        }
    }

    /// The first boundary at or after `millis`.
    ///
    /// Snapping a requested window's end up through this is what keeps the last bucket of a page
    /// whole: stopping mid-bucket would emit a bar built from part of its period.
    pub fn align_up(&self, millis: i64) -> i64 {
        let start = self.start_of(millis);
        if start == millis { millis } else { self.advance(start) }
    }

    /// How many bucket starts lie in `[from, to)`.
    ///
    /// O(1) in every arm, including `Month` — this is the pre-flight for a response size cap, so it
    /// must not walk the range it is measuring.
    pub fn count_between(&self, from_ms: i64, to_ms: i64) -> u64 {
        if to_ms <= from_ms {
            return 0;
        }
        let count = match self {
            Bucketing::Fixed { width_ms } => ceil_div(to_ms, *width_ms) - ceil_div(from_ms, *width_ms),
            Bucketing::Week => ceil_div(to_ms - MONDAY_OFFSET_MS, WEEK_MS) - ceil_div(from_ms - MONDAY_OFFSET_MS, WEEK_MS),
            Bucketing::Month => self.month_index_at_or_after(to_ms) - self.month_index_at_or_after(from_ms),
        };
        count.max(0) as u64
    }

    /// Index, in months since year 0, of the first month whose start is at or after `millis`.
    fn month_index_at_or_after(&self, millis: i64) -> i64 {
        let Some(instant) = DateTime::from_timestamp_millis(millis) else {
            return 0;
        };
        let date = instant.date_naive();
        let index = i64::from(date.year()) * 12 + i64::from(date.month()) - 1;
        // Anywhere past the 1st at 00:00 belongs to the month after this one.
        if self.start_of(millis) < millis { index + 1 } else { index }
    }
}

/// Whether every `target` bucket is a union of whole `source` candles.
///
/// Integer divisibility of [`Interval::as_seconds`] is not enough on its own: it accepts `1d -> 1mo`
/// (30x) and `3d -> 1mo` (10x), neither of which has calendar-correct boundaries, so a source candle
/// would straddle a bucket edge and be counted in the wrong bar. It does correctly reject the
/// straddling *fixed* cases like `3m -> 5m`.
pub fn nests_in(source: Interval, target: Interval) -> bool {
    match (Bucketing::of(source), Bucketing::of(target)) {
        (Bucketing::Fixed { width_ms: source }, Bucketing::Fixed { width_ms: target }) => target >= source && target % source == 0,
        // Every interval from `1s` to `1d` divides a day, so on those grids every UTC midnight is a
        // source boundary — and therefore so is every Monday and every 1st. `3d` does not divide a
        // day and so nests into neither.
        (Bucketing::Fixed { width_ms: source }, Bucketing::Week | Bucketing::Month) => DAY_MS % source == 0,
        (Bucketing::Week, Bucketing::Week) | (Bucketing::Month, Bucketing::Month) => true,
        // Weeks straddle month ends, and neither is a whole number of the other.
        (Bucketing::Week, Bucketing::Month) | (Bucketing::Month, Bucketing::Week) => false,
        // A fixed target is at most `3d` wide, so it is always finer than a week or a month.
        (Bucketing::Week | Bucketing::Month, Bucketing::Fixed { .. }) => false,
    }
}

fn first_of_month(year: i32, month: u32) -> Option<i64> {
    NaiveDate::from_ymd_opt(year, month, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .map(|instant| instant.and_utc().timestamp_millis())
}

/// `ceil(a / b)` for a positive `b`, flooring pre-epoch values into the past like `div_euclid`.
fn ceil_div(a: i64, b: i64) -> i64 {
    -((-a).div_euclid(b))
}

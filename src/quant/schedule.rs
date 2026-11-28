// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! When a periodic algorithm acts.
//!
//! "Every N candles" is not what a monthly contribution means. An instance configured for thirty
//! candles buys monthly on daily data, half-hourly on minute data, and lines up with a month
//! boundary on neither — so a calendar rule has to be stated as a calendar, and the boundary has to
//! come from the candle's own timestamp rather than from a counter. A source with holes in it (a
//! market that was closed, a month the vendor never published) then still fires on the first candle
//! of each period instead of drifting by however many candles are missing.
//!
//! [`Bucketing`] already knows where a period begins and already knows why a week and a month cannot
//! be a fixed number of milliseconds. This is the thin thing on top of it that a strategy holds: a
//! [`Period`] it was configured with, and the position it has reached, which is exactly the kind of
//! state [`Adapter::store_state`](crate::quant::algorithm::Adapter::store_state) exists for — a
//! resume that forgets it either buys twice in one month or skips one.

use serde::{Deserialize, Serialize};

use crate::quant::{Bucketing, Timestamp};

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

/// How often a periodic algorithm acts.
///
/// The three calendar arms are [`Bucketing`]'s and mean the first candle of a new UTC day, of a new
/// week starting Monday, or of a new calendar month — on any candle interval, since the boundary is
/// read off the timestamp rather than counted.
///
/// [`Candles`](Self::Candles) is the one arm that is not a calendar and is deliberately kept
/// separate rather than dressed up as one. A count of candles is a count: an algorithm is not told
/// its run's interval (a [`Ticker`](neurotrader_market_data::Ticker) carries none), so `n` candles
/// cannot be converted into a width of time, and pretending otherwise is the very confusion the rest
/// of this file exists to remove. It is here because "act every candle" and "act every tenth candle"
/// are genuinely useful and genuinely mean what they say.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    /// Every `n`th candle, counting the first one as due. `1` is every candle.
    Candles(usize),
    /// The first candle of every UTC day.
    Day,
    /// The first candle of every week, starting Monday 00:00 UTC.
    Week,
    /// The first candle of every calendar month. The default: it is what a periodic contribution
    /// ordinarily means, and the one period a user is most likely to already be on.
    #[default]
    Month,
}

impl Period {
    /// The grid this period's boundaries fall on, or `None` for the counted arm, which has none.
    pub fn bucketing(&self) -> Option<Bucketing> {
        match self {
            Period::Candles(_) => None,
            Period::Day => Some(Bucketing::Fixed { width_ms: DAY_MS }),
            Period::Week => Some(Bucketing::Week),
            Period::Month => Some(Bucketing::Month),
        }
    }

    /// Whether this period is one an algorithm can act on at all. A schedule of every zeroth candle
    /// is not a slow schedule but no schedule, and is refused where the parameters are validated.
    pub fn is_usable(&self) -> bool {
        !matches!(self, Period::Candles(0))
    }
}

/// A [`Period`] together with where an instance has got to in it.
///
/// Held by the algorithm and asked, once per candle, whether this candle opens a new period. It is
/// part of what a pause has to write down: nothing else on disk records that this month's purchase
/// has already been made.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    period: Period,
    /// Start of the period the last due candle belonged to, for the calendar arms. `None` before the
    /// first candle, which is why the first candle of a run is always due.
    #[serde(default)]
    current: Option<i64>,
    /// How many candles have arrived since the last due one, for the counted arm.
    #[serde(default)]
    since: usize,
    /// Whether any candle has arrived at all. The counted arm fires on the first one, and a zero
    /// counter cannot say on its own whether that has happened yet.
    #[serde(default)]
    started: bool,
}

impl Schedule {
    pub fn new(period: Period) -> Self {
        Self {
            period,
            current: None,
            since: 0,
            started: false,
        }
    }

    pub fn period(&self) -> Period {
        self.period
    }

    /// Whether `at` is the first candle of a period this schedule has not acted on yet.
    ///
    /// Consumes the candle either way: it is called once per candle, from `step`, and the answer is
    /// what moves the schedule forward. The first candle of a run is always due — a monthly
    /// contribution starts on the month the run starts in, not the one after it.
    pub fn is_due(&mut self, at: Timestamp) -> bool {
        match self.period {
            Period::Candles(n) => {
                if !self.started {
                    self.started = true;
                    self.since = 0;
                    return true;
                }
                self.since += 1;
                // A period of zero is refused at validation; treated as every candle here rather
                // than dividing by it, so a hand-written parameter blob cannot hang a run.
                if self.since >= n.max(1) {
                    self.since = 0;
                    return true;
                }
                false
            }
            _ => {
                let bucketing = self.period.bucketing().expect("every calendar period has a grid");
                let start = bucketing.start_of(at.timestamp_millis());
                self.started = true;
                if self.current == Some(start) {
                    return false;
                }
                self.current = Some(start);
                true
            }
        }
    }

    /// The JSON schema fragment describing a [`Period`], for an algorithm's `parameter_schema`.
    ///
    /// Written once here rather than in each periodic algorithm: they all take the same vocabulary,
    /// and a description of it that drifted per algorithm would be worse than none.
    pub fn schema(title: &str, description: &str) -> serde_json::Value {
        serde_json::json!({
            "title": title,
            "description": format!(
                "{}. One of \"day\", \"week\" or \"month\" for the first candle of each calendar period, \
                 or {{\"candles\": N}} to act every N candles regardless of the calendar",
                description
            ),
            "default": "month",
            "oneOf": [
                { "type": "string", "enum": ["day", "week", "month"], "title": "Calendar period" },
                {
                    "type": "object",
                    "title": "Every N candles",
                    "properties": {
                        "candles": { "type": "integer", "minimum": 1, "title": "Candles", "ui:widget": "spinbox", "ui:step": 1 }
                    },
                    "required": ["candles"],
                    "additionalProperties": false
                }
            ]
        })
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Self::new(Period::default())
    }
}

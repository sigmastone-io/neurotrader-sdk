// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::quant::{OHLC, indicators::indicator::Indicator};

/// The three values one candle produces, in the order [`Kind::outputs`] declares them.
///
/// [`Kind::outputs`]: crate::quant::indicators::Kind::outputs
pub type Macd = [f64; 3];

/// An exponential average seeded with a simple mean of its first window.
///
/// Deliberately not [`EMA`](crate::quant::indicators::EMA), which seeds with the first close. That
/// difference is a known open question about what an exponential average *is* (see
/// `data/indicator-ground-truth/README.md` and issue #47) and it decays but never disappears — which
/// is survivable for a single average being compared against a reference and is not survivable here,
/// where two averages are *subtracted*. The difference between the two seeds is largest early and on
/// the slow leg, so a MACD built from close-seeded averages does not converge to the reference so much
/// as inherit a moving offset.
///
/// So this is TA-Lib's seeding, kept private to the MACD: the first value is the mean of the first
/// `period` inputs and every one after it is smoothed by `2 / (period + 1)`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Seeded {
    period: usize,
    factor: f64,
    /// Inputs seen while the seed window fills, capped at `period`.
    seen: usize,
    /// Their sum, and then nothing: once the window is full the average carries itself forward.
    sum: f64,
    value: f64,
}

impl Seeded {
    fn new(period: usize) -> Self {
        Self {
            period,
            factor: 2.0 / (period as f64 + 1.0),
            seen: 0,
            sum: 0.0,
            value: f64::NAN,
        }
    }

    /// One input in, the current average out, or `NaN` while the seed window is still filling.
    fn update(&mut self, input: f64) -> f64 {
        if self.seen < self.period {
            self.seen += 1;
            self.sum += input;
            if self.seen < self.period {
                return f64::NAN;
            }
            self.value = self.sum / self.period as f64;
            return self.value;
        }
        self.value += (input - self.value) * self.factor;
        self.value
    }

    /// The average as it stands, without feeding it anything.
    fn current(&self) -> f64 {
        self.value
    }
}

/// Moving average convergence/divergence: the gap between a fast and a slow exponential average, an
/// average of that gap, and the difference between the two.
///
/// It trades the same thing the SMA crossover does — a fast average overtaking a slow one — and it is
/// in the suite for what it forces rather than for what it signals: it is the worked example of an
/// indicator computed *from another indicator's output*, with a signal line that is an average of an
/// average, and three published series where one would do.
///
/// All three outputs begin on the same candle, which is `(slow - 1) + (signal - 1)`. The line itself
/// could be reported from `slow - 1`, and TA-Lib does not report it there either: the three are one
/// reading of one indicator, and a chart that drew the line for eight candles before the signal it is
/// meant to be compared against would invite exactly the crossing that cannot be computed yet.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MACD {
    pub fast_period: usize,
    pub slow_period: usize,
    pub signal_period: usize,
    fast: Seeded,
    slow: Seeded,
    signal: Seeded,
    /// How many candles have arrived, which is what decides when the fast leg starts. Capped, so it
    /// cannot run away on a long series.
    seen: usize,
}

pub struct MACDConfig {
    pub fast_period: usize,
    pub slow_period: usize,
    pub signal_period: usize,
}

impl Default for MACDConfig {
    fn default() -> Self {
        Self {
            fast_period: 12,
            slow_period: 26,
            signal_period: 9,
        }
    }
}

impl Indicator<Macd> for MACD {
    type Config = MACDConfig;

    fn name(&self) -> &str {
        "Moving Average Convergence Divergence"
    }

    fn description(&self) -> &str {
        "The gap between a fast and a slow exponential moving average, its own moving average, and the difference between them."
    }

    fn update(&mut self, data: &OHLC, _: &()) -> Macd {
        let close = data.close_f64();
        let slow = self.slow.update(close);

        // The two legs are made to *begin together*, on the candle the slow one completes. The fast
        // leg therefore ignores the first `slow - fast` closes and seeds on the ones immediately
        // before that candle rather than on the first `fast` of the series.
        //
        // This is what TA-Lib does, and it is the difference between the two averages meeting on
        // equal terms and the fast one arriving with `slow - fast` extra candles of smoothing behind
        // it. Since the indicator *is* the difference between them, that head start would show up in
        // every value rather than washing out.
        let offset = self.slow_period.saturating_sub(self.fast_period);
        if self.seen >= offset {
            self.fast.update(close);
        }
        self.seen = self.seen.saturating_add(1);

        // The slow leg is the later of the two, so its warm-up is the line's.
        if !slow.is_finite() {
            return [f64::NAN; 3];
        }
        let fast = self.fast.current();
        let line = fast - slow;
        let signal = self.signal.update(line);
        if !signal.is_finite() {
            return [f64::NAN; 3];
        }
        [line, signal, line - signal]
    }

    fn new(config: Self::Config) -> Self
    where
        Self: Sized,
    {
        Self {
            fast_period: config.fast_period,
            slow_period: config.slow_period,
            signal_period: config.signal_period,
            fast: Seeded::new(config.fast_period),
            slow: Seeded::new(config.slow_period),
            signal: Seeded::new(config.signal_period),
            seen: 0,
        }
    }
}

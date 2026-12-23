// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Analysis tools across the waist: the frame both sides exchange, and the plugin's side of the
//! calls.
//!
//! A tool is addressed the way an algorithm is. The manifest lists it, `nt_instance_new` builds an
//! instance of it by its [`ToolId`](crate::analysis::ToolId), and `nt_instance_call` reaches it with
//! the four tags [`Method::ToolCompute`], [`Method::ToolBegin`], [`Method::ToolStep`] and
//! [`Method::ToolRead`]. No symbol was added for it, so a library that publishes no tool exports
//! what it always did.
//!
//! # The frame
//!
//! Every payload but the bars is one frame: a JSON header, then arrays of 8-byte words.
//!
//! ```text
//! word 0            the length of the header in bytes
//! words 1..         the header, padded with zeros to a whole word
//! the rest          the arrays, one after another, in the order the header lists their lengths
//! ```
//!
//! The header holds what a fixed layout cannot describe: the parameters of the step, the names of
//! the outputs, the reason an output is undefined. Every number is in an array, including a single
//! scalar, for two reasons. The host resamples by calling `compute` thousands of times on series of
//! the length of the run, and an array is read in place where JSON would be parsed each time. And
//! JSON has no spelling for `NaN`, which a series legitimately holds for a bar not yet seen, and
//! which a scalar must be able to carry across so that the host can say the tool returned one.
//!
//! Both buffers are 8-aligned, as for [`Method::Step`], and the words are in the byte order of the
//! machine, since both sides run in one process.
//!
//! # What a call may be repeated
//!
//! `compute` keeps nothing and `read` changes nothing, so the host's retry with a larger buffer
//! simply runs them again. `begin` resets the state, so it too may be repeated. `step` answers with
//! an empty payload, which always fits, so it is never retried.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::abi::frame::BUFFER_ALIGN;
use crate::abi::method::Method;
use crate::abi::plugin::{refuse, write_out};
use crate::abi::record::AbiError;
use crate::abi::status::Status;
use crate::analysis::{
    AcrossRuns, AfterRun, Bar, Candidates, Column, Context, Distribution, Execution, Input, Inputs, IntervalEstimate, Outputs, PerBar, Position,
    PositionSeries, PriceSeries, RunFacts, Table, Trade, Value,
};
use crate::quant::{Interval, OHLC, Timestamp};
use crate::trading::OrderSide;
use crate::trading::order::OrderId;
use neurotrader_market_data::{AssetId, TickerId};
use uuid::Uuid;

/// Stamped at the head of every [`ToolInstance`]. It differs from the word an algorithm instance
/// carries, which is how one `nt_instance_call` tells the two apart.
pub(crate) const MAGIC: u64 = 0x4e54_5f54_4f4f_4c01;

/// The inputs this build encodes for a tool and decodes for it: each a name in [`encode_compute`] and its decoder, and, for those a bar carries,
/// a flag in [`BarBatch`]. A library says so in its manifest ([`Manifest::tool_inputs`](crate::abi::Manifest::tool_inputs)). `signal` is in the
/// vocabulary and not here: no host hands it over yet.
pub const HANDED: &[Input] = &[
    Input::Equity,
    Input::Returns,
    Input::LogReturns,
    Input::Drawdown,
    Input::Trades,
    Input::Fills,
    Input::Prices,
    Input::Benchmark,
    Input::RiskFree,
    Input::Positions,
    Input::Candidates,
];

/// What a build handed over before a library's manifest said so: everything of [`HANDED`] but `positions`, the first input to cross after the
/// manifest began to list them. This list is closed. An input added from here on is told from the manifest.
pub const HANDED_BEFORE_THE_LIST: &[Input] = &[
    Input::Equity,
    Input::Returns,
    Input::LogReturns,
    Input::Drawdown,
    Input::Trades,
    Input::Fills,
    Input::Prices,
    Input::Benchmark,
    Input::RiskFree,
    Input::Candidates,
];

const WORD: usize = 8;

/// The words of one round trip.
const TRADE_WORDS: usize = 8;

/// The words of one execution.
const FILL_WORDS: usize = 10;

/// The words of one candle of a price series.
const CANDLE_WORDS: usize = 11;

/// The words a price series begins with: the instrument in two, the interval, the number of candles.
const SERIES_WORDS: usize = 4;

/// The words a position series begins with: the asset in two, then the number of bars. Three runs of that many numbers follow: the
/// quantities held, the quantities owed, the rates.
const HOLDING_WORDS: usize = 3;

/// The words of one position of a bar: the asset in two, the quantity held, the quantity owed, the rate. A rate that is absent crosses as
/// `NaN`, which no rate is.
const POSITION_WORDS: usize = 5;

/// The words of one bar before its round trips and its executions.
const BAR_WORDS: usize = 10;

const TRADE_SHORT: u64 = 1;
const TRADE_COST: u64 = 1 << 1;
const TRADE_PROCEEDS: u64 = 1 << 2;
const TRADE_PNL: u64 = 1 << 3;

const FILL_SELL: u64 = 1;
const FILL_MAKER: u64 = 1 << 1;
const FILL_VALUE: u64 = 1 << 2;
const FILL_FEE: u64 = 1 << 3;
/// The fee is one the run's equity did not bear. Spelt as the exception, so that a fee from a host
/// built before there was the distinction is read as one that it did.
const FILL_FEE_OUTSIDE: u64 = 1 << 4;

const BAR_EQUITY: u64 = 1;
const BAR_DRAWDOWN: u64 = 1 << 1;
const BAR_RETURN: u64 = 1 << 2;
const BAR_RETURN_CLOSED: u64 = 1 << 3;
const BAR_LOG_RETURN: u64 = 1 << 4;
const BAR_LOG_RETURN_CLOSED: u64 = 1 << 5;
const BAR_BENCHMARK: u64 = 1 << 6;
const BAR_BENCHMARK_CLOSED: u64 = 1 << 7;
const BAR_RISK_FREE: u64 = 1 << 8;
const BAR_RISK_FREE_CLOSED: u64 = 1 << 9;
const BAR_TRADES: u64 = 1 << 10;
/// After the round trips of the bar come a word with the number of executions, then those. Without
/// the flag there is no such word, so a host that lends a tool no executions sends the bars a
/// library built before there were any can read.
const BAR_FILLS: u64 = 1 << 11;
/// After those come a word with the number of price series, then the series, under the same rule.
const BAR_PRICES: u64 = 1 << 12;
/// After those come a word with the number of positions, then the positions, under the same rule.
const BAR_POSITIONS: u64 = 1 << 13;

// ---------------------------------------------------------------------------------------------
// The frame.

/// An encoded payload, held as words so that its bytes are 8-aligned wherever it is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frame {
    words: Vec<u64>,
}

impl Frame {
    /// The bytes to hand across, which start on an 8-byte boundary.
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: a `u64` slice is valid as bytes of eight times its length, and `u8` has no
        // alignment to satisfy.
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast::<u8>(), self.words.len() * WORD) }
    }
}

#[derive(Serialize, Deserialize)]
struct Header<T> {
    /// The length of each array that follows, in words.
    arrays: Vec<usize>,
    body: T,
}

/// Collects the arrays of a frame, then closes it with its header.
#[derive(Default)]
struct Writer {
    arrays: Vec<usize>,
    words: Vec<u64>,
}

impl Writer {
    fn floats(&mut self, values: &[f64]) {
        self.arrays.push(values.len());
        self.words.extend(values.iter().map(|value| value.to_bits()));
    }

    fn times(&mut self, stamps: &[Timestamp]) {
        self.arrays.push(stamps.len());
        self.words.extend(stamps.iter().map(|stamp| stamp.timestamp_micros() as u64));
    }

    fn trades(&mut self, trades: &[Trade]) {
        self.arrays.push(trades.len() * TRADE_WORDS);
        for trade in trades {
            push_trade(&mut self.words, trade);
        }
    }

    fn fills(&mut self, fills: &[Execution]) {
        self.arrays.push(fills.len() * FILL_WORDS);
        for fill in fills {
            push_fill(&mut self.words, fill);
        }
    }

    fn prices(&mut self, prices: &[PriceSeries<'_>]) {
        let before = self.words.len();
        for series in prices {
            push_series(&mut self.words, series);
        }
        self.arrays.push(self.words.len() - before);
    }

    fn positions(&mut self, positions: &[PositionSeries<'_>]) {
        let before = self.words.len();
        for series in positions {
            self.words.reserve(HOLDING_WORDS + 3 * series.held().len());
            self.words.extend(id_words(&series.asset));
            self.words.push(series.held().len() as u64);
            for values in [series.held(), series.owed(), series.rate()] {
                self.words.extend(values.iter().map(|value| value.to_bits()));
            }
        }
        self.arrays.push(self.words.len() - before);
    }

    fn finish<T: Serialize>(self, body: T) -> Result<Frame, AbiError> {
        let header = Header { arrays: self.arrays, body };
        let json = serde_json::to_vec(&header).map_err(|error| AbiError::BadHeader(error.to_string()))?;
        let mut words = Vec::with_capacity(1 + json.len().div_ceil(WORD) + self.words.len());
        words.push(json.len() as u64);
        for chunk in json.chunks(WORD) {
            let mut word = [0u8; WORD];
            word[..chunk.len()].copy_from_slice(chunk);
            words.push(u64::from_ne_bytes(word));
        }
        words.extend(self.words);
        Ok(Frame { words })
    }
}

fn push_trade(words: &mut Vec<u64>, trade: &Trade) {
    let mut flags = 0;
    if trade.short {
        flags |= TRADE_SHORT;
    }
    if trade.cost.is_some() {
        flags |= TRADE_COST;
    }
    if trade.proceeds.is_some() {
        flags |= TRADE_PROCEEDS;
    }
    if trade.pnl.is_some() {
        flags |= TRADE_PNL;
    }
    words.push(trade.opened_at.timestamp_micros() as u64);
    words.push(trade.closed_at.timestamp_micros() as u64);
    words.push(trade.quantity.to_bits());
    words.push(trade.cost.unwrap_or(0.0).to_bits());
    words.push(trade.proceeds.unwrap_or(0.0).to_bits());
    words.push(trade.pnl.unwrap_or(0.0).to_bits());
    words.push(trade.holding_steps);
    words.push(flags);
}

fn read_trade(words: &[u64]) -> Result<Trade, AbiError> {
    let flags = words[7];
    let optional = |bit: u64, word: u64| (flags & bit != 0).then(|| f64::from_bits(word));
    Ok(Trade {
        opened_at: time(words[0])?,
        closed_at: time(words[1])?,
        quantity: f64::from_bits(words[2]),
        cost: optional(TRADE_COST, words[3]),
        proceeds: optional(TRADE_PROCEEDS, words[4]),
        pnl: optional(TRADE_PNL, words[5]),
        holding_steps: words[6],
        short: flags & TRADE_SHORT != 0,
    })
}

/// Reads an array of rows of `N` words each into `into`, in place of what it held.
fn read_rows<const N: usize, T>(words: &[u64], into: &mut Vec<T>, read: impl Fn(&[u64]) -> Result<T, AbiError>) -> Result<(), AbiError> {
    let (rows, rest) = words.as_chunks::<N>();
    if !rest.is_empty() {
        return Err(AbiError::LengthMismatch {
            expected: words.len().next_multiple_of(N) * WORD,
            actual: words.len() * WORD,
        });
    }
    into.clear();
    for row in rows {
        into.push(read(row)?);
    }
    Ok(())
}

fn read_trades(words: &[u64], into: &mut Vec<Trade>) -> Result<(), AbiError> {
    read_rows::<TRADE_WORDS, _>(words, into, read_trade)
}

fn read_fills(words: &[u64], into: &mut Vec<Execution>) -> Result<(), AbiError> {
    read_rows::<FILL_WORDS, _>(words, into, read_fill)
}

/// An identifier as two words, which is its sixteen bytes in their own order on any machine.
fn id_words(id: &Uuid) -> [u64; 2] {
    let bytes = id.into_bytes();
    let (halves, _) = bytes.as_chunks::<WORD>();
    [u64::from_ne_bytes(halves[0]), u64::from_ne_bytes(halves[1])]
}

fn read_id(words: &[u64]) -> Uuid {
    let mut bytes = [0u8; 16];
    bytes[..WORD].copy_from_slice(&words[0].to_ne_bytes());
    bytes[WORD..].copy_from_slice(&words[1].to_ne_bytes());
    Uuid::from_bytes(bytes)
}

fn push_fill(words: &mut Vec<u64>, fill: &Execution) {
    let mut flags = 0;
    if fill.side == OrderSide::Sell {
        flags |= FILL_SELL;
    }
    if fill.maker {
        flags |= FILL_MAKER;
    }
    if fill.value.is_some() {
        flags |= FILL_VALUE;
    }
    if fill.fee.is_some() {
        flags |= FILL_FEE;
    }
    if !fill.fee_in_equity {
        flags |= FILL_FEE_OUTSIDE;
    }
    words.push(fill.timestamp.timestamp_micros() as u64);
    words.extend(id_words(&fill.ticker));
    words.extend(id_words(&fill.order));
    words.push(fill.price.to_bits());
    words.push(fill.quantity.to_bits());
    words.push(fill.value.unwrap_or(0.0).to_bits());
    words.push(fill.fee.unwrap_or(0.0).to_bits());
    words.push(flags);
}

fn read_fill(words: &[u64]) -> Result<Execution, AbiError> {
    let flags = words[9];
    let optional = |bit: u64, word: u64| (flags & bit != 0).then(|| f64::from_bits(word));
    Ok(Execution {
        timestamp: time(words[0])?,
        ticker: TickerId::from(read_id(&words[1..3])),
        order: OrderId::from(read_id(&words[3..5])),
        side: if flags & FILL_SELL != 0 { OrderSide::Sell } else { OrderSide::Buy },
        price: f64::from_bits(words[5]),
        quantity: f64::from_bits(words[6]),
        value: optional(FILL_VALUE, words[7]),
        fee: optional(FILL_FEE, words[8]),
        fee_in_equity: flags & FILL_FEE_OUTSIDE == 0,
        maker: flags & FILL_MAKER != 0,
    })
}

/// An interval as the bytes of its name, which is at most three long. A name rather than a number,
/// so that the list of intervals can change without one being read as another.
fn interval_word(interval: Interval) -> u64 {
    let name = interval.as_str().as_bytes();
    let mut bytes = [0u8; WORD];
    bytes[..name.len()].copy_from_slice(name);
    u64::from_ne_bytes(bytes)
}

fn read_interval(word: u64) -> Result<Interval, AbiError> {
    let bytes = word.to_ne_bytes();
    let name = String::from_utf8_lossy(&bytes);
    let name = name.trim_end_matches('\0');
    name.parse().map_err(|()| AbiError::UnknownInterval(name.to_owned()))
}

fn push_series(words: &mut Vec<u64>, series: &PriceSeries<'_>) {
    words.reserve(SERIES_WORDS + series.candles().len() * CANDLE_WORDS);
    words.extend(id_words(&series.ticker));
    words.push(interval_word(series.interval));
    words.push(series.candles().len() as u64);
    for candle in series.candles() {
        words.extend([
            candle.open_time().timestamp_micros() as u64,
            candle.open_f64().to_bits(),
            candle.high_f64().to_bits(),
            candle.low_f64().to_bits(),
            candle.close_f64().to_bits(),
            candle.volume().to_bits(),
            candle.close_time().timestamp_micros() as u64,
            candle.quote_asset_volume().to_bits(),
            candle.number_of_trades(),
            candle.taker_buy_base_asset_volume().to_bits(),
            candle.taker_buy_quote_asset_volume().to_bits(),
        ]);
    }
}

fn read_candle(words: &[u64]) -> Result<OHLC, AbiError> {
    OHLC::from_f64(
        time(words[0])?,
        f64::from_bits(words[1]),
        f64::from_bits(words[2]),
        f64::from_bits(words[3]),
        f64::from_bits(words[4]),
        f64::from_bits(words[5]),
        time(words[6])?,
        f64::from_bits(words[7]),
        words[8],
        f64::from_bits(words[9]),
        f64::from_bits(words[10]),
    )
    .ok_or(AbiError::BadAmount("price of a candle"))
}

/// The price series of one call or one bar, decoded. The candles of all of them are in one vector,
/// since that is the memory worth keeping from one bar to the next.
#[derive(Default)]
struct Prices {
    candles: Vec<OHLC>,
    /// The instrument, the interval and the position after the last candle of each series.
    heads: Vec<(TickerId, Interval, usize)>,
}

impl Prices {
    fn clear(&mut self) {
        self.candles.clear();
        self.heads.clear();
    }

    /// Reads one series from the front of `words` and answers what follows it, or the number of
    /// words that are missing.
    fn take<'a>(&mut self, words: &'a [u64]) -> Result<&'a [u64], Cut> {
        let Some((head, rest)) = words.split_at_checked(SERIES_WORDS) else {
            return Err(Cut::Short(SERIES_WORDS - words.len()));
        };
        let length = (head[3] as usize).saturating_mul(CANDLE_WORDS);
        let Some((candles, rest)) = rest.split_at_checked(length) else {
            return Err(Cut::Short(length - rest.len()));
        };
        let interval = read_interval(head[2]).map_err(Cut::Unreadable)?;
        for words in candles.as_chunks::<CANDLE_WORDS>().0 {
            self.candles.push(read_candle(words).map_err(Cut::Unreadable)?);
        }
        self.heads.push((TickerId::from(read_id(&head[..2])), interval, self.candles.len()));
        Ok(rest)
    }

    fn series(&self) -> Vec<PriceSeries<'_>> {
        let mut from = 0;
        self.heads
            .iter()
            .map(|&(ticker, interval, to)| PriceSeries::new(ticker, interval, &self.candles[std::mem::replace(&mut from, to)..to]))
            .collect()
    }
}

/// The position series of one call, decoded. The numbers of all of them are in one vector, three runs for each series.
#[derive(Default)]
struct Holdings {
    values: Vec<f64>,
    /// The asset and the number of bars of each series.
    heads: Vec<(AssetId, usize)>,
}

impl Holdings {
    fn clear(&mut self) {
        self.values.clear();
        self.heads.clear();
    }

    /// Reads one series from the front of `words` and answers what follows it, or the number of words that are missing.
    fn take<'a>(&mut self, words: &'a [u64]) -> Result<&'a [u64], Cut> {
        let Some((head, rest)) = words.split_at_checked(HOLDING_WORDS) else {
            return Err(Cut::Short(HOLDING_WORDS - words.len()));
        };
        let bars = head[2] as usize;
        let length = bars.saturating_mul(3);
        let Some((values, rest)) = rest.split_at_checked(length) else {
            return Err(Cut::Short(length - rest.len()));
        };
        self.values.extend(values.iter().map(|word| f64::from_bits(*word)));
        self.heads.push((AssetId::from(read_id(&head[..2])), bars));
        Ok(rest)
    }

    fn series(&self) -> Vec<PositionSeries<'_>> {
        let mut from = 0;
        self.heads
            .iter()
            .map(|&(asset, bars)| {
                let (held, rest) = self.values[from..from + 3 * bars].split_at(bars);
                let (owed, rate) = rest.split_at(bars);
                from += 3 * bars;
                PositionSeries::new(asset, held, owed, rate)
            })
            .collect()
    }
}

fn push_position(words: &mut Vec<u64>, position: &Position) {
    words.extend(id_words(&position.asset));
    words.extend([
        position.held.to_bits(),
        position.owed.to_bits(),
        position.rate.unwrap_or(f64::NAN).to_bits(),
    ]);
}

fn read_positions(words: &[u64], into: &mut Vec<Position>) {
    into.clear();
    into.extend(words.as_chunks::<POSITION_WORDS>().0.iter().map(|words| {
        let rate = f64::from_bits(words[4]);
        Position {
            asset: AssetId::from(read_id(&words[..2])),
            held: f64::from_bits(words[2]),
            owed: f64::from_bits(words[3]),
            rate: (!rate.is_nan()).then_some(rate),
        }
    }));
}

/// Why a price series or a position series could not be read.
enum Cut {
    /// The payload ends this many words before the series does.
    Short(usize),
    Unreadable(AbiError),
}

impl Cut {
    fn within(self, payload: usize) -> AbiError {
        match self {
            Cut::Short(words) => AbiError::LengthMismatch {
                expected: words.saturating_mul(WORD).saturating_add(payload),
                actual: payload,
            },
            Cut::Unreadable(error) => error,
        }
    }
}

fn time(word: u64) -> Result<Timestamp, AbiError> {
    let raw = word as i64;
    Timestamp::from_timestamp_micros(raw).ok_or(AbiError::BadTimestamp(raw))
}

/// Reads a payload as words, in place.
fn words(payload: &[u8]) -> Result<&[u64], AbiError> {
    if !(payload.as_ptr() as usize).is_multiple_of(BUFFER_ALIGN) {
        return Err(AbiError::Misaligned);
    }
    if !payload.len().is_multiple_of(WORD) {
        return Err(AbiError::LengthMismatch {
            expected: payload.len().next_multiple_of(WORD),
            actual: payload.len(),
        });
    }
    // SAFETY: the pointer is 8-aligned and the length a whole number of words, both checked above,
    // and every bit pattern is a `u64`.
    Ok(unsafe { std::slice::from_raw_parts(payload.as_ptr().cast::<u64>(), payload.len() / WORD) })
}

fn floats(words: &[u64]) -> &[f64] {
    // SAFETY: `f64` has the size and alignment of `u64`, and every bit pattern is an `f64`.
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<f64>(), words.len()) }
}

/// Splits a frame into its header and its arrays, in place.
fn open<'a, T: Deserialize<'a>>(payload: &'a [u8]) -> Result<(T, Vec<&'a [u64]>), AbiError> {
    let words = words(payload)?;
    let Some((&header_len, rest)) = words.split_first() else {
        return Err(AbiError::LengthMismatch { expected: WORD, actual: 0 });
    };
    let header_len = header_len as usize;
    let header_words = header_len.div_ceil(WORD);
    if header_words > rest.len() {
        return Err(AbiError::LengthMismatch {
            expected: WORD.saturating_add(header_len),
            actual: payload.len(),
        });
    }
    let (header, mut rest) = rest.split_at(header_words);
    // SAFETY: the header's words hold at least `header_len` bytes, checked above.
    let json = unsafe { std::slice::from_raw_parts(header.as_ptr().cast::<u8>(), header_len) };
    let header: Header<T> = serde_json::from_slice(json).map_err(|error| AbiError::BadHeader(error.to_string()))?;

    let described = header.arrays.iter().try_fold(0usize, |sum, len| sum.checked_add(*len));
    if described != Some(rest.len()) {
        return Err(AbiError::LengthMismatch {
            expected: described.unwrap_or(usize::MAX).saturating_mul(WORD),
            actual: rest.len() * WORD,
        });
    }
    let mut arrays = Vec::with_capacity(header.arrays.len());
    for len in header.arrays {
        let (array, tail) = rest.split_at(len);
        arrays.push(array);
        rest = tail;
    }
    Ok((header.body, arrays))
}

// ---------------------------------------------------------------------------------------------
// The requests.

/// A [`Context`] as it crosses, owning what the context borrows.
#[derive(Serialize, Deserialize)]
struct ContextBody {
    periods_per_year: f64,
    confidence: f64,
    parameters: Json,
    seed: u64,
    run: RunFacts,
}

impl ContextBody {
    fn of(context: &Context<'_>) -> Self {
        Self {
            periods_per_year: context.periods_per_year,
            confidence: context.confidence,
            parameters: context.parameters.clone(),
            seed: context.seed,
            run: context.run.clone(),
        }
    }

    fn context(&self) -> Context<'_> {
        Context {
            periods_per_year: self.periods_per_year,
            confidence: self.confidence,
            parameters: &self.parameters,
            seed: self.seed,
            run: &self.run,
        }
    }
}

/// The header of every request: the context, and what each array is.
///
/// The arrays are named so that a host may add one without a plugin built before it misreading the
/// rest: a name the plugin does not know is skipped.
#[derive(Serialize, Deserialize)]
struct Request {
    context: ContextBody,
    inputs: Vec<String>,
    /// How many configurations were tried. Present for a tool across runs only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count: Option<u64>,
    /// The candidate chosen, by its position among the `returns` arrays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected: Option<usize>,
}

const TIMESTAMPS: &str = "timestamps";
const PERIOD_ENDS: &str = "period_ends";
const EQUITY: &str = "equity";
const DRAWDOWN: &str = "drawdown";
const RETURNS: &str = "returns";
const LOG_RETURNS: &str = "log_returns";
const BENCHMARK: &str = "benchmark";
const RISK_FREE: &str = "risk_free";
const TRADES: &str = "trades";
const FILLS: &str = "fills";
const PRICES: &str = "prices";
const POSITIONS: &str = "positions";

/// The payload of [`Method::ToolCompute`] for a tool at the point `after_run`. The host's half.
pub fn encode_compute(inputs: &Inputs<'_>, context: &Context<'_>) -> Result<Frame, AbiError> {
    let mut writer = Writer::default();
    let mut names = vec![TIMESTAMPS.to_owned()];
    writer.times(inputs.timestamps);
    if let Some(period_ends) = inputs.period_ends {
        names.push(PERIOD_ENDS.to_owned());
        writer.times(period_ends);
    }
    let series = [
        (EQUITY, inputs.equity),
        (DRAWDOWN, inputs.drawdown),
        (RETURNS, inputs.returns),
        (LOG_RETURNS, inputs.log_returns),
        (BENCHMARK, inputs.benchmark),
        (RISK_FREE, inputs.risk_free),
    ];
    for (name, values) in series {
        if let Some(values) = values {
            names.push(name.to_owned());
            writer.floats(values);
        }
    }
    if let Some(trades) = inputs.trades {
        names.push(TRADES.to_owned());
        writer.trades(trades);
    }
    if let Some(fills) = inputs.fills {
        names.push(FILLS.to_owned());
        writer.fills(fills);
    }
    if let Some(prices) = inputs.prices {
        names.push(PRICES.to_owned());
        writer.prices(prices);
    }
    if let Some(positions) = inputs.positions {
        names.push(POSITIONS.to_owned());
        writer.positions(positions);
    }
    writer.finish(Request {
        context: ContextBody::of(context),
        inputs: names,
        count: None,
        selected: None,
    })
}

/// The payload of [`Method::ToolCompute`] for a tool at the point `across_runs`. The host's half.
pub fn encode_candidates(candidates: &Candidates<'_>, context: &Context<'_>) -> Result<Frame, AbiError> {
    let mut writer = Writer::default();
    let mut names = Vec::with_capacity(candidates.returns.len() + 2);
    for returns in &candidates.returns {
        names.push(RETURNS.to_owned());
        writer.floats(returns);
    }
    if !candidates.period_ends.is_empty() {
        names.push(PERIOD_ENDS.to_owned());
        writer.times(candidates.period_ends);
    }
    if !candidates.risk_free.is_empty() {
        names.push(RISK_FREE.to_owned());
        writer.floats(candidates.risk_free);
    }
    writer.finish(Request {
        context: ContextBody::of(context),
        inputs: names,
        count: Some(candidates.count),
        selected: candidates.selected,
    })
}

/// The payload of [`Method::ToolBegin`]: the context alone. The host's half.
pub fn encode_begin(context: &Context<'_>) -> Result<Frame, AbiError> {
    Writer::default().finish(Request {
        context: ContextBody::of(context),
        inputs: Vec::new(),
        count: None,
        selected: None,
    })
}

/// The payload of [`Method::ToolStep`]: one bar after another, with no header.
///
/// A batch rather than a bar, because a per-bar tool is run by replaying a stored run and a call
/// across the waist for each of a million bars would cost more than the tool. The host chooses the
/// size, and sends a batch of one where it wants to read after each bar. The tool cannot tell: its
/// `step` is called once for each bar either way.
///
/// The host keeps one and [`clear`](Self::clear)s it, so that a replay allocates for its first
/// batch only.
#[derive(Debug, Clone, Default)]
pub struct BarBatch {
    words: Vec<u64>,
    bars: usize,
}

impl BarBatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bar: &Bar<'_>) {
        let mut flags = 0;
        let mut closed = |declared: u64, present: u64, value: Option<Option<f64>>| match value {
            Some(Some(value)) => {
                flags |= declared | present;
                value
            }
            Some(None) => {
                flags |= declared;
                0.0
            }
            None => 0.0,
        };
        let period_return = closed(BAR_RETURN, BAR_RETURN_CLOSED, bar.period_return);
        let period_log_return = closed(BAR_LOG_RETURN, BAR_LOG_RETURN_CLOSED, bar.period_log_return);
        let period_benchmark = closed(BAR_BENCHMARK, BAR_BENCHMARK_CLOSED, bar.period_benchmark);
        let period_risk_free = closed(BAR_RISK_FREE, BAR_RISK_FREE_CLOSED, bar.period_risk_free);
        if bar.equity.is_some() {
            flags |= BAR_EQUITY;
        }
        if bar.drawdown.is_some() {
            flags |= BAR_DRAWDOWN;
        }
        if bar.trades.is_some() {
            flags |= BAR_TRADES;
        }
        if bar.fills.is_some() {
            flags |= BAR_FILLS;
        }
        if bar.prices.is_some() {
            flags |= BAR_PRICES;
        }
        if bar.positions.is_some() {
            flags |= BAR_POSITIONS;
        }
        let trades = bar.trades.unwrap_or(&[]);

        self.words.push(bar.index as u64);
        self.words.push(bar.timestamp.timestamp_micros() as u64);
        self.words.push(flags);
        self.words.push(bar.equity.unwrap_or(0.0).to_bits());
        self.words.push(bar.drawdown.unwrap_or(0.0).to_bits());
        self.words.push(period_return.to_bits());
        self.words.push(period_log_return.to_bits());
        self.words.push(period_benchmark.to_bits());
        self.words.push(period_risk_free.to_bits());
        self.words.push(trades.len() as u64);
        for trade in trades {
            push_trade(&mut self.words, trade);
        }
        if let Some(fills) = bar.fills {
            self.words.push(fills.len() as u64);
            for fill in fills {
                push_fill(&mut self.words, fill);
            }
        }
        if let Some(prices) = bar.prices {
            self.words.push(prices.len() as u64);
            for series in prices {
                push_series(&mut self.words, series);
            }
        }
        if let Some(positions) = bar.positions {
            self.words.push(positions.len() as u64);
            for position in positions {
                push_position(&mut self.words, position);
            }
        }
        self.bars += 1;
    }

    /// How many bars the batch holds.
    pub fn len(&self) -> usize {
        self.bars
    }

    pub fn is_empty(&self) -> bool {
        self.bars == 0
    }

    pub fn clear(&mut self) {
        self.words.clear();
        self.bars = 0;
    }

    /// The bytes to hand across, which start on an 8-byte boundary.
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: as `Frame::as_bytes`.
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast::<u8>(), self.words.len() * WORD) }
    }
}

/// Feeds every bar of a batch to `step`, in order.
fn each_bar(payload: &[u8], rows: &mut Rows, mut step: impl FnMut(&Bar<'_>)) -> Result<(), AbiError> {
    let mut rest = words(payload)?;
    let short = |rest: &[u64], needed: usize| AbiError::LengthMismatch {
        expected: payload.len() + (needed - rest.len()) * WORD,
        actual: payload.len(),
    };
    while !rest.is_empty() {
        if rest.len() < BAR_WORDS {
            return Err(short(rest, BAR_WORDS));
        }
        let (head, tail) = rest.split_at(BAR_WORDS);
        let trade_words = (head[9] as usize).saturating_mul(TRADE_WORDS);
        if tail.len() < trade_words {
            return Err(short(tail, trade_words));
        }
        let (raw_trades, tail) = tail.split_at(trade_words);
        rest = tail;

        let flags = head[2];
        let mut raw_fills: &[u64] = &[];
        if flags & BAR_FILLS != 0 {
            let Some((&count, tail)) = rest.split_first() else {
                return Err(short(rest, 1));
            };
            let fill_words = (count as usize).saturating_mul(FILL_WORDS);
            if tail.len() < fill_words {
                return Err(short(tail, fill_words));
            }
            (raw_fills, rest) = tail.split_at(fill_words);
        }
        rows.prices.clear();
        if flags & BAR_PRICES != 0 {
            let Some((&count, tail)) = rest.split_first() else {
                return Err(short(rest, 1));
            };
            rest = tail;
            for _ in 0..count {
                rest = rows.prices.take(rest).map_err(|cut| cut.within(payload.len()))?;
            }
        }
        let prices = rows.prices.series();
        if flags & BAR_POSITIONS != 0 {
            let Some((&count, tail)) = rest.split_first() else {
                return Err(short(rest, 1));
            };
            let position_words = (count as usize).saturating_mul(POSITION_WORDS);
            if tail.len() < position_words {
                return Err(short(tail, position_words));
            }
            let (raw_positions, tail) = tail.split_at(position_words);
            rest = tail;
            read_positions(raw_positions, &mut rows.positions);
        }

        let closed = |present: u64, word: u64| (flags & present != 0).then(|| f64::from_bits(word));
        let mut bar = Bar::new(head[0] as usize, time(head[1])?);
        if flags & BAR_EQUITY != 0 {
            bar = bar.with_equity(f64::from_bits(head[3]));
        }
        if flags & BAR_DRAWDOWN != 0 {
            bar = bar.with_drawdown(f64::from_bits(head[4]));
        }
        if flags & BAR_RETURN != 0 {
            bar = bar.with_period_return(closed(BAR_RETURN_CLOSED, head[5]));
        }
        if flags & BAR_LOG_RETURN != 0 {
            bar = bar.with_period_log_return(closed(BAR_LOG_RETURN_CLOSED, head[6]));
        }
        if flags & BAR_BENCHMARK != 0 {
            bar = bar.with_period_benchmark(closed(BAR_BENCHMARK_CLOSED, head[7]));
        }
        if flags & BAR_RISK_FREE != 0 {
            bar = bar.with_period_risk_free(closed(BAR_RISK_FREE_CLOSED, head[8]));
        }
        if flags & BAR_TRADES != 0 {
            read_trades(raw_trades, &mut rows.trades)?;
            bar = bar.with_trades(&rows.trades);
        }
        if flags & BAR_FILLS != 0 {
            read_fills(raw_fills, &mut rows.fills)?;
            bar = bar.with_fills(&rows.fills);
        }
        if flags & BAR_PRICES != 0 {
            bar = bar.with_prices(&prices);
        }
        if flags & BAR_POSITIONS != 0 {
            bar = bar.with_positions(&rows.positions);
        }
        step(&bar);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The outputs.

/// One output as the header describes it. Its numbers are in the arrays, taken in the order of the
/// entries: one word for a scalar, four for an interval, one array for a series, one for each
/// number or time column of a table, and two for a distribution.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Entry {
    Scalar { name: String },
    Interval { name: String, method: String },
    Series { name: String },
    Table { name: String, columns: Vec<ColumnEntry> },
    Distribution { name: String, marks: Vec<String> },
    Undefined { name: String, reason: String },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ColumnEntry {
    Number {
        name: String,
    },
    Time {
        name: String,
    },
    /// Text has no array: the cells are here.
    Text {
        name: String,
        cells: Vec<String>,
    },
}

/// The reply of [`Method::ToolCompute`] and [`Method::ToolRead`]. The plugin's half.
///
/// Nothing is checked here. What a tool returned crosses as it is, a scalar that is not finite
/// included, so that the host is the one place that holds a result against the declaration.
pub fn encode_outputs(outputs: &Outputs) -> Result<Frame, AbiError> {
    let mut writer = Writer::default();
    let mut entries = Vec::with_capacity(outputs.entries().len());
    for (name, value) in outputs.entries() {
        let name = name.clone();
        entries.push(match value {
            Value::Scalar(number) => {
                writer.floats(&[*number]);
                Entry::Scalar { name }
            }
            Value::Interval(interval) => {
                writer.floats(&[interval.estimate, interval.lower, interval.upper, interval.level]);
                Entry::Interval {
                    name,
                    method: interval.method.clone(),
                }
            }
            Value::Series(values) => {
                writer.floats(values);
                Entry::Series { name }
            }
            Value::Table(table) => {
                let mut columns = Vec::with_capacity(table.columns().len());
                for (column, cells) in table.columns() {
                    let name = column.clone();
                    columns.push(match cells {
                        Column::Numbers(cells) => {
                            writer.floats(cells);
                            ColumnEntry::Number { name }
                        }
                        Column::Times(cells) => {
                            writer.times(cells);
                            ColumnEntry::Time { name }
                        }
                        Column::Text(cells) => ColumnEntry::Text { name, cells: cells.clone() },
                    });
                }
                Entry::Table { name, columns }
            }
            Value::Distribution(distribution) => {
                writer.floats(&distribution.sample);
                let values: Vec<f64> = distribution.marks.iter().map(|mark| mark.value).collect();
                writer.floats(&values);
                Entry::Distribution {
                    name,
                    marks: distribution.marks.iter().map(|mark| mark.label.clone()).collect(),
                }
            }
            Value::Undefined(reason) => Entry::Undefined {
                name,
                reason: reason.clone(),
            },
        });
    }
    writer.finish(entries)
}

/// Reads the reply [`encode_outputs`] wrote. The host's half.
///
/// The buffer must be 8-aligned, which the [`AlignedBuffer`](crate::abi::frame::AlignedBuffer) a
/// host holds is.
pub fn decode_outputs(payload: &[u8]) -> Result<Outputs, AbiError> {
    let (entries, arrays): (Vec<Entry>, _) = open(payload)?;
    let mut arrays = arrays.into_iter();
    let mut next = |words: Option<usize>| -> Result<&[u64], AbiError> {
        let array = arrays
            .next()
            .ok_or(AbiError::BadHeader("the header describes fewer arrays than its outputs need".to_owned()))?;
        match words {
            Some(expected) if array.len() != expected => Err(AbiError::LengthMismatch {
                expected: expected * WORD,
                actual: array.len() * WORD,
            }),
            _ => Ok(array),
        }
    };

    let mut outputs = Outputs::new();
    for entry in entries {
        match entry {
            Entry::Scalar { name } => outputs.scalar(name, f64::from_bits(next(Some(1))?[0])),
            Entry::Interval { name, method } => {
                let numbers = floats(next(Some(4))?);
                outputs.interval(
                    name,
                    IntervalEstimate {
                        estimate: numbers[0],
                        lower: numbers[1],
                        upper: numbers[2],
                        level: numbers[3],
                        method,
                    },
                );
            }
            Entry::Series { name } => outputs.series(name, floats(next(None)?).to_vec()),
            Entry::Table { name, columns } => {
                let mut table = Table::new();
                for column in columns {
                    table = match column {
                        ColumnEntry::Number { name } => table.numbers(name, floats(next(None)?).to_vec()),
                        ColumnEntry::Time { name } => {
                            let stamps = next(None)?.iter().map(|word| time(*word)).collect::<Result<Vec<_>, _>>()?;
                            table.times(name, stamps)
                        }
                        ColumnEntry::Text { name, cells } => table.text(name, cells),
                    };
                }
                outputs.table(name, table);
            }
            Entry::Distribution { name, marks } => {
                let mut distribution = Distribution::new(floats(next(None)?).to_vec());
                let values = floats(next(Some(marks.len()))?);
                for (label, value) in marks.into_iter().zip(values) {
                    distribution = distribution.mark(label, *value);
                }
                outputs.distribution(name, distribution);
            }
            Entry::Undefined { name, reason } => outputs.undefined(name, reason),
        }
    }
    Ok(outputs)
}

// ---------------------------------------------------------------------------------------------
// The plugin's side of the calls.

/// The computation of one tool, by its point.
pub enum ToolKind {
    AfterRun(Box<dyn AfterRun>),
    PerBar(Box<dyn PerBar>),
    AcrossRuns(Box<dyn AcrossRuns>),
}

/// Stamps decoded from the words they crossed as, kept between calls.
///
/// A resampling host calls `compute` thousands of times with the same stamps and different
/// returns. Comparing the words with the last call's is a pass over memory; converting them again
/// is a division for each. The series of numbers need no such care, since they are read in place.
#[derive(Default)]
struct Stamps {
    raw: Vec<u64>,
    decoded: Vec<Timestamp>,
}

impl Stamps {
    fn set(&mut self, raw: &[u64]) -> Result<(), AbiError> {
        if self.raw == raw {
            return Ok(());
        }
        // Emptied first, so that a stamp that cannot be read leaves no pair that disagrees.
        self.raw.clear();
        self.decoded.clear();
        for word in raw {
            self.decoded.push(time(*word)?);
        }
        self.raw.extend_from_slice(raw);
        Ok(())
    }

    fn clear(&mut self) {
        self.raw.clear();
        self.decoded.clear();
    }
}

/// The rows a tool reads as types rather than as numbers, decoded for one call or one bar and kept
/// for the memory they hold.
#[derive(Default)]
struct Rows {
    trades: Vec<Trade>,
    fills: Vec<Execution>,
    prices: Prices,
    /// The position series of a call, and the positions of a bar.
    holdings: Holdings,
    positions: Vec<Position>,
}

/// One live tool instance, and what its calls reuse.
///
/// `repr(C)` so that the magic word is the first word, which is where
/// [`call`](crate::abi::plugin::call) reads it before it knows which kind of instance it holds.
#[repr(C)]
pub struct ToolInstance {
    magic: u64,
    tool: ToolKind,
    timestamps: Stamps,
    period_ends: Stamps,
    rows: Rows,
}

/// Takes ownership of a constructed tool and returns the handle the host will address it by.
///
/// A tool takes neither the parameters nor the seed `nt_instance_new` carries: both reach it in the
/// [`Context`] of each call, because one instance serves every step of a pipeline that uses the
/// tool with whatever parameters that step has.
pub fn install(tool: ToolKind) -> u64 {
    let instance = Box::new(ToolInstance {
        magic: MAGIC,
        tool,
        timestamps: Stamps::default(),
        period_ends: Stamps::default(),
        rows: Rows::default(),
    });
    Box::into_raw(instance) as u64
}

/// Drops the instance a handle names.
///
/// # Safety
///
/// `handle` must be one [`install`] returned, whose magic word the caller has read, and that has not
/// been freed.
pub(crate) unsafe fn free(handle: u64) -> i32 {
    let instance = unsafe { &mut *(handle as *mut ToolInstance) };
    instance.magic = 0;
    drop(unsafe { Box::from_raw(handle as *mut ToolInstance) });
    Status::Ok.as_raw()
}

/// Dispatches one call on a tool instance.
///
/// A method the instance's point does not have is [`Status::UnknownMethod`], as an algorithm's
/// method is: the host asked for something this instance cannot do, which is its mistake and not a
/// fault here.
///
/// # Safety
///
/// `handle` must be a live tool handle, and `out` and `out_len` as for
/// [`write_out`](crate::abi::plugin::write_out).
pub(crate) unsafe fn call(handle: u64, method: Method, payload: &[u8], out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    let instance = unsafe { &mut *(handle as *mut ToolInstance) };
    let ToolInstance {
        tool,
        timestamps,
        period_ends,
        rows,
        ..
    } = instance;

    let result = match (method, tool) {
        (Method::ToolCompute, ToolKind::AfterRun(tool)) => after_run(tool.as_ref(), payload, timestamps, period_ends, rows),
        (Method::ToolCompute, ToolKind::AcrossRuns(tool)) => across_runs(tool.as_ref(), payload, period_ends),
        (Method::ToolBegin, ToolKind::PerBar(tool)) => match open::<Request>(payload) {
            Ok((request, _)) => tool.begin(&request.context.context()).map(|()| None).map_err(Failure::Refused),
            Err(error) => Err(Failure::Input(error)),
        },
        (Method::ToolStep, ToolKind::PerBar(tool)) => each_bar(payload, rows, |bar| tool.step(bar)).map(|()| None).map_err(Failure::Input),
        (Method::ToolRead, ToolKind::PerBar(tool)) => Ok(Some(tool.read())),
        _ => return Status::UnknownMethod.as_raw(),
    };

    match result {
        Ok(None) => unsafe { write_out(&[], out, capacity, out_len) },
        Ok(Some(outputs)) => match encode_outputs(&outputs) {
            Ok(frame) => unsafe { write_out(frame.as_bytes(), out, capacity, out_len) },
            Err(_) => Status::Internal.as_raw(),
        },
        Err(Failure::Refused(refusal)) => unsafe { refuse(refusal.message(), out, capacity, out_len) },
        // The reason goes out as the payload, for the host's log. The status is what the host acts on.
        Err(Failure::Input(error)) => match unsafe { write_out(error.to_string().as_bytes(), out, capacity, out_len) } {
            code if code == Status::Ok.as_raw() => Status::InvalidInput.as_raw(),
            code => code,
        },
    }
}

enum Failure {
    Refused(crate::analysis::Refusal),
    Input(AbiError),
}

fn after_run(
    tool: &dyn AfterRun,
    payload: &[u8],
    timestamps: &mut Stamps,
    period_ends: &mut Stamps,
    rows: &mut Rows,
) -> Result<Option<Outputs>, Failure> {
    let (request, arrays): (Request, _) = open(payload).map_err(Failure::Input)?;
    if request.inputs.len() != arrays.len() {
        return Err(Failure::Input(AbiError::BadHeader(
            "the header names a different number of arrays than it measures".to_owned(),
        )));
    }

    let mut series: [Option<&[f64]>; 6] = [None; 6];
    let (mut has_stamps, mut has_period_ends, mut has_trades, mut has_fills, mut has_prices) = (false, false, false, false, false);
    let mut has_positions = false;
    for (name, array) in request.inputs.iter().zip(arrays) {
        match name.as_str() {
            TIMESTAMPS => {
                timestamps.set(array).map_err(Failure::Input)?;
                has_stamps = true;
            }
            PERIOD_ENDS => {
                period_ends.set(array).map_err(Failure::Input)?;
                has_period_ends = true;
            }
            EQUITY => series[0] = Some(floats(array)),
            DRAWDOWN => series[1] = Some(floats(array)),
            RETURNS => series[2] = Some(floats(array)),
            LOG_RETURNS => series[3] = Some(floats(array)),
            BENCHMARK => series[4] = Some(floats(array)),
            RISK_FREE => series[5] = Some(floats(array)),
            TRADES => {
                read_trades(array, &mut rows.trades).map_err(Failure::Input)?;
                has_trades = true;
            }
            FILLS => {
                read_fills(array, &mut rows.fills).map_err(Failure::Input)?;
                has_fills = true;
            }
            PRICES => {
                rows.prices.clear();
                let mut rest = array;
                while !rest.is_empty() {
                    rest = rows.prices.take(rest).map_err(|cut| Failure::Input(cut.within(payload.len())))?;
                }
                has_prices = true;
            }
            POSITIONS => {
                rows.holdings.clear();
                let mut rest = array;
                while !rest.is_empty() {
                    rest = rows.holdings.take(rest).map_err(|cut| Failure::Input(cut.within(payload.len())))?;
                }
                has_positions = true;
            }
            // An input a later host hands over and this build has no name for.
            _ => {}
        }
    }
    if !has_stamps {
        timestamps.clear();
    }

    let mut inputs = Inputs::new(&timestamps.decoded);
    if has_period_ends {
        inputs = inputs.with_period_ends(&period_ends.decoded);
    }
    if let Some(equity) = series[0] {
        inputs = inputs.with_equity(equity);
    }
    if let Some(drawdown) = series[1] {
        inputs = inputs.with_drawdown(drawdown);
    }
    if let Some(returns) = series[2] {
        inputs = inputs.with_returns(returns);
    }
    if let Some(log_returns) = series[3] {
        inputs = inputs.with_log_returns(log_returns);
    }
    if let Some(benchmark) = series[4] {
        inputs = inputs.with_benchmark(benchmark);
    }
    if let Some(risk_free) = series[5] {
        inputs = inputs.with_risk_free(risk_free);
    }
    if has_trades {
        inputs = inputs.with_trades(&rows.trades);
    }
    if has_fills {
        inputs = inputs.with_fills(&rows.fills);
    }
    let prices = if has_prices { rows.prices.series() } else { Vec::new() };
    if has_prices {
        inputs = inputs.with_prices(&prices);
    }
    let positions = if has_positions { rows.holdings.series() } else { Vec::new() };
    if has_positions {
        inputs = inputs.with_positions(&positions);
    }

    tool.compute(&inputs, &request.context.context()).map(Some).map_err(Failure::Refused)
}

fn across_runs(tool: &dyn AcrossRuns, payload: &[u8], period_ends: &mut Stamps) -> Result<Option<Outputs>, Failure> {
    let (request, arrays): (Request, _) = open(payload).map_err(Failure::Input)?;
    if request.inputs.len() != arrays.len() {
        return Err(Failure::Input(AbiError::BadHeader(
            "the header names a different number of arrays than it measures".to_owned(),
        )));
    }

    let mut returns = Vec::new();
    let mut risk_free: &[f64] = &[];
    let mut has_period_ends = false;
    for (name, array) in request.inputs.iter().zip(arrays) {
        match name.as_str() {
            RETURNS => returns.push(floats(array)),
            RISK_FREE => risk_free = floats(array),
            PERIOD_ENDS => {
                period_ends.set(array).map_err(Failure::Input)?;
                has_period_ends = true;
            }
            _ => {}
        }
    }
    if !has_period_ends {
        period_ends.clear();
    }

    let mut candidates = Candidates::new(request.count.unwrap_or(returns.len() as u64), returns)
        .with_period_ends(&period_ends.decoded)
        .with_risk_free(risk_free);
    if let Some(selected) = request.selected {
        candidates = candidates.with_selected(selected);
    }
    tool.compute(&candidates, &request.context.context()).map(Some).map_err(Failure::Refused)
}

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What a tool reads: the declared inputs of a run, whole or one bar at a time, and the candidates of a choice.
//!
//! Two clocks run through these types and are worth keeping apart. The **bars** of the run carry
//! equity and drawdown, one value each. The **return periods** of the pipeline's return basis carry
//! returns, log returns, the benchmark and the risk-free rate, and are usually fewer: a run on hourly
//! bars is analysed on daily returns unless the user says otherwise. A series a tool returns is on
//! the bars.

use crate::analysis::definition::Input;
use crate::quant::{Interval, OHLC, Timestamp};
use crate::trading::OrderSide;
use crate::trading::order::OrderId;
use neurotrader_market_data::{AssetId, TickerId};
use std::borrow::Cow;

/// One closed round trip: a lot from the fill that opened it to the fill that exhausted it.
#[derive(Clone, Debug, PartialEq)]
pub struct Trade {
    pub opened_at: Timestamp,
    pub closed_at: Timestamp,
    pub quantity: f64,
    /// What the lot cost, in the run's primary quote asset. `None` where a leg could not be valued
    /// at the moment of its fill.
    pub cost: Option<f64>,
    /// What the lot brought, in the same asset, or `None` likewise.
    pub proceeds: Option<f64>,
    /// The net profit or loss. `None` where either leg could not be valued: such a trip happened and
    /// is counted, and has no figure to score. A tool says how it treats one; it does not read it as
    /// zero.
    pub pnl: Option<f64>,
    /// Bars between opening and closing, as the broker counted them.
    pub holding_steps: u64,
    /// Whether the lot was a short: opened by delivering the asset, closed by receiving it back.
    pub short: bool,
}

/// One execution: a quantity of one instrument that changed hands at one price.
///
/// An order that traded in parts is several of these under one [`order`](Self::order). A trade at a
/// broker is called a fill, which is the name of the input; the type is named for what it holds so
/// that it is not confused with [`trading::Fill`](crate::trading::Fill), the part of an order an
/// algorithm sees. What it adds to that is what a figure about a whole run needs: both amounts in
/// the one asset the run is accounted in.
#[derive(Clone, Debug, PartialEq)]
pub struct Execution {
    /// When it happened. In a backtest, the opening of the candle the order was worked against.
    pub timestamp: Timestamp,
    pub ticker: TickerId,
    /// The order that traded. Where the broker minted it, as it does for a stop that fired, it is
    /// the minted order and not the one the algorithm placed.
    pub order: OrderId,
    pub side: OrderSide,
    /// The price, in the quote asset of the instrument.
    pub price: f64,
    /// The quantity, in the base asset of the instrument. It is the whole of what traded: a fee
    /// charged in the base asset has not been taken off it.
    pub quantity: f64,
    /// What changed hands, before the fee, in the run's primary quote asset. `None` where neither
    /// side of the instrument is that asset, since no price of the execution leads to it.
    pub value: Option<f64>,
    /// The fee, in the run's primary quote asset. Negative where the venue paid a rebate.
    ///
    /// A fee charged in either asset of the instrument is valued at the price of the execution. One
    /// charged in a third asset, as Binance does where the account pays its fees in BNB, is valued
    /// at the last price of that asset before the execution. `None` where no such price is known,
    /// or where the venue restated the fee afterwards. A tool says how it treats one; it does not
    /// read it as zero.
    pub fee: Option<f64>,
    /// Whether the run's equity bore the fee. It did not where the fee came out of a balance that
    /// equity leaves out: equity counts only the assets the run trades, so a fee paid in BNB by a
    /// run on BTCEUR lowered the account at the venue and not the curve. Adding such a fee back to
    /// a figure taken from equity would count a cost that was never in it.
    pub fee_in_equity: bool,
    /// Whether the order was resting on the book when it traded. Venues charge the two sides at
    /// different rates.
    pub maker: bool,
}

/// The candles of one instrument at one interval, as the algorithm instance read them.
///
/// An instance that reads an instrument at two intervals has a series for each. The candles are
/// whole and in the order of their opening, and a period in which the venue had nothing to report
/// is absent rather than filled in, so a tool that needs the time of a candle reads it from the
/// candle and not from its position.
#[derive(Clone, Debug, PartialEq)]
pub struct PriceSeries<'a> {
    pub ticker: TickerId,
    pub interval: Interval,
    candles: Cow<'a, [OHLC]>,
}

impl<'a> PriceSeries<'a> {
    /// The series over `candles`, borrowed or owned.
    pub fn new(ticker: TickerId, interval: Interval, candles: impl Into<Cow<'a, [OHLC]>>) -> Self {
        Self {
            ticker,
            interval,
            candles: candles.into(),
        }
    }

    pub fn candles(&self) -> &[OHLC] {
        &self.candles
    }
}

/// What the account held and owed of one asset on each bar of the run, as the broker valued it.
///
/// A position is of an asset and not of an instrument, because that is how the account is kept: one that buys through two instruments of the same
/// base asset holds one balance of it. The asset the run is accounted in is cash and has no series, so a run that only ever held cash has none at
/// all. There are two quantities and not one signed one, because a balance is never negative: what the account owes of an asset is a second
/// number, and a short position is the asset owed.
///
/// The three series have one value for each bar of the run, at the moment the equity of that bar was taken, so the positions of a bar and its
/// equity are of one account at one instant.
#[derive(Clone, Debug)]
pub struct PositionSeries<'a> {
    pub asset: AssetId,
    held: Cow<'a, [f64]>,
    owed: Cow<'a, [f64]>,
    rate: Cow<'a, [f64]>,
}

impl<'a> PositionSeries<'a> {
    /// The series of `asset` over `held`, `owed` and `rate`, each borrowed or owned.
    ///
    /// Panics where the three are not of one length. That is a defect of whoever built them, as reading an undeclared input is, and a series
    /// that ended early would otherwise be read as an account that sold.
    pub fn new(asset: AssetId, held: impl Into<Cow<'a, [f64]>>, owed: impl Into<Cow<'a, [f64]>>, rate: impl Into<Cow<'a, [f64]>>) -> Self {
        let (held, owed, rate) = (held.into(), owed.into(), rate.into());
        assert!(
            held.len() == owed.len() && held.len() == rate.len(),
            "the series of a position are of {}, {} and {} bars",
            held.len(),
            owed.len(),
            rate.len()
        );
        Self { asset, held, owed, rate }
    }

    /// The quantity held on each bar, free and frozen together. Never negative, and zero on a bar the account held none.
    pub fn held(&self) -> &[f64] {
        &self.held
    }

    /// The quantity owed on each bar, principal and the interest accrued on it. Never negative, and zero throughout on an account that cannot
    /// borrow.
    pub fn owed(&self) -> &[f64] {
        &self.owed
    }

    /// What one unit of the asset was worth on each bar, in the run's primary quote asset, as the broker converted it.
    ///
    /// `NaN` on a bar where nothing of the asset was held or owed, and on one where the broker had no rate: it converts through an instrument
    /// that relates the asset to the primary quote asset directly, and counts nothing for an asset that none does. Such a position is still a
    /// position. A tool that needs its value says how many bars it could not value; it does not read the value as zero.
    pub fn rate(&self) -> &[f64] {
        &self.rate
    }
}

/// Two series are the same where they are of one asset and agree on every bar. The rates are compared as the bits they are, so that a bar
/// without a rate is equal to a bar without a rate, which `NaN` compared as a number never is.
impl PartialEq for PositionSeries<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.asset == other.asset
            && self.held == other.held
            && self.owed == other.owed
            && self.rate.len() == other.rate.len()
            && self
                .rate
                .iter()
                .zip(other.rate.iter())
                .all(|(own, theirs)| own.to_bits() == theirs.to_bits())
    }
}

/// One asset of the account on one bar: a [`PositionSeries`] at one position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub asset: AssetId,
    /// The quantity held, free and frozen together.
    pub held: f64,
    /// The quantity owed, principal and interest.
    pub owed: f64,
    /// What one unit was worth in the run's primary quote asset, or `None` where the broker had no rate.
    pub rate: Option<f64>,
}

/// The declared inputs of one run, for a tool at [`Point::AfterRun`](crate::analysis::Point::AfterRun).
///
/// Each input is a borrowed slice, because the host computes it once and lends the same memory to
/// every tool of the pipeline.
///
/// **An accessor panics when the tool did not declare the input.** There is no value it could
/// return that would not be read as data: an empty slice is a run with no trades. Reading what was
/// not declared is a defect of the tool, never a property of the run, so it ends the step as a
/// failure on the first call. A declared input the run cannot supply never reaches a tool at all;
/// the host reports the step as not computable instead.
///
/// The setters are for the host, and for a test that drives a tool.
#[derive(Clone, Debug, Default)]
pub struct Inputs<'a> {
    pub(crate) timestamps: &'a [Timestamp],
    pub(crate) period_ends: Option<&'a [Timestamp]>,
    pub(crate) equity: Option<&'a [f64]>,
    pub(crate) drawdown: Option<&'a [f64]>,
    pub(crate) returns: Option<&'a [f64]>,
    pub(crate) log_returns: Option<&'a [f64]>,
    pub(crate) benchmark: Option<&'a [f64]>,
    pub(crate) risk_free: Option<&'a [f64]>,
    pub(crate) trades: Option<&'a [Trade]>,
    pub(crate) fills: Option<&'a [Execution]>,
    pub(crate) prices: Option<&'a [PriceSeries<'a>]>,
    pub(crate) positions: Option<&'a [PositionSeries<'a>]>,
}

impl<'a> Inputs<'a> {
    /// The inputs of a run whose bars are at `timestamps`, with nothing else supplied yet.
    pub fn new(timestamps: &'a [Timestamp]) -> Self {
        Self {
            timestamps,
            ..Self::default()
        }
    }

    pub fn with_equity(mut self, equity: &'a [f64]) -> Self {
        self.equity = Some(equity);
        self
    }

    pub fn with_drawdown(mut self, drawdown: &'a [f64]) -> Self {
        self.drawdown = Some(drawdown);
        self
    }

    /// The end of each return period, which every series on the return basis is aligned with.
    pub fn with_period_ends(mut self, period_ends: &'a [Timestamp]) -> Self {
        self.period_ends = Some(period_ends);
        self
    }

    pub fn with_returns(mut self, returns: &'a [f64]) -> Self {
        self.returns = Some(returns);
        self
    }

    pub fn with_log_returns(mut self, log_returns: &'a [f64]) -> Self {
        self.log_returns = Some(log_returns);
        self
    }

    pub fn with_benchmark(mut self, benchmark: &'a [f64]) -> Self {
        self.benchmark = Some(benchmark);
        self
    }

    pub fn with_risk_free(mut self, risk_free: &'a [f64]) -> Self {
        self.risk_free = Some(risk_free);
        self
    }

    pub fn with_trades(mut self, trades: &'a [Trade]) -> Self {
        self.trades = Some(trades);
        self
    }

    pub fn with_fills(mut self, fills: &'a [Execution]) -> Self {
        self.fills = Some(fills);
        self
    }

    pub fn with_prices(mut self, prices: &'a [PriceSeries<'a>]) -> Self {
        self.prices = Some(prices);
        self
    }

    pub fn with_positions(mut self, positions: &'a [PositionSeries<'a>]) -> Self {
        self.positions = Some(positions);
        self
    }

    /// The time of each bar of the run. Always present, since a returned series is laid on it.
    pub fn timestamps(&self) -> &'a [Timestamp] {
        self.timestamps
    }

    /// The end of each return period: one per value of [`returns`](Self::returns) and of every
    /// other series on the return basis. Present when any of those is declared.
    pub fn period_ends(&self) -> &'a [Timestamp] {
        self.period_ends.unwrap_or_else(|| undeclared("the return periods"))
    }

    /// Equity per bar, in the run's primary quote asset.
    pub fn equity(&self) -> &'a [f64] {
        self.equity.unwrap_or_else(|| undeclared(Input::Equity.as_str()))
    }

    /// Drawdown per bar: the fall from the running peak of equity as a fraction of that peak, zero
    /// at a peak and never negative.
    pub fn drawdown(&self) -> &'a [f64] {
        self.drawdown.unwrap_or_else(|| undeclared(Input::Drawdown.as_str()))
    }

    /// Simple returns, one per return period.
    pub fn returns(&self) -> &'a [f64] {
        self.returns.unwrap_or_else(|| undeclared(Input::Returns.as_str()))
    }

    /// Log returns, one per return period.
    pub fn log_returns(&self) -> &'a [f64] {
        self.log_returns.unwrap_or_else(|| undeclared(Input::LogReturns.as_str()))
    }

    /// The benchmark's simple returns over the same periods.
    pub fn benchmark(&self) -> &'a [f64] {
        self.benchmark.unwrap_or_else(|| undeclared(Input::Benchmark.as_str()))
    }

    /// The risk-free simple return of each period.
    pub fn risk_free(&self) -> &'a [f64] {
        self.risk_free.unwrap_or_else(|| undeclared(Input::RiskFree.as_str()))
    }

    /// The closed round trips, in the order they closed.
    pub fn trades(&self) -> &'a [Trade] {
        self.trades.unwrap_or_else(|| undeclared(Input::Trades.as_str()))
    }

    /// The executions, in the order the broker made them. Empty for a run that traded nothing.
    pub fn fills(&self) -> &'a [Execution] {
        self.fills.unwrap_or_else(|| undeclared(Input::Fills.as_str()))
    }

    /// The candles the algorithm instance read over the bars of the run, one series for each of its
    /// data sources and in their order.
    ///
    /// A candle is here if it closed by the close of the last bar, so a candle of a longer interval
    /// that was still forming when the run ended is not.
    pub fn prices(&self) -> &'a [PriceSeries<'a>] {
        self.prices.unwrap_or_else(|| undeclared(Input::Prices.as_str()))
    }

    /// What the account held and owed on each bar: one series for each asset it ever held or owed, other than the primary quote asset, in the
    /// order in which they first appear. Empty for a run that never left cash.
    pub fn positions(&self) -> &'a [PositionSeries<'a>] {
        self.positions.unwrap_or_else(|| undeclared(Input::Positions.as_str()))
    }
}

/// One bar of the run, for a tool at [`Point::PerBar`](crate::analysis::Point::PerBar).
///
/// The per-bar inputs have a value on every bar. The inputs on the return basis have one only on the
/// bar that closes a return period, and are `None` on the others; a tool that accumulates returns
/// does so on those bars alone.
///
/// As with [`Inputs`], reading an input the tool did not declare panics.
#[derive(Clone, Debug)]
pub struct Bar<'a> {
    pub(crate) index: usize,
    pub(crate) timestamp: Timestamp,
    pub(crate) equity: Option<f64>,
    pub(crate) drawdown: Option<f64>,
    pub(crate) period_return: Option<Option<f64>>,
    pub(crate) period_log_return: Option<Option<f64>>,
    pub(crate) period_benchmark: Option<Option<f64>>,
    pub(crate) period_risk_free: Option<Option<f64>>,
    pub(crate) trades: Option<&'a [Trade]>,
    pub(crate) fills: Option<&'a [Execution]>,
    pub(crate) prices: Option<&'a [PriceSeries<'a>]>,
    pub(crate) positions: Option<&'a [Position]>,
}

impl<'a> Bar<'a> {
    /// The bar at position `index` of the run, with nothing else supplied yet.
    pub fn new(index: usize, timestamp: Timestamp) -> Self {
        Self {
            index,
            timestamp,
            equity: None,
            drawdown: None,
            period_return: None,
            period_log_return: None,
            period_benchmark: None,
            period_risk_free: None,
            trades: None,
            fills: None,
            prices: None,
            positions: None,
        }
    }

    pub fn with_equity(mut self, equity: f64) -> Self {
        self.equity = Some(equity);
        self
    }

    pub fn with_drawdown(mut self, drawdown: f64) -> Self {
        self.drawdown = Some(drawdown);
        self
    }

    /// Supplies the return of the period this bar closes, or `None` for a bar that closes none.
    pub fn with_period_return(mut self, period_return: Option<f64>) -> Self {
        self.period_return = Some(period_return);
        self
    }

    pub fn with_period_log_return(mut self, period_log_return: Option<f64>) -> Self {
        self.period_log_return = Some(period_log_return);
        self
    }

    pub fn with_period_benchmark(mut self, period_benchmark: Option<f64>) -> Self {
        self.period_benchmark = Some(period_benchmark);
        self
    }

    pub fn with_period_risk_free(mut self, period_risk_free: Option<f64>) -> Self {
        self.period_risk_free = Some(period_risk_free);
        self
    }

    /// Supplies the round trips that closed on this bar.
    pub fn with_trades(mut self, trades: &'a [Trade]) -> Self {
        self.trades = Some(trades);
        self
    }

    /// Supplies the executions made on this bar.
    pub fn with_fills(mut self, fills: &'a [Execution]) -> Self {
        self.fills = Some(fills);
        self
    }

    /// Supplies the candles that closed on this bar.
    pub fn with_prices(mut self, prices: &'a [PriceSeries<'a>]) -> Self {
        self.prices = Some(prices);
        self
    }

    /// Supplies what the account held and owed on this bar.
    pub fn with_positions(mut self, positions: &'a [Position]) -> Self {
        self.positions = Some(positions);
        self
    }

    /// The position of the bar in the run, from zero.
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn timestamp(&self) -> Timestamp {
        self.timestamp
    }

    pub fn equity(&self) -> f64 {
        self.equity.unwrap_or_else(|| undeclared(Input::Equity.as_str()))
    }

    pub fn drawdown(&self) -> f64 {
        self.drawdown.unwrap_or_else(|| undeclared(Input::Drawdown.as_str()))
    }

    /// The simple return of the period this bar closes, or `None` when it closes none.
    pub fn period_return(&self) -> Option<f64> {
        self.period_return.unwrap_or_else(|| undeclared(Input::Returns.as_str()))
    }

    pub fn period_log_return(&self) -> Option<f64> {
        self.period_log_return.unwrap_or_else(|| undeclared(Input::LogReturns.as_str()))
    }

    pub fn period_benchmark(&self) -> Option<f64> {
        self.period_benchmark.unwrap_or_else(|| undeclared(Input::Benchmark.as_str()))
    }

    pub fn period_risk_free(&self) -> Option<f64> {
        self.period_risk_free.unwrap_or_else(|| undeclared(Input::RiskFree.as_str()))
    }

    /// The round trips that closed on this bar, which is usually none.
    pub fn trades(&self) -> &'a [Trade] {
        self.trades.unwrap_or_else(|| undeclared(Input::Trades.as_str()))
    }

    /// The executions made on this bar, in the order the broker made them.
    pub fn fills(&self) -> &'a [Execution] {
        self.fills.unwrap_or_else(|| undeclared(Input::Fills.as_str()))
    }

    /// The candles that closed on this bar: the same series in the same order on every bar, each
    /// with the candles of that bar alone.
    ///
    /// On the interval of the run that is one candle, or none where the venue had nothing to report.
    /// A series of a longer interval has none on most bars.
    pub fn prices(&self) -> &'a [PriceSeries<'a>] {
        self.prices.unwrap_or_else(|| undeclared(Input::Prices.as_str()))
    }

    /// What the account held and owed on this bar: the assets of which it held or owed anything, other than the primary quote asset, in a
    /// fixed order. Empty on a bar that was all cash, so an asset comes and goes from one bar to the next.
    pub fn positions(&self) -> &'a [Position] {
        self.positions.unwrap_or_else(|| undeclared(Input::Positions.as_str()))
    }
}

/// The candidates one was chosen from, for a tool at [`Point::AcrossRuns`](crate::analysis::Point::AcrossRuns).
///
/// The count is separate from the series because they answer different questions. Every
/// configuration that was started counts as a candidate, whether it finished or not, since the
/// correction for having chosen among many is a correction for how many were tried. Only the
/// candidates that finished have returns.
///
/// The series are on the same return periods, so they are of one length, and so are the stamps of
/// those periods and the risk-free returns where the host supplies them. The setters are for the
/// host, and for a test that drives a tool.
#[derive(Clone, Debug)]
pub struct Candidates<'a> {
    pub(crate) count: u64,
    pub(crate) returns: Vec<&'a [f64]>,
    pub(crate) selected: Option<usize>,
    pub(crate) period_ends: &'a [Timestamp],
    pub(crate) risk_free: &'a [f64],
}

impl<'a> Candidates<'a> {
    /// `count` candidates, with the return series of those that finished. The series are on the
    /// same return periods and are therefore of one length.
    pub fn new(count: u64, returns: Vec<&'a [f64]>) -> Self {
        Self {
            count,
            returns,
            selected: None,
            period_ends: &[],
            risk_free: &[],
        }
    }

    /// Names the candidate that was chosen, by its position in [`returns`](Self::returns).
    pub fn with_selected(mut self, selected: usize) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Supplies the stamp of the bar that ends each return period.
    pub fn with_period_ends(mut self, period_ends: &'a [Timestamp]) -> Self {
        self.period_ends = period_ends;
        self
    }

    /// Supplies the risk-free return of each period.
    pub fn with_risk_free(mut self, risk_free: &'a [f64]) -> Self {
        self.risk_free = risk_free;
        self
    }

    /// How many configurations were tried.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// The return series of each finished candidate, in a fixed order.
    pub fn returns(&self) -> &[&'a [f64]] {
        &self.returns
    }

    /// The position in [`returns`](Self::returns) of the candidate that was chosen, or `None`
    /// where no finished candidate was. The figures that correct for selection are statements about
    /// this candidate.
    pub fn selected(&self) -> Option<usize> {
        self.selected.filter(|selected| *selected < self.returns.len())
    }

    /// The stamp of the bar that ends each return period, or empty where the host supplies none.
    pub fn period_ends(&self) -> &'a [Timestamp] {
        self.period_ends
    }

    /// The risk-free return of each period, or `None` where the host supplies none. A tool that
    /// needs excess returns and finds none reads the rate as zero and says so.
    pub fn risk_free(&self) -> Option<&'a [f64]> {
        (!self.risk_free.is_empty()).then_some(self.risk_free)
    }
}

/// Ends the call of a tool that read what it did not declare.
fn undeclared<T>(input: &str) -> T {
    panic!("the tool read {input}, which its definition does not declare")
}

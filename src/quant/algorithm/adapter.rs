// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use dyn_clone::DynClone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

use neurotrader_market_data::{AssetId, Ticker, TickerId};

use crate::quant::OHLC;
use crate::quant::algorithm::{AlgorithmId, Category, Definition};
use crate::quant::indicators::IndicatorSet;
use crate::trading::{AccountView, Action, FillReport, Holding, InstrumentRules, Order};

/// Trait defining the interface for trading algorithms.
///
/// An algorithm must implement methods for initialization, validation, and
/// execution within a simulation context. It receives market data, simulation
/// state, and produces a decision to be filed in the market. The decisions are
/// either new orders to be filed, changes to existing orders, (e.g.,
/// cancellations or modifications, closing trades, etc.), or None if no action
/// is taken.
pub trait Adapter: DynClone + Send + Sync {
    /// Convenience method to get the algorithm ID from its definition
    fn id(&self) -> &AlgorithmId {
        &self.definition().id
    }

    /// Convenience method to get the algorithm name from its definition
    fn name(&self) -> &str {
        self.definition().name.as_str()
    }

    /// Convenience method to get the algorithm description from its definition
    fn description(&self) -> &str {
        self.definition().description.as_str()
    }

    /// Convenience method to get the algorithm category from its definition
    fn category(&self) -> &HashSet<Category> {
        &self.definition().category
    }

    /// Get the current parameters of the algorithm as a JSON value.
    fn parameters(&self) -> Option<Value>;

    /// Get the algorithm definition, including metadata and parameter schema
    /// Implementors should return maintain an owned AlgorithmDefinition and return it here
    /// This method should have been non-self, but Rust does not support dyn-compatible static
    /// methods
    fn definition(&self) -> &Definition;

    /// Validate the algorithm against the provided simulation settings. This must be invoked before
    /// initialization and running to ensure that all preconditions of the algorithm are met.
    fn validate(&self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError>;

    /// The indicators this instance needs, as a JSON [`Declaration`], or `None` for an algorithm
    /// that needs none.
    ///
    /// A *declaration* and nothing else: it does not ask the engine to compute anything. The engine
    /// never learns what a moving average is — the values are produced here, by
    /// [`IndicatorSet`], which the provided [`initialize`](Self::initialize) builds and the provided
    /// [`run`](Self::run) feeds. What the strategy author writes is the declaration and
    /// `set.value(handle)`.
    ///
    /// It is a JSON string rather than a Rust type because algorithms are meant to become plugins,
    /// possibly not written in Rust. It belongs to the *instance*: parameters can change a period,
    /// so what an instance actually needs depends on how it was constructed.
    /// [`Definition::indicators`] carries the same document rendered with the default parameters,
    /// which is what the catalog shows.
    ///
    /// [`Declaration`]: crate::quant::indicators::Declaration
    /// [`Definition::indicators`]: crate::quant::algorithm::Definition::indicators
    fn indicators(&self) -> Option<&str> {
        None
    }

    /// Where this instance keeps its built indicators. Required of any algorithm that declares some
    /// — the trait has the machinery but, having no fields, nowhere to put it.
    fn indicator_set(&self) -> Option<&IndicatorSet> {
        None
    }

    /// The same slot, to build into and to update through.
    fn indicator_set_mut(&mut self) -> Option<&mut IndicatorSet> {
        None
    }

    /// The names of the series this instance produces, in the order
    /// [`indicator_values`](Self::indicator_values) reports them.
    ///
    /// Fixed once [`initialize`](Self::initialize) has run, and therefore for the whole run: it is
    /// the column layout of the run's indicator file.
    ///
    /// This and its sibling are what the host persists, and they exist *instead of* the host reading
    /// [`indicator_set`](Self::indicator_set) directly. An algorithm across a plugin boundary has an
    /// [`IndicatorSet`] the host cannot borrow — the values are computed on the algorithm's side and
    /// arrive as numbers — so a host that reached for the set could only support algorithms compiled
    /// into it. The default is the right answer for anything holding its own set.
    fn indicator_columns(&self) -> Vec<String> {
        self.indicator_set()
            .map(|set| set.columns().into_iter().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// The current value of each series, in [`indicator_columns`](Self::indicator_columns) order.
    /// One row of the run's indicator file.
    ///
    /// A warm-up value is `NaN` and is reported like any other: the host records the row rather than
    /// skipping it, because a gap is the honest record that the strategy had no value at that candle.
    fn indicator_values(&self) -> Vec<f64> {
        self.indicator_set().map(IndicatorSet::values).unwrap_or_default()
    }

    /// Feeds one boundary of history to the declared indicators without running the strategy.
    ///
    /// What a live run's warm-up calls, candle set by candle set, before the first live `step`: the
    /// indicators see a continuous series, the strategy sees none of it. The default feeds the set
    /// this instance holds, exactly as [`run`](Self::run) does before handing over, and is the right
    /// answer for anything holding its own set. A wrapper around other algorithms forwards it to
    /// each of them with the candles each reads; an algorithm whose set the host cannot reach leaves
    /// it alone and says so through [`cannot_warm`](Self::cannot_warm).
    fn warm(&mut self, market_state: &HashMap<TickerId, OHLC>) {
        if let Some(set) = self.indicator_set_mut() {
            set.update(market_state);
        }
    }

    /// The declared indicators alone, as they stand — what a warm-up takes before feeding history so
    /// that a wider pass can start from the same fresh set.
    ///
    /// `None` means there is nothing the host can prime: no indicators declared, or a set it cannot
    /// reach. It is the indicators and never the strategy's own state, which is why this is not
    /// [`capture`](Self::capture): a reset between warm-up passes must not touch what the strategy
    /// keeps.
    fn capture_indicators(&self) -> Option<Value> {
        self.indicator_set().filter(|set| !set.is_empty()).map(IndicatorSet::capture)
    }

    /// Puts the declared indicators back to what [`capture_indicators`](Self::capture_indicators)
    /// produced.
    fn restore_indicators(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        let name = self.name().to_owned();
        match self.indicator_set_mut() {
            Some(set) => set.restore(state).map_err(Into::into),
            None => Err(AlgorithmError::ValidationError(format!(
                "{}: there are no indicators here to restore",
                name
            ))),
        }
    }

    /// Why the host cannot prime this instance's indicators, when it cannot.
    ///
    /// `None` when it can, and when there is nothing to prime. An algorithm that computes its
    /// indicators somewhere the host cannot feed — across a plugin boundary — answers with the
    /// reason, so that a run can report that it starts cold rather than discovering it on the first
    /// `step`. A wrapper answers for the children it cannot warm, naming each.
    fn cannot_warm(&self) -> Option<String> {
        None
    }

    /// The seed this instance's randomness is to be drawn from, supplied once before
    /// [`initialize`](Self::initialize).
    ///
    /// The host derives it per instance from the run's own seed, which is recorded in `info.json` —
    /// so an algorithm that draws everything from here makes a run replayable, and one that reaches
    /// for `rand::rng()` or the clock makes it not. That is the whole of the contract: the engine
    /// guarantees the seed, the author guarantees the strategy uses it (see [`crate::determinism`]).
    ///
    /// A resumed run is handed the *same* seed again, not a fresh one, so an algorithm that keeps a
    /// generator must save its cursor in [`store_state`](Self::store_state) — re-seeding alone would
    /// replay every draw the run had already made.
    ///
    /// Optional to implement: an algorithm that decides nothing at random has nothing to do with it.
    fn seed(&mut self, seed: u64) {
        let _ = seed;
    }

    /// The rules of the instruments this instance trades: the tick of their prices, the step of their quantities and the minimums of an
    /// order, per ticker ([`InstrumentRules`]).
    ///
    /// Supplied before [`initialize`](Self::initialize), and again if a venue changes them during a run. Every ticker the instance reads
    /// has an entry or is an instrument without rules, which an algorithm reads as [`InstrumentRules::none`]; an operation that needs a
    /// rule such an instrument does not have answers with an error, and the algorithm falls back on what it does without one.
    ///
    /// The broker holds every order to the same rules. It floors a quantity to the step, refuses a price that is off the tick and
    /// refuses an order under a minimum, in a backtest as at the venue. An algorithm that keeps these and sizes with them sends what the
    /// broker accepts: it sells the balance floored to the step ([`InstrumentRules::sellable`]) and puts a computed level on the tick
    /// ([`InstrumentRules::price`]).
    ///
    /// Optional to implement. The default keeps nothing, which is the right answer for an algorithm that places no order.
    fn rules(&mut self, rules: &HashMap<TickerId, InstrumentRules>) {
        let _ = rules;
    }

    /// Prepares this instance for a run against `tickers`.
    ///
    /// Provided, and what the engine calls: it builds the declared indicators first, so that
    /// [`setup`](Self::setup) can already resolve its handles, and then hands over to the algorithm.
    /// An algorithm implements `setup`; overriding this instead means its indicators are never
    /// built.
    fn initialize(&mut self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        // Copied out because the borrow of `self` the declaration comes from would otherwise still
        // be live when the set below is written back into it.
        if let Some(declaration) = self.indicators().map(str::to_owned) {
            let set = IndicatorSet::build(&declaration, &tickers)?;
            let Some(slot) = self.indicator_set_mut() else {
                return Err(crate::quant::indicators::IndicatorError::NoStorage.into());
            };
            *slot = set;
        }
        self.setup(tickers)
    }

    /// Everything this algorithm needs to do before the first candle: resolve its tickers, look up
    /// its indicator handles, reset whatever it carries between runs.
    fn setup(&mut self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError>;

    /// Run the algorithm logic for the current execution set, producing a set of actions to be
    /// taken.
    ///
    /// Provided, and what the engine calls: it feeds this candle to the declared indicators before
    /// the strategy sees anything, so [`step`](Self::step) always reads values that include the
    /// candle it is deciding on. An algorithm implements `step`; overriding this instead means its
    /// indicators are never updated.
    fn run(
        &mut self,
        holdings: &HashMap<AssetId, Holding>,
        open_orders: &[Order],
        market_state: &HashMap<TickerId, OHLC>,
        account: &AccountView,
    ) -> Vec<Action> {
        if let Some(set) = self.indicator_set_mut() {
            set.update(market_state);
        }
        self.step(holdings, open_orders, market_state, account)
    }

    /// What the broker executed against this instance's orders since its last step.
    ///
    /// Called by the host **before** [`run`](Self::run) on a step with fills to report, and not at
    /// all on a step without. The fills are the ones the broker made while working the candle that
    /// just closed, so they land on the first step whose holdings already reflect them, and never on
    /// the step that asked for the order — a market order emitted on candle `t` fills against
    /// `t+1` and is reported on the step for `t+1`, with `t+1`'s candle. Sorted by order id, then by
    /// time, so that a strategy iterating them is reproducible.
    ///
    /// Optional to implement, and most strategies have no need: [`run`](Self::run) already supplies
    /// what is still open, and what is no longer open was filled or died, which the holdings say.
    /// It exists for the strategy that has to know *which* order a movement belongs to — one that
    /// works several orders on one ticker at once, or hosts other strategies and must hand each its
    /// own executions.
    fn fills(&mut self, fills: &[FillReport]) {
        let _ = fills;
    }

    /// The strategy itself: one candle set in, the actions it wants taken out.
    ///
    /// **`market_state` may be partial, or empty.** A step is a time boundary rather than a candle:
    /// the host calls this at every boundary of its schedule with whatever candles closed there,
    /// and a ticker whose candle did not — a coarser interval mid-period, a gap in the source, a
    /// quiet or disconnected venue in a live run — is simply absent from the map. An algorithm must
    /// treat absence as an ordinary state, never index the map by an assumed ticker, and decide for
    /// itself what a missing price means to its own rule: skipping the step is the usual answer,
    /// and skipping a *portfolio-wide* action is the safe one, because acting on the tickers that
    /// are present means acting against stale prices for the ones that are not. Being invoked on an
    /// empty map is deliberate — it is what lets a time-based rule fire while a feed is down.
    ///
    /// `open_orders` is the business this instance still has outstanding with the broker: everything
    /// it submitted that has neither traded nor died. It is supplied rather than remembered because
    /// an algorithm knows what it asked for but not what became of it — the broker is the only thing
    /// that knows whether an entry filled, whether a bracket is still protecting a position, or
    /// whether the collateral it is holding has been given back.
    ///
    /// `account` is the account beyond its balances: equity, liabilities, the margin level, whether
    /// a margin call stands, and the leverage the simulation offers ([`AccountView`]). It is what a
    /// strategy sizes a levered trade against and what it reads to stay clear of liquidation; on a
    /// spot account it says there is nothing to borrow and the margin level is infinite, so a
    /// strategy written for margin does not misbehave there. Leverage itself is asked for on the
    /// order, [`Order::with_leverage`](crate::trading::Order::with_leverage), one level per trade.
    fn step(
        &mut self,
        holdings: &HashMap<AssetId, Holding>,
        open_orders: &[Order],
        market_state: &HashMap<TickerId, OHLC>,
        account: &AccountView,
    ) -> Vec<Action>;

    /// Everything this instance would need to be put back exactly as it is now, for a run that is
    /// being paused.
    ///
    /// The shape of the value is the algorithm's own business — nothing outside it is ever
    /// interpreted, only stored beside the run's other artifacts and handed back to
    /// [`restore_state`](Self::restore_state). Optional to implement: the default reports `None`,
    /// which is the honest answer for an algorithm that derives everything it needs from the
    /// candles and the open orders it is given.
    ///
    /// Note what does *not* belong here. What the algorithm has working with the broker: open orders
    /// are supplied to [`run`](Self::run) rather than remembered, and a resume restores them from the
    /// broker's own state. And its declared indicators: those are captured and put back through
    /// [`indicator_set`](Self::indicator_set), by the same machinery that built them, without the
    /// algorithm implementing anything. This is for what only the algorithm knows — a position in a
    /// schedule, a random generator's cursor.
    fn store_state(&self) -> Option<Value> {
        None
    }

    /// Puts back what [`store_state`](Self::store_state) produced.
    ///
    /// Called once on a resumed run, immediately after [`initialize`](Self::initialize), so it
    /// overwrites a cold start rather than competing with one. The default ignores the payload,
    /// which is correct for an algorithm that stores nothing — it will never be handed one it did
    /// not produce.
    ///
    /// A payload this algorithm cannot read is an error rather than something to carry on from:
    /// resuming with half-restored indicators would silently produce different decisions from the
    /// ones the run was making before the pause, which is worse than refusing to resume.
    fn restore_state(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        let _ = state;
        Ok(())
    }

    /// Everything a paused run has to write down about this instance: what the algorithm keeps, and
    /// what its declared indicators were holding, in one [`InstanceState`] envelope.
    ///
    /// The indicators are captured here rather than by the algorithm because they were built by the
    /// trait and are fed by the trait, so keeping them across a pause is the trait's business too —
    /// which is the whole reason [`store_state`](Self::store_state) can be about nothing but what
    /// only the algorithm knows.
    ///
    /// This is what the host calls; `store_state` is what an algorithm implements. Overriding this
    /// instead is how an algorithm silently loses its indicators across a pause, exactly as with
    /// [`initialize`](Self::initialize) and [`run`](Self::run). The one legitimate override is a
    /// wrapper around an algorithm that already produced an envelope of its own — a plugin builds
    /// this one on its own side of the boundary, since that is the side its indicators are on, and
    /// the host must pass it through rather than wrap it twice.
    fn capture(&self) -> Option<Value> {
        let state = InstanceState {
            algorithm: self.store_state(),
            indicators: self.indicator_set().filter(|set| !set.is_empty()).map(IndicatorSet::capture),
        };
        if state.algorithm.is_none() && state.indicators.is_none() {
            return None;
        }
        serde_json::to_value(state).ok()
    }

    /// Puts back what [`capture`](Self::capture) produced, on a run being resumed.
    ///
    /// The indicators go back first, for the same reason they are built first: whatever the
    /// algorithm restores may already depend on them.
    fn restore(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        let state: InstanceState = serde_json::from_value(state.clone())
            .map_err(|error| AlgorithmError::InvalidParameters(self.name().to_owned(), format!("saved state is not readable: {}", error)))?;

        if let Some(saved) = state.indicators.as_ref() {
            let name = self.name().to_owned();
            let Some(set) = self.indicator_set_mut() else {
                return Err(AlgorithmError::ValidationError(format!(
                    "{}: the saved state holds indicators, but this algorithm declares none.",
                    name
                )));
            };
            set.restore(saved)?;
        }
        if let Some(saved) = state.algorithm.as_ref() {
            self.restore_state(saved)?;
        }
        Ok(())
    }
}

// Make Adapter implement Clone
dyn_clone::clone_trait_object!(Adapter);

/// What one algorithm instance leaves behind when a run is paused.
///
/// Two independent halves: what the algorithm chose to keep, whose shape is entirely its own
/// business, and what its declared indicators were holding, which the trait captured for it. Both
/// are optional — an algorithm may keep nothing, declare nothing, or neither.
///
/// It lives here rather than in the host because both sides of a plugin boundary have to write the
/// same envelope: the plugin's indicators are on the plugin's side, so it is the plugin that fills
/// the second half in.
#[derive(Serialize, Deserialize, Default)]
pub struct InstanceState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indicators: Option<Value>,
}

#[derive(thiserror::Error, Debug)]
pub enum AlgorithmError {
    #[error("Algorithm Not Found: {0}")]
    NotFound(String),

    #[error("Invalid Parameters for Algorithm {0}: {1}")]
    InvalidParameters(String, String),

    #[error("Algorithm Validation Error: {0}")]
    ValidationError(String),

    #[error("Algorithm Execution Error: {0}")]
    ExecutionError(String),
}

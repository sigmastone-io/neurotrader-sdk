// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use neurotrader_market_data::{Ticker, TickerId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::quant::OHLC;
use crate::quant::indicators::declaration::{Declaration, Entry, OUTPUT_SEPARATOR, Rule, SERIES_SEPARATOR, Source};
use crate::quant::indicators::error::IndicatorError;
use crate::quant::indicators::instrument::Instrument;
use crate::quant::indicators::kind::Placement;

/// A resolved position in an [`IndicatorSet`].
///
/// Looked up once, in `setup`, and read on every candle after that: the body's access is an index
/// rather than a hash of a string it re-types on every step. A handle belongs to the set that
/// produced it — there is only ever one per algorithm instance, so there is nothing to mix up.
///
/// A handle addresses one *series*, which is one output of one indicator on one ticker. For a kind
/// with a single output — every moving average — that is the same thing as the indicator, which is why
/// nothing an algorithm does with a handle changed when kinds gained more of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle(usize);

/// One built indicator, bound to the ticker that feeds it, holding the values it last produced.
///
/// Distinct from a [`Series`] because they are not the same count: one Bollinger indicator is one
/// binding and three series. Candles are fed to the binding, once, and every series reading from it
/// sees the result — computing the middle band three times would be both slower and a chance for the
/// three to disagree.
#[derive(Clone, Debug)]
struct Bound {
    /// What this binding is called in a capture: the declared name plus the ticker suffix a fan-out
    /// adds, and never an output. It is not a column — a multi-output indicator backs several of
    /// those, and keying its state by any one of them would store the same indicator repeatedly.
    key: String,
    ticker: TickerId,
    instrument: Instrument,
    /// Aligned with [`Kind::outputs`](crate::quant::indicators::Kind::outputs), `NaN` until the
    /// indicator has a full window. Allocated once, here, so a candle costs no allocation.
    values: Vec<f64>,
}

/// One series: one output of one bound indicator, and one column of the run's indicator file.
#[derive(Clone, Debug)]
struct Series {
    /// The declared name, without the output or ticker suffixes a series name adds.
    name: String,
    /// Which output of the indicator this is, or `None` for a kind that produces a single value.
    output: Option<Cow<'static, str>>,
    /// What this series is called on the wire and in the run's output file.
    column: String,
    label: String,
    placement: Placement,
    ticker: TickerId,
    /// Which binding produces it, and which of that binding's values it is.
    bound: usize,
    slot: usize,
}

/// The machinery behind a declaration: it builds the declared indicators, feeds them every candle,
/// and hands the current values to the strategy body and to the run's output.
///
/// An algorithm keeps one of these and otherwise ignores it. The trait's provided `initialize`
/// builds it from the declaration, the trait's provided `run` updates it before the strategy is
/// asked for anything, and the engine reads it afterwards to persist the series. What is left for
/// the strategy author is `set.value(handle)`.
///
/// Empty is the ordinary state for an algorithm that declares nothing, which is why this is
/// `Default` and why nothing downstream has to special-case it.
#[derive(Clone, Debug, Default)]
pub struct IndicatorSet {
    /// The built indicators, one per (entry, ticker) pair.
    bindings: Vec<Bound>,
    /// The columns, one per (entry, ticker, output) triple, in declaration order.
    series: Vec<Series>,
    /// Declared name to every series it produced, in declaration order. One per output for a `first`
    /// or explicit source, one per output per ticker for a fan-out.
    by_name: HashMap<String, Vec<usize>>,
    /// The values of a [`supplied`](Self::supplied) set, one per series, and `None` for a set that computes its own.
    supplied: Option<Vec<f64>>,
}

/// One series of a set, as a host describes it to a plugin whose indicators the host computes.
///
/// The host composes the column names, so the plugin is told them instead of repeating the rules; and the position in the list is the
/// position of the value in every [`Step`](crate::abi::Method::Step) that follows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesEntry {
    /// The name the series is stored under, with its output and its ticker where it has them: `bb.upper@BTCEUR`.
    pub column: String,
    /// The name the declaration gave the indicator: `bb`.
    pub name: String,
    /// Which output of the indicator it is, or absent for a kind that produces one value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The ticker it is computed from.
    pub ticker: TickerId,
}

/// One indicator's worth of what a pause has to keep: the indicator itself, and the values it last
/// produced.
///
/// The values are `Option`s because JSON has no `NaN`; `None` is the warm-up sentinel on the way back
/// in. Recording them at all matters for the same reason the indicator's own state does — an
/// indicator that has warmed up must not look like one that has not.
#[derive(Serialize, Deserialize)]
struct BoundState {
    instrument: Instrument,
    #[serde(default)]
    values: Vec<Option<f64>>,
}

impl IndicatorSet {
    /// Builds the declared indicators against the tickers an algorithm actually reads.
    ///
    /// This is where a declaration stops being a document and becomes instances: `kind` and `params`
    /// go through the registry, and [`Source`] is resolved against `tickers` — which is why it
    /// cannot happen any earlier than `initialize`. Everything it can refuse, it refuses here,
    /// before the first candle.
    pub fn build(document: &str, tickers: &[Ticker]) -> Result<Self, IndicatorError> {
        let declaration = Declaration::parse(document)?;

        let mut bindings: Vec<Bound> = Vec::new();
        let mut series: Vec<Series> = Vec::new();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut columns: HashSet<String> = HashSet::new();

        for entry in declaration.indicators.iter() {
            let targets = resolve(entry, tickers)?;
            // A fan-out has to name its series per ticker or they would collide; anything else names
            // one series per output and those keep the name the declaration gave them.
            let fanned_out = matches!(entry.source, Source::Rule(Rule::All));
            for target in targets {
                let instrument = entry.kind.build(&entry.params).map_err(|reason| IndicatorError::Entry {
                    name: entry.name.clone(),
                    reason,
                })?;
                let outputs = entry.kind.outputs();
                let symbol = fanned_out.then(|| target.symbol());
                let bound = bindings.len();
                bindings.push(Bound {
                    key: compose(&entry.name, None, symbol),
                    ticker: *target.id(),
                    instrument,
                    values: vec![f64::NAN; outputs.len()],
                });

                for (slot, output) in outputs.iter().enumerate() {
                    let column = compose(&entry.name, output.suffix, symbol);
                    if !columns.insert(column.clone()) {
                        return Err(IndicatorError::DuplicateSeries(column));
                    }
                    by_name.entry(entry.name.clone()).or_default().push(series.len());
                    series.push(Series {
                        name: entry.name.clone(),
                        output: output.suffix.map(Cow::Borrowed),
                        column,
                        label: label(entry, output.suffix, symbol),
                        placement: output.placement,
                        ticker: *target.id(),
                        bound,
                        slot,
                    });
                }
            }
        }

        Ok(Self {
            bindings,
            series,
            by_name,
            supplied: None,
        })
    }

    /// A set whose values arrive from the host and are not computed here.
    ///
    /// What a plugin holds when the host computes its indicators: the same handles, looked up by the same names, over values that
    /// [`supply`](Self::supply) puts in place before every step. So an algorithm reads its indicators in one way whoever computes them.
    /// Such a set has nothing to feed, to capture or to restore, since all three are the host's.
    pub fn supplied(entries: Vec<SeriesEntry>) -> Self {
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let values = vec![f64::NAN; entries.len()];
        let series = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                by_name.entry(entry.name.clone()).or_default().push(index);
                Series {
                    name: entry.name,
                    output: entry.output.map(Cow::Owned),
                    label: entry.column.clone(),
                    column: entry.column,
                    // How a series is drawn is the host's to know, and it does not ask this set.
                    placement: Placement::Overlay,
                    ticker: entry.ticker,
                    bound: 0,
                    slot: index,
                }
            })
            .collect();
        Self {
            bindings: Vec::new(),
            series,
            by_name,
            supplied: Some(values),
        }
    }

    /// Puts this step's values in place, in the order of the entries the set was made from. Says whether it took them: a set that
    /// computes its own takes none, and a list of another length would give every value after the gap another series' name.
    pub fn supply(&mut self, values: &[f64]) -> bool {
        match self.supplied.as_mut() {
            Some(held) if held.len() == values.len() => {
                held.copy_from_slice(values);
                true
            }
            _ => false,
        }
    }

    /// The series of this set as a host describes them to a plugin, in the order of [`values`](Self::values).
    pub fn entries(&self) -> Vec<SeriesEntry> {
        self.series
            .iter()
            .map(|series| SeriesEntry {
                column: series.column.clone(),
                name: series.name.clone(),
                output: series.output.as_deref().map(str::to_owned),
                ticker: series.ticker,
            })
            .collect()
    }

    /// Whether a declaration would build against these tickers, without keeping the result. What
    /// makes an impossible declaration a refusal to start rather than a run with a missing series.
    pub fn validate(document: &str, tickers: &[Ticker]) -> Result<(), IndicatorError> {
        Self::build(document, tickers).map(|_| ())
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    pub fn len(&self) -> usize {
        self.series.len()
    }

    /// The handle for a declared name, when it produced exactly one series.
    ///
    /// `None` when there is more than one and therefore no single value to mean: a name fanned out
    /// over several tickers, or one on a kind with several outputs. Those are reached through
    /// [`handle_on`](Self::handle_on) and [`handle_output`](Self::handle_output).
    pub fn handle(&self, name: &str) -> Option<Handle> {
        match self.by_name.get(name)?.as_slice() {
            [only] => Some(Handle(*only)),
            _ => None,
        }
    }

    /// The handle for a declared name on one particular ticker, when that pair is one series.
    ///
    /// `None` for a kind with several outputs, where naming the ticker still leaves a choice —
    /// [`handle_output_on`](Self::handle_output_on) is the one that resolves it.
    pub fn handle_on(&self, name: &str, ticker: &TickerId) -> Option<Handle> {
        self.only(name, |series| series.ticker == *ticker)
    }

    /// The handle for one named output of a declared name — `handle_output("bb", "upper")`.
    ///
    /// `None` for a name that was fanned out over several tickers, which leaves the output named and
    /// the ticker not.
    pub fn handle_output(&self, name: &str, output: &str) -> Option<Handle> {
        self.only(name, |series| series.output.as_deref() == Some(output))
    }

    /// The handle for one named output of a declared name on one particular ticker: the fully
    /// qualified form, and the only one that resolves a multi-output indicator under a fan-out.
    pub fn handle_output_on(&self, name: &str, output: &str, ticker: &TickerId) -> Option<Handle> {
        self.only(name, |series| series.output.as_deref() == Some(output) && series.ticker == *ticker)
    }

    /// The one series of `name` matching `wanted`, or `None` if there is not exactly one.
    ///
    /// Ambiguity is `None` rather than the first match: a handle that silently picked one of several
    /// series would have a strategy reading a value it did not ask for, which is the failure mode this
    /// whole lookup exists to prevent.
    fn only(&self, name: &str, wanted: impl Fn(&Series) -> bool) -> Option<Handle> {
        let mut found = self.by_name.get(name)?.iter().filter(|index| wanted(&self.series[**index]));
        let first = *found.next()?;
        found.next().is_none().then_some(Handle(first))
    }

    /// The latest value behind a handle. `NaN` while the indicator is warming up, which is a value
    /// the strategy is expected to test for rather than an error.
    pub fn value(&self, handle: Handle) -> f64 {
        self.read(&self.series[handle.0])
    }

    fn read(&self, series: &Series) -> f64 {
        match &self.supplied {
            Some(values) => values[series.slot],
            None => self.bindings[series.bound].values[series.slot],
        }
    }

    /// The latest value of a name that produced exactly one series.
    pub fn value_of(&self, name: &str) -> Option<f64> {
        self.handle(name).map(|handle| self.value(handle))
    }

    /// Feeds this candle set to every indicator whose ticker is in it.
    ///
    /// Called by the trait's provided `run` before the strategy body, so a body always reads values
    /// that include the candle it is deciding on. A series whose ticker did not produce a candle
    /// this step keeps its previous value: an indicator is a level, and a gap in one source is not a
    /// reason to reset it.
    pub fn update(&mut self, market: &HashMap<TickerId, OHLC>) {
        for bound in self.bindings.iter_mut() {
            if let Some(candle) = market.get(&bound.ticker) {
                bound.instrument.update(candle, &mut bound.values);
            }
        }
    }

    /// The series names, in declaration order. The column layout of the run's indicator file, fixed
    /// once the set is built and therefore for the whole run.
    pub fn columns(&self) -> Vec<&str> {
        self.series.iter().map(|series| series.column.as_str()).collect()
    }

    /// The current values, in the same order as [`columns`](Self::columns). One row of the run's
    /// indicator file.
    pub fn values(&self) -> Vec<f64> {
        self.series.iter().map(|series| self.read(series)).collect()
    }

    /// The same row, into a buffer the caller keeps: a host sends it with every candle.
    pub fn values_into(&self, out: &mut Vec<f64>) {
        out.clear();
        out.extend(self.series.iter().map(|series| self.read(series)));
    }

    /// What a chart needs to draw these series: the column they are stored under, what to call them,
    /// where they belong, and which ticker they were computed from.
    pub fn descriptors(&self) -> Vec<Descriptor<'_>> {
        self.series
            .iter()
            .map(|series| Descriptor {
                column: &series.column,
                name: &series.name,
                output: series.output.as_deref(),
                label: &series.label,
                placement: series.placement,
                ticker: series.ticker,
            })
            .collect()
    }

    /// Everything a resumed run needs to put these indicators back as they stand.
    ///
    /// Keyed by name rather than by position so that it survives a declaration that has been
    /// reordered, and so that a mismatch is something [`restore`](Self::restore) can name. The key is
    /// the *binding* — the declared name with a fan-out's ticker suffix and no output — because that
    /// is what an indicator is: keying by column would store a three-band indicator three times and
    /// leave a resume to decide which copy is the real one.
    pub fn capture(&self) -> Value {
        let state: HashMap<&str, BoundState> = self
            .bindings
            .iter()
            .map(|bound| {
                (
                    bound.key.as_str(),
                    BoundState {
                        instrument: bound.instrument.clone(),
                        values: bound.values.iter().map(|value| value.is_finite().then_some(*value)).collect(),
                    },
                )
            })
            .collect();
        serde_json::to_value(state).unwrap_or(Value::Null)
    }

    /// Puts back what [`capture`](Self::capture) produced, onto a set that has just been built cold.
    ///
    /// An indicator the payload does not mention is an error rather than one left cold: resuming with
    /// a half-warmed indicator would silently produce different decisions from the ones the run was
    /// making before the pause, which is worse than refusing to resume.
    pub fn restore(&mut self, state: &Value) -> Result<(), IndicatorError> {
        let mut saved: HashMap<String, BoundState> =
            serde_json::from_value(state.clone()).map_err(|error| IndicatorError::StateMismatch(error.to_string()))?;

        for bound in self.bindings.iter_mut() {
            let Some(saved) = saved.remove(&bound.key) else {
                return Err(IndicatorError::StateMismatch(format!(
                    "the saved state has nothing for the indicator '{}'",
                    bound.key
                )));
            };
            if saved.instrument.kind() != bound.instrument.kind() {
                return Err(IndicatorError::StateMismatch(format!(
                    "the indicator '{}' was saved as a {} and is declared as a {}",
                    bound.key,
                    saved.instrument.kind().as_str(),
                    bound.instrument.kind().as_str()
                )));
            }
            // The kinds agree, so the output count does too unless the build itself has changed under
            // a paused run. Checked anyway rather than zipped over: a short payload would leave the
            // tail of a multi-output indicator cold, which is the exact thing this refuses to do.
            if saved.values.len() != bound.values.len() {
                return Err(IndicatorError::StateMismatch(format!(
                    "the indicator '{}' was saved with {} value(s) and now produces {}",
                    bound.key,
                    saved.values.len(),
                    bound.values.len()
                )));
            }
            bound.instrument = saved.instrument;
            for (slot, value) in bound.values.iter_mut().zip(saved.values) {
                *slot = value.unwrap_or(f64::NAN);
            }
        }

        if let Some(orphan) = saved.keys().next() {
            return Err(IndicatorError::StateMismatch(format!(
                "the saved state holds an indicator '{}' this declaration does not declare",
                orphan
            )));
        }
        Ok(())
    }
}

/// What a reader needs to know about one stored series without re-deriving it from the declaration.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor<'a> {
    pub column: &'a str,
    pub name: &'a str,
    /// Which output of the declared indicator this is, or `None` where the kind produces one value.
    pub output: Option<&'a str>,
    pub label: &'a str,
    pub placement: Placement,
    pub ticker: TickerId,
}

/// The name of one series, or of one binding when `output` is `None`.
///
/// The single definition of the naming scheme, so a column written into a run's Parquet file and a
/// column rebuilt from the declaration to read it back cannot disagree. Each part appears only when
/// there is something to distinguish: a single-output kind on a single ticker is called exactly what
/// the declaration called it, which is what it has always been.
fn compose(name: &str, output: Option<&str>, symbol: Option<&str>) -> String {
    let mut composed = String::from(name);
    if let Some(output) = output {
        composed.push(OUTPUT_SEPARATOR);
        composed.push_str(output);
    }
    if let Some(symbol) = symbol {
        composed.push(SERIES_SEPARATOR);
        composed.push_str(symbol);
    }
    composed
}

/// What a chart calls one series: the declared label, which output of it this is, and the ticker a
/// fan-out spread it over.
fn label(entry: &Entry, output: Option<&str>, symbol: Option<&str>) -> String {
    let mut label = match output {
        Some(output) => format!("{} {}", entry.label(), output),
        None => entry.label().to_string(),
    };
    if let Some(symbol) = symbol {
        label = format!("{} ({})", label, symbol);
    }
    label
}

/// The tickers one declaration entry applies to.
fn resolve<'a>(entry: &Entry, tickers: &'a [Ticker]) -> Result<Vec<&'a Ticker>, IndicatorError> {
    match &entry.source {
        Source::Rule(Rule::First) => tickers
            .first()
            .map(|ticker| vec![ticker])
            .ok_or_else(|| IndicatorError::NoTickers(entry.name.clone())),
        Source::Rule(Rule::All) => {
            if tickers.is_empty() {
                return Err(IndicatorError::NoTickers(entry.name.clone()));
            }
            Ok(tickers.iter().collect())
        }
        Source::Ticker { ticker_id } => tickers
            .iter()
            .find(|ticker| ticker.id() == ticker_id)
            .map(|ticker| vec![ticker])
            .ok_or_else(|| IndicatorError::UnknownTicker {
                name: entry.name.clone(),
                ticker: ticker_id.to_string(),
            }),
        // Resolved against what this algorithm reads rather than against the catalog: a ticker that
        // exists but is not one of the algorithm's would otherwise resolve and then never receive a
        // candle, which is a silently dead series.
        Source::Symbol { symbol, market } => tickers
            .iter()
            .find(|ticker| ticker.symbol() == symbol && ticker.market() == market.as_str())
            .map(|ticker| vec![ticker])
            .ok_or_else(|| IndicatorError::UnknownSymbol {
                name: entry.name.clone(),
                symbol: symbol.clone(),
                market: market.clone(),
            }),
    }
}

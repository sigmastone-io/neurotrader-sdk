// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What a tool says about itself before it is called.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::analysis::output::{OutputDeclaration, OutputType};

mod id {
    use id_type::id_type;
    id_type!(ToolId);
}
pub use id::ToolId;

/// The catalogue entry of a tool, and the whole of what a host knows about it without calling it.
///
/// JSON on the wire for the reason an indicator declaration is: it has to reach tools that are not
/// written in Rust, and a client renders from it. Every field a client or a host acts on is here, so
/// that nothing is learned by running the tool that could have been known before.
///
/// A definition an author writes should pass [`check`](Self::check). A host runs it when it
/// registers a tool and refuses the tool otherwise.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    /// The durable identity, chosen by the author once. A pipeline step names its tool by this and
    /// by nothing else, so a tool may be renamed freely and must never be renumbered.
    pub id: ToolId,
    pub name: String,
    pub description: String,
    /// Where a catalogue files the tool. Presentation only: nothing is computed differently for it.
    pub group: Group,
    /// When the tool is called, which decides the trait it implements.
    pub point: Point,
    /// Everything the tool reads, and the closed list of it. A run that cannot supply one of these
    /// makes the step not computable, and the host decides that from this list without calling the
    /// tool.
    pub inputs: Vec<Input>,
    /// The pipeline settings the tool's figures depend on. A result states which ones it rested on,
    /// and changing a setting recomputes only the steps that list it; a tool that reads a setting it
    /// did not list would be left stale, which is why the [`Context`](crate::analysis::Context) of
    /// such a tool carries `NaN` in that setting's place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conventions: Vec<Convention>,
    /// The parameter object's JSON Schema, by the convention of
    /// [`Definition::parameter_schema`](crate::quant::algorithm::Definition::parameter_schema): a
    /// numeric entry carries `default`, `minimum` and `maximum`. `None` for a tool that takes no
    /// parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter_schema: Option<Value>,
    /// Every output the tool can return. It returns each of them on every call, as a value or as
    /// undefined with a reason.
    pub outputs: Vec<OutputDeclaration>,
    /// The one input the tool's scalar outputs are a function of, where there is one. See
    /// [`Resamplable`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resamplable: Option<Resamplable>,
}

/// The heading a catalogue lists a tool under.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// What the run did: returns, risk, drawdown, trades.
    Description,
    /// How far a figure can be trusted: intervals and tests on one run.
    Confidence,
    /// What survives the choice among many runs.
    Selection,
    /// A tool an author wrote, which a catalogue keeps apart from the ones that ship.
    Custom,
}

/// When a tool is called.
///
/// The point is declared rather than inferred from the trait because a host reads it before it
/// holds an instance: it decides where a pipeline lists the step, what the step may read, and
/// whether there is a value while a run is still in progress.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Point {
    /// Fed one bar at a time, with its outputs readable after any of them. See
    /// [`PerBar`](crate::analysis::PerBar).
    PerBar,
    /// Called once with the whole of a finished run. See [`AfterRun`](crate::analysis::AfterRun).
    AfterRun,
    /// Called once with the candidates one was chosen from. See [`AcrossRuns`](crate::analysis::AcrossRuns).
    AcrossRuns,
}

/// One thing a tool can read.
///
/// A closed vocabulary rather than a query, so that "can this run supply this tool" has an answer
/// without running anything. The derived series (`returns`, `log_returns`, `drawdown`) are in it
/// because the host computes each once per run and hands the same array to every tool that asks:
/// two tools of one pipeline cannot then disagree on what a return is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// Equity per bar of the run.
    Equity,
    /// Simple returns on the pipeline's return basis.
    Returns,
    /// Log returns on the same basis.
    LogReturns,
    /// Drawdown per bar, as a non-negative fraction of the running peak.
    Drawdown,
    /// The closed round trips.
    Trades,
    /// The executions, each valued in the run's primary quote asset. See
    /// [`Execution`](crate::analysis::Execution).
    Fills,
    /// The candles of the instruments the algorithm instance read. See
    /// [`PriceSeries`](crate::analysis::PriceSeries).
    Prices,
    /// Benchmark returns on the return basis.
    Benchmark,
    /// Risk-free returns on the return basis.
    RiskFree,
    /// The series the algorithm declared as indicators.
    Signal,
    /// What the account held and owed of each asset on each bar. See
    /// [`PositionSeries`](crate::analysis::PositionSeries).
    Positions,
    /// The candidates one was chosen from: how many there were, and the return series of each that
    /// finished. Only at [`Point::AcrossRuns`].
    Candidates,
}

impl Input {
    /// The name as the declaration spells it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Input::Equity => "equity",
            Input::Returns => "returns",
            Input::LogReturns => "log_returns",
            Input::Drawdown => "drawdown",
            Input::Trades => "trades",
            Input::Fills => "fills",
            Input::Prices => "prices",
            Input::Benchmark => "benchmark",
            Input::RiskFree => "risk_free",
            Input::Signal => "signal",
            Input::Positions => "positions",
            Input::Candidates => "candidates",
        }
    }
}

impl fmt::Display for Input {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A setting of the pipeline that a tool's figures depend on.
///
/// These are the choices a library of primitives leaves to each caller, and the reason two analyses
/// of one run disagree. They are set once on the pipeline and resolved by the host to plain numbers
/// and series; a tool never chooses one. The seed is absent on purpose: it is not a setting, every
/// tool is handed one, and it does not change for a run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Convention {
    /// The frequency of [`Input::Returns`], [`Input::LogReturns`], [`Input::Benchmark`] and
    /// [`Input::RiskFree`]. Not handed over as a value: the tool sees it as the length of those
    /// series.
    ReturnBasis,
    /// Periods per year on the return basis: [`Context::periods_per_year`](crate::analysis::Context::periods_per_year).
    Annualisation,
    /// The rate behind [`Input::RiskFree`].
    RiskFree,
    /// The choice behind [`Input::Benchmark`].
    Benchmark,
    /// The confidence level: [`Context::confidence`](crate::analysis::Context::confidence).
    Confidence,
}

/// The input a tool's scalar outputs are a function of.
///
/// By declaring one, a tool states that calling it on a resampled copy of that input is meaningful,
/// and the host may then report an interval for any of its scalars without the tool containing a
/// line of resampling. The statement is about scalars only: a series or a table of a resampled run
/// is not kept.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Resamplable {
    /// A function of the returns, of what the host rebuilds from them (the equity series on the
    /// run's starting equity, and its drawdown), and of the risk-free return and the benchmark
    /// return of each period. A tool that also reads anything else cannot declare this.
    ///
    /// The risk-free series is admitted because it is paired with the returns period by period: the
    /// host draws periods, and hands over the return and the risk-free return of each period drawn,
    /// so an excess return in a resampled copy is one that happened. Without it a Sharpe ratio,
    /// which is defined on excess returns, could never be given an interval.
    ///
    /// The benchmark is admitted for the same reason: its return is drawn with the return of the
    /// same period, so what a copy says of the two together (a beta, a difference of two ratios) is
    /// said of pairs that happened.
    Returns,
    /// A function of the round trips and of nothing else.
    Trades,
}

/// Why a definition is refused.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum DeclarationError {
    #[error("the tool has no name")]
    NoName,
    #[error("the tool declares no input")]
    NoInput,
    #[error("the tool declares no output")]
    NoOutput,
    #[error("the input `{0}` is declared twice")]
    DuplicateInput(Input),
    #[error("the convention `{0:?}` is declared twice")]
    DuplicateConvention(Convention),
    #[error("the input `candidates` is read only at the point `across_runs`")]
    CandidatesOutsideAcrossRuns,
    #[error("a tool at the point `across_runs` reads the input `candidates`")]
    AcrossRunsWithoutCandidates,
    #[error("`{0}` is not a name: lower-case letters, digits and underscores, starting with a letter")]
    BadName(String),
    #[error("the output `{0}` is declared twice")]
    DuplicateOutput(String),
    #[error("the output `{0}` has no label")]
    NoLabel(String),
    #[error("the output `{0}` declares `better`, which only a scalar or an interval has")]
    BetterOnUnranked(String),
    #[error("the output `{0}` declares `headline`, which only a scalar or an interval has")]
    HeadlineOnUnranked(String),
    #[error("the headline `{output}` names the companion `{companion}`, which is not another scalar or interval of the tool")]
    HeadlineCompanion { output: String, companion: String },
    #[error("the table `{0}` declares no column")]
    TableWithoutColumns(String),
    #[error("the output `{0}` declares columns and is not a table")]
    ColumnsOutsideTable(String),
    #[error("the table `{output}` declares the column `{column}` twice")]
    DuplicateColumn { output: String, column: String },
    #[error(
        "a tool resamplable by returns reads only returns, log returns, equity, drawdown, risk-free returns and the benchmark, and this one reads `{0}`"
    )]
    ResamplableReturnsReads(Input),
    #[error("a tool resamplable by trades reads only trades, and this one reads `{0}`")]
    ResamplableTradesReads(Input),
    #[error("the tool declares itself resamplable and has no scalar output to resample")]
    ResamplableWithoutScalar,
}

impl ToolDefinition {
    /// Whether the definition keeps the rules a host and a client rely on.
    ///
    /// Everything here is decidable from the document alone, which is the point: a tool that would
    /// fail on its first call for a reason its declaration already shows is refused when it is
    /// registered instead.
    pub fn check(&self) -> Result<(), DeclarationError> {
        if self.name.trim().is_empty() {
            return Err(DeclarationError::NoName);
        }
        if self.inputs.is_empty() {
            return Err(DeclarationError::NoInput);
        }
        if self.outputs.is_empty() {
            return Err(DeclarationError::NoOutput);
        }

        let mut inputs = HashSet::new();
        for input in &self.inputs {
            if !inputs.insert(*input) {
                return Err(DeclarationError::DuplicateInput(*input));
            }
        }
        let mut conventions = HashSet::new();
        for convention in &self.conventions {
            if !conventions.insert(*convention) {
                return Err(DeclarationError::DuplicateConvention(*convention));
            }
        }

        match (self.point, inputs.contains(&Input::Candidates)) {
            (Point::AcrossRuns, false) => return Err(DeclarationError::AcrossRunsWithoutCandidates),
            (Point::PerBar | Point::AfterRun, true) => return Err(DeclarationError::CandidatesOutsideAcrossRuns),
            _ => {}
        }

        let mut names = HashSet::new();
        for output in &self.outputs {
            if !is_name(&output.name) {
                return Err(DeclarationError::BadName(output.name.clone()));
            }
            if !names.insert(output.name.as_str()) {
                return Err(DeclarationError::DuplicateOutput(output.name.clone()));
            }
            if output.label.trim().is_empty() {
                return Err(DeclarationError::NoLabel(output.name.clone()));
            }
            if output.better.is_some() && !matches!(output.kind, OutputType::Scalar | OutputType::Interval) {
                return Err(DeclarationError::BetterOnUnranked(output.name.clone()));
            }
            if let Some(headline) = &output.headline {
                if !matches!(output.kind, OutputType::Scalar | OutputType::Interval) {
                    return Err(DeclarationError::HeadlineOnUnranked(output.name.clone()));
                }
                if let Some(companion) = &headline.companion {
                    let figure = self.outputs.iter().any(|other| {
                        other.name == *companion && other.name != output.name && matches!(other.kind, OutputType::Scalar | OutputType::Interval)
                    });
                    if !figure {
                        return Err(DeclarationError::HeadlineCompanion {
                            output: output.name.clone(),
                            companion: companion.clone(),
                        });
                    }
                }
            }
            match (output.kind, output.columns.is_empty()) {
                (OutputType::Table, true) => return Err(DeclarationError::TableWithoutColumns(output.name.clone())),
                (OutputType::Table, false) => {}
                (_, false) => return Err(DeclarationError::ColumnsOutsideTable(output.name.clone())),
                (_, true) => {}
            }
            let mut columns = HashSet::new();
            for column in &output.columns {
                if !is_name(&column.name) {
                    return Err(DeclarationError::BadName(column.name.clone()));
                }
                if !columns.insert(column.name.as_str()) {
                    return Err(DeclarationError::DuplicateColumn {
                        output: output.name.clone(),
                        column: column.name.clone(),
                    });
                }
            }
        }

        if let Some(resamplable) = self.resamplable {
            const FROM_RETURNS: [Input; 6] = [
                Input::Returns,
                Input::LogReturns,
                Input::Equity,
                Input::Drawdown,
                Input::RiskFree,
                Input::Benchmark,
            ];
            for input in &self.inputs {
                match resamplable {
                    Resamplable::Returns if !FROM_RETURNS.contains(input) => return Err(DeclarationError::ResamplableReturnsReads(*input)),
                    Resamplable::Trades if *input != Input::Trades => return Err(DeclarationError::ResamplableTradesReads(*input)),
                    _ => {}
                }
            }
            // A tool resamplable by trades has passed the loop only if `trades` is its one input;
            // one resamplable by returns has read at least one series derived from them. Both are
            // therefore settled by the loop and the `NoInput` rule above, and what is left is that
            // there is something to put an interval on.
            if !self.outputs.iter().any(|output| output.kind == OutputType::Scalar) {
                return Err(DeclarationError::ResamplableWithoutScalar);
            }
        }

        Ok(())
    }

    /// The declaration of the output `name`, if the tool has one.
    pub fn output(&self, name: &str) -> Option<&OutputDeclaration> {
        self.outputs.iter().find(|output| output.name == name)
    }

    /// Whether the tool declared this input.
    pub fn reads(&self, input: Input) -> bool {
        self.inputs.contains(&input)
    }

    /// Whether the tool declared this convention.
    pub fn depends_on(&self, convention: Convention) -> bool {
        self.conventions.contains(&convention)
    }
}

/// The form of an output or column name.
///
/// Narrow on purpose. A name is written into stored results, into the column names of the files
/// beside them and into the conditions a user sets (`win_rate.lower`), so it has to survive all
/// three unquoted; a dot in particular would be read as the bound of an interval.
fn is_name(name: &str) -> bool {
    let mut characters = name.chars();
    matches!(characters.next(), Some(first) if first.is_ascii_lowercase())
        && characters.all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_')
}

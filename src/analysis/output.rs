// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What a tool returns: the five output types, as they are declared and as they are filled.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::analysis::definition::ToolDefinition;
use crate::quant::Timestamp;

/// The most values a [`Distribution`] may carry.
///
/// A distribution is drawn as a histogram, and no histogram a person reads is improved by the
/// hundred-thousand-and-first value; without a bound, a tool over a long run would have the host
/// store a second copy of the run.
pub const MAX_SAMPLE: usize = 100_000;

/// One output of a tool, as its definition declares it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OutputDeclaration {
    /// The name the tool fills it under, and the name stored results and a user's conditions refer
    /// to. Lower-case letters, digits and underscores.
    pub name: String,
    /// What a person reads beside the value.
    pub label: String,
    /// Which of the five types it is.
    #[serde(rename = "type")]
    pub kind: OutputType,
    /// How a client formats it. For a table, the unit of each column is its own and this one is
    /// [`Unit::None`].
    #[serde(default)]
    pub unit: Unit,
    /// Which direction is the good one, for a scalar or an interval that has one. A client ranks and
    /// colours by it; an output with no good direction (a beta, a skewness) leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub better: Option<Better>,
    /// Set on the few figures of the tool a person should read first. A client shows them ahead of
    /// the rest, in the order of their ranks; a scalar or an interval alone may be one. Most outputs
    /// leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<Headline>,
    /// The columns of a table, in order. Empty for every other type.
    ///
    /// Declared, where the rows are not, because the declaration is complete: a client lays out the
    /// table's header, and a host names the stored columns, before the tool has run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ColumnDeclaration>,
}

/// The place of an output among the figures a person reads first.
///
/// The tool declares it, and not the client, for the reason the label and the unit are declared: a
/// client has no knowledge of any particular tool, and the author of a tool is the one who knows
/// which of its figures answers the question it was written for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    /// Where it stands among the headline figures of a pipeline's tools: the lowest first, and the
    /// order of declaration between equal ranks.
    pub rank: u32,
    /// Another scalar or interval of the same tool, by name, shown smaller beside this one: the
    /// figure that qualifies it (a compound rate beside a total return).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<String>,
}

/// The five types an output can have.
///
/// Five and no more, because a client has one renderer for each and none for any particular tool.
/// A result that fits none of them is a table.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OutputType {
    /// One number.
    Scalar,
    /// An estimate with a lower and an upper bound.
    Interval,
    /// One number per bar of the run.
    Series,
    /// Named, typed columns and any number of rows.
    Table,
    /// A sample of numbers, which a client bins.
    Distribution,
}

impl fmt::Display for OutputType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            OutputType::Scalar => "scalar",
            OutputType::Interval => "interval",
            OutputType::Series => "series",
            OutputType::Table => "table",
            OutputType::Distribution => "distribution",
        })
    }
}

/// What a number measures, from a closed list, so that a client formats it without guessing.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// A dimensionless ratio, shown as it is: a Sharpe ratio, a profit factor.
    Ratio,
    /// A part of a whole, shown as a percentage: `0.413` is 41.3 %. A return, a drawdown.
    Fraction,
    /// A probability in `[0, 1]`.
    Probability,
    /// An amount in the run's primary quote asset.
    Currency,
    /// A number of bars of the run.
    Bars,
    /// A length of time, in seconds.
    Duration,
    /// A whole number of things.
    Count,
    /// A number with no unit, or a column that is not a number.
    #[default]
    None,
}

/// Which direction of a figure is the good one.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Better {
    Higher,
    Lower,
}

/// One column of a table, as the definition declares it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ColumnDeclaration {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: ColumnType,
    #[serde(default)]
    pub unit: Unit,
}

/// What the cells of a column hold.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    Number,
    Text,
    Time,
}

impl fmt::Display for ColumnType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ColumnType::Number => "number",
            ColumnType::Text => "text",
            ColumnType::Time => "time",
        })
    }
}

/// An estimate with its range, where the tool has a closed form for one.
///
/// The level and the method travel with the numbers because an interval without them cannot be
/// compared with another: a 90 % interval is narrower than a 95 % one of the same data, and a Wald
/// interval differs from a Wilson one. The estimate is not required to lie inside the bounds; some
/// honest intervals do not contain theirs.
#[derive(Clone, Debug, PartialEq)]
pub struct IntervalEstimate {
    pub estimate: f64,
    pub lower: f64,
    pub upper: f64,
    /// The confidence level as a fraction, normally [`Context::confidence`](crate::analysis::Context::confidence).
    pub level: f64,
    /// The name of the method, in lower case: `wilson`, `mertens`.
    pub method: String,
}

/// The cells of one column of a returned table.
#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    /// Numbers. A cell with no value is `NaN`: the recovery time of a drawdown that never recovered.
    Numbers(Vec<f64>),
    Text(Vec<String>),
    Times(Vec<Timestamp>),
}

impl Column {
    /// The number of cells.
    pub fn len(&self) -> usize {
        match self {
            Column::Numbers(cells) => cells.len(),
            Column::Text(cells) => cells.len(),
            Column::Times(cells) => cells.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The declared type this column fills.
    pub fn kind(&self) -> ColumnType {
        match self {
            Column::Numbers(_) => ColumnType::Number,
            Column::Text(_) => ColumnType::Text,
            Column::Times(_) => ColumnType::Time,
        }
    }
}

/// A returned table: the declared columns, each with one cell per row.
///
/// Held by column because that is how it is stored and how every consumer reads it. A table may
/// have no rows; that is a result (no drawdown episode), not an undefined output.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    columns: Vec<(String, Column)>,
}

impl Table {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a column of numbers under a declared name.
    pub fn numbers(mut self, name: impl Into<String>, cells: Vec<f64>) -> Self {
        self.columns.push((name.into(), Column::Numbers(cells)));
        self
    }

    /// Adds a column of text under a declared name.
    pub fn text(mut self, name: impl Into<String>, cells: Vec<String>) -> Self {
        self.columns.push((name.into(), Column::Text(cells)));
        self
    }

    /// Adds a column of timestamps under a declared name.
    pub fn times(mut self, name: impl Into<String>, cells: Vec<Timestamp>) -> Self {
        self.columns.push((name.into(), Column::Times(cells)));
        self
    }

    /// The columns in the order they were added.
    pub fn columns(&self) -> &[(String, Column)] {
        &self.columns
    }

    /// The number of rows, taken from the first column.
    pub fn rows(&self) -> usize {
        self.columns.first().map_or(0, |(_, column)| column.len())
    }
}

/// A value a client draws on a distribution: the observed figure among its resampled ones, a mean.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub label: String,
    pub value: f64,
}

/// A returned distribution: the sample itself, in any order.
///
/// The sample and not a histogram, because the bin width is a choice about presentation and the
/// tool is the wrong place to make it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Distribution {
    pub sample: Vec<f64>,
    pub marks: Vec<Mark>,
}

impl Distribution {
    pub fn new(sample: Vec<f64>) -> Self {
        Self { sample, marks: Vec::new() }
    }

    /// Adds a marked value.
    pub fn mark(mut self, label: impl Into<String>, value: f64) -> Self {
        self.marks.push(Mark { label: label.into(), value });
        self
    }
}

/// One returned output.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Scalar(f64),
    Interval(IntervalEstimate),
    Series(Vec<f64>),
    Table(Table),
    Distribution(Distribution),
    /// The output could not be computed on this run, and why. Fills an output of any type.
    Undefined(String),
}

impl Value {
    /// The type this value fills, or `None` for an undefined one, which fills any.
    pub fn kind(&self) -> Option<OutputType> {
        match self {
            Value::Scalar(_) => Some(OutputType::Scalar),
            Value::Interval(_) => Some(OutputType::Interval),
            Value::Series(_) => Some(OutputType::Series),
            Value::Table(_) => Some(OutputType::Table),
            Value::Distribution(_) => Some(OutputType::Distribution),
            Value::Undefined(_) => None,
        }
    }
}

/// What a tool returns: its declared outputs, each filled by name.
///
/// Filled by name rather than returned as a struct so that one type serves every tool and the host
/// needs no code per tool. The price is that a misspelt name is not a compile error; it is caught by
/// [`conform`](Self::conform), which the host runs on what every call returns, so a tool that
/// breaks its own declaration fails on its first call and not on some later run.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Outputs {
    entries: Vec<(String, Value)>,
}

impl Outputs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fills a scalar. The number must be finite: one that is not is the tool's cue to call
    /// [`undefined`](Self::undefined) with the reason instead.
    pub fn scalar(&mut self, name: impl Into<String>, value: f64) {
        self.entries.push((name.into(), Value::Scalar(value)));
    }

    /// Fills an interval.
    pub fn interval(&mut self, name: impl Into<String>, interval: IntervalEstimate) {
        self.entries.push((name.into(), Value::Interval(interval)));
    }

    /// Fills a series: exactly one value per bar of the run, with `NaN` where there is none yet, as
    /// with an indicator's warm-up.
    pub fn series(&mut self, name: impl Into<String>, values: Vec<f64>) {
        self.entries.push((name.into(), Value::Series(values)));
    }

    /// Fills a table.
    pub fn table(&mut self, name: impl Into<String>, table: Table) {
        self.entries.push((name.into(), Value::Table(table)));
    }

    /// Fills a distribution.
    pub fn distribution(&mut self, name: impl Into<String>, distribution: Distribution) {
        self.entries.push((name.into(), Value::Distribution(distribution)));
    }

    /// Reports an output of any type as not computable on this run, with the reason a person will
    /// read: `no losing round trip`.
    pub fn undefined(&mut self, name: impl Into<String>, reason: impl Into<String>) {
        self.entries.push((name.into(), Value::Undefined(reason.into())));
    }

    /// The value filled under `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.entries.iter().find(|(entry, _)| entry == name).map(|(_, value)| value)
    }

    /// The scalar filled under `name`, if that is what was filled.
    pub fn scalar_value(&self, name: &str) -> Option<f64> {
        match self.get(name) {
            Some(Value::Scalar(value)) => Some(*value),
            _ => None,
        }
    }

    /// Every entry, in the order it was filled.
    pub fn entries(&self) -> &[(String, Value)] {
        &self.entries
    }

    /// Gives up the entries, for a host that stores them.
    pub fn into_entries(self) -> Vec<(String, Value)> {
        self.entries
    }

    /// Whether these outputs are what `definition` declares, for a run of `bars` bars.
    ///
    /// The rules, each of which a stored result and a client rely on:
    ///
    /// * every declared output is filled exactly once, and nothing else is;
    /// * a value has its declared type, or is undefined with a reason that is not empty;
    /// * a scalar is finite, and so are the three numbers of an interval, whose bounds are in order and whose level lies strictly between 0 and 1;
    /// * a series has `bars` values;
    /// * a table has its declared columns, in the declared order and of the declared types, all of one length;
    /// * a distribution has at most [`MAX_SAMPLE`] values, all finite, and finite marks.
    ///
    /// The first breach found is returned. A host treats one as a failure of the step, not as a
    /// result: the tool is wrong, not the run.
    pub fn conform(&self, definition: &ToolDefinition, bars: usize) -> Result<(), ContractViolation> {
        let mut filled = HashSet::new();
        for (name, value) in &self.entries {
            let Some(declared) = definition.output(name) else {
                return Err(ContractViolation::Undeclared(name.clone()));
            };
            if !filled.insert(name.as_str()) {
                return Err(ContractViolation::FilledTwice(name.clone()));
            }
            if let Some(returned) = value.kind()
                && returned != declared.kind
            {
                return Err(ContractViolation::WrongType {
                    name: name.clone(),
                    declared: declared.kind,
                    returned,
                });
            }
            match value {
                Value::Undefined(reason) if reason.trim().is_empty() => return Err(ContractViolation::NoReason(name.clone())),
                Value::Undefined(_) => {}
                Value::Scalar(number) if !number.is_finite() => return Err(ContractViolation::NotFinite(name.clone())),
                Value::Scalar(_) => {}
                Value::Interval(interval) => {
                    if ![interval.estimate, interval.lower, interval.upper]
                        .iter()
                        .all(|number| number.is_finite())
                    {
                        return Err(ContractViolation::NotFinite(name.clone()));
                    }
                    if interval.lower > interval.upper {
                        return Err(ContractViolation::BoundsOutOfOrder(name.clone()));
                    }
                    if !(interval.level > 0.0 && interval.level < 1.0) {
                        return Err(ContractViolation::LevelOutOfRange(name.clone()));
                    }
                }
                Value::Series(values) if values.len() != bars => {
                    return Err(ContractViolation::SeriesLength {
                        name: name.clone(),
                        bars,
                        returned: values.len(),
                    });
                }
                Value::Series(_) => {}
                Value::Table(table) => {
                    let declared_names: Vec<&str> = declared.columns.iter().map(|column| column.name.as_str()).collect();
                    let returned_names: Vec<&str> = table.columns.iter().map(|(column, _)| column.as_str()).collect();
                    if declared_names != returned_names {
                        return Err(ContractViolation::TableColumns(name.clone()));
                    }
                    for (declaration, (column, cells)) in declared.columns.iter().zip(&table.columns) {
                        if cells.kind() != declaration.kind {
                            return Err(ContractViolation::ColumnType {
                                name: name.clone(),
                                column: column.clone(),
                                declared: declaration.kind,
                                returned: cells.kind(),
                            });
                        }
                        if cells.len() != table.rows() {
                            return Err(ContractViolation::RaggedTable(name.clone()));
                        }
                    }
                }
                Value::Distribution(distribution) => {
                    if distribution.sample.len() > MAX_SAMPLE {
                        return Err(ContractViolation::SampleTooLarge {
                            name: name.clone(),
                            returned: distribution.sample.len(),
                        });
                    }
                    let marks = distribution.marks.iter().map(|mark| mark.value);
                    if !distribution.sample.iter().copied().chain(marks).all(f64::is_finite) {
                        return Err(ContractViolation::NotFinite(name.clone()));
                    }
                }
            }
        }
        match definition.outputs.iter().find(|declared| !filled.contains(declared.name.as_str())) {
            Some(missing) => Err(ContractViolation::NotFilled(missing.name.clone())),
            None => Ok(()),
        }
    }
}

/// How a tool's outputs depart from its declaration.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum ContractViolation {
    #[error("the output `{0}` is not declared")]
    Undeclared(String),
    #[error("the output `{0}` is filled twice")]
    FilledTwice(String),
    #[error("the declared output `{0}` is not filled")]
    NotFilled(String),
    #[error("the output `{name}` is declared as {declared} and filled as {returned}")]
    WrongType {
        name: String,
        declared: OutputType,
        returned: OutputType,
    },
    #[error("the output `{0}` is undefined without a reason")]
    NoReason(String),
    #[error("the output `{0}` holds a number that is not finite")]
    NotFinite(String),
    #[error("the interval `{0}` has its lower bound above its upper bound")]
    BoundsOutOfOrder(String),
    #[error("the interval `{0}` has a level outside (0, 1)")]
    LevelOutOfRange(String),
    #[error("the series `{name}` has {returned} values for a run of {bars} bars")]
    SeriesLength { name: String, bars: usize, returned: usize },
    #[error("the table `{0}` does not have its declared columns in their declared order")]
    TableColumns(String),
    #[error("the column `{column}` of the table `{name}` is declared as {declared} and filled as {returned}")]
    ColumnType {
        name: String,
        column: String,
        declared: ColumnType,
        returned: ColumnType,
    },
    #[error("the columns of the table `{0}` differ in length")]
    RaggedTable(String),
    #[error("the distribution `{name}` has {returned} values, above the bound of {MAX_SAMPLE}")]
    SampleTooLarge { name: String, returned: usize },
}

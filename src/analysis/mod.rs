// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The analysis tool contract: what a tool declares, what it is handed, and what it returns.
//!
//! A tool is a small computation over a finished run: a set of performance figures, a drawdown
//! table, the statistics of the round trips. A user combines tools into a pipeline, and the host
//! runs the pipeline over a stored run and keeps what comes back. This module is the whole of what
//! the two sides agree on. It holds no tool and no mathematics; the tools that ship with the product
//! live in the host and are written against these types exactly as an author's tool is.
//!
//! # The shape of a tool
//!
//! * A [`ToolDefinition`] says, before anything runs, what the tool reads ([`Input`]), which pipeline settings it depends on ([`Convention`]), what
//!   it takes as parameters, and every output it can return with its type ([`OutputDeclaration`]).
//! * One trait carries the computation, chosen by the tool's [`Point`]: [`AfterRun`], [`PerBar`] or [`AcrossRuns`].
//! * The tool is handed [`Inputs`] and a [`Context`] and fills an [`Outputs`] by name.
//!
//! # Three rules of the declaration
//!
//! **It is complete.** A tool is handed nothing it did not declare and may return nothing it did not
//! declare. That is what lets a host say whether a run can supply a tool without calling it, and
//! what lets a client render a result with no code from the author: there are five output types
//! ([`OutputType`]) and one renderer for each.
//!
//! **It is static.** It does not depend on the parameters. A tool whose outputs would change with a
//! parameter declares all of them and returns the ones that do not apply as undefined, with a
//! reason.
//!
//! **Output names are part of the contract.** Stored results and the conditions a user sets on them
//! refer to an output by its name, so renaming one is publishing a new output.
//!
//! # A value that cannot be computed is said to be so
//!
//! A profit factor with no losing trade, a Sharpe ratio over a flat equity curve: such an output is
//! [`undefined`](Outputs::undefined) with a reason. It is never zero, because zero is a plausible
//! value of nearly every figure and a reader cannot tell it from a real one, and never `NaN` in a
//! scalar, because a `NaN` says nothing about why. The tool still succeeds and its other outputs
//! stand. [`Refusal`] is for the different case in which the tool cannot work at all.
//!
//! # No tool reads another tool
//!
//! Returns, log returns and drawdown are inputs the host derives once per run and hands to every
//! tool that declares them. They are not the output of a tool. The consequence is that the steps of
//! a pipeline are independent: there is no order to set, no cycle to refuse and no step that fails
//! because another did.
//!
//! # Uncertainty belongs to the host
//!
//! A tool gives point estimates. A tool that declares itself [`Resamplable`] states that its scalar
//! outputs are a function of one input, and the host may then call it again on resampled copies of
//! that input and report an interval for any of its scalars. For returns, the copy carries what the
//! host rebuilds from them and the risk-free return and the benchmark return of each period drawn. A tool returns an
//! [`IntervalEstimate`] of its own only where a closed form exists. This is why
//! [`AfterRun::compute`] takes `&self` and must keep nothing between calls.
//!
//! # Determinism is half the author's
//!
//! The outputs must be a function of the inputs and the context and of nothing else: no clock, no
//! file, no unseeded generator. A tool that draws takes its stream from
//! [`Context::generator`]. As with an algorithm, nothing at this boundary can enforce it.
//!
//! # What is not here
//!
//! Of the input vocabulary, `signal` can be declared and is not yet handed over, so a host reports
//! a tool that declares it as not computable.
//!
//! # A tool in a plugin
//!
//! The tools that ship with the product are compiled into the host. An author's tool is published
//! by a plugin library with [`export_plugin!`](crate::export_plugin), listed in
//! [`Manifest::tools`](crate::abi::Manifest::tools), and called across the library boundary as
//! [`abi::tool`](crate::abi::tool) describes. Nothing in a tool's code differs between the two.

pub mod context;
pub mod definition;
pub mod input;
pub mod output;
pub mod tool;

pub use context::{Context, Refusal, RunFacts};
pub use definition::{Convention, DeclarationError, Group, Input, Point, Resamplable, ToolDefinition, ToolId};
pub use input::{Bar, Candidates, Execution, Inputs, Position, PositionSeries, PriceSeries, Trade};
pub use output::{
    Better, Column, ColumnDeclaration, ColumnType, ContractViolation, Distribution, Headline, IntervalEstimate, MAX_SAMPLE, Mark, OutputDeclaration,
    OutputType, Outputs, Table, Unit, Value,
};
pub use tool::{AcrossRuns, AfterRun, PerBar};

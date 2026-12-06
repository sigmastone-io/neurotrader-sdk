// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The computation itself: one trait per point, of which a tool implements exactly the one its
//! definition names.
//!
//! Three traits rather than one with three optional methods, because a tool is one of the three and
//! a trait that let it be none, or two, would put into every host the question of what that means.

use crate::analysis::context::{Context, Refusal};
use crate::analysis::input::{Bar, Candidates, Inputs};
use crate::analysis::output::Outputs;

/// A tool called once with the whole of a finished run.
///
/// `compute` takes `&self` and must keep nothing between calls. The host may call it many times on
/// different inputs for one result, which is what resampling is, and in any order; a tool that
/// remembered its last call would return figures that depended on that order.
///
/// Every declared output is filled on every call, as a value or as
/// [`undefined`](Outputs::undefined). `Err` is for a tool that cannot work at all on these
/// parameters and this run; see [`Refusal`].
pub trait AfterRun: Send {
    fn compute(&self, inputs: &Inputs<'_>, context: &Context<'_>) -> Result<Outputs, Refusal>;
}

/// A tool fed one bar at a time, whose outputs can be read after any of them.
///
/// The order of calls is `begin` once, then `step` for each bar in time order, with `read` at any
/// point in between and after. The host runs such a tool by replaying a stored run, and the same
/// tool attached to a run in progress would see the same calls, so nothing here may depend on which
/// of the two is happening.
///
/// A scalar read before the tool has seen enough bars is undefined with a reason, and a series is
/// always as long as the whole run, with `NaN` for the bars not yet seen.
pub trait PerBar: Send {
    /// Sets the state for a run, or declines it. Called before the first bar, and again before
    /// every later replay, so it must leave nothing of an earlier run behind.
    fn begin(&mut self, context: &Context<'_>) -> Result<(), Refusal>;

    /// Takes one bar. It cannot fail: whatever it could object to was known at `begin`, and a bar
    /// it cannot use leaves an output undefined at `read`.
    fn step(&mut self, bar: &Bar<'_>);

    /// The outputs as of the bars seen so far. It does not change the state, so reading twice gives
    /// the same answer and reading does not disturb the bars that follow.
    fn read(&self) -> Outputs;
}

/// A tool called once with the candidates one was chosen from.
///
/// The same rules as [`AfterRun`]: no state between calls, and every declared output filled.
pub trait AcrossRuns: Send {
    fn compute(&self, candidates: &Candidates<'_>, context: &Context<'_>) -> Result<Outputs, Refusal>;
}

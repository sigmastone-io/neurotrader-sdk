// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Which method a call is asking for.

/// The methods `nt_instance_call` dispatches over.
///
/// A tag rather than one export per method, for two reasons: a later method costs no new symbol and
/// therefore no ABI break for a plugin that does not implement it (the answer is
/// [`Status::UnknownMethod`](super::Status::UnknownMethod)), and the tag is the same tag a message
/// would carry over a socket the day an out-of-process algorithm exists.
///
/// These are exactly the methods an algorithm *implements*.
/// [`initialize`](crate::quant::algorithm::Adapter::initialize) and
/// [`run`](crate::quant::algorithm::Adapter::run) are absent because they are provided and stay on
/// the plugin's side of the wall — what they do is build the declared indicators and feed them the
/// candle, which is plumbing the plugin already owns. `definition` is absent because the manifest
/// carries it.
///
/// Values are frozen. Renaming a variant is free; renumbering one is an ABI break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Method {
    /// In: the tickers, as JSON. Out: nothing, or a refusal message.
    Validate = 1,

    /// In: the tickers, as JSON. Out: the ordered series names this instance will emit, as a JSON
    /// array of strings.
    ///
    /// The reply is what makes the one positional array of `Step` safe. Indicator values arrive as a
    /// bare `f64` array in declaration order, and a host that merely assumed that order would record
    /// one series under another's name and never fail; instead it compares this list against the one
    /// it derives from the declaration itself, once, before the first candle.
    ///
    /// For an algorithm with [`host_indicators`](crate::quant::algorithm::Definition::host_indicators) set, in: a
    /// [`SetupRequest`](super::SetupRequest), as JSON. Out: nothing, since the host wrote the list.
    Setup = 2,

    /// In: [`StepRequestHeader`](super::StepRequestHeader) and its arrays. Out:
    /// [`StepReplyHeader`](super::StepReplyHeader) and its arrays. The only method that does not
    /// speak JSON, and the only one that runs more than a handful of times.
    Step = 3,

    /// In: nothing. Out: the instance's parameters as JSON, or an empty payload for an algorithm
    /// that has none.
    Parameters = 4,

    /// In: nothing. Out: the instance's indicator declaration as a JSON document, or an empty
    /// payload for an algorithm that declares none.
    Indicators = 5,

    /// In: nothing. Out: the `{algorithm, indicators}` envelope as JSON, or an empty payload.
    ///
    /// The whole envelope, not the algorithm's half: a plugin's indicators live on the plugin's
    /// side, so the plugin is what fills the second half in. See
    /// [`Adapter::capture`](crate::quant::algorithm::Adapter::capture).
    ///
    /// For an algorithm with [`host_indicators`](crate::quant::algorithm::Definition::host_indicators) set, the algorithm's own state with
    /// no envelope around it: the indicators are on the host's side, so the host writes the envelope.
    StoreState = 6,

    /// In: what `StoreState` produced. Out: nothing, or a refusal message.
    RestoreState = 7,
    /// In: a [`FillsHeader`](super::FillsHeader) and its [`NtFill`](super::NtFill) array. Out:
    /// nothing. The second method that speaks records rather than JSON, for the same reason `Step`
    /// does: it is per candle. Sent only on a step that has fills to report, before that step.
    ///
    /// Added after version 2 with no bump: a plugin built before it answers
    /// [`Status::UnknownMethod`](super::Status::UnknownMethod), which the host takes as "not
    /// interested" and stops sending. Such a plugin is limited, not misread.
    Fills = 8,

    /// In: a tool [frame](super::tool) of the context and the inputs. Out: a frame of the outputs,
    /// or a refusal message. Sent to an instance of a tool at the point `after_run` or
    /// `across_runs`, which is what decides which inputs the frame holds.
    ///
    /// The four tool methods arrived after version 2 with no bump, for the reason `Fills` did: a
    /// library built before them publishes no tool, so no host has an instance to send them to.
    ToolCompute = 9,

    /// In: a tool frame of the context alone. Out: nothing, or a refusal message. Sent to an
    /// instance of a tool at the point `per_bar` before the first bar of every replay.
    ToolBegin = 10,

    /// In: a [`BarBatch`](super::tool::BarBatch), one bar after another. Out: nothing.
    ToolStep = 11,

    /// In: nothing. Out: a frame of the outputs as of the bars sent so far.
    ToolRead = 12,
}

impl Method {
    /// The tag as it crosses the waist.
    pub const fn as_raw(self) -> u32 {
        self as u32
    }

    /// Reads a tag back, or `None` for one this build has no name for — which is
    /// [`Status::UnknownMethod`](super::Status::UnknownMethod) and not a fault.
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            1 => Some(Method::Validate),
            2 => Some(Method::Setup),
            3 => Some(Method::Step),
            4 => Some(Method::Parameters),
            5 => Some(Method::Indicators),
            6 => Some(Method::StoreState),
            7 => Some(Method::RestoreState),
            8 => Some(Method::Fills),
            9 => Some(Method::ToolCompute),
            10 => Some(Method::ToolBegin),
            11 => Some(Method::ToolStep),
            12 => Some(Method::ToolRead),
            _ => None,
        }
    }
}

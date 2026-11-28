// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What an export returns.

/// The result of a call across the waist.
///
/// `Ok` is zero and every failure is negative, so a host may test the sign before it looks any
/// closer, and an unrecognized negative value is still recognizably a failure. A plugin built
/// against a later SDK may therefore return a code this host has no name for without the host
/// mistaking it for success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    /// The call succeeded. For a call that produces a payload, the length written is reported
    /// through the out-length pointer.
    Ok = 0,

    /// The output buffer was too small. Nothing was written; the length *needed* was reported
    /// through the out-length pointer. The host grows the buffer and calls again.
    BufferTooSmall = -1,

    /// The method tag is not one this plugin knows. Not a fault: a host built against a later SDK
    /// may ask for something this plugin was never compiled to answer.
    UnknownMethod = -2,

    /// `nt_instance_new` was given an `AlgorithmId` this library does not publish.
    UnknownAlgorithm = -3,

    /// The handle is not one this library issued, or has already been freed.
    InvalidHandle = -4,

    /// The input buffer could not be read as the payload the method expects — malformed JSON, a
    /// record array whose length disagrees with its header, a null pointer.
    InvalidInput = -5,

    /// The algorithm refused: invalid parameters, a configuration it cannot trade, a saved state it
    /// cannot read. A message is written to the output buffer as UTF-8, and is the algorithm's own
    /// explanation rather than a code.
    Refused = -6,

    /// The algorithm panicked and the unwind was caught at the boundary. The instance must be
    /// considered unusable: what its author's invariants were mid-panic is not knowable from here.
    Panicked = -7,

    /// The boundary itself failed — a payload that could not be serialized, an allocation that did
    /// not succeed. Distinct from [`Refused`](Self::Refused) because the fault is the plugin
    /// machinery's rather than the strategy's.
    Internal = -8,
}

impl Status {
    /// The code as it crosses the waist.
    pub const fn as_raw(self) -> i32 {
        self as i32
    }

    /// Reads a code back, or `None` for one this build has no name for.
    ///
    /// A `None` from a negative value is still a failure and must be treated as one; only zero is
    /// success.
    pub const fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            0 => Some(Status::Ok),
            -1 => Some(Status::BufferTooSmall),
            -2 => Some(Status::UnknownMethod),
            -3 => Some(Status::UnknownAlgorithm),
            -4 => Some(Status::InvalidHandle),
            -5 => Some(Status::InvalidInput),
            -6 => Some(Status::Refused),
            -7 => Some(Status::Panicked),
            -8 => Some(Status::Internal),
            _ => None,
        }
    }
}

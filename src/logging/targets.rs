// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The logging target vocabulary available to an algorithm.
//!
//! Targets name semantic components, not modules. The engine defines one per subsystem and builds
//! its `EnvFilter` from that list; a target it does not know about is filtered out entirely, which
//! is why an algorithm has exactly one to use rather than a name of its own choosing.
//!
//! ```ignore
//! tracing::debug!(target: targets::ALGORITHM, "{}: crossed above, buying.", ticker_id);
//! ```
//!
//! Note the colon in `target:`. Written `target =` it compiles, and quietly becomes an ordinary
//! event field while the event itself is filed under the module path.

/// Trading algorithms. Every log call from an algorithm passes this as its `target:`.
pub const ALGORITHM: &str = "ALGORITHM";

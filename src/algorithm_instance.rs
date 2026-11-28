// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The identity of one configured algorithm inside a run.
//!
//! A runner may hold several instances of the same algorithm — the same strategy with two sets of
//! parameters, compared side by side — so the *instance* is what a decision, an order and a broker
//! account are attributed to, not the algorithm type.
//!
//! An algorithm never mints one and never needs to know its own: it leaves
//! [`Action::initiator`](crate::trading::Action) at its default and the host stamps the real value
//! on every action the instance returns.

mod id {
    use id_type::id_type;
    id_type!(AlgorithmInstanceId);
}
pub use id::AlgorithmInstanceId;

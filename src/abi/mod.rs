// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The plugin boundary: the layouts and tags both sides of the waist agree on.
//!
//! A plugin is a native dynamic library and the engine is a separate binary, so nothing they
//! exchange may depend on Rust's unstable ABI. What they exchange instead is defined here, and this
//! module is deliberately the only place either side may look it up — a host that hand-rolled a
//! layout would be defining a second, silently divergent contract.
//!
//! # Two representations, split by cadence
//!
//! [`Method::Step`] runs once per candle per instance, which in a backtest is millions of times, and
//! everything it carries is a number. It crosses as the fixed [`record`] layouts with no
//! serialization at all.
//!
//! Every other method runs once per run or once per instance, and carries something a fixed layout
//! cannot describe — an author's parameter object, a saved state whose shape is the algorithm's own
//! business, a ticker's symbol. Those cross as JSON, which is already what they are in this crate's
//! types.
//!
//! # Nothing is allocated across the waist
//!
//! Every call writes into a buffer the host supplies. A call that will not fit writes nothing,
//! reports the length it needs, and returns [`Status::BufferTooSmall`]; the host grows the buffer and
//! asks again. There is therefore no plugin allocation for the host to release and no way for the
//! two allocators to meet.
//!
//! # Arrays are keyed or ordered, never neither
//!
//! Each record in an array carries the UUID it belongs to, *and* the order of every array is part of
//! the contract — see [`record`] for which array is sorted and which keeps the order it was built
//! in. A host must never hand across the iteration order of a `HashMap`: a plugin that merely sums
//! in array order would then produce different results run to run, since floating point addition is
//! not associative, and the run would stop being reproducible with nothing in the strategy being
//! wrong.
//!
//! # Analysis tools
//!
//! A library may publish analysis tools beside its algorithms, or instead of them. They share the
//! symbols, the handle and the buffer protocol, and have four method tags and a payload of their
//! own, described in [`tool`].
//!
//! The design and its reasoning are `doc/10. algorithm-plugins.md` in the engine repository.

pub mod export;
pub mod frame;
pub mod log_sink;
pub mod manifest;
pub mod method;
pub mod plugin;
pub mod record;
pub mod setup;
pub mod status;
pub mod tool;

pub use frame::{FillsHeader, StepReplyHeader, StepRequestHeader};
pub use manifest::Manifest;
pub use method::Method;
pub use record::{AbiError, MAX_LEVERAGE_LEVELS, NtAccount, NtAction, NtCandle, NtFill, NtHolding, NtLiability, NtOrderView};
pub use setup::SetupRequest;
pub use status::Status;

/// The version of the waist itself: the symbol set, the method tags, and the record layouts.
///
/// The host reads this through `nt_abi_version` before it trusts anything else in the library, and
/// refuses a mismatch outright. It is bumped whenever a record grows a field that its `reserved`
/// tail cannot absorb, whenever a method's payload changes shape, whenever a symbol is added or
/// removed, and whenever a *guarantee* a plugin was compiled to assume is weakened — that is,
/// whenever a plugin built against an older SDK would be misread or misbehave rather than merely
/// be limited.
///
/// Version 2 changed no layout: it weakened the `Step` contract. The candle array used to carry one
/// entry per ticker the instance reads; it now carries the candles that closed at this boundary,
/// which may be fewer, or none (see `Adapter::step`). A version-1 plugin indexing by an assumed
/// ticker would misread exactly the runs the change exists for, which is what makes this a bump
/// rather than a note.
///
/// Margin arrived after version 2 with no bump, additively: [`NtOrderView`] and [`NtAction`] carry
/// the order's leverage in a word their `reserved` tails already held (a zero there reads as the
/// spot level), and the `Step` request grew an [`NtAccount`] record and an [`NtLiability`] array
/// **after** the arrays a version-2 plugin reads, with the liability count in the header word that
/// was padding. A plugin built before margin therefore decodes the request it always did, ignores
/// the tail it does not know about, and places spot orders — limited, not misread — while one built
/// after it reads a request from an older host as a spot account with no record behind it.
///
/// Stock accounts arrived after margin, also with no bump. [`NtAccount`]'s padding byte became the
/// flag that the account's cash is split by settlement, and its two `reserved` words the settled and
/// unsettled figures, so an older host's zeros read as cash that settles at once. The `Day`
/// time-in-force took the next free tag: a plugin built before it never places a `Day` order, and
/// a plugin is only shown its own orders, so it never meets the tag either.
///
/// Indicators computed by the host arrived the same way. An algorithm asks for them in its `Definition`, and only one that does is sent the
/// other payload of `Setup` and the values behind the liabilities of a `Step`.
pub const ABI_VERSION: u32 = 2;

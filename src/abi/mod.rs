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
//! serialization at all. An amount in them is exact ([`NtDecimal`]), and a statistic is an `f64`.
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
pub use record::{AbiError, MAX_LEVERAGE_LEVELS, NtAccount, NtAction, NtCandle, NtDecimal, NtFill, NtHolding, NtLiability, NtOrderView};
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
/// Version 3 changed every record: an amount crosses as an exact [`NtDecimal`] where it was an `f64`,
/// and a candle carries each price in both forms. A plugin built against version 2 would read the
/// first sixteen bytes of a balance as two numbers, so nothing of it is kept: the account record is
/// always in a `Step` request, `Setup` always carries the object that holds the tickers, the rules of
/// their instruments and the series, and a host refuses a library of another version. What version 2
/// had gained without a bump is simply part of this one: leverage on an order, the account record
/// and the liabilities, cash split by settlement, the `Day` time in force, the fills of
/// [`Method::Fills`], and the indicators a host computes.
pub const ABI_VERSION: u32 = 3;

/// The release of the SDK that this build is, such as `0.1.0-beta.6`.
///
/// A release of the SDK has the version of the release of Neurotrader that it is made for, and a
/// further release of the SDK for the same Neurotrader adds one more number (`0.1.0-beta.6.1`). A
/// library states it in its [manifest](Manifest::sdk_version), and a host reads it after
/// [`ABI_VERSION`]: a library made for another release of Neurotrader is refused. The two versions
/// answer different questions. [`ABI_VERSION`] says that the two sides can read each other's
/// records. This one says that they were made from the same contract, with the same indicators,
/// which no layout shows.
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The vocabulary an algorithm and a broker trade in: plain data types with no behavior of their
//! own.
//!
//! What is here is the half an algorithm touches — what it is told ([`Holding`], [`Order`],
//! [`Fill`], [`AccountView`]) and what it asks for ([`Action`]). The engine's own types — positions, balances,
//! broker state, the execution journal and the timelines a run writes — are not part of the plugin
//! contract and stay in the engine.

pub mod account;
pub mod action;
pub mod fill;
pub mod holding;
pub mod order;
pub mod order_side;
pub mod order_status;
pub mod order_type;
pub mod rules;
pub mod time_in_force;

pub use account::{AccountView, Liability, MarginTerms, Settlement};
pub use action::Action;
pub use fill::{Fill, FillReport};
pub use holding::{Holding, HoldingError};
pub use order::{FillTotals, OcoGroupId, Order, OrderId, SPOT_LEVERAGE};
pub use order_side::OrderSide;
pub use order_status::OrderStatus;
pub use order_type::OrderType;
pub use rules::{FinerTick, InstrumentRules, RulesError};
pub use time_in_force::TimeInForce;

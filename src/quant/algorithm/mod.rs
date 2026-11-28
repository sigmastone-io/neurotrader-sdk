// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The strategy plugin contract.
//!
//! [`Adapter`] is the trait every trading algorithm implements, [`Definition`] is the catalog entry
//! that describes it, and [`AlgorithmError`] is how it refuses. Everything the engine needs from an
//! algorithm, and nothing it needs from the engine, is here.

pub mod adapter;
pub mod category;
pub mod definition;

pub use adapter::Adapter;
pub use adapter::AlgorithmError;
pub use adapter::InstanceState;
pub use category::Category;
pub use definition::AlgorithmId;
pub use definition::Definition;

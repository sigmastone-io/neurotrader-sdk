// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::quant::algorithm;
use crate::quant::algorithm::Slots;

mod id {
    use id_type::id_type;
    id_type!(AlgorithmId);
}
pub use id::AlgorithmId;

/// Definition for a quant algorithm, including metadata and parameter schema.
/// This struct is used for serialization and deserialization of algorithm
/// definitions, not instances. It includes all the necessary information to
/// identify and describe an algorithm type.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Definition {
    pub id: AlgorithmId,
    pub name: String,
    pub description: String,
    pub category: HashSet<algorithm::Category>,

    /// The parameter object's JSON Schema, or `None` for an algorithm that takes no parameters.
    ///
    /// **The convention for a numeric parameter**: its entry under `properties` has `type`
    /// `integer` or `number` and carries `default`, `minimum` and `maximum`, with `minimum <= default
    /// <= maximum`. The range is the range of values a user could sensibly sweep, not the range the
    /// type allows, and a client reads it as such: to bound a field, to offer a sweep, to compare a
    /// built algorithm with the specification it was written from. A generated algorithm always
    /// writes all three; one written by hand should. A boolean parameter has a `default` and no range.
    /// [`parameter_ranges`](crate::quant::algorithm::parameter_ranges) reads them back.
    pub parameter_schema: Option<Value>,

    /// The indicators this algorithm declares, rendered with its default parameters.
    ///
    /// A catalog entry, so that `GET /v1/algorithms` can say what a strategy actually looks at and
    /// two strategies can be compared on more than a name. The declaration that a *run* uses belongs
    /// to the instance and comes from
    /// [`Adapter::indicators`](crate::quant::algorithm::Adapter::indicators): parameters can change
    /// a period, so an instance's needs are not the type's.
    ///
    /// A parsed [`Declaration`](crate::quant::indicators::Declaration) rather than the string the
    /// instance returns, so that it goes onto the wire as JSON rather than as JSON inside a string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indicators: Option<Value>,

    /// The instruments this algorithm takes, where it declares them: a slot for each, with its role
    /// and what it requires of the base and the quote asset.
    ///
    /// In the catalog for the same reason as [`indicators`](Self::indicators): a client can show an
    /// algorithm's slots before it is added to a simulation and offer for each only the tickers that
    /// fit. `None` is an algorithm that matches its tickers by its own code, as every algorithm did
    /// before slots existed; the engine reads nothing into it. An algorithm that declares slots calls
    /// [`Slots::assign`](crate::quant::algorithm::Slots::assign) in `validate` and `setup`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<Slots>,

    /// Whether the host computes the indicators this algorithm declares, and not the library it is in.
    ///
    /// For an algorithm that is not written in Rust, which has no [`IndicatorSet`](crate::quant::indicators::IndicatorSet) to compute
    /// them with. The host asks such an instance for its declaration ([`Method::Indicators`](crate::abi::Method::Indicators)), builds
    /// the set itself, sends [`Method::Setup`](crate::abi::Method::Setup) a [`SetupRequest`](crate::abi::SetupRequest) in place of the
    /// bare tickers, and puts the values behind every [`Method::Step`](crate::abi::Method::Step). There is then one implementation of
    /// each indicator, whatever language an algorithm is written in.
    ///
    /// `false`, and absent from the JSON, is an algorithm that computes its own, as every plugin did before this field existed. A Rust
    /// algorithm may ask for it as well, and is written no differently: its values appear in the set it already reads them from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_indicators: bool,
}

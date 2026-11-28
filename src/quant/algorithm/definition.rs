// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::quant::algorithm;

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
}

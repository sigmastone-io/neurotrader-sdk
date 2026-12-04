// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The numeric parameters of a parameter schema, read by the convention
//! [`Definition::parameter_schema`](crate::quant::algorithm::Definition::parameter_schema) states.
//!
//! A reader rather than a type the schema is built from: the schema stays JSON Schema, which every
//! client already renders, and nothing an author writes changes shape. What this gives a host is
//! one way to ask "what are this algorithm's parameters, their defaults and their ranges", so that
//! the answer is the same for a field's bounds, a sweep and a comparison with a specification.

use serde_json::Value;

/// One numeric parameter: its key under `properties`, and the three numbers of the convention as
/// the schema states them. A number the schema leaves out, or writes as something that is not a
/// number, is `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterRange {
    pub key: String,
    /// Whether the schema says `integer` rather than `number`.
    pub integer: bool,
    pub default: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
}

impl ParameterRange {
    /// Whether the entry keeps the convention: all three numbers, finite, in order, and whole where
    /// the parameter is an integer.
    pub fn is_complete(&self) -> bool {
        let (Some(default), Some(minimum), Some(maximum)) = (self.default, self.minimum, self.maximum) else {
            return false;
        };
        let numbers = [minimum, default, maximum];
        numbers.iter().all(|number| number.is_finite())
            && minimum <= default
            && default <= maximum
            && (!self.integer || numbers.iter().all(|number| number.fract() == 0.0))
    }
}

/// The numeric parameters of a schema, by key. Entries of any other
/// type are passed over; a schema with no `properties` object has none.
pub fn parameter_ranges(schema: &Value) -> Vec<ParameterRange> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    properties
        .iter()
        .filter_map(|(key, entry)| {
            let integer = match entry.get("type").and_then(Value::as_str) {
                Some("integer") => true,
                Some("number") => false,
                _ => return None,
            };
            Some(ParameterRange {
                key: key.clone(),
                integer,
                default: entry.get("default").and_then(Value::as_f64),
                minimum: entry.get("minimum").and_then(Value::as_f64),
                maximum: entry.get("maximum").and_then(Value::as_f64),
            })
        })
        .collect()
}

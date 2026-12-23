// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The cases of `frames/rules.json`, which hold the operations on the rules of an instrument to one answer in every language.
//!
//! `frames/rules.py` writes the file. It computes each answer from the definition of the operation, with fractions and whole numbers of
//! any size, and uses nothing of an SDK. The tests of the Python and C++ packages read a copy of the same file.
//!
//! An answer is compared as text, so the places of an amount are part of it: `50600.00` on a tick of `0.01`, and not `50600`.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use neurotrader_sdk::decimal::{Decimal, Rounding};
use neurotrader_sdk::trading::{InstrumentRules, RulesError};

fn amount(case: &Value, name: &str) -> Decimal {
    case[name]
        .as_str()
        .unwrap_or_else(|| panic!("{case} has no text {name}"))
        .parse()
        .unwrap_or_else(|_| panic!("{name} of {case} is not an amount"))
}

fn text(result: Result<Decimal, RulesError>) -> Result<Value, RulesError> {
    result.map(|amount| Value::String(amount.to_string()))
}

fn order(result: Result<Option<Decimal>, RulesError>) -> Result<Value, RulesError> {
    result.map(|quantity| quantity.map_or(Value::Null, |quantity| Value::String(quantity.to_string())))
}

fn answer(rules: &InstrumentRules, case: &Value) -> Result<Value, RulesError> {
    match case["operation"].as_str().expect("an operation") {
        "floor_quantity" => text(rules.floor_quantity(amount(case, "quantity"))),
        "price" => {
            let rounding: Rounding = serde_json::from_value(case["rounding"].clone()).expect("a direction of rounding");
            match case.get("value_f64") {
                Some(number) => text(rules.price(number.as_f64().expect("a number"), rounding)),
                None => text(rules.price(amount(case, "value"), rounding)),
            }
        }
        "is_on_tick" => rules.is_on_tick(amount(case, "price")).map(Value::Bool),
        "notional" => text(rules.notional(amount(case, "quantity"), amount(case, "price"))),
        "sellable" => order(rules.sellable(amount(case, "balance"), amount(case, "price"))),
        "affordable" => order(rules.affordable(amount(case, "cash"), amount(case, "price"))),
        other => panic!("{other} is not an operation of the rules"),
    }
}

#[test]
fn every_case_of_the_reference_has_the_answer_the_definition_gives() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frames").join("rules.json");
    let document: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("frames/rules.json")).expect("a JSON document");
    let instruments: HashMap<String, InstrumentRules> = serde_json::from_value(document["instruments"].clone()).expect("the instruments");
    let cases = document["cases"].as_array().expect("the cases");
    assert!(cases.len() > 100, "the file was cut short");

    let mut wrong = Vec::new();
    for case in cases {
        let rules = &instruments[case["instrument"].as_str().expect("an instrument")];
        let expected = match case.get("error") {
            Some(reason) => Err(reason.as_str().expect("a reason").to_owned()),
            None => Ok(case["result"].clone()),
        };
        let found = answer(rules, case).map_err(|error| error.reason().to_owned());
        if found != expected {
            wrong.push(format!("{case}\n    gave {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} cases differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The analysis tool contract: the declaration on the wire, every refusal of a declaration, every
//! breach of one by a tool's outputs, the context's readers, and one toy tool at each computation
//! point whose figures are small enough to work out by hand.

use chrono::{Duration, TimeZone, Utc};
use neurotrader_market_data::AssetId;
use neurotrader_sdk::abi::Manifest;
use neurotrader_sdk::analysis::{
    AcrossRuns, AfterRun, Bar, Better, Candidates, ColumnDeclaration, ColumnType, Context, ContractViolation, Convention, DeclarationError,
    Distribution, Group, Headline, Input, Inputs, IntervalEstimate, MAX_SAMPLE, OutputDeclaration, OutputType, Outputs, PerBar, Point, Refusal,
    Resamplable, RunFacts, Table, ToolDefinition, ToolId, Trade, Unit, Value,
};
use neurotrader_sdk::quant::{Interval, Timestamp};
use serde_json::{Value as Json, json};
use uuid::Uuid;

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

fn output(name: &str, kind: OutputType, unit: Unit) -> OutputDeclaration {
    OutputDeclaration {
        name: name.to_owned(),
        label: name.replace('_', " "),
        kind,
        unit,
        better: None,
        headline: None,
        columns: Vec::new(),
    }
}

fn column(name: &str, kind: ColumnType, unit: Unit) -> ColumnDeclaration {
    ColumnDeclaration {
        name: name.to_owned(),
        label: name.to_owned(),
        kind,
        unit,
    }
}

/// A definition with one output of every type, which the breach tests fill correctly and then spoil
/// one entry at a time.
fn definition() -> ToolDefinition {
    ToolDefinition {
        id: ToolId::from(Uuid::from_u128(0x70)),
        name: "Return summary".to_owned(),
        description: "The mean and the volatility of the returns.".to_owned(),
        group: Group::Description,
        point: Point::AfterRun,
        inputs: vec![Input::Returns, Input::Equity],
        conventions: vec![Convention::Annualisation],
        parameter_schema: Some(json!({
            "type": "object",
            "properties": { "window": { "type": "integer", "default": 2, "minimum": 2, "maximum": 500 } }
        })),
        outputs: vec![
            OutputDeclaration {
                better: Some(Better::Higher),
                headline: Some(Headline {
                    rank: 10,
                    companion: Some("volatility".to_owned()),
                }),
                ..output("mean", OutputType::Scalar, Unit::Fraction)
            },
            OutputDeclaration {
                better: Some(Better::Lower),
                ..output("volatility", OutputType::Scalar, Unit::Fraction)
            },
            output("mean_interval", OutputType::Interval, Unit::Fraction),
            output("equity_index", OutputType::Series, Unit::Ratio),
            OutputDeclaration {
                columns: vec![
                    column("which", ColumnType::Text, Unit::None),
                    column("value", ColumnType::Number, Unit::Fraction),
                ],
                ..output("extremes", OutputType::Table, Unit::None)
            },
            output("sample", OutputType::Distribution, Unit::Fraction),
        ],
        resamplable: Some(Resamplable::Returns),
    }
}

fn start() -> Timestamp {
    Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap()
}

fn facts(bars: usize) -> RunFacts {
    RunFacts {
        interval: Interval::OneDay,
        first: start(),
        last: start() + Duration::days(bars as i64 - 1),
        bars,
        quote: AssetId::from(Uuid::from_u128(7)),
    }
}

fn context<'a>(parameters: &'a Json, run: &'a RunFacts) -> Context<'a> {
    Context {
        periods_per_year: 4.0,
        confidence: 0.95,
        parameters,
        seed: 11,
        run,
    }
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-12
}

/// Outputs that keep [`definition`] for a run of three bars.
fn conforming() -> Outputs {
    let mut outputs = Outputs::new();
    outputs.scalar("mean", 0.005);
    outputs.undefined("volatility", "fewer than two returns");
    outputs.interval(
        "mean_interval",
        IntervalEstimate {
            estimate: 0.005,
            lower: -0.01,
            upper: 0.02,
            level: 0.95,
            method: "normal".to_owned(),
        },
    );
    outputs.series("equity_index", vec![f64::NAN, 1.0, 1.01]);
    outputs.table(
        "extremes",
        Table::new()
            .text("which", vec!["best".to_owned(), "worst".to_owned()])
            .numbers("value", vec![0.03, -0.02]),
    );
    outputs.distribution("sample", Distribution::new(vec![0.01, -0.02]).mark("mean", -0.005));
    outputs
}

/// [`conforming`] with the entry `name` replaced.
fn spoiled(name: &str, value: Value) -> Outputs {
    let mut outputs = Outputs::new();
    for (entry, original) in conforming().into_entries() {
        let replacement = if entry == name { value.clone() } else { original };
        match replacement {
            Value::Scalar(number) => outputs.scalar(entry, number),
            Value::Interval(interval) => outputs.interval(entry, interval),
            Value::Series(values) => outputs.series(entry, values),
            Value::Table(table) => outputs.table(entry, table),
            Value::Distribution(distribution) => outputs.distribution(entry, distribution),
            Value::Undefined(reason) => outputs.undefined(entry, reason),
        }
    }
    outputs
}

// ---------------------------------------------------------------------------------------------
// The declaration on the wire
// ---------------------------------------------------------------------------------------------

/// The document the contract's design gives as its example is read as it stands and written back
/// unchanged: the wire form is the published one.
#[test]
fn the_published_declaration_round_trips() {
    let document = json!({
        "id": "5f0c1d1e-6a57-4e0c-9a55-2b6f0d1c7a11",
        "name": "Performance metrics",
        "description": "Annualised return, volatility and the ratios built on them.",
        "group": "description",
        "point": "after_run",
        "inputs": ["returns", "equity"],
        "conventions": ["annualisation", "risk_free"],
        "parameter_schema": {
            "type": "object",
            "properties": {
                "sortino_target": { "type": "number", "default": 0.0, "minimum": -0.01, "maximum": 0.01 }
            }
        },
        "outputs": [
            { "name": "cagr", "label": "CAGR", "type": "scalar", "unit": "fraction", "better": "higher" },
            { "name": "volatility", "label": "Annualised volatility", "type": "scalar", "unit": "fraction", "better": "lower" },
            { "name": "sharpe_annualised", "label": "Sharpe ratio (annualised)", "type": "scalar", "unit": "ratio", "better": "higher" },
            { "name": "rolling_sharpe", "label": "Rolling Sharpe ratio", "type": "series", "unit": "ratio" }
        ],
        "resamplable": "returns"
    });

    let definition: ToolDefinition = serde_json::from_value(document.clone()).expect("the published example parses");
    assert_eq!(
        definition.id,
        ToolId::from(Uuid::parse_str("5f0c1d1e-6a57-4e0c-9a55-2b6f0d1c7a11").unwrap())
    );
    assert_eq!(definition.point, Point::AfterRun);
    assert_eq!(definition.inputs, [Input::Returns, Input::Equity]);
    assert_eq!(definition.conventions, [Convention::Annualisation, Convention::RiskFree]);
    assert_eq!(definition.outputs[3].kind, OutputType::Series);
    assert_eq!(definition.outputs[3].better, None);
    assert_eq!(definition.resamplable, Some(Resamplable::Returns));
    assert_eq!(definition.check(), Ok(()));

    assert_eq!(serde_json::to_value(&definition).unwrap(), document);
}

#[test]
fn the_optional_fields_of_a_declaration_may_be_left_out() {
    let definition: ToolDefinition = serde_json::from_value(json!({
        "id": "5f0c1d1e-6a57-4e0c-9a55-2b6f0d1c7a11",
        "name": "Trade count",
        "description": "",
        "group": "custom",
        "point": "after_run",
        "inputs": ["trades"],
        "outputs": [{ "name": "trades", "label": "Trades", "type": "scalar" }]
    }))
    .expect("a minimal declaration parses");

    assert!(definition.conventions.is_empty());
    assert_eq!(definition.parameter_schema, None);
    assert_eq!(definition.resamplable, None);
    assert_eq!(definition.outputs[0].unit, Unit::None);
    assert_eq!(definition.outputs[0].headline, None);
    assert_eq!(definition.check(), Ok(()));
}

#[test]
fn every_word_of_the_vocabulary_is_spelt_as_the_design_spells_it() {
    let inputs = [
        (Input::Equity, "equity"),
        (Input::Returns, "returns"),
        (Input::LogReturns, "log_returns"),
        (Input::Drawdown, "drawdown"),
        (Input::Trades, "trades"),
        (Input::Fills, "fills"),
        (Input::Prices, "prices"),
        (Input::Benchmark, "benchmark"),
        (Input::RiskFree, "risk_free"),
        (Input::Signal, "signal"),
        (Input::Positions, "positions"),
        (Input::Candidates, "candidates"),
    ];
    for (input, word) in inputs {
        assert_eq!(serde_json::to_value(input).unwrap(), json!(word));
        assert_eq!(input.as_str(), word);
        assert_eq!(input.to_string(), word);
    }

    assert_eq!(
        serde_json::to_value([Point::PerBar, Point::AfterRun, Point::AcrossRuns]).unwrap(),
        json!(["per_bar", "after_run", "across_runs"])
    );
    assert_eq!(
        serde_json::to_value([Group::Description, Group::Confidence, Group::Selection, Group::Custom]).unwrap(),
        json!(["description", "confidence", "selection", "custom"])
    );
    assert_eq!(
        serde_json::to_value([
            Convention::ReturnBasis,
            Convention::Annualisation,
            Convention::RiskFree,
            Convention::Benchmark,
            Convention::Confidence
        ])
        .unwrap(),
        json!(["return_basis", "annualisation", "risk_free", "benchmark", "confidence"])
    );
    assert_eq!(
        serde_json::to_value([
            OutputType::Scalar,
            OutputType::Interval,
            OutputType::Series,
            OutputType::Table,
            OutputType::Distribution
        ])
        .unwrap(),
        json!(["scalar", "interval", "series", "table", "distribution"])
    );
    assert_eq!(
        serde_json::to_value([
            Unit::Ratio,
            Unit::Fraction,
            Unit::Probability,
            Unit::Currency,
            Unit::Bars,
            Unit::Duration,
            Unit::Count,
            Unit::None
        ])
        .unwrap(),
        json!(["ratio", "fraction", "probability", "currency", "bars", "duration", "count", "none"])
    );
    assert_eq!(
        serde_json::to_value([Resamplable::Returns, Resamplable::Trades]).unwrap(),
        json!(["returns", "trades"])
    );
    assert_eq!(serde_json::to_value([Better::Higher, Better::Lower]).unwrap(), json!(["higher", "lower"]));
    assert_eq!(
        serde_json::to_value([ColumnType::Number, ColumnType::Text, ColumnType::Time]).unwrap(),
        json!(["number", "text", "time"])
    );
}

#[test]
fn a_word_outside_the_vocabulary_is_refused() {
    let mut document = serde_json::to_value(definition()).unwrap();
    document["inputs"] = json!(["returns", "weather"]);
    assert!(serde_json::from_value::<ToolDefinition>(document).is_err());
}

// ---------------------------------------------------------------------------------------------
// The rules of a declaration
// ---------------------------------------------------------------------------------------------

#[test]
fn the_fixture_declaration_keeps_the_rules() {
    assert_eq!(definition().check(), Ok(()));
}

/// One definition per rule, each differing from the sound one in the single respect the rule names.
#[test]
fn every_rule_of_a_declaration_is_enforced() {
    let broken = |change: fn(&mut ToolDefinition)| {
        let mut definition = definition();
        change(&mut definition);
        definition.check().expect_err("the changed declaration is refused")
    };

    assert_eq!(broken(|d| d.name = "  ".to_owned()), DeclarationError::NoName);
    assert_eq!(broken(|d| d.inputs.clear()), DeclarationError::NoInput);
    assert_eq!(broken(|d| d.outputs.clear()), DeclarationError::NoOutput);
    assert_eq!(broken(|d| d.inputs.push(Input::Equity)), DeclarationError::DuplicateInput(Input::Equity));
    assert_eq!(
        broken(|d| d.conventions.push(Convention::Annualisation)),
        DeclarationError::DuplicateConvention(Convention::Annualisation)
    );
    assert_eq!(
        broken(|d| d.inputs.push(Input::Candidates)),
        DeclarationError::CandidatesOutsideAcrossRuns
    );
    assert_eq!(broken(|d| d.point = Point::AcrossRuns), DeclarationError::AcrossRunsWithoutCandidates);
    assert_eq!(
        broken(|d| d.outputs[0].label = String::new()),
        DeclarationError::NoLabel("mean".to_owned())
    );
    assert_eq!(
        broken(|d| d.outputs[2].name = "mean".to_owned()),
        DeclarationError::DuplicateOutput("mean".to_owned())
    );
    assert_eq!(
        broken(|d| d.outputs[3].better = Some(Better::Higher)),
        DeclarationError::BetterOnUnranked("equity_index".to_owned())
    );
    assert_eq!(
        broken(|d| d.outputs[3].headline = Some(Headline { rank: 1, companion: None })),
        DeclarationError::HeadlineOnUnranked("equity_index".to_owned())
    );
    let companion = |name: &str| DeclarationError::HeadlineCompanion {
        output: "mean".to_owned(),
        companion: name.to_owned(),
    };
    assert_eq!(
        broken(|d| d.outputs[0].headline.as_mut().unwrap().companion = Some("mean".to_owned())),
        companion("mean")
    );
    assert_eq!(
        broken(|d| d.outputs[0].headline.as_mut().unwrap().companion = Some("absent".to_owned())),
        companion("absent")
    );
    assert_eq!(
        broken(|d| d.outputs[0].headline.as_mut().unwrap().companion = Some("equity_index".to_owned())),
        companion("equity_index")
    );
    assert_eq!(
        broken(|d| d.outputs[4].columns.clear()),
        DeclarationError::TableWithoutColumns("extremes".to_owned())
    );
    assert_eq!(
        broken(|d| d.outputs[0].columns.push(column("value", ColumnType::Number, Unit::None))),
        DeclarationError::ColumnsOutsideTable("mean".to_owned())
    );
    assert_eq!(
        broken(|d| d.outputs[4].columns[1].name = "which".to_owned()),
        DeclarationError::DuplicateColumn {
            output: "extremes".to_owned(),
            column: "which".to_owned()
        }
    );
    assert_eq!(
        broken(|d| d.outputs[4].columns[0].name = "Which".to_owned()),
        DeclarationError::BadName("Which".to_owned())
    );
    assert_eq!(
        broken(|d| d.inputs.push(Input::Trades)),
        DeclarationError::ResamplableReturnsReads(Input::Trades)
    );
    assert_eq!(
        broken(|d| d.inputs.push(Input::Prices)),
        DeclarationError::ResamplableReturnsReads(Input::Prices)
    );
    assert_eq!(
        broken(|d| d.resamplable = Some(Resamplable::Trades)),
        DeclarationError::ResamplableTradesReads(Input::Returns)
    );
    assert_eq!(
        broken(|d| d.outputs.retain(|output| output.kind != OutputType::Scalar)),
        DeclarationError::ResamplableWithoutScalar
    );
}

/// A name is written into stored results and into a user's conditions, where `win_rate.lower` means
/// the bound of an interval; anything that would not survive there unquoted is refused.
#[test]
fn an_output_name_is_lower_case_letters_digits_and_underscores() {
    for name in ["", "Mean", "mean value", "mean.lower", "mean-value", "1st", "_mean", "moyenne_é"] {
        let mut definition = definition();
        definition.outputs[0].name = name.to_owned();
        assert_eq!(definition.check(), Err(DeclarationError::BadName(name.to_owned())), "{name:?}");
    }
    for name in ["m", "mean", "mean_2", "var_95"] {
        let mut definition = definition();
        definition.outputs[0].name = name.to_owned();
        assert_eq!(definition.check(), Ok(()), "{name:?}");
    }
}

#[test]
fn a_tool_resamplable_by_returns_may_read_the_risk_free_return_of_each_period() {
    // A Sharpe ratio is of excess returns. The host draws periods and hands over both series for
    // the periods drawn, so the pairing survives resampling.
    let mut definition = definition();
    definition.inputs = vec![Input::Returns, Input::LogReturns, Input::Equity, Input::Drawdown, Input::RiskFree];
    assert_eq!(definition.resamplable, Some(Resamplable::Returns));
    assert_eq!(definition.check(), Ok(()));

    // A tool resampled by trades still reads trades alone.
    definition.inputs = vec![Input::Trades, Input::RiskFree];
    definition.resamplable = Some(Resamplable::Trades);
    assert_eq!(definition.check(), Err(DeclarationError::ResamplableTradesReads(Input::RiskFree)));
}

#[test]
fn a_tool_resamplable_by_returns_may_read_the_benchmark_return_of_each_period() {
    // A beta is of pairs of returns. The host draws periods and hands over the return and the
    // benchmark return of each period drawn, so the pairing survives resampling.
    let mut definition = definition();
    definition.inputs = vec![Input::Returns, Input::Benchmark, Input::RiskFree];
    assert_eq!(definition.resamplable, Some(Resamplable::Returns));
    assert_eq!(definition.check(), Ok(()));

    // What is not paired with the returns is still refused.
    definition.inputs = vec![Input::Returns, Input::Trades];
    assert_eq!(definition.check(), Err(DeclarationError::ResamplableReturnsReads(Input::Trades)));
}

#[test]
fn a_tool_across_runs_reads_the_candidates() {
    let mut definition = definition();
    definition.point = Point::AcrossRuns;
    definition.inputs = vec![Input::Candidates];
    definition.resamplable = None;
    assert_eq!(definition.check(), Ok(()));
}

#[test]
fn a_tool_resamplable_by_trades_reads_trades_alone() {
    let mut definition = definition();
    definition.inputs = vec![Input::Trades];
    definition.resamplable = Some(Resamplable::Trades);
    assert_eq!(definition.check(), Ok(()));

    definition.inputs.push(Input::Equity);
    assert_eq!(definition.check(), Err(DeclarationError::ResamplableTradesReads(Input::Equity)));
}

#[test]
fn a_definition_answers_what_it_reads_and_depends_on() {
    let definition = definition();
    assert!(definition.reads(Input::Returns));
    assert!(!definition.reads(Input::Trades));
    assert!(definition.depends_on(Convention::Annualisation));
    assert!(!definition.depends_on(Convention::Confidence));
    assert_eq!(definition.output("volatility").map(|output| output.unit), Some(Unit::Fraction));
    assert!(definition.output("sharpe").is_none());
}

// ---------------------------------------------------------------------------------------------
// Outputs against a declaration
// ---------------------------------------------------------------------------------------------

#[test]
fn outputs_that_keep_the_declaration_conform() {
    assert_eq!(conforming().conform(&definition(), 3), Ok(()));
}

#[test]
fn an_undefined_value_fills_an_output_of_any_type() {
    let mut outputs = Outputs::new();
    for declared in &definition().outputs {
        outputs.undefined(&declared.name, "the run has one bar");
    }
    assert_eq!(outputs.conform(&definition(), 1), Ok(()));
}

#[test]
fn a_table_with_no_rows_is_a_result() {
    let empty = Table::new().text("which", Vec::new()).numbers("value", Vec::new());
    assert_eq!(empty.rows(), 0);
    assert_eq!(spoiled("extremes", Value::Table(empty)).conform(&definition(), 3), Ok(()));
}

#[test]
fn a_missing_cell_of_a_table_and_a_warm_up_of_a_series_are_nan() {
    let table = Table::new().text("which", vec!["best".to_owned()]).numbers("value", vec![f64::NAN]);
    assert_eq!(spoiled("extremes", Value::Table(table)).conform(&definition(), 3), Ok(()));
    assert_eq!(
        spoiled("equity_index", Value::Series(vec![f64::NAN; 3])).conform(&definition(), 3),
        Ok(())
    );
}

#[test]
fn every_breach_of_a_declaration_is_named() {
    let definition = definition();
    let name = |name: &str| name.to_owned();
    let interval = |estimate, lower, upper, level| {
        Value::Interval(IntervalEstimate {
            estimate,
            lower,
            upper,
            level,
            method: "normal".to_owned(),
        })
    };

    let mut undeclared = conforming();
    undeclared.scalar("sharpe", 1.0);
    assert_eq!(undeclared.conform(&definition, 3), Err(ContractViolation::Undeclared(name("sharpe"))));

    let mut twice = conforming();
    twice.scalar("mean", 0.006);
    assert_eq!(twice.conform(&definition, 3), Err(ContractViolation::FilledTwice(name("mean"))));

    let mut missing = Outputs::new();
    missing.scalar("mean", 0.005);
    assert_eq!(missing.conform(&definition, 3), Err(ContractViolation::NotFilled(name("volatility"))));

    assert_eq!(
        spoiled("mean", Value::Series(vec![0.0; 3])).conform(&definition, 3),
        Err(ContractViolation::WrongType {
            name: name("mean"),
            declared: OutputType::Scalar,
            returned: OutputType::Series
        })
    );
    assert_eq!(
        spoiled("volatility", Value::Undefined("  ".to_owned())).conform(&definition, 3),
        Err(ContractViolation::NoReason(name("volatility")))
    );

    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            spoiled("mean", Value::Scalar(number)).conform(&definition, 3),
            Err(ContractViolation::NotFinite(name("mean")))
        );
    }

    assert_eq!(
        spoiled("mean_interval", interval(f64::NAN, 0.0, 1.0, 0.95)).conform(&definition, 3),
        Err(ContractViolation::NotFinite(name("mean_interval")))
    );
    assert_eq!(
        spoiled("mean_interval", interval(0.5, 0.0, f64::INFINITY, 0.95)).conform(&definition, 3),
        Err(ContractViolation::NotFinite(name("mean_interval")))
    );
    assert_eq!(
        spoiled("mean_interval", interval(0.5, 1.0, 0.0, 0.95)).conform(&definition, 3),
        Err(ContractViolation::BoundsOutOfOrder(name("mean_interval")))
    );
    for level in [0.0, 1.0, 95.0, -0.5, f64::NAN] {
        assert_eq!(
            spoiled("mean_interval", interval(0.5, 0.0, 1.0, level)).conform(&definition, 3),
            Err(ContractViolation::LevelOutOfRange(name("mean_interval"))),
            "{level}"
        );
    }

    assert_eq!(
        spoiled("equity_index", Value::Series(vec![1.0, 1.01])).conform(&definition, 3),
        Err(ContractViolation::SeriesLength {
            name: name("equity_index"),
            bars: 3,
            returned: 2
        })
    );

    let reordered = Table::new().numbers("value", vec![0.03]).text("which", vec!["best".to_owned()]);
    assert_eq!(
        spoiled("extremes", Value::Table(reordered)).conform(&definition, 3),
        Err(ContractViolation::TableColumns(name("extremes")))
    );
    let short = Table::new().text("which", vec!["best".to_owned()]);
    assert_eq!(
        spoiled("extremes", Value::Table(short)).conform(&definition, 3),
        Err(ContractViolation::TableColumns(name("extremes")))
    );
    let mistyped = Table::new().text("which", vec!["best".to_owned()]).text("value", vec!["0.03".to_owned()]);
    assert_eq!(
        spoiled("extremes", Value::Table(mistyped)).conform(&definition, 3),
        Err(ContractViolation::ColumnType {
            name: name("extremes"),
            column: name("value"),
            declared: ColumnType::Number,
            returned: ColumnType::Text
        })
    );
    let ragged = Table::new()
        .text("which", vec!["best".to_owned(), "worst".to_owned()])
        .numbers("value", vec![0.03]);
    assert_eq!(
        spoiled("extremes", Value::Table(ragged)).conform(&definition, 3),
        Err(ContractViolation::RaggedTable(name("extremes")))
    );

    assert_eq!(
        spoiled("sample", Value::Distribution(Distribution::new(vec![0.0; MAX_SAMPLE + 1]))).conform(&definition, 3),
        Err(ContractViolation::SampleTooLarge {
            name: name("sample"),
            returned: MAX_SAMPLE + 1
        })
    );
    assert_eq!(
        spoiled("sample", Value::Distribution(Distribution::new(vec![0.0; MAX_SAMPLE]))).conform(&definition, 3),
        Ok(())
    );
    assert_eq!(
        spoiled("sample", Value::Distribution(Distribution::new(vec![0.0, f64::NAN]))).conform(&definition, 3),
        Err(ContractViolation::NotFinite(name("sample")))
    );
    assert_eq!(
        spoiled("sample", Value::Distribution(Distribution::new(vec![0.0]).mark("mean", f64::INFINITY))).conform(&definition, 3),
        Err(ContractViolation::NotFinite(name("sample")))
    );
}

/// An interval is not required to contain its estimate: some sound intervals do not.
#[test]
fn an_interval_may_lie_beside_its_estimate() {
    let beside = Value::Interval(IntervalEstimate {
        estimate: 0.5,
        lower: 0.6,
        upper: 0.9,
        level: 0.9,
        method: "percentile".to_owned(),
    });
    assert_eq!(spoiled("mean_interval", beside).conform(&definition(), 3), Ok(()));
}

#[test]
fn outputs_are_read_back_by_name() {
    let outputs = conforming();
    assert_eq!(outputs.scalar_value("mean"), Some(0.005));
    assert_eq!(outputs.scalar_value("volatility"), None);
    assert_eq!(outputs.get("volatility"), Some(&Value::Undefined("fewer than two returns".to_owned())));
    assert_eq!(outputs.get("sharpe"), None);
    assert_eq!(outputs.entries().len(), 6);
    assert_eq!(outputs.get("mean").and_then(Value::kind), Some(OutputType::Scalar));
    assert_eq!(outputs.get("volatility").and_then(Value::kind), None);
}

// ---------------------------------------------------------------------------------------------
// The context
// ---------------------------------------------------------------------------------------------

#[test]
fn the_context_reads_parameters_by_their_type() {
    let parameters = json!({ "window": 20, "target": 0.5, "strict": true, "label": "x" });
    let run = facts(3);
    let context = context(&parameters, &run);

    assert_eq!(context.integer("window"), Ok(20));
    assert_eq!(context.number("window"), Ok(20.0));
    assert_eq!(context.number("target"), Ok(0.5));
    assert_eq!(context.flag("strict"), Ok(true));

    assert_eq!(
        context.integer("target").unwrap_err().message(),
        "the parameter `target` is not a whole number"
    );
    assert_eq!(context.number("label").unwrap_err().message(), "the parameter `label` is not a number");
    assert_eq!(context.number("absent").unwrap_err().message(), "the parameter `absent` is not a number");
    assert_eq!(
        context.flag("window").unwrap_err().message(),
        "the parameter `window` is not true or false"
    );
    assert_eq!(
        context.number("absent").unwrap_err().to_string(),
        "the parameter `absent` is not a number"
    );
}

#[test]
fn a_tool_without_parameters_is_handed_null_and_every_reader_refuses() {
    let run = facts(3);
    let context = context(&Json::Null, &run);
    assert!(context.number("window").is_err());
    assert!(context.integer("window").is_err());
    assert!(context.flag("window").is_err());
}

#[test]
fn the_generator_starts_at_the_same_place_on_every_call() {
    use rand::RngExt;

    let run = facts(3);
    let context = context(&Json::Null, &run);
    let first: [u64; 4] = std::array::from_fn({
        let mut generator = context.generator();
        move |_| generator.random()
    });
    let second: [u64; 4] = std::array::from_fn({
        let mut generator = context.generator();
        move |_| generator.random()
    });
    assert_eq!(first, second);

    let other = Context { seed: 12, ..context };
    assert_ne!(other.generator(), context.generator());
}

/// A year is 365.25 days. 2024-01-01 to 2025-01-01 is 366 days, and 1,461 days are four years
/// exactly.
#[test]
fn elapsed_time_is_in_years_of_365_25_days() {
    let run = |days: i64| RunFacts {
        last: start() + Duration::days(days),
        ..facts(2)
    };
    assert!(close(run(1461).years(), 4.0));
    assert!(close(run(366).years(), 366.0 / 365.25));
    assert!(close(run(0).years(), 0.0));

    let half_day = RunFacts {
        last: start() + Duration::hours(12),
        ..facts(2)
    };
    assert!(close(half_day.years(), 0.5 / 365.25));
}

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

fn trade(pnl: Option<f64>) -> Trade {
    Trade {
        opened_at: start(),
        closed_at: start() + Duration::days(1),
        quantity: 1.0,
        cost: pnl.map(|_| 100.0),
        proceeds: pnl.map(|pnl| 100.0 + pnl),
        pnl,
        holding_steps: 1,
        short: false,
    }
}

#[test]
fn inputs_lend_what_was_supplied() {
    let timestamps = [start(), start() + Duration::days(1)];
    let period_ends = [start() + Duration::days(1)];
    let (equity, drawdown, returns, log_returns) = ([100.0, 99.0], [0.0, 0.01], [-0.01], [(0.99f64).ln()]);
    let (benchmark, risk_free, trades) = ([0.002], [0.0001], [trade(Some(-1.0))]);

    let inputs = Inputs::new(&timestamps)
        .with_equity(&equity)
        .with_drawdown(&drawdown)
        .with_period_ends(&period_ends)
        .with_returns(&returns)
        .with_log_returns(&log_returns)
        .with_benchmark(&benchmark)
        .with_risk_free(&risk_free)
        .with_trades(&trades);

    assert_eq!(inputs.timestamps(), timestamps);
    assert_eq!(inputs.period_ends(), period_ends);
    assert_eq!(inputs.equity(), equity);
    assert_eq!(inputs.drawdown(), drawdown);
    assert_eq!(inputs.returns(), returns);
    assert_eq!(inputs.log_returns(), log_returns);
    assert_eq!(inputs.benchmark(), benchmark);
    assert_eq!(inputs.risk_free(), risk_free);
    assert_eq!(inputs.trades(), trades);
}

#[test]
#[should_panic(expected = "the tool read trades, which its definition does not declare")]
fn reading_an_input_that_was_not_declared_ends_the_call() {
    let timestamps = [start()];
    let equity = [100.0];
    Inputs::new(&timestamps).with_equity(&equity).trades();
}

#[test]
#[should_panic(expected = "the tool read returns, which its definition does not declare")]
fn reading_a_bar_value_that_was_not_declared_ends_the_call() {
    Bar::new(0, start()).with_equity(100.0).period_return();
}

#[test]
fn a_bar_tells_a_period_that_closed_from_one_that_did_not() {
    let trades = [trade(Some(2.0))];
    let closing = Bar::new(23, start())
        .with_equity(101.0)
        .with_drawdown(0.0)
        .with_period_return(Some(0.01))
        .with_period_log_return(Some(1.01f64.ln()))
        .with_period_benchmark(Some(0.002))
        .with_period_risk_free(Some(0.0))
        .with_trades(&trades);
    assert_eq!(closing.index(), 23);
    assert_eq!(closing.timestamp(), start());
    assert_eq!(closing.equity(), 101.0);
    assert_eq!(closing.drawdown(), 0.0);
    assert_eq!(closing.period_return(), Some(0.01));
    assert_eq!(closing.period_log_return(), Some(1.01f64.ln()));
    assert_eq!(closing.period_benchmark(), Some(0.002));
    assert_eq!(closing.period_risk_free(), Some(0.0));
    assert_eq!(closing.trades().len(), 1);

    let within = Bar::new(5, start()).with_period_return(None).with_trades(&[]);
    assert_eq!(within.period_return(), None);
    assert!(within.trades().is_empty());
}

// ---------------------------------------------------------------------------------------------
// A toy tool after the run
// ---------------------------------------------------------------------------------------------

/// The mean of the returns and their annualised volatility, with the sample divisor.
struct ReturnSummary;

impl AfterRun for ReturnSummary {
    fn compute(&self, inputs: &Inputs<'_>, context: &Context<'_>) -> Result<Outputs, Refusal> {
        let returns = inputs.returns();
        let window = context.integer("window")? as usize;
        if window > returns.len() {
            return Err(Refusal::new(format!(
                "the window of {window} is longer than the {} returns of the run",
                returns.len()
            )));
        }

        let count = returns.len() as f64;
        let mean = returns.iter().sum::<f64>() / count;
        let mut outputs = Outputs::new();
        outputs.scalar("mean", mean);

        let squares = returns.iter().map(|value| (value - mean).powi(2)).sum::<f64>();
        if returns.len() < 2 {
            outputs.undefined("volatility", "fewer than two returns");
        } else if squares == 0.0 {
            outputs.undefined("volatility", "the returns do not vary");
        } else {
            outputs.scalar("volatility", (squares / (count - 1.0)).sqrt() * context.periods_per_year.sqrt());
        }
        outputs.undefined("mean_interval", "not part of the toy");

        let equity = inputs.equity();
        outputs.series("equity_index", equity.iter().map(|value| value / equity[0]).collect());

        let best = returns.iter().copied().fold(f64::MIN, f64::max);
        let worst = returns.iter().copied().fold(f64::MAX, f64::min);
        outputs.table(
            "extremes",
            Table::new()
                .text("which", vec!["best".to_owned(), "worst".to_owned()])
                .numbers("value", vec![best, worst]),
        );
        outputs.distribution("sample", Distribution::new(returns.to_vec()).mark("mean", mean));
        Ok(outputs)
    }
}

/// Returns of 1 %, -2 %, 3 % and 0 %. By hand: the mean is 0.02 / 4 = 0.005; the deviations are
/// 0.005, -0.025, 0.025 and -0.005, whose squares sum to 0.0013; the sample variance is 0.0013 / 3
/// and, at four periods a year, the annualised volatility is 2 * sqrt(0.0013 / 3) = 0.0416333200.
#[test]
fn the_toy_after_run_tool_gives_the_hand_computed_figures() {
    let timestamps: Vec<Timestamp> = (0..5).map(|day| start() + Duration::days(day)).collect();
    let returns = [0.01, -0.02, 0.03, 0.0];
    let equity = [100.0, 101.0, 98.98, 101.9494, 101.9494];
    let parameters = json!({ "window": 2 });
    let run = facts(5);
    let context = context(&parameters, &run);
    let inputs = Inputs::new(&timestamps)
        .with_period_ends(&timestamps[1..])
        .with_returns(&returns)
        .with_equity(&equity);

    let outputs = ReturnSummary.compute(&inputs, &context).expect("the toy computes");
    assert_eq!(outputs.conform(&definition(), run.bars), Ok(()));

    assert!(close(outputs.scalar_value("mean").unwrap(), 0.005));
    let volatility = outputs.scalar_value("volatility").unwrap();
    assert!(close(volatility, 2.0 * (0.0013f64 / 3.0).sqrt()));
    assert!((volatility - 0.041_633_320_0).abs() < 1e-10);

    let Some(Value::Series(index)) = outputs.get("equity_index") else {
        panic!("a series")
    };
    assert_eq!(index.len(), 5);
    assert!(close(index[4], 1.019494));
    let Some(Value::Table(extremes)) = outputs.get("extremes") else {
        panic!("a table")
    };
    assert_eq!(extremes.rows(), 2);
    assert_eq!(extremes.columns()[1].1, neurotrader_sdk::analysis::Column::Numbers(vec![0.03, -0.02]));

    // Nothing is kept between calls: the same inputs give the same outputs, however often.
    assert_eq!(ReturnSummary.compute(&inputs, &context).unwrap(), outputs);
}

#[test]
fn an_output_with_no_value_is_undefined_and_the_others_stand() {
    let timestamps = [start(), start() + Duration::days(1), start() + Duration::days(2)];
    let returns = [0.01, 0.01];
    let equity = [100.0, 101.0, 102.01];
    let parameters = json!({ "window": 2 });
    let run = facts(3);
    let inputs = Inputs::new(&timestamps).with_returns(&returns).with_equity(&equity);

    let outputs = ReturnSummary.compute(&inputs, &context(&parameters, &run)).expect("the toy computes");
    assert_eq!(outputs.conform(&definition(), 3), Ok(()));
    assert_eq!(outputs.get("volatility"), Some(&Value::Undefined("the returns do not vary".to_owned())));
    assert!(close(outputs.scalar_value("mean").unwrap(), 0.01));
}

#[test]
fn a_tool_that_cannot_work_refuses_with_what_to_change() {
    let timestamps = [start(), start() + Duration::days(1)];
    let returns = [0.01];
    let equity = [100.0, 101.0];
    let parameters = json!({ "window": 20 });
    let run = facts(2);
    let inputs = Inputs::new(&timestamps).with_returns(&returns).with_equity(&equity);

    let refusal = ReturnSummary.compute(&inputs, &context(&parameters, &run)).unwrap_err();
    assert_eq!(refusal.message(), "the window of 20 is longer than the 1 returns of the run");

    let unparameterised = ReturnSummary.compute(&inputs, &context(&Json::Null, &run)).unwrap_err();
    assert_eq!(unparameterised.message(), "the parameter `window` is not a whole number");
}

// ---------------------------------------------------------------------------------------------
// A toy tool per bar
// ---------------------------------------------------------------------------------------------

fn deepest_definition() -> ToolDefinition {
    ToolDefinition {
        id: ToolId::from(Uuid::from_u128(0x71)),
        name: "Deepest drawdown".to_owned(),
        description: "The deepest drawdown so far.".to_owned(),
        group: Group::Description,
        point: Point::PerBar,
        inputs: vec![Input::Drawdown],
        conventions: Vec::new(),
        parameter_schema: None,
        outputs: vec![
            output("deepest", OutputType::Scalar, Unit::Fraction),
            output("deepest_so_far", OutputType::Series, Unit::Fraction),
        ],
        resamplable: None,
    }
}

/// The deepest drawdown seen so far, and that figure at every bar.
#[derive(Default)]
struct Deepest {
    so_far: Vec<f64>,
    bars: usize,
}

impl PerBar for Deepest {
    fn begin(&mut self, context: &Context<'_>) -> Result<(), Refusal> {
        self.so_far.clear();
        self.bars = context.run.bars;
        Ok(())
    }

    fn step(&mut self, bar: &Bar<'_>) {
        let before = self.so_far.last().copied().unwrap_or(0.0);
        self.so_far.push(before.max(bar.drawdown()));
    }

    fn read(&self) -> Outputs {
        let mut outputs = Outputs::new();
        match self.so_far.last() {
            Some(deepest) => outputs.scalar("deepest", *deepest),
            None => outputs.undefined("deepest", "no bar yet"),
        }
        let mut series = self.so_far.clone();
        series.resize(self.bars, f64::NAN);
        outputs.series("deepest_so_far", series);
        outputs
    }
}

#[test]
fn the_toy_per_bar_tool_is_readable_at_any_bar_and_reading_changes_nothing() {
    let definition = deepest_definition();
    assert_eq!(definition.check(), Ok(()));

    let drawdown = [0.0, 0.02, 0.01, 0.05, 0.0];
    let run = facts(drawdown.len());
    let context = context(&Json::Null, &run);
    let mut tool = Deepest::default();
    tool.begin(&context).expect("the toy begins");

    let before = tool.read();
    assert_eq!(before.conform(&definition, run.bars), Ok(()));
    assert_eq!(before.get("deepest"), Some(&Value::Undefined("no bar yet".to_owned())));

    let mut seen = Vec::new();
    for (index, value) in drawdown.iter().enumerate() {
        tool.step(&Bar::new(index, start() + Duration::days(index as i64)).with_drawdown(*value));
        let outputs = tool.read();
        assert_eq!(outputs.conform(&definition, run.bars), Ok(()));
        // Compared as text, since a series still in warm-up holds `NaN`, which equals nothing.
        assert_eq!(
            format!("{:?}", tool.read()),
            format!("{outputs:?}"),
            "reading twice gives the same answer"
        );
        seen.push(outputs.scalar_value("deepest").unwrap());
    }
    assert_eq!(seen, [0.0, 0.02, 0.02, 0.05, 0.05]);

    let Some(Value::Series(series)) = tool.read().get("deepest_so_far").cloned() else {
        panic!("a series")
    };
    assert_eq!(series, [0.0, 0.02, 0.02, 0.05, 0.05]);

    // A second replay starts from nothing.
    tool.begin(&context).expect("the toy begins again");
    tool.step(&Bar::new(0, start()).with_drawdown(0.01));
    assert_eq!(tool.read().scalar_value("deepest"), Some(0.01));
    let Some(Value::Series(partial)) = tool.read().get("deepest_so_far").cloned() else {
        panic!("a series")
    };
    assert_eq!(partial[0], 0.01);
    assert!(partial[1..].iter().all(|value| value.is_nan()));
}

// ---------------------------------------------------------------------------------------------
// A toy tool across runs
// ---------------------------------------------------------------------------------------------

/// The best mean return among the finished candidates, and how many were tried.
struct BestMean;

impl AcrossRuns for BestMean {
    fn compute(&self, candidates: &Candidates<'_>, _context: &Context<'_>) -> Result<Outputs, Refusal> {
        let mut outputs = Outputs::new();
        outputs.scalar("count", candidates.count() as f64);
        let best = candidates
            .returns()
            .iter()
            .filter(|returns| !returns.is_empty())
            .map(|returns| returns.iter().sum::<f64>() / returns.len() as f64);
        match best.reduce(f64::max) {
            Some(best) => outputs.scalar("best_mean", best),
            None => outputs.undefined("best_mean", "no candidate finished"),
        }
        Ok(outputs)
    }
}

#[test]
fn the_toy_across_runs_tool_counts_every_candidate_and_reads_the_finished_ones() {
    let definition = ToolDefinition {
        id: ToolId::from(Uuid::from_u128(0x72)),
        name: "Best mean".to_owned(),
        description: String::new(),
        group: Group::Selection,
        point: Point::AcrossRuns,
        inputs: vec![Input::Candidates],
        conventions: Vec::new(),
        parameter_schema: None,
        outputs: vec![
            output("count", OutputType::Scalar, Unit::Count),
            output("best_mean", OutputType::Scalar, Unit::Fraction),
        ],
        resamplable: None,
    };
    assert_eq!(definition.check(), Ok(()));

    let run = facts(3);
    let context = context(&Json::Null, &run);
    let (first, second) = ([0.01, 0.03], [0.02, -0.02]);

    let candidates = Candidates::new(5, vec![&first, &second]);
    let outputs = BestMean.compute(&candidates, &context).expect("the toy computes");
    assert_eq!(outputs.conform(&definition, run.bars), Ok(()));
    assert_eq!(outputs.scalar_value("count"), Some(5.0));
    assert!(close(outputs.scalar_value("best_mean").unwrap(), 0.02));

    let unfinished = BestMean.compute(&Candidates::new(3, Vec::new()), &context).expect("the toy computes");
    assert_eq!(unfinished.conform(&definition, run.bars), Ok(()));
    assert_eq!(unfinished.get("best_mean"), Some(&Value::Undefined("no candidate finished".to_owned())));
}

#[test]
fn the_candidates_name_the_chosen_one_and_carry_the_clock_only_where_the_host_supplies_them() {
    let (first, second) = ([0.01, 0.03], [0.02, -0.02]);
    let bare = Candidates::new(2, vec![&first, &second]);
    assert_eq!(bare.selected(), None);
    assert!(bare.period_ends().is_empty());
    assert_eq!(bare.risk_free(), None);

    let ends = [start() + Duration::days(1), start() + Duration::days(2)];
    let free = [0.001, 0.002];
    let whole = Candidates::new(2, vec![&first, &second])
        .with_selected(1)
        .with_period_ends(&ends)
        .with_risk_free(&free);
    assert_eq!(whole.selected(), Some(1));
    assert_eq!(whole.period_ends(), &ends);
    assert_eq!(whole.risk_free(), Some(&free[..]));

    // A position no finished candidate has names none.
    assert_eq!(Candidates::new(2, vec![&first]).with_selected(1).selected(), None);
}

// ---------------------------------------------------------------------------------------------
// The manifest
// ---------------------------------------------------------------------------------------------

/// A library that publishes no tool writes the manifest it always wrote, and a manifest written
/// before tools existed is read as having none.
#[test]
fn a_manifest_without_tools_is_the_manifest_it_was() {
    let manifest = Manifest::new("plugin", Vec::new());
    let document = serde_json::to_value(&manifest).unwrap();
    assert!(document.get("tools").is_none());

    let read: Manifest = serde_json::from_value(json!({ "name": "plugin", "abi_version": 2, "sdk_version": "0.1.0", "algorithms": [] }))
        .expect("a manifest from before tools parses");
    assert!(read.tools.is_empty());
}

#[test]
fn a_manifest_carries_its_tools() {
    let manifest = Manifest::new("plugin", Vec::new()).with_tools(vec![definition(), deepest_definition()]);
    let bytes = serde_json::to_vec(&manifest).unwrap();
    let read: Manifest = serde_json::from_slice(&bytes).expect("the manifest is JSON");
    assert_eq!(read.tools, [definition(), deepest_definition()]);
    assert!(read.algorithms.is_empty());
}

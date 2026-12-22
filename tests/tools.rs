// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Analysis tools through the generated exports, driven the way the engine will drive them.
//!
//! `export_plugin!` is expanded here with tools and no algorithm, which is the library
//! `tests/export.rs` does not cover: the one whose `algorithms` section is absent. The calls go
//! through the same `extern "C"` functions, over 8-aligned buffers, with the frames a host encodes.

use chrono::{Duration, TimeZone, Utc};
use neurotrader_market_data::{AssetId, TickerId};
use serde_json::{Value as Json, json};
use uuid::Uuid;

use neurotrader_sdk::abi::frame::AlignedBuffer;
use neurotrader_sdk::abi::tool::{self, BarBatch};
use neurotrader_sdk::abi::{Manifest, Method, Status};
use neurotrader_sdk::analysis::{
    AcrossRuns, AfterRun, Bar, Candidates, Column, ColumnDeclaration, ColumnType, Context, Distribution, Execution, Group, Input, Inputs,
    IntervalEstimate, OutputDeclaration, OutputType, Outputs, PerBar, Point, Position, PositionSeries, PriceSeries, Refusal, RunFacts, Table,
    ToolDefinition, ToolId, Trade, Unit, Value,
};
use neurotrader_sdk::quant::{Interval, OHLC, Timestamp};
use neurotrader_sdk::trading::OrderSide;
use neurotrader_sdk::trading::order::OrderId;

const SUMMARY_ID: u128 = 0x5101;
const RUNNING_ID: u128 = 0x5102;
const SPREAD_ID: u128 = 0x5103;
const LEDGER_ID: u128 = 0x5104;
const TALLY_ID: u128 = 0x5105;
const QUOTES_ID: u128 = 0x5106;
const TAPE_ID: u128 = 0x5107;
const BOOK_ID: u128 = 0x5108;
const WATCH_ID: u128 = 0x5109;

fn output(name: &str, kind: OutputType) -> OutputDeclaration {
    OutputDeclaration {
        name: name.to_owned(),
        label: name.to_owned(),
        kind,
        unit: Unit::None,
        better: None,
        headline: None,
        columns: Vec::new(),
    }
}

fn definition(id: u128, name: &str, point: Point, inputs: Vec<Input>, outputs: Vec<OutputDeclaration>) -> ToolDefinition {
    ToolDefinition {
        id: ToolId::from(Uuid::from_u128(id)),
        name: name.to_owned(),
        description: "A tool of the test suite.".to_owned(),
        group: Group::Custom,
        point,
        inputs,
        conventions: Vec::new(),
        parameter_schema: None,
        outputs,
        resamplable: None,
    }
}

/// A tool at the point `after_run` that returns one output of every type, each built from a
/// different input, so that an input that crossed wrongly shows in some output.
struct Summary;

impl Summary {
    fn definition() -> ToolDefinition {
        let trades = OutputDeclaration {
            columns: vec![
                ColumnDeclaration {
                    name: "closed_at".to_owned(),
                    label: "Closed".to_owned(),
                    kind: ColumnType::Time,
                    unit: Unit::None,
                },
                ColumnDeclaration {
                    name: "side".to_owned(),
                    label: "Side".to_owned(),
                    kind: ColumnType::Text,
                    unit: Unit::None,
                },
                ColumnDeclaration {
                    name: "pnl".to_owned(),
                    label: "Profit".to_owned(),
                    kind: ColumnType::Number,
                    unit: Unit::Currency,
                },
            ],
            ..output("trades", OutputType::Table)
        };
        definition(
            SUMMARY_ID,
            "Summary",
            Point::AfterRun,
            vec![Input::Equity, Input::Returns, Input::Trades],
            vec![
                output("sum", OutputType::Scalar),
                output("scaled", OutputType::Scalar),
                output("span", OutputType::Interval),
                output("doubled", OutputType::Series),
                trades,
                output("sample", OutputType::Distribution),
                output("ratio", OutputType::Scalar),
            ],
        )
    }

    fn new() -> Self {
        Summary
    }
}

impl AfterRun for Summary {
    fn compute(&self, inputs: &Inputs<'_>, context: &Context<'_>) -> Result<Outputs, Refusal> {
        let scale = context.number("scale")?;
        let returns = inputs.returns();
        let mut outputs = Outputs::new();
        outputs.scalar("sum", returns.iter().sum());
        outputs.scalar("scaled", scale * context.seed as f64 * context.periods_per_year);
        outputs.interval(
            "span",
            IntervalEstimate {
                estimate: 0.0,
                lower: returns.iter().copied().fold(f64::INFINITY, f64::min),
                upper: returns.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                level: context.confidence,
                method: "range".to_owned(),
            },
        );
        // `NaN` on the first bar, which a series may hold and JSON could not carry.
        let mut doubled: Vec<f64> = inputs.equity().iter().map(|equity| equity * 2.0).collect();
        doubled[0] = f64::NAN;
        outputs.series("doubled", doubled);
        let trades = inputs.trades();
        outputs.table(
            "trades",
            Table::new()
                .times("closed_at", trades.iter().map(|trade| trade.closed_at).collect())
                .text(
                    "side",
                    trades.iter().map(|trade| if trade.short { "short" } else { "long" }.to_owned()).collect(),
                )
                .numbers("pnl", trades.iter().map(|trade| trade.pnl.unwrap_or(f64::NAN)).collect()),
        );
        outputs.distribution("sample", Distribution::new(returns.to_vec()).mark("first", returns[0]));
        outputs.undefined("ratio", format!("{} bars at {}", context.run.bars, inputs.timestamps().len()));
        Ok(outputs)
    }
}

/// A tool at the point `per_bar`: the sum of the period returns so far, and the equity of each bar.
#[derive(Default)]
struct Running {
    bars: usize,
    sum: f64,
    equity: Vec<f64>,
    trades: usize,
}

impl Running {
    fn definition() -> ToolDefinition {
        definition(
            RUNNING_ID,
            "Running",
            Point::PerBar,
            vec![Input::Equity, Input::Returns, Input::Trades],
            vec![
                output("sum", OutputType::Scalar),
                output("equity", OutputType::Series),
                output("trades", OutputType::Scalar),
            ],
        )
    }

    fn new() -> Self {
        Self::default()
    }
}

impl PerBar for Running {
    fn begin(&mut self, context: &Context<'_>) -> Result<(), Refusal> {
        if context.parameters.get("refuse").is_some() {
            return Err(Refusal::new("the step asked to be refused"));
        }
        *self = Self {
            bars: context.run.bars,
            equity: vec![f64::NAN; context.run.bars],
            ..Self::default()
        };
        Ok(())
    }

    fn step(&mut self, bar: &Bar<'_>) {
        self.equity[bar.index()] = bar.equity();
        self.sum += bar.period_return().unwrap_or(0.0);
        self.trades += bar.trades().len();
    }

    fn read(&self) -> Outputs {
        let mut outputs = Outputs::new();
        outputs.scalar("sum", self.sum);
        outputs.series("equity", self.equity.clone());
        outputs.scalar("trades", self.trades as f64);
        debug_assert_eq!(self.equity.len(), self.bars);
        outputs
    }
}

/// A tool at the point `after_run` that reads the executions and nothing else: each one written out
/// as text, so that a field that crossed wrongly shows.
struct Ledger;

fn spelled(fill: &Execution) -> String {
    format!("{fill:?}")
}

impl Ledger {
    fn definition() -> ToolDefinition {
        let lines = OutputDeclaration {
            columns: vec![ColumnDeclaration {
                name: "fill".to_owned(),
                label: "Fill".to_owned(),
                kind: ColumnType::Text,
                unit: Unit::None,
            }],
            ..output("lines", OutputType::Table)
        };
        definition(LEDGER_ID, "Ledger", Point::AfterRun, vec![Input::Fills], vec![lines])
    }

    fn new() -> Self {
        Ledger
    }
}

impl AfterRun for Ledger {
    fn compute(&self, inputs: &Inputs<'_>, _context: &Context<'_>) -> Result<Outputs, Refusal> {
        let mut outputs = Outputs::new();
        outputs.table("lines", Table::new().text("fill", inputs.fills().iter().map(spelled).collect()));
        Ok(outputs)
    }
}

/// A tool at the point `per_bar` that reads the round trips and the executions of each bar, which
/// follow one another in the frame.
#[derive(Default)]
struct Tally {
    fees: f64,
    trades: usize,
    fills: Vec<f64>,
}

impl Tally {
    fn definition() -> ToolDefinition {
        definition(
            TALLY_ID,
            "Tally",
            Point::PerBar,
            vec![Input::Trades, Input::Fills],
            vec![
                output("fees", OutputType::Scalar),
                output("trades", OutputType::Scalar),
                output("fills", OutputType::Series),
            ],
        )
    }

    fn new() -> Self {
        Self::default()
    }
}

impl PerBar for Tally {
    fn begin(&mut self, _context: &Context<'_>) -> Result<(), Refusal> {
        *self = Self::default();
        Ok(())
    }

    fn step(&mut self, bar: &Bar<'_>) {
        self.trades += bar.trades().len();
        self.fills.push(bar.fills().len() as f64);
        self.fees += bar.fills().iter().filter_map(|fill| fill.fee).sum::<f64>();
    }

    fn read(&self) -> Outputs {
        let mut outputs = Outputs::new();
        outputs.scalar("fees", self.fees);
        outputs.scalar("trades", self.trades as f64);
        outputs.series("fills", self.fills.clone());
        outputs
    }
}

/// What a price series held, with every field of every candle, as one line of text.
fn written(series: &PriceSeries<'_>) -> String {
    format!("{:?}", series)
}

fn text_table(name: &str) -> OutputDeclaration {
    OutputDeclaration {
        columns: vec![ColumnDeclaration {
            name: "series".to_owned(),
            label: "Series".to_owned(),
            kind: ColumnType::Text,
            unit: Unit::None,
        }],
        ..output(name, OutputType::Table)
    }
}

/// A tool at the point `after_run` that writes out the price series it was handed.
struct Quotes;

impl Quotes {
    fn definition() -> ToolDefinition {
        definition(QUOTES_ID, "Quotes", Point::AfterRun, vec![Input::Prices], vec![text_table("lines")])
    }

    fn new() -> Self {
        Quotes
    }
}

impl AfterRun for Quotes {
    fn compute(&self, inputs: &Inputs<'_>, _context: &Context<'_>) -> Result<Outputs, Refusal> {
        let mut outputs = Outputs::new();
        outputs.table("lines", Table::new().text("series", inputs.prices().iter().map(written).collect()));
        Ok(outputs)
    }
}

/// A tool at the point `per_bar` that writes out the executions and the price series of each bar,
/// which follow one another in the frame.
#[derive(Default)]
struct Tape {
    lines: Vec<String>,
}

impl Tape {
    fn definition() -> ToolDefinition {
        definition(
            TAPE_ID,
            "Tape",
            Point::PerBar,
            vec![Input::Fills, Input::Prices],
            vec![text_table("lines")],
        )
    }

    fn new() -> Self {
        Self::default()
    }
}

impl PerBar for Tape {
    fn begin(&mut self, _context: &Context<'_>) -> Result<(), Refusal> {
        self.lines.clear();
        Ok(())
    }

    fn step(&mut self, bar: &Bar<'_>) {
        self.lines.push(format!("{} {}", bar.index(), bar.fills().len()));
        self.lines.extend(bar.prices().iter().map(written));
    }

    fn read(&self) -> Outputs {
        let mut outputs = Outputs::new();
        outputs.table("lines", Table::new().text("series", self.lines.clone()));
        outputs
    }
}

/// A tool at the point `across_runs`: how far the chosen candidate's total is above the mean total.
struct Spread;

impl Spread {
    fn definition() -> ToolDefinition {
        definition(
            SPREAD_ID,
            "Spread",
            Point::AcrossRuns,
            vec![Input::Candidates],
            vec![output("lead", OutputType::Scalar), output("tried", OutputType::Scalar)],
        )
    }

    fn new() -> Self {
        Spread
    }
}

impl AcrossRuns for Spread {
    fn compute(&self, candidates: &Candidates<'_>, _context: &Context<'_>) -> Result<Outputs, Refusal> {
        let totals: Vec<f64> = candidates.returns().iter().map(|returns| returns.iter().sum()).collect();
        let mean = totals.iter().sum::<f64>() / totals.len() as f64;
        let mut outputs = Outputs::new();
        match candidates.selected() {
            Some(selected) => outputs.scalar("lead", totals[selected] - mean - candidates.risk_free().map_or(0.0, |rates| rates[0])),
            None => outputs.undefined("lead", "no candidate was chosen"),
        }
        outputs.scalar("tried", candidates.count() as f64 + candidates.period_ends().len() as f64);
        Ok(outputs)
    }
}

/// A tool at the point `after_run` that writes out the position series it was handed.
struct Book;

impl Book {
    fn definition() -> ToolDefinition {
        definition(BOOK_ID, "Book", Point::AfterRun, vec![Input::Positions], vec![text_table("lines")])
    }

    fn new() -> Self {
        Book
    }
}

impl AfterRun for Book {
    fn compute(&self, inputs: &Inputs<'_>, _context: &Context<'_>) -> Result<Outputs, Refusal> {
        let lines = inputs.positions().iter().map(|series| format!("{series:?}")).collect();
        let mut outputs = Outputs::new();
        outputs.table("lines", Table::new().text("series", lines));
        Ok(outputs)
    }
}

/// A tool at the point `per_bar` that writes out the price series and the positions of each bar,
/// which follow one another in the frame.
#[derive(Default)]
struct Watch {
    lines: Vec<String>,
}

impl Watch {
    fn definition() -> ToolDefinition {
        definition(
            WATCH_ID,
            "Watch",
            Point::PerBar,
            vec![Input::Prices, Input::Positions],
            vec![text_table("lines")],
        )
    }

    fn new() -> Self {
        Self::default()
    }
}

impl PerBar for Watch {
    fn begin(&mut self, _context: &Context<'_>) -> Result<(), Refusal> {
        self.lines.clear();
        Ok(())
    }

    fn step(&mut self, bar: &Bar<'_>) {
        self.lines.push(format!("{} {}", bar.index(), bar.prices().len()));
        self.lines.extend(bar.positions().iter().map(|position| format!("{position:?}")));
    }

    fn read(&self) -> Outputs {
        let mut outputs = Outputs::new();
        outputs.table("lines", Table::new().text("series", self.lines.clone()));
        outputs
    }
}

neurotrader_sdk::export_plugin! {
    after_run: [Summary, Ledger, Quotes, Book],
    per_bar: [Running, Tally, Tape, Watch],
    across_runs: [Spread],
}

// ---------------------------------------------------------------------------------------------
// The host's side of a call.

fn call(handle: u64, method: Method, input: &[u8]) -> (i32, AlignedBuffer, usize) {
    let mut buffer = AlignedBuffer::with_capacity(16);
    let mut len = 0usize;
    let send = |buffer: &mut AlignedBuffer, len: &mut usize| unsafe {
        nt_instance_call(
            handle,
            method.as_raw(),
            input.as_ptr(),
            input.len(),
            buffer.as_mut_slice().as_mut_ptr(),
            buffer.capacity(),
            len,
        )
    };
    let mut status = send(&mut buffer, &mut len);
    if status == Status::BufferTooSmall.as_raw() {
        buffer.reserve(len);
        status = send(&mut buffer, &mut len);
    }
    (status, buffer, len)
}

fn outputs_of(handle: u64, method: Method, input: &[u8]) -> Outputs {
    let (status, buffer, len) = call(handle, method, input);
    assert_eq!(status, Status::Ok.as_raw(), "{}", String::from_utf8_lossy(&buffer.as_slice()[..len]));
    tool::decode_outputs(&buffer.as_slice()[..len]).expect("the reply is a frame of outputs")
}

fn instance(id: u128) -> u64 {
    let raw = Uuid::from_u128(id).into_bytes();
    let mut handle = 0u64;
    let status = unsafe { nt_instance_new(raw.as_ptr(), std::ptr::null(), 0, 0, &mut handle) };
    assert_eq!(status, Status::Ok.as_raw());
    handle
}

fn start() -> Timestamp {
    Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap()
}

fn stamps(bars: usize) -> Vec<Timestamp> {
    (0..bars).map(|bar| start() + Duration::days(bar as i64)).collect()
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
        confidence: 0.9,
        parameters,
        seed: 3,
        run,
    }
}

fn trade(day: i64, pnl: Option<f64>, short: bool) -> Trade {
    Trade {
        opened_at: start() + Duration::days(day - 1),
        closed_at: start() + Duration::days(day),
        quantity: 2.0,
        cost: Some(100.0),
        proceeds: None,
        pnl,
        holding_steps: 1,
        short,
    }
}

// ---------------------------------------------------------------------------------------------

#[test]
fn the_manifest_lists_the_tools_and_no_algorithm() {
    let mut buffer = vec![0u8; 16_384];
    let mut len = 0usize;
    let status = unsafe { nt_manifest(buffer.as_mut_ptr(), buffer.len(), &mut len) };
    assert_eq!(status, Status::Ok.as_raw());
    let manifest: Manifest = serde_json::from_slice(&buffer[..len]).expect("the manifest is JSON");

    assert!(manifest.algorithms.is_empty());
    let names: Vec<&str> = manifest.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(
        names,
        ["Summary", "Ledger", "Quotes", "Book", "Running", "Tally", "Tape", "Watch", "Spread"]
    );
    assert_eq!(manifest.tools[4].point, Point::PerBar);

    // The library says which inputs its build hands to a tool, and `positions` is one of them.
    let handed: Vec<&str> = tool::HANDED.iter().map(|input| input.as_str()).collect();
    assert_eq!(manifest.tool_inputs, handed);
    assert!(manifest.hands(Input::Positions) && manifest.hands(Input::Prices));
    assert!(!manifest.hands(Input::Signal), "no host hands the signal over yet");

    // A manifest from before the list is of a build that handed over everything until then, and
    // a manifest with no tool has no list.
    let mut json: Json = serde_json::from_slice(&buffer[..len]).unwrap();
    json.as_object_mut().unwrap().remove("tool_inputs");
    let earlier: Manifest = serde_json::from_value(json).unwrap();
    assert!(earlier.hands(Input::Prices) && earlier.hands(Input::Candidates));
    assert!(!earlier.hands(Input::Positions) && !earlier.hands(Input::Signal));
    let bare = serde_json::to_value(Manifest::new("bare", Vec::new())).unwrap();
    assert!(bare.get("tool_inputs").is_none() && bare.get("tools").is_none());
    // A later build may hand over an input this one has no name for, and is read all the same.
    let mut later = serde_json::to_value(&manifest).unwrap();
    later["tool_inputs"].as_array_mut().unwrap().push(json!("order_book"));
    let later: Manifest = serde_json::from_value(later).unwrap();
    assert!(later.hands(Input::Positions));
}

#[test]
fn a_tool_after_the_run_is_handed_its_inputs_and_returns_every_type() {
    let handle = instance(SUMMARY_ID);
    let timestamps = stamps(4);
    let equity = [100.0, 101.0, 99.0, 104.0];
    let returns = [0.01, -0.02, 0.05];
    let trades = [trade(1, Some(4.5), false), trade(3, None, true)];
    let inputs = Inputs::new(&timestamps).with_equity(&equity).with_returns(&returns).with_trades(&trades);
    let (parameters, run) = (json!({ "scale": 2.0 }), facts(4));
    let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();

    let outputs = outputs_of(handle, Method::ToolCompute, request.as_bytes());

    assert_eq!(outputs.scalar_value("sum"), Some(0.01 + -0.02 + 0.05));
    // The seed, the convention and a parameter, each from the header.
    assert_eq!(outputs.scalar_value("scaled"), Some(2.0 * 3.0 * 4.0));
    let Some(Value::Interval(span)) = outputs.get("span") else {
        panic!("an interval")
    };
    assert_eq!((span.lower, span.upper, span.level, span.method.as_str()), (-0.02, 0.05, 0.9, "range"));
    let Some(Value::Series(doubled)) = outputs.get("doubled") else {
        panic!("a series")
    };
    assert!(doubled[0].is_nan());
    assert_eq!(doubled[1..], [202.0, 198.0, 208.0]);
    let Some(Value::Table(table)) = outputs.get("trades") else {
        panic!("a table")
    };
    let expected = Table::new()
        .times("closed_at", vec![trades[0].closed_at, trades[1].closed_at])
        .text("side", vec!["long".to_owned(), "short".to_owned()])
        .numbers("pnl", vec![4.5, f64::NAN]);
    assert_eq!(table.columns()[..2], expected.columns()[..2]);
    let (_, neurotrader_sdk::analysis::Column::Numbers(pnl)) = &table.columns()[2] else {
        panic!("numbers")
    };
    // A round trip without a profit crosses as one without, and not as zero.
    assert!(pnl[0] == 4.5 && pnl[1].is_nan());
    let Some(Value::Distribution(sample)) = outputs.get("sample") else {
        panic!("a distribution")
    };
    assert_eq!(sample.sample, returns);
    assert_eq!((sample.marks[0].label.as_str(), sample.marks[0].value), ("first", 0.01));
    assert_eq!(outputs.get("ratio"), Some(&Value::Undefined("4 bars at 4".to_owned())));
    // What crossed is what the host holds against the declaration.
    assert_eq!(outputs.conform(&Summary::definition(), 4), Ok(()));

    // The same instance again with other returns and the same stamps: nothing of the first call
    // is left in the answer.
    let returns = [0.5, 0.25, 0.25];
    let inputs = Inputs::new(&timestamps).with_equity(&equity).with_returns(&returns).with_trades(&[]);
    let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();
    let outputs = outputs_of(handle, Method::ToolCompute, request.as_bytes());
    assert_eq!(outputs.scalar_value("sum"), Some(1.0));
    let Some(Value::Table(table)) = outputs.get("trades") else {
        panic!("a table")
    };
    assert_eq!(table.rows(), 0);

    assert_eq!(unsafe { nt_instance_free(handle) }, Status::Ok.as_raw());
    assert_eq!(unsafe { nt_instance_free(handle) }, Status::InvalidHandle.as_raw());
}

fn fill(day: i64, value: Option<f64>, fee: Option<f64>) -> Execution {
    Execution {
        timestamp: start() + Duration::days(day),
        ticker: TickerId::from(Uuid::from_u128(0x0123_4567_89ab_cdef_0011_2233_4455_6677)),
        order: OrderId::from(Uuid::from_u128(0xfedc_ba98_7654_3210_8899_aabb_ccdd_eeff)),
        side: if value.is_some() { OrderSide::Buy } else { OrderSide::Sell },
        price: 250.5,
        quantity: 0.125,
        value,
        fee,
        fee_in_equity: day != 2,
        maker: fee.is_none(),
    }
}

#[test]
fn an_execution_crosses_with_every_field_and_an_unknown_amount_stays_unknown() {
    let handle = instance(LEDGER_ID);
    let timestamps = stamps(3);
    let (parameters, run) = (Json::Null, facts(3));
    let fills = [fill(1, Some(31.3125), Some(0.03)), fill(2, None, None), fill(2, Some(0.0), Some(-0.01))];
    let compute = |fills: &[Execution]| {
        let inputs = Inputs::new(&timestamps).with_fills(fills);
        let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();
        outputs_of(handle, Method::ToolCompute, request.as_bytes())
    };

    let expected = Table::new().text("fill", fills.iter().map(spelled).collect());
    assert_eq!(compute(&fills).get("lines"), Some(&Value::Table(expected)));
    // A run that traded nothing: the input is there and empty, and nothing of the last call is left.
    let Some(Value::Table(none)) = compute(&[]).get("lines").cloned() else {
        panic!("a table")
    };
    assert_eq!(none.rows(), 0);
    unsafe { nt_instance_free(handle) };
}

#[test]
fn the_executions_of_a_bar_follow_its_round_trips() {
    let handle = instance(TALLY_ID);
    let (parameters, run) = (Json::Null, facts(4));
    let begin = tool::encode_begin(&context(&parameters, &run)).unwrap();
    assert_eq!(call(handle, Method::ToolBegin, begin.as_bytes()).0, Status::Ok.as_raw());

    let timestamps = stamps(4);
    let closed = [trade(2, Some(1.0), false)];
    let fills = [fill(2, Some(10.0), Some(0.5)), fill(2, Some(10.0), None), fill(3, Some(10.0), Some(0.25))];
    let mut batch = BarBatch::new();
    batch.push(&Bar::new(0, timestamps[0]).with_trades(&[]).with_fills(&[]));
    batch.push(&Bar::new(1, timestamps[1]).with_trades(&closed).with_fills(&[]));
    batch.push(&Bar::new(2, timestamps[2]).with_trades(&closed).with_fills(&fills[..2]));
    batch.push(&Bar::new(3, timestamps[3]).with_trades(&[]).with_fills(&fills[2..]));
    assert_eq!(call(handle, Method::ToolStep, batch.as_bytes()).0, Status::Ok.as_raw());

    let outputs = outputs_of(handle, Method::ToolRead, &[]);
    assert_eq!(outputs.scalar_value("fees"), Some(0.75));
    assert_eq!(outputs.scalar_value("trades"), Some(2.0));
    assert_eq!(outputs.get("fills"), Some(&Value::Series(vec![0.0, 0.0, 2.0, 1.0])));

    // A batch cut inside the executions of its last bar is refused rather than read short.
    let cut = &batch.as_bytes()[..batch.as_bytes().len() - 8];
    assert_eq!(call(handle, Method::ToolStep, cut).0, Status::InvalidInput.as_raw());
    unsafe { nt_instance_free(handle) };
}

/// A candle in which no two fields are alike.
fn candle(day: i64, seed: f64) -> OHLC {
    let opened = start() + Duration::days(day);
    OHLC::from_f64(
        opened,
        seed + 1.0,
        seed + 2.0,
        seed + 3.0,
        seed + 4.0,
        seed + 5.0,
        opened + Duration::milliseconds(86_399_999),
        seed + 6.0,
        seed as u64 + 7,
        seed + 8.0,
        seed + 9.0,
    )
    .expect("prices a test wrote")
}

fn instrument(seed: u128) -> TickerId {
    TickerId::from(Uuid::from_u128(0x0123_4567_89ab_cdef_0011_2233_4455_0000 + seed))
}

fn lines(outputs: &Outputs) -> Vec<String> {
    let Some(Value::Table(table)) = outputs.get("lines") else {
        panic!("a table")
    };
    match &table.columns()[0].1 {
        Column::Text(cells) => cells.clone(),
        other => panic!("text, not {other:?}"),
    }
}

#[test]
fn the_price_series_cross_in_their_order_with_every_field_of_every_candle() {
    let handle = instance(QUOTES_ID);
    let timestamps = stamps(3);
    let (parameters, run) = (Json::Null, facts(3));
    let compute = |prices: &[PriceSeries<'_>]| {
        let inputs = Inputs::new(&timestamps).with_prices(prices);
        let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();
        lines(&outputs_of(handle, Method::ToolCompute, request.as_bytes()))
    };

    let daily = [candle(0, 10.0), candle(1, 20.0), candle(2, 30.0)];
    let prices = [
        PriceSeries::new(instrument(2), Interval::OneDay, &daily[..]),
        // The same instrument again at another interval, then one that had no candle.
        PriceSeries::new(instrument(2), Interval::OneMonth, vec![candle(0, 40.0)]),
        PriceSeries::new(instrument(1), Interval::OneWeek, vec![]),
    ];
    assert_eq!(compute(&prices), prices.iter().map(written).collect::<Vec<_>>());
    // Nothing of the last call is left.
    assert_eq!(compute(&[]), Vec::<String>::new());
    unsafe { nt_instance_free(handle) };
}

#[test]
fn the_candles_of_a_bar_follow_its_executions() {
    let handle = instance(TAPE_ID);
    let (parameters, run) = (Json::Null, facts(2));
    let begin = tool::encode_begin(&context(&parameters, &run)).unwrap();
    assert_eq!(call(handle, Method::ToolBegin, begin.as_bytes()).0, Status::Ok.as_raw());

    let timestamps = stamps(2);
    let fills = [fill(1, Some(10.0), Some(0.5))];
    let daily = [candle(0, 10.0), candle(1, 20.0)];
    let on = |bar: usize, whole: bool| {
        [
            PriceSeries::new(instrument(1), Interval::OneDay, &daily[bar..bar + 1]),
            PriceSeries::new(instrument(1), Interval::ThreeDays, if whole { &daily[..1] } else { &[] }),
        ]
    };
    let (first, second) = (on(0, false), on(1, true));
    let mut batch = BarBatch::new();
    batch.push(&Bar::new(0, timestamps[0]).with_fills(&[]).with_prices(&first));
    batch.push(&Bar::new(1, timestamps[1]).with_fills(&fills).with_prices(&second));
    assert_eq!(call(handle, Method::ToolStep, batch.as_bytes()).0, Status::Ok.as_raw());

    let mut expected = vec!["0 0".to_owned()];
    expected.extend(first.iter().map(written));
    expected.push("1 1".to_owned());
    expected.extend(second.iter().map(written));
    assert_eq!(lines(&outputs_of(handle, Method::ToolRead, &[])), expected);

    // A batch cut inside the candles of its last bar is refused rather than read short.
    let cut = &batch.as_bytes()[..batch.as_bytes().len() - 8];
    assert_eq!(call(handle, Method::ToolStep, cut).0, Status::InvalidInput.as_raw());
    unsafe { nt_instance_free(handle) };
}

fn asset(seed: u128) -> AssetId {
    AssetId::from(Uuid::from_u128(0x0a55_e700_0000_0000_0000_0000_0000_0000 + seed))
}

#[test]
fn the_position_series_cross_with_what_is_held_what_is_owed_and_a_rate_that_may_be_absent() {
    let handle = instance(BOOK_ID);
    let timestamps = stamps(3);
    let (parameters, run) = (Json::Null, facts(3));
    let compute = |positions: &[PositionSeries<'_>]| {
        let inputs = Inputs::new(&timestamps).with_positions(positions);
        let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();
        lines(&outputs_of(handle, Method::ToolCompute, request.as_bytes()))
    };

    let held = [0.5, 0.5, 0.0];
    let positions = [
        // Held on two bars and sold on the third, where it has no rate any more.
        PositionSeries::new(asset(1), &held[..], vec![0.0; 3], vec![100.0, 110.0, f64::NAN]),
        // Owed and never held, an asset the broker had no rate for on any bar.
        PositionSeries::new(asset(2), vec![0.0; 3], vec![2.0, 2.0, 2.5], vec![f64::NAN; 3]),
    ];
    let written: Vec<String> = positions.iter().map(|series| format!("{series:?}")).collect();
    assert!(written[0].contains("NaN") && written[1].contains("2.5"));
    assert_eq!(compute(&positions), written);
    // A run that never left cash has no series, and nothing of the last call is left.
    assert_eq!(compute(&[]), Vec::<String>::new());
    unsafe { nt_instance_free(handle) };
}

#[test]
fn two_position_series_are_equal_where_they_agree_on_every_bar_and_an_absent_rate_is_an_absent_rate() {
    let series = |held: f64, rate: f64| PositionSeries::new(asset(1), vec![held, 0.0], vec![0.0, 0.0], vec![rate, f64::NAN]);
    assert_eq!(series(0.5, 100.0), series(0.5, 100.0));
    assert_eq!(series(0.5, f64::NAN), series(0.5, f64::NAN));
    assert_ne!(series(0.5, 100.0), series(0.5, 101.0));
    assert_ne!(series(0.5, 100.0), series(0.25, 100.0));
    assert_ne!(series(0.5, 100.0), series(0.5, f64::NAN));
    let other = PositionSeries::new(asset(2), vec![0.5, 0.0], vec![0.0, 0.0], vec![100.0, f64::NAN]);
    assert_ne!(series(0.5, 100.0), other);
}

#[test]
#[should_panic(expected = "the series of a position are of 2, 2 and 1 bars")]
fn the_series_of_a_position_are_of_one_length() {
    let _ = PositionSeries::new(asset(1), vec![0.5, 0.5], vec![0.0, 0.0], vec![100.0]);
}

#[test]
fn the_positions_of_a_bar_follow_its_candles() {
    let handle = instance(WATCH_ID);
    let (parameters, run) = (Json::Null, facts(3));
    let begin = tool::encode_begin(&context(&parameters, &run)).unwrap();
    assert_eq!(call(handle, Method::ToolBegin, begin.as_bytes()).0, Status::Ok.as_raw());

    let timestamps = stamps(3);
    let daily = [candle(0, 10.0), candle(1, 20.0), candle(2, 30.0)];
    let on = |bar: usize| [PriceSeries::new(instrument(1), Interval::OneDay, &daily[bar..bar + 1])];
    let (first, second, third) = (on(0), on(1), on(2));
    let held = [
        Position {
            asset: asset(1),
            held: 0.5,
            owed: 0.0,
            rate: Some(100.0),
        },
        Position {
            asset: asset(2),
            held: 0.0,
            owed: 2.0,
            rate: None,
        },
    ];
    let mut batch = BarBatch::new();
    // All cash, then two positions, then one of them: an asset comes and goes.
    batch.push(&Bar::new(0, timestamps[0]).with_prices(&first).with_positions(&[]));
    batch.push(&Bar::new(1, timestamps[1]).with_prices(&second).with_positions(&held));
    batch.push(&Bar::new(2, timestamps[2]).with_prices(&third).with_positions(&held[1..]));
    assert_eq!(call(handle, Method::ToolStep, batch.as_bytes()).0, Status::Ok.as_raw());

    let expected = vec![
        "0 1".to_owned(),
        "1 1".to_owned(),
        format!("{:?}", held[0]),
        format!("{:?}", held[1]),
        "2 1".to_owned(),
        format!("{:?}", held[1]),
    ];
    assert_eq!(lines(&outputs_of(handle, Method::ToolRead, &[])), expected);

    // A batch cut inside the positions of its last bar is refused rather than read short.
    let cut = &batch.as_bytes()[..batch.as_bytes().len() - 8];
    assert_eq!(call(handle, Method::ToolStep, cut).0, Status::InvalidInput.as_raw());
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_tool_that_refuses_says_why() {
    let handle = instance(SUMMARY_ID);
    let timestamps = stamps(2);
    let inputs = Inputs::new(&timestamps).with_equity(&[1.0, 1.0]).with_returns(&[0.0]).with_trades(&[]);
    let (parameters, run) = (Json::Null, facts(2));
    let request = tool::encode_compute(&inputs, &context(&parameters, &run)).unwrap();

    let (status, buffer, len) = call(handle, Method::ToolCompute, request.as_bytes());

    assert_eq!(status, Status::Refused.as_raw());
    assert_eq!(&buffer.as_slice()[..len], b"the parameter `scale` is not a number");
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_tool_per_bar_takes_its_bars_in_batches_and_is_read_between_them() {
    let handle = instance(RUNNING_ID);
    let (parameters, run) = (Json::Null, facts(4));
    let begin = tool::encode_begin(&context(&parameters, &run)).unwrap();
    assert_eq!(call(handle, Method::ToolBegin, begin.as_bytes()).0, Status::Ok.as_raw());

    let timestamps = stamps(4);
    let closed = [trade(2, Some(1.0), false)];
    let bar = |index: usize, period_return: Option<f64>| {
        Bar::new(index, timestamps[index])
            .with_equity(100.0 + index as f64)
            .with_period_return(period_return)
            .with_trades(if index == 2 { &closed } else { &[] })
    };

    let mut batch = BarBatch::new();
    batch.push(&bar(0, None));
    batch.push(&bar(1, Some(0.25)));
    let (status, _, len) = call(handle, Method::ToolStep, batch.as_bytes());
    assert_eq!((status, len), (Status::Ok.as_raw(), 0));

    let outputs = outputs_of(handle, Method::ToolRead, &[]);
    assert_eq!(outputs.scalar_value("sum"), Some(0.25));
    let Some(Value::Series(equity)) = outputs.get("equity") else {
        panic!("a series")
    };
    assert_eq!(equity[..2], [100.0, 101.0]);
    assert!(equity[2].is_nan() && equity[3].is_nan());

    batch.clear();
    batch.push(&bar(2, Some(0.5)));
    batch.push(&bar(3, None));
    assert_eq!(batch.len(), 2);
    assert_eq!(call(handle, Method::ToolStep, batch.as_bytes()).0, Status::Ok.as_raw());
    let outputs = outputs_of(handle, Method::ToolRead, &[]);
    assert_eq!(outputs.scalar_value("sum"), Some(0.75));
    assert_eq!(outputs.scalar_value("trades"), Some(1.0));
    assert!(outputs.conform(&Running::definition(), 4).is_ok());

    // A second replay starts from nothing, and a refusal at `begin` carries its message.
    assert_eq!(call(handle, Method::ToolBegin, begin.as_bytes()).0, Status::Ok.as_raw());
    assert_eq!(outputs_of(handle, Method::ToolRead, &[]).scalar_value("sum"), Some(0.0));
    let parameters = json!({ "refuse": true });
    let refused = tool::encode_begin(&context(&parameters, &run)).unwrap();
    let (status, buffer, len) = call(handle, Method::ToolBegin, refused.as_bytes());
    assert_eq!(status, Status::Refused.as_raw());
    assert_eq!(&buffer.as_slice()[..len], b"the step asked to be refused");
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_tool_across_runs_is_handed_the_candidates() {
    let handle = instance(SPREAD_ID);
    let (first, second, third) = ([0.1, 0.1], [0.3, 0.3], [0.0, 0.2]);
    let period_ends = stamps(2);
    let risk_free = [0.01, 0.01];
    let candidates = Candidates::new(9, vec![&first, &second, &third])
        .with_selected(1)
        .with_period_ends(&period_ends)
        .with_risk_free(&risk_free);
    let (parameters, run) = (Json::Null, facts(3));
    let request = tool::encode_candidates(&candidates, &context(&parameters, &run)).unwrap();

    let outputs = outputs_of(handle, Method::ToolCompute, request.as_bytes());

    let mean = (0.2 + 0.6 + 0.2) / 3.0;
    assert_eq!(outputs.scalar_value("lead"), Some(0.6 - mean - 0.01));
    // Nine tried, and the two stamps that crossed.
    assert_eq!(outputs.scalar_value("tried"), Some(11.0));

    let unchosen = Candidates::new(3, vec![&first, &second, &third]);
    let request = tool::encode_candidates(&unchosen, &context(&parameters, &run)).unwrap();
    let outputs = outputs_of(handle, Method::ToolCompute, request.as_bytes());
    assert_eq!(outputs.get("lead"), Some(&Value::Undefined("no candidate was chosen".to_owned())));
    assert_eq!(outputs.scalar_value("tried"), Some(3.0));
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_method_of_another_point_and_a_payload_that_is_no_frame_are_refused() {
    let after_run = instance(SUMMARY_ID);
    let per_bar = instance(RUNNING_ID);

    // A method the instance's point does not have, and an algorithm's method on a tool.
    assert_eq!(call(after_run, Method::ToolRead, &[]).0, Status::UnknownMethod.as_raw());
    assert_eq!(call(per_bar, Method::ToolCompute, &[]).0, Status::UnknownMethod.as_raw());
    assert_eq!(call(after_run, Method::Parameters, &[]).0, Status::UnknownMethod.as_raw());

    // No frame at all, a header that describes more than was sent, and a batch cut short.
    assert_eq!(call(after_run, Method::ToolCompute, &[]).0, Status::InvalidInput.as_raw());
    let (status, buffer, len) = call(after_run, Method::ToolCompute, bytemuck_free(&[400u64, 0]));
    assert_eq!(status, Status::InvalidInput.as_raw());
    assert!(String::from_utf8_lossy(&buffer.as_slice()[..len]).contains("header describes"));
    let mut batch = BarBatch::new();
    batch.push(&Bar::new(0, start()).with_equity(1.0));
    let bytes = batch.as_bytes();
    assert_eq!(
        call(per_bar, Method::ToolStep, &bytes[..bytes.len() - 8]).0,
        Status::InvalidInput.as_raw()
    );

    // A tool this library does not publish.
    let raw = Uuid::from_u128(0x9999).into_bytes();
    let mut handle = 0u64;
    let status = unsafe { nt_instance_new(raw.as_ptr(), std::ptr::null(), 0, 0, &mut handle) };
    assert_eq!(status, Status::UnknownAlgorithm.as_raw());

    unsafe { nt_instance_free(after_run) };
    unsafe { nt_instance_free(per_bar) };
}

/// Words as the bytes they are, which a `u64` slice keeps 8-aligned.
fn bytemuck_free(words: &'static [u64]) -> &'static [u8] {
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 8) }
}

#[test]
fn a_reply_that_does_not_fit_reports_the_length_and_is_computed_again() {
    let handle = instance(SPREAD_ID);
    let returns = [0.1, 0.2];
    let (parameters, run) = (Json::Null, facts(3));
    let request = tool::encode_candidates(&Candidates::new(1, vec![&returns]).with_selected(0), &context(&parameters, &run)).unwrap();

    let mut len = 0usize;
    let status = unsafe {
        nt_instance_call(
            handle,
            Method::ToolCompute.as_raw(),
            request.as_bytes().as_ptr(),
            request.as_bytes().len(),
            std::ptr::null_mut(),
            0,
            &mut len,
        )
    };
    assert_eq!(status, Status::BufferTooSmall.as_raw());
    assert!(len > 0 && len.is_multiple_of(8));

    let outputs = outputs_of(handle, Method::ToolCompute, request.as_bytes());
    assert_eq!(outputs.scalar_value("tried"), Some(1.0));
    unsafe { nt_instance_free(handle) };
}

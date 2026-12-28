// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The generated exports, driven the way the engine will drive them.
//!
//! `export_algorithms!` produces `extern "C"` symbols, and a macro is only checked when it is
//! expanded — so a library that does not expand it somewhere is a library whose FFI has never been
//! compiled. Expanding it into a test binary costs nothing and exercises the real thing: the same
//! generated functions, called through the same signatures, over the same buffers.
//!
//! What is deliberately *not* here is a `cdylib` and a `dlopen`. That is the host's half, and it
//! belongs to the engine's test suite; everything below the symbol boundary is what this crate owns.

use std::collections::{HashMap, HashSet};

use neurotrader_market_data::{AssetId, Ticker, TickerId};
use serde_json::{Value, json};
use uuid::Uuid;

use neurotrader_sdk::abi::{Manifest, Method, NtAccount, NtLiability, SetupRequest, Status, frame};
use neurotrader_sdk::prelude::*;
use neurotrader_sdk::quant::OHLC;

/// The id is fixed rather than minted, because it is what `nt_instance_new` addresses and the test
/// has to be able to ask for the wrong one too.
const TOY_ID: u128 = 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10;

/// An algorithm with just enough behaviour to prove a call arrived: it buys once, on the candle its
/// parameter names, and reports what it was handed so the test can check the arrays crossed intact.
#[derive(Clone, Default)]
struct Toy {
    buy_on: u64,
    seen: u64,
    seed: u64,
    holdings_seen: usize,
    orders_seen: usize,
    fills_seen: usize,
    /// The margin level the last step showed, so the test can check the account crossed.
    margin_level_seen: f64,
    levels_seen: usize,
    /// The free balance the last step showed, as text, so the test can check it crossed exactly.
    balance_seen: Option<String>,
    /// The tick the host supplied for the ticker, and whether it had arrived when `setup` ran.
    tick_seen: Option<String>,
    rules_came_first: bool,
}

impl Toy {
    fn definition() -> Definition {
        Definition {
            id: AlgorithmId::from(Uuid::from_u128(TOY_ID)),
            name: "Toy".to_owned(),
            description: "Buys once, on a candle of its choosing.".to_owned(),
            category: HashSet::from([Category::Test]),
            parameter_schema: Some(json!({ "type": "object" })),
            indicators: None,
            slots: None,
            host_indicators: false,
        }
    }

    fn new(parameters: Option<Value>) -> Self {
        let buy_on = parameters
            .as_ref()
            .and_then(|value| value.get("buy_on"))
            .and_then(Value::as_u64)
            .unwrap_or(1);
        Self { buy_on, ..Self::default() }
    }
}

impl Adapter for Toy {
    fn definition(&self) -> &Definition {
        // A leak, and acceptable in a test double: the trait wants a reference to something the
        // instance owns, and a real algorithm keeps its definition in a field.
        Box::leak(Box::new(Toy::definition()))
    }

    fn parameters(&self) -> Option<Value> {
        Some(json!({ "buy_on": self.buy_on }))
    }

    fn seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    fn validate(&self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        if tickers.is_empty() {
            return Err(AlgorithmError::ValidationError("this toy needs a ticker".to_owned()));
        }
        Ok(())
    }

    fn rules(&mut self, rules: &HashMap<TickerId, InstrumentRules>) {
        self.tick_seen = rules.values().next().and_then(|rules| rules.price_tick).map(|tick| tick.to_string());
    }

    fn setup(&mut self, _tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        self.seen = 0;
        self.rules_came_first = self.tick_seen.is_some();
        Ok(())
    }

    fn step(
        &mut self,
        holdings: &HashMap<AssetId, Holding>,
        open_orders: &[Order],
        market_state: &HashMap<TickerId, OHLC>,
        account: &AccountView,
    ) -> Vec<Action> {
        self.seen += 1;
        self.holdings_seen = holdings.len();
        self.balance_seen = holdings.values().next().map(|holding| holding.free().to_string());
        self.orders_seen = open_orders.len();
        self.margin_level_seen = account.margin_level;
        self.levels_seen = account.terms.as_ref().map(|terms| terms.leverage_levels.len()).unwrap_or(0);
        if self.seen != self.buy_on {
            return vec![];
        }
        let Some(ticker) = market_state.keys().next() else {
            return vec![];
        };
        vec![Action::SubmitOrder {
            initiator: AlgorithmInstanceId::default(),
            order: Order::new_market_order(*ticker, OrderSide::Buy, Decimal::ONE, TimeInForce::GoodTillCanceled),
        }]
    }

    fn fills(&mut self, fills: &[neurotrader_sdk::trading::FillReport]) {
        self.fills_seen += fills.len();
    }

    fn store_state(&self) -> Option<Value> {
        Some(json!({
            "seen": self.seen,
            "seed": self.seed,
            "fills": self.fills_seen,
            "margin_level": self.margin_level_seen,
            "levels": self.levels_seen,
            "balance": self.balance_seen,
            "tick": self.tick_seen,
            "rules_came_first": self.rules_came_first,
        }))
    }

    fn restore_state(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        self.seen = state
            .get("seen")
            .and_then(Value::as_u64)
            .ok_or_else(|| AlgorithmError::ValidationError("no seen".to_owned()))?;
        Ok(())
    }
}

neurotrader_sdk::export_algorithms!(Toy);

// ---------------------------------------------------------------------------------------------
// The host's side of a call, written once so the tests below read as the sequence they describe.
// ---------------------------------------------------------------------------------------------

/// Calls one method, growing the buffer once if the plugin says it must — which is the whole of the
/// no-allocation-crosses protocol, from the caller's end.
fn call(handle: u64, method: Method, input: &[u8]) -> (i32, Vec<u8>) {
    call_raw(handle, method.as_raw(), input)
}

/// The same, by tag rather than by name — which is how a host built against a later SDK would reach
/// a method this build has no variant for.
fn call_raw(handle: u64, method: u32, input: &[u8]) -> (i32, Vec<u8>) {
    let mut buffer = frame::AlignedBuffer::with_capacity(64);
    let mut len = 0usize;

    let mut status = unsafe {
        nt_instance_call(
            handle,
            method,
            input.as_ptr(),
            input.len(),
            buffer.as_mut_slice().as_mut_ptr(),
            buffer.capacity(),
            &mut len,
        )
    };
    if status == Status::BufferTooSmall.as_raw() {
        buffer.reserve(len);
        status = unsafe {
            nt_instance_call(
                handle,
                method,
                input.as_ptr(),
                input.len(),
                buffer.as_mut_slice().as_mut_ptr(),
                buffer.capacity(),
                &mut len,
            )
        };
    }
    (status, buffer.as_slice()[..len].to_vec())
}

fn manifest() -> Manifest {
    let mut buffer = vec![0u8; 4096];
    let mut len = 0usize;
    let status = unsafe { nt_manifest(buffer.as_mut_ptr(), buffer.len(), &mut len) };
    assert_eq!(status, Status::Ok.as_raw());
    serde_json::from_slice(&buffer[..len]).expect("the manifest is JSON")
}

fn new_instance(id: Uuid, parameters: Option<Value>, seed: u64) -> Result<u64, i32> {
    let raw = id.into_bytes();
    let params = parameters.map(|value| serde_json::to_vec(&value).unwrap()).unwrap_or_default();
    let mut handle = 0u64;
    let status = unsafe { nt_instance_new(raw.as_ptr(), params.as_ptr(), params.len(), seed, &mut handle) };
    if status == Status::Ok.as_raw() { Ok(handle) } else { Err(status) }
}

/// What `Setup` carries: the ticker the run resolved, and the rules of its instrument.
fn setup_json() -> Vec<u8> {
    // One real ticker from the catalog: `setup` takes the tickers the run resolved, and building one
    // by hand would be testing this file's idea of a ticker rather than the wire.
    let catalog = neurotrader_market_data::Catalog;
    let ticker = catalog.tickers().first().expect("the catalog has tickers").clone();
    let rules = InstrumentRules {
        price_tick: Some("0.01".parse().unwrap()),
        quantity_step: Some("0.00001".parse().unwrap()),
        notional_min: Some("5".parse().unwrap()),
        ..InstrumentRules::none()
    };
    let request = SetupRequest {
        rules: HashMap::from([(*ticker.id(), rules)]),
        tickers: vec![ticker],
        series: Vec::new(),
    };
    serde_json::to_vec(&request).expect("a setup request is serializable")
}

// ---------------------------------------------------------------------------------------------

#[test]
fn the_library_reports_the_abi_it_was_built_against() {
    assert_eq!(nt_abi_version(), neurotrader_sdk::abi::ABI_VERSION);
}

/// A release has an entry in the changelog, and the README shows how to depend on it by its tag.
#[test]
fn the_documents_name_the_version_of_this_release() {
    let version = neurotrader_sdk::abi::SDK_VERSION;
    assert!(
        include_str!("../CHANGELOG.md").contains(&format!("\n## {version}\n")),
        "CHANGELOG.md has no entry for {version}"
    );
    assert!(
        include_str!("../README.md").contains(&format!("tag = \"v{version}\"")),
        "README.md does not name the tag of {version}"
    );
}

#[test]
fn the_manifest_lists_every_algorithm_the_library_publishes() {
    let manifest = manifest();

    assert_eq!(manifest.abi_version, neurotrader_sdk::abi::ABI_VERSION);
    assert_eq!(manifest.sdk_version, neurotrader_sdk::abi::SDK_VERSION);
    assert_eq!(manifest.algorithms.len(), 1);
    assert_eq!(manifest.algorithms[0].id, AlgorithmId::from(Uuid::from_u128(TOY_ID)));
    assert_eq!(manifest.algorithms[0].name, "Toy");
}

/// The first call the host makes with a buffer it guessed at. It must be told the length, not given
/// a truncated answer.
#[test]
fn a_buffer_too_small_reports_the_length_needed_and_writes_nothing() {
    let mut tiny = [0u8; 4];
    let mut len = 0usize;

    let status = unsafe { nt_manifest(tiny.as_mut_ptr(), tiny.len(), &mut len) };

    assert_eq!(status, Status::BufferTooSmall.as_raw());
    assert!(len > tiny.len(), "the host is told how much to grow to");
    assert_eq!(tiny, [0u8; 4], "nothing is written into a buffer that will not hold the answer");
}

#[test]
fn an_algorithm_this_library_does_not_publish_is_refused() {
    let status = new_instance(Uuid::from_u128(0xdead_beef), None, 1).unwrap_err();
    assert_eq!(status, Status::UnknownAlgorithm.as_raw());
}

#[test]
fn an_instance_takes_its_parameters_and_its_seed() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), Some(json!({ "buy_on": 3 })), 99).expect("the toy is published");

    let (status, payload) = call(handle, Method::Parameters, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    let parameters: Value = serde_json::from_slice(&payload).expect("parameters are JSON");
    assert_eq!(parameters["buy_on"], 3);

    // The seed is applied before anything else the instance does, so it is already in the state the
    // instance would save.
    let (status, payload) = call(handle, Method::StoreState, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    let state: Value = serde_json::from_slice(&payload).expect("state is JSON");
    assert_eq!(state["algorithm"]["seed"], 99);

    assert_eq!(unsafe { nt_instance_free(handle) }, Status::Ok.as_raw());
}

/// An algorithm with no parameters is handed nothing, not a JSON `null` it would have to tell apart
/// from a parameter someone set to null.
#[test]
fn absent_parameters_cross_as_an_empty_payload() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");
    let (status, payload) = call(handle, Method::Indicators, &[]);

    assert_eq!(status, Status::Ok.as_raw());
    assert!(payload.is_empty(), "an algorithm that declares no indicators sends no document");

    unsafe { nt_instance_free(handle) };
}

/// The algorithm's own refusal, carried as its message rather than reduced to a code — and the
/// status says it was the strategy that refused, not the boundary that failed.
#[test]
fn an_algorithm_that_refuses_says_why() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");

    let (status, payload) = call(handle, Method::Validate, b"[]");

    assert_eq!(status, Status::Refused.as_raw());
    assert!(
        String::from_utf8_lossy(&payload).contains("this toy needs a ticker"),
        "the message is the algorithm's own"
    );

    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_step_carries_the_arrays_across_and_brings_actions_back() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), Some(json!({ "buy_on": 1 })), 7).expect("the toy is published");
    let tickers = setup_json();
    assert_eq!(call(handle, Method::Setup, &tickers).0, Status::Ok.as_raw());

    let ticker = TickerId::from(Uuid::from_u128(42));
    let candles = [neurotrader_sdk::abi::NtCandle::new(&ticker, &OHLC::one())];
    // A balance no `f64` holds: what the algorithm reads is this figure and not the nearest one.
    let balance: Decimal = "1000.12345678901234567".parse().unwrap();
    let holdings = [neurotrader_sdk::abi::NtHolding::new(
        &AssetId::from(Uuid::from_u128(7)),
        &Holding::new(balance),
    )];

    let view = AccountView {
        assets: Decimal::from(1_000),
        liabilities: Decimal::from(400),
        equity: Decimal::from(600),
        margin_level: 2.5,
        margin_call: false,
        liquidated: false,
        borrowings: HashMap::from([(
            AssetId::from(Uuid::from_u128(7)),
            neurotrader_sdk::trading::Liability {
                borrowed: Decimal::from(400),
                interest: Decimal::ZERO,
            },
        )]),
        terms: Some(neurotrader_sdk::trading::MarginTerms {
            leverage_levels: vec![2.0, 3.0],
            margin_call_level: 1.3,
            normal_level: 1.5,
            liquidation_level: 1.1,
        }),
        settlement: None,
    };
    let account = NtAccount::new(&view);
    let liabilities: Vec<NtLiability> = view
        .borrowings
        .iter()
        .map(|(asset, liability)| NtLiability::new(asset, liability))
        .collect();

    let mut request = frame::AlignedBuffer::with_capacity(frame::request_len(1, 1, 0, 1));
    let written = frame::encode_request(&candles, &holdings, &[], &account, &liabilities, request.as_mut_slice()).expect("sized for it");

    let (status, payload) = call(handle, Method::Step, &request.as_slice()[..written]);
    assert_eq!(status, Status::Ok.as_raw());

    let words = aligned(&payload);
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr() as *const u8, payload.len()) };
    let (actions, values) = frame::decode_reply(bytes).expect("the plugin's own reply");
    assert_eq!(actions.len(), 1, "the toy buys on its first candle");
    assert_eq!(actions[0].kind, neurotrader_sdk::abi::record::tag::ACTION_SUBMIT);
    assert_eq!(actions[0].ticker, ticker.0.into_bytes(), "the ticker it saw is the ticker it traded");
    assert_eq!(actions[0].quantity.value("quantity"), Ok(Decimal::ONE));
    assert!(actions[0].limit_price.is_absent(), "a market order names no price");
    assert!(values.is_empty(), "an algorithm that declares no indicators reports no values");

    // The account crossed beside the arrays: the toy saw the margin level and the two levels on offer.
    let (status, payload) = call(handle, Method::StoreState, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    let state: Value = serde_json::from_slice(&payload).expect("state is JSON");
    assert_eq!(state["algorithm"]["margin_level"], 2.5);
    assert_eq!(state["algorithm"]["levels"], 2);
    assert_eq!(
        state["algorithm"]["balance"], "1000.12345678901234567",
        "the balance crossed digit for digit"
    );

    unsafe { nt_instance_free(handle) };
}

/// The rules of an instrument cross in `Setup`, as text, and reach the algorithm before its `setup`
/// runs, so that it can size from them there. A step that leaves out the account record, or a
/// `Setup` that is the bare list of tickers of the version before this one, is refused.
#[test]
fn the_rules_reach_the_algorithm_before_its_setup() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");

    let payload: Value = serde_json::from_slice(&setup_json()).unwrap();
    let rules = payload["rules"].as_object().expect("the rules are keyed by ticker");
    assert_eq!(
        rules.values().next().unwrap()["price_tick"],
        "0.01",
        "an amount in the rules is text: {payload}"
    );
    assert!(
        rules.values().next().unwrap().get("price_max").is_none(),
        "a rule the venue does not have is left out"
    );

    assert_eq!(call(handle, Method::Setup, &setup_json()).0, Status::Ok.as_raw());
    let (_, state) = call(handle, Method::StoreState, &[]);
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(state["algorithm"]["tick"], "0.01");
    assert_eq!(state["algorithm"]["rules_came_first"], true);

    let bare = serde_json::to_vec(&payload["tickers"]).unwrap();
    assert_eq!(call(handle, Method::Setup, &bare).0, Status::InvalidInput.as_raw());

    let candles = [neurotrader_sdk::abi::NtCandle::new(&TickerId::from(Uuid::from_u128(42)), &OHLC::one())];
    let mut request = frame::AlignedBuffer::with_capacity(frame::request_len(1, 0, 0, 0));
    let written =
        frame::encode_request(&candles, &[], &[], &NtAccount::new(&AccountView::default()), &[], request.as_mut_slice()).expect("sized for it");
    let without_account = &request.as_slice()[..written - size_of::<NtAccount>()];
    assert_eq!(call(handle, Method::Step, without_account).0, Status::InvalidInput.as_raw());

    unsafe { nt_instance_free(handle) };
}

/// `Step` is the only method that changes the algorithm, so the buffer-too-small retry must serve
/// the reply that was already computed rather than run the candle again.
///
/// This is not hypothetical: the toy buys on a candle it counts to, and a retry that re-ran it would
/// skip straight past that candle and buy nothing — which is precisely how this was found.
#[test]
fn a_step_whose_reply_did_not_fit_is_not_run_a_second_time() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), Some(json!({ "buy_on": 1 })), 7).expect("the toy is published");
    call(handle, Method::Setup, &setup_json());

    let candles = [neurotrader_sdk::abi::NtCandle::new(&TickerId::from(Uuid::from_u128(42)), &OHLC::one())];
    let mut request = frame::AlignedBuffer::with_capacity(frame::request_len(1, 0, 0, 0));
    let written =
        frame::encode_request(&candles, &[], &[], &NtAccount::new(&AccountView::default()), &[], request.as_mut_slice()).expect("sized for it");
    let request = &request.as_slice()[..written];

    // A buffer that cannot hold one action, so the first attempt must come back short.
    let mut tiny = frame::AlignedBuffer::with_capacity(16);
    let mut len = 0usize;
    let short = unsafe {
        nt_instance_call(
            handle,
            Method::Step.as_raw(),
            request.as_ptr(),
            request.len(),
            tiny.as_mut_slice().as_mut_ptr(),
            tiny.capacity(),
            &mut len,
        )
    };
    assert_eq!(short, Status::BufferTooSmall.as_raw());
    assert_eq!(len, frame::reply_len(1, 0), "the length needed is the reply it already computed");

    // The retry, which must deliver that same reply.
    let (status, payload) = call(handle, Method::Step, request);
    assert_eq!(status, Status::Ok.as_raw());
    let words = aligned(&payload);
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr() as *const u8, payload.len()) };
    let (actions, _) = frame::decode_reply(bytes).expect("the plugin's own reply");
    assert_eq!(actions.len(), 1, "the candle happened once, and its one action survived the retry");

    // And the candle really did only happen once: the toy buys on its first and never again.
    let (_, payload) = call(handle, Method::Step, request);
    let words = aligned(&payload);
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr() as *const u8, payload.len()) };
    let (actions, _) = frame::decode_reply(bytes).expect("the plugin's own reply");
    assert!(actions.is_empty(), "the next candle is the toy's second, not its third");

    unsafe { nt_instance_free(handle) };
}

/// The reply is read back out of a fresh aligned buffer: `Vec<u8>` is 1-aligned, which is exactly
/// the mistake the alignment check exists to catch, and a test that fell into it would be testing
/// the check rather than the reply.
fn aligned(payload: &[u8]) -> Vec<u64> {
    let mut words = vec![0u64; payload.len().div_ceil(8)];
    unsafe { std::ptr::copy_nonoverlapping(payload.as_ptr(), words.as_mut_ptr() as *mut u8, payload.len()) };
    words
}

#[test]
fn state_goes_out_and_comes_back() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");
    let tickers = setup_json();
    call(handle, Method::Setup, &tickers);

    let saved = json!({ "algorithm": { "seen": 12, "seed": 1 } });
    let payload = serde_json::to_vec(&saved).unwrap();
    assert_eq!(call(handle, Method::RestoreState, &payload).0, Status::Ok.as_raw());

    let (status, out) = call(handle, Method::StoreState, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    let state: Value = serde_json::from_slice(&out).expect("state is JSON");
    assert_eq!(state["algorithm"]["seen"], 12, "the instance came back where it left off");

    unsafe { nt_instance_free(handle) };
}

/// A host built against a later SDK may ask for a method this plugin was never compiled to answer.
/// That is not a fault and must not be reported as one.
#[test]
fn a_method_this_library_does_not_know_is_not_a_fault() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");

    let (status, _) = call_raw(handle, 9_999, &[]);

    assert_eq!(status, Status::UnknownMethod.as_raw());
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_handle_that_was_never_issued_is_refused() {
    let mut len = 0usize;
    let status = unsafe { nt_instance_call(0, Method::Parameters.as_raw(), std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut len) };
    assert_eq!(status, Status::InvalidHandle.as_raw());
}

/// The one double-free this design can catch: the magic word is cleared before the box is dropped,
/// so a second free sees a handle that is no longer an instance rather than dropping freed memory.
#[test]
fn freeing_the_same_handle_twice_is_refused_the_second_time() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");

    assert_eq!(unsafe { nt_instance_free(handle) }, Status::Ok.as_raw());
    assert_eq!(unsafe { nt_instance_free(handle) }, Status::InvalidHandle.as_raw());
}

/// `Fills` is the second method that speaks records: the host sends the executions since the last
/// step, the algorithm takes them through its provided `fills`, and nothing comes back. A tag this
/// build has no name for is `UnknownMethod`, which is what a plugin built before `Fills` answers.
#[test]
fn fills_reach_the_algorithm_and_an_unknown_tag_is_refused_by_name() {
    let handle = new_instance(Uuid::from_u128(TOY_ID), None, 1).expect("the toy is published");
    assert_eq!(call(handle, Method::Setup, &setup_json()).0, Status::Ok.as_raw());

    let report = neurotrader_sdk::trading::FillReport {
        order: neurotrader_sdk::trading::OrderId::new(),
        parent: None,
        ticker: TickerId::from(Uuid::from_u128(42)),
        side: OrderSide::Buy,
        fill: neurotrader_sdk::trading::Fill {
            price: Decimal::from(100),
            quantity: Decimal::ONE,
            fee: "0.1".parse().unwrap(),
            fee_asset: AssetId::from(Uuid::from_u128(7)),
            timestamp: chrono::Utc::now(),
        },
    };
    let records = [neurotrader_sdk::abi::NtFill::new(&report), neurotrader_sdk::abi::NtFill::new(&report)];
    let mut payload = frame::AlignedBuffer::with_capacity(frame::fills_len(2));
    let written = frame::encode_fills(&records, payload.as_mut_slice()).expect("sized for two");

    let (status, reply) = call(handle, Method::Fills, &payload.as_slice()[..written]);
    assert_eq!(status, Status::Ok.as_raw());
    assert!(reply.is_empty(), "nothing comes back from a fills delivery");

    let (status, state) = call(handle, Method::StoreState, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(state["algorithm"]["fills"], json!(2), "both reports reached the algorithm: {state}");

    // A payload that is not a fills frame is refused as input, not acted on.
    assert_eq!(call(handle, Method::Fills, &[1, 2, 3]).0, Status::InvalidInput.as_raw());
    // And a tag from a later SDK is unknown, not undefined.
    assert_eq!(call_raw(handle, 9, &[]).0, Status::UnknownMethod.as_raw());

    unsafe { nt_instance_free(handle) };
}

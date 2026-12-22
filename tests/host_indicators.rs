// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! An algorithm whose indicators the host computes, driven through the generated exports, beside the
//! same algorithm computing its own.

use std::collections::{HashMap, HashSet};

use chrono::DateTime;
use neurotrader_market_data::{AssetId, Catalog, Ticker, TickerId};
use serde_json::{Value, json};
use uuid::Uuid;

use neurotrader_sdk::abi::{AbiError, Manifest, Method, NtAccount, NtAction, NtCandle, SetupRequest, Status, frame};
use neurotrader_sdk::prelude::*;
use neurotrader_sdk::quant::OHLC;
use neurotrader_sdk::quant::indicators::{Handle, IndicatorSet, SeriesEntry};

const HOSTED_ID: u128 = 1;
const OWN_ID: u128 = 2;

/// A band over three candles: one indicator, three series, so that an order can be got wrong.
const DECLARATION: &str = r#"{"version":1,"indicators":[{"name":"bb","kind":"bollinger","params":{"period":3,"multiplier":2.0}}]}"#;

/// Buys one unit whenever the close is above the upper band, and counts its steps.
#[derive(Clone)]
struct Breakout {
    definition: Definition,
    indicators: IndicatorSet,
    upper: Option<Handle>,
    steps: u64,
}

impl Breakout {
    fn with_id(id: u128) -> Self {
        Self {
            definition: definition(id),
            indicators: IndicatorSet::default(),
            upper: None,
            steps: 0,
        }
    }
}

fn definition(id: u128) -> Definition {
    Definition {
        id: AlgorithmId::from(Uuid::from_u128(id)),
        name: "Breakout".to_owned(),
        description: "Buys above the upper band.".to_owned(),
        category: HashSet::from([Category::Test]),
        parameter_schema: None,
        indicators: serde_json::from_str(DECLARATION).ok(),
        slots: None,
        host_indicators: id == HOSTED_ID,
    }
}

impl Adapter for Breakout {
    fn definition(&self) -> &Definition {
        &self.definition
    }

    fn parameters(&self) -> Option<Value> {
        None
    }

    fn validate(&self, _tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        Ok(())
    }

    fn indicators(&self) -> Option<&str> {
        Some(DECLARATION)
    }

    fn indicator_set(&self) -> Option<&IndicatorSet> {
        Some(&self.indicators)
    }

    fn indicator_set_mut(&mut self) -> Option<&mut IndicatorSet> {
        Some(&mut self.indicators)
    }

    fn setup(&mut self, _tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        self.upper = self.indicators.handle_output("bb", "upper");
        self.upper
            .map(|_| ())
            .ok_or_else(|| AlgorithmError::ValidationError("there is no upper band".to_owned()))
    }

    fn step(&mut self, _: &HashMap<AssetId, Holding>, _: &[Order], market: &HashMap<TickerId, OHLC>, _: &AccountView) -> Vec<Action> {
        self.steps += 1;
        let upper = self.indicators.value(self.upper.expect("setup found it"));
        market
            .iter()
            .filter(|(_, candle)| candle.close_f64() > upper)
            .map(|(ticker, _)| Action::SubmitOrder {
                initiator: AlgorithmInstanceId::default(),
                order: Order::new_market_order(*ticker, OrderSide::Buy, Decimal::ONE, TimeInForce::GoodTillCanceled),
            })
            .collect()
    }

    fn store_state(&self) -> Option<Value> {
        Some(json!({ "steps": self.steps }))
    }

    fn restore_state(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        self.steps = state["steps"]
            .as_u64()
            .ok_or_else(|| AlgorithmError::ValidationError("no steps".to_owned()))?;
        Ok(())
    }
}

#[derive(Clone)]
struct Hosted;

impl Hosted {
    fn definition() -> Definition {
        definition(HOSTED_ID)
    }

    #[allow(clippy::new_ret_no_self)]
    fn new(_: Option<Value>) -> Breakout {
        Breakout::with_id(HOSTED_ID)
    }
}

#[derive(Clone)]
struct Own;

impl Own {
    fn definition() -> Definition {
        definition(OWN_ID)
    }

    #[allow(clippy::new_ret_no_self)]
    fn new(_: Option<Value>) -> Breakout {
        Breakout::with_id(OWN_ID)
    }
}

neurotrader_sdk::export_plugin! {
    algorithms: [Own, Hosted],
}

// The host's side of a call.

fn instance(id: u128) -> u64 {
    let mut handle = 0;
    let raw = Uuid::from_u128(id).into_bytes();
    let status = unsafe { nt_instance_new(raw.as_ptr(), std::ptr::null(), 0, 1, &mut handle) };
    assert_eq!(status, Status::Ok.as_raw());
    handle
}

fn call(handle: u64, method: Method, input: &[u8]) -> (i32, Vec<u8>) {
    let mut reply = frame::AlignedBuffer::with_capacity(4096);
    let mut length = 0;
    let status = unsafe {
        nt_instance_call(
            handle,
            method.as_raw(),
            input.as_ptr(),
            input.len(),
            reply.as_mut_slice().as_mut_ptr(),
            reply.capacity(),
            &mut length,
        )
    };
    (status, reply.as_slice()[..length].to_vec())
}

/// One step on one candle, with the host's values behind the request. The actions and how many values came back.
fn step(handle: u64, ticker: &Ticker, close: f64, values: &[f64]) -> Result<(usize, usize), i32> {
    let mut request = frame::AlignedBuffer::with_capacity(4096);
    let written = frame::encode_request(
        &[NtCandle::new(ticker.id(), &candle(close))],
        &[],
        &[],
        &NtAccount::new(&AccountView::default()),
        &[],
        request.as_mut_slice(),
    )
    .unwrap();
    let written = frame::append_indicators(written, values, request.as_mut_slice()).unwrap();

    let mut reply = frame::AlignedBuffer::with_capacity(4096);
    let mut length = 0;
    let status = unsafe {
        nt_instance_call(
            handle,
            Method::Step.as_raw(),
            request.as_slice().as_ptr(),
            written,
            reply.as_mut_slice().as_mut_ptr(),
            reply.capacity(),
            &mut length,
        )
    };
    if status != Status::Ok.as_raw() {
        return Err(status);
    }
    let (actions, returned): (&[NtAction], &[f64]) = frame::decode_reply(&reply.as_slice()[..length]).unwrap();
    Ok((actions.len(), returned.len()))
}

fn candle(close: f64) -> OHLC {
    let (opened, closed) = (
        DateTime::from_timestamp_micros(0).unwrap(),
        DateTime::from_timestamp_micros(59_999_999).unwrap(),
    );
    OHLC::from_f64(opened, close, close, close, close, 1.0, closed, close, 1, 0.0, 0.0).expect("a price a test wrote")
}

fn ticker() -> &'static Ticker {
    Catalog.tickers().first().expect("the catalog has tickers")
}

fn set_up_hosted() -> (u64, IndicatorSet) {
    let handle = instance(HOSTED_ID);
    let (status, declaration) = call(handle, Method::Indicators, &[]);
    assert_eq!(status, Status::Ok.as_raw());

    let tickers = vec![ticker().clone()];
    let set = IndicatorSet::build(std::str::from_utf8(&declaration).unwrap(), &tickers).unwrap();
    let request = SetupRequest {
        tickers,
        rules: HashMap::new(),
        series: set.entries(),
    };
    let (status, reply) = call(handle, Method::Setup, &serde_json::to_vec(&request).unwrap());
    assert_eq!(status, Status::Ok.as_raw(), "{}", String::from_utf8_lossy(&reply));
    assert!(reply.is_empty(), "the host wrote the list, so nothing names the series back");
    (handle, set)
}

#[test]
fn the_manifest_names_who_opted_in_and_says_nothing_where_nobody_did() {
    let mut buffer = vec![0; 8192];
    let mut length = 0;
    assert_eq!(
        unsafe { nt_manifest(buffer.as_mut_ptr(), buffer.len(), &mut length) },
        Status::Ok.as_raw()
    );
    let manifest: Manifest = serde_json::from_slice(&buffer[..length]).unwrap();

    let opted_in: Vec<bool> = manifest.algorithms.iter().map(|algorithm| algorithm.host_indicators).collect();
    assert_eq!(opted_in, [false, true]);

    let plain = serde_json::to_value(definition(OWN_ID)).unwrap();
    assert!(
        plain.get("host_indicators").is_none(),
        "a definition without it writes the bytes it always did"
    );
}

/// The point of the whole arrangement: whoever computes the indicators, the strategy decides the same.
#[test]
fn the_hosts_values_decide_what_the_plugins_own_would() {
    let (hosted, mut set) = set_up_hosted();
    let own = instance(OWN_ID);
    let request = SetupRequest {
        tickers: vec![ticker().clone()],
        ..SetupRequest::default()
    };
    let (status, columns) = call(own, Method::Setup, &serde_json::to_vec(&request).unwrap());
    assert_eq!(status, Status::Ok.as_raw());
    assert_eq!(
        serde_json::from_slice::<Vec<String>>(&columns).unwrap(),
        set.columns(),
        "one list, whoever composes it"
    );

    for close in [10.0, 10.0, 10.0, 10.0, 10.0, 9.0, 12.0, 10.0, 11.0] {
        set.update(&HashMap::from([(*ticker().id(), candle(close))]));
        let (from_host, returned) = step(hosted, ticker(), close, &set.values()).unwrap();
        let (from_own, reported) = step(own, ticker(), close, &[]).unwrap();

        assert_eq!(from_host, from_own, "at a close of {close}");
        assert_eq!((returned, reported), (0, set.len()), "only the side that computes them reports them");
    }

    // Above any band, so that the comparison above is not one of nothing with nothing.
    assert_eq!(step(hosted, ticker(), 100.0, &[1.0, 2.0, 3.0]).unwrap().0, 1);
    assert_eq!(
        step(hosted, ticker(), 100.0, &[f64::NAN; 3]).unwrap().0,
        0,
        "a series still warming up is NaN"
    );
    for handle in [hosted, own] {
        unsafe { nt_instance_free(handle) };
    }
}

#[test]
fn a_step_with_another_number_of_values_is_refused_and_does_not_run() {
    let (handle, _) = set_up_hosted();
    for values in [&[][..], &[1.0], &[1.0, 2.0, 3.0, 4.0]] {
        assert_eq!(step(handle, ticker(), 10.0, values), Err(Status::InvalidInput.as_raw()));
    }
    let (_, state) = call(handle, Method::StoreState, &[]);
    assert_eq!(serde_json::from_slice::<Value>(&state).unwrap(), json!({ "steps": 0 }));
    unsafe { nt_instance_free(handle) };
}

/// The host keeps the indicators, so the algorithm's state crosses alone and the host writes the envelope.
#[test]
fn only_the_algorithms_own_state_crosses() {
    let (handle, _) = set_up_hosted();
    step(handle, ticker(), 10.0, &[f64::NAN; 3]).unwrap();
    let (status, state) = call(handle, Method::StoreState, &[]);
    assert_eq!(status, Status::Ok.as_raw());
    assert_eq!(serde_json::from_slice::<Value>(&state).unwrap(), json!({ "steps": 1 }));

    let (resumed, _) = set_up_hosted();
    assert_eq!(call(resumed, Method::RestoreState, &state).0, Status::Ok.as_raw());
    assert_eq!(call(resumed, Method::StoreState, &[]).1, state);
    for handle in [handle, resumed] {
        unsafe { nt_instance_free(handle) };
    }
}

/// `Setup` has one payload for both kinds. The bare list of tickers that the version before this one sent to an algorithm with its own
/// indicators is malformed for either, and not half-read. What differs is the answer: an algorithm with its own indicators names its
/// series, and one whose indicators the host computes names nothing.
#[test]
fn both_kinds_take_the_same_setup_payload() {
    let bare = serde_json::to_vec(&[ticker()]).unwrap();
    for id in [HOSTED_ID, OWN_ID] {
        let handle = instance(id);
        assert_eq!(call(handle, Method::Setup, &bare).0, Status::InvalidInput.as_raw());
        unsafe { nt_instance_free(handle) };
    }

    let object = serde_json::to_vec(&SetupRequest {
        tickers: vec![ticker().clone()],
        rules: HashMap::new(),
        series: Vec::new(),
    })
    .unwrap();
    let handle = instance(OWN_ID);
    let (status, reply) = call(handle, Method::Setup, &object);
    assert_eq!(status, Status::Ok.as_raw());
    let named: Vec<String> = serde_json::from_slice(&reply).expect("the series it will report, by name");
    assert!(!named.is_empty());
    unsafe { nt_instance_free(handle) };
}

#[test]
fn a_supplied_set_is_read_as_a_computed_one_is() {
    let other = TickerId::from(Uuid::from_u128(9));
    let entry = |column: &str, output: Option<&str>, ticker: TickerId| SeriesEntry {
        column: column.to_owned(),
        name: "bb".to_owned(),
        output: output.map(str::to_owned),
        ticker,
    };
    let mut set = IndicatorSet::supplied(vec![
        entry("bb.upper@A", Some("upper"), *ticker().id()),
        entry("bb.upper@B", Some("upper"), other),
    ]);

    assert!(set.handle("bb").is_none(), "an ambiguous name is refused, as ever");
    let handle = set.handle_output_on("bb", "upper", &other).unwrap();
    assert!(set.value(handle).is_nan(), "nothing has been supplied yet");
    assert!(set.supply(&[1.0, 2.0]));
    assert_eq!(set.value(handle), 2.0);
    assert!(!set.supply(&[1.0]), "a list of another length is not taken");
    assert_eq!(set.values(), [1.0, 2.0]);
}

#[test]
fn a_tail_that_is_not_whole_numbers_is_a_length_mismatch() {
    let mut buffer = frame::AlignedBuffer::with_capacity(1024);
    let written = frame::encode_request(&[], &[], &[], &NtAccount::new(&AccountView::default()), &[], buffer.as_mut_slice()).unwrap();
    assert!(frame::decode_request(&buffer.as_slice()[..written]).unwrap().indicators.is_empty());
    assert!(matches!(
        frame::decode_request(&buffer.as_slice()[..written + 4]),
        Err(AbiError::LengthMismatch { .. })
    ));
}

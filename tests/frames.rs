// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The recorded frames in `frames/`, for the tests of an SDK in another language.
//!
//! Each `<name>.bin` is a payload exactly as it crosses the boundary, and `<name>.json` beside it is what
//! it says. A test in another language reads the bytes and compares them with the values, or the other way
//! round, and so holds its own layouts to these without building any Rust.
//!
//! Two spellings in the JSON: a number JSON has no word for is the string `"NaN"` or `"Infinity"`, and an
//! id is its UUID, with `null` for the all-zero id that means there is none.
//!
//! This test holds the files to the code. After a deliberate change to a record, write them again:
//!
//! ```bash
//! UPDATE_FRAMES=1 cargo test --test frames
//! ```

use std::path::PathBuf;

use serde_json::{Value, json};
use uuid::Uuid;

use neurotrader_sdk::abi::record::tag;
use neurotrader_sdk::abi::{NtAccount, NtAction, NtCandle, NtFill, NtHolding, NtLiability, NtOrderView, frame};

fn number(value: f64) -> Value {
    if value.is_nan() {
        json!("NaN")
    } else if value.is_infinite() {
        json!(if value > 0.0 { "Infinity" } else { "-Infinity" })
    } else {
        json!(value)
    }
}

fn id(raw: [u8; 16]) -> Value {
    let id = Uuid::from_bytes(raw);
    if id.is_nil() { Value::Null } else { json!(id) }
}

/// An id no two fields share, so that a layout off by one field reads a value the test can name.
fn raw(value: u128) -> [u8; 16] {
    Uuid::from_u128(0x1000_0000_0000_4000_8000_0000_0000_0000 + value).into_bytes()
}

fn candle() -> NtCandle {
    NtCandle {
        ticker: raw(1),
        open_time_us: 1_700_000_000_000_000,
        close_time_us: 1_700_000_059_999_999,
        open: 100.5,
        high: 101.25,
        low: 99.75,
        close: 100.75,
        volume: 12.5,
        quote_asset_volume: 1_259.375,
        taker_buy_base_asset_volume: 6.25,
        taker_buy_quote_asset_volume: 629.6875,
        number_of_trades: 42,
        reserved: [0; 3],
    }
}

fn candle_json(record: &NtCandle) -> Value {
    json!({
        "ticker": id(record.ticker),
        "open_time_us": record.open_time_us,
        "close_time_us": record.close_time_us,
        "open": number(record.open),
        "high": number(record.high),
        "low": number(record.low),
        "close": number(record.close),
        "volume": number(record.volume),
        "quote_asset_volume": number(record.quote_asset_volume),
        "taker_buy_base_asset_volume": number(record.taker_buy_base_asset_volume),
        "taker_buy_quote_asset_volume": number(record.taker_buy_quote_asset_volume),
        "number_of_trades": record.number_of_trades,
    })
}

fn holding_json(record: &NtHolding) -> Value {
    json!({ "asset": id(record.asset), "free": number(record.free), "frozen": number(record.frozen) })
}

fn order() -> NtOrderView {
    NtOrderView {
        id: raw(20),
        parent: raw(21),
        oco_group: raw(22),
        ticker: raw(1),
        quantity: 2.0,
        trigger_price: 98.5,
        limit_price: 98.25,
        filled_quantity: 0.5,
        filled_notional: 49.125,
        fees: 0.0625,
        created_us: 1_700_000_000_000_001,
        updated_us: 1_700_000_000_000_002,
        tif_expiry_us: 1_700_086_400_000_000,
        side: tag::SIDE_SELL,
        order_type: tag::TYPE_STOP_LIMIT,
        status: tag::STATUS_PARTIALLY_FILLED,
        time_in_force: tag::TIF_GTD,
        _pad: [0; 4],
        leverage: 3.0,
        reserved: [0; 1],
    }
}

fn order_json(record: &NtOrderView) -> Value {
    json!({
        "id": id(record.id),
        "parent": id(record.parent),
        "oco_group": id(record.oco_group),
        "ticker": id(record.ticker),
        "quantity": number(record.quantity),
        "trigger_price": number(record.trigger_price),
        "limit_price": number(record.limit_price),
        "filled_quantity": number(record.filled_quantity),
        "filled_notional": number(record.filled_notional),
        "fees": number(record.fees),
        "created_us": record.created_us,
        "updated_us": record.updated_us,
        "tif_expiry_us": record.tif_expiry_us,
        "side": record.side,
        "order_type": record.order_type,
        "status": record.status,
        "time_in_force": record.time_in_force,
        "leverage": number(record.leverage),
    })
}

fn account_json(record: &NtAccount) -> Value {
    json!({
        "assets": number(record.assets),
        "liabilities": number(record.liabilities),
        "equity": number(record.equity),
        "margin_level": number(record.margin_level),
        "margin_call_level": number(record.margin_call_level),
        "normal_level": number(record.normal_level),
        "liquidation_level": number(record.liquidation_level),
        "leverage_levels": record.leverage_levels[..record.level_count as usize].iter().copied().map(number).collect::<Vec<_>>(),
        "margin_call": record.margin_call,
        "margin_account": record.margin_account,
        "liquidated": record.liquidated,
        "has_settlement": record.has_settlement,
        "settled_cash": number(record.settled_cash),
        "unsettled_cash": number(record.unsettled_cash),
    })
}

fn request(
    candles: &[NtCandle],
    holdings: &[NtHolding],
    orders: &[NtOrderView],
    account: &NtAccount,
    liabilities: &[NtLiability],
    indicators: &[f64],
) -> (Vec<u8>, Value) {
    let needed = frame::request_len(candles.len(), holdings.len(), orders.len(), liabilities.len()) + size_of_val(indicators);
    let mut buffer = frame::AlignedBuffer::with_capacity(needed);
    let written = frame::encode_request(candles, holdings, orders, account, liabilities, buffer.as_mut_slice()).unwrap();
    let written = frame::append_indicators(written, indicators, buffer.as_mut_slice()).unwrap();
    assert_eq!(written, needed);

    // Described from what the decoder reads, so that the file states what crossed and not what was meant to.
    let decoded = frame::decode_request(&buffer.as_slice()[..written]).unwrap();
    let described = json!({
        "candles": decoded.candles.iter().map(candle_json).collect::<Vec<_>>(),
        "holdings": decoded.holdings.iter().map(holding_json).collect::<Vec<_>>(),
        "orders": decoded.orders.iter().map(order_json).collect::<Vec<_>>(),
        "account": decoded.account.map(account_json),
        "liabilities": decoded.liabilities.iter().map(|record| json!({
            "asset": id(record.asset), "borrowed": number(record.borrowed), "interest": number(record.interest),
        })).collect::<Vec<_>>(),
        "indicators": decoded.indicators.iter().copied().map(number).collect::<Vec<_>>(),
    });
    (buffer.as_slice()[..written].to_vec(), described)
}

fn spot_account() -> NtAccount {
    NtAccount::new(&neurotrader_sdk::trading::AccountView::default())
}

fn margin_account() -> NtAccount {
    let mut leverage_levels = spot_account().leverage_levels;
    leverage_levels[..3].copy_from_slice(&[2.0, 3.0, 5.0]);
    NtAccount {
        assets: 30_000.0,
        liabilities: 20_000.0,
        equity: 10_000.0,
        margin_level: 1.5,
        margin_call_level: 1.25,
        normal_level: 1.75,
        liquidation_level: 1.125,
        leverage_levels,
        level_count: 3,
        margin_call: 1,
        margin_account: 1,
        has_settlement: 1,
        settled_cash: 2_500.0,
        unsettled_cash: 750.0,
        ..spot_account()
    }
}

fn step_request() -> (Vec<u8>, Value) {
    let later = NtCandle {
        ticker: raw(2),
        number_of_trades: 7,
        ..candle()
    };
    let holdings = [
        NtHolding {
            asset: raw(10),
            free: 1_000.5,
            frozen: 24.25,
            reserved: [0; 2],
        },
        NtHolding {
            asset: raw(11),
            free: 0.125,
            frozen: 0.0,
            reserved: [0; 2],
        },
    ];
    let liability = NtLiability {
        asset: raw(10),
        borrowed: 19_990.0,
        interest: 10.0,
        reserved: [0; 2],
    };
    request(
        &[candle(), later],
        &holdings,
        &[order()],
        &margin_account(),
        &[liability],
        &[100.25, f64::NAN, -3.5],
    )
}

/// What a quiet boundary looks like: no candle closed, nothing is held, and the account is a spot one.
fn step_request_empty() -> (Vec<u8>, Value) {
    request(&[], &[], &[], &spot_account(), &[], &[])
}

fn step_reply() -> (Vec<u8>, Value) {
    let blank = NtAction {
        order_id: [0; 16],
        oco_group: [0; 16],
        ticker: [0; 16],
        quantity: 0.0,
        trigger_price: f64::NAN,
        limit_price: f64::NAN,
        tif_expiry_us: 0,
        kind: tag::ACTION_CANCEL,
        side: 0,
        order_type: 0,
        time_in_force: 0,
        _pad: [0; 4],
        leverage: 1.0,
        reserved: [0; 2],
    };
    let actions = [
        NtAction { order_id: raw(20), ..blank },
        NtAction {
            oco_group: raw(22),
            ticker: raw(1),
            quantity: 2.0,
            trigger_price: 98.5,
            limit_price: 98.25,
            tif_expiry_us: 1_700_086_400_000_000,
            kind: tag::ACTION_SUBMIT,
            side: tag::SIDE_SELL,
            order_type: tag::TYPE_STOP_LIMIT,
            time_in_force: tag::TIF_GTD,
            leverage: 3.0,
            ..blank
        },
        NtAction {
            order_id: raw(23),
            kind: tag::ACTION_CLOSE,
            ..blank
        },
    ];
    let mut buffer = frame::AlignedBuffer::with_capacity(frame::reply_len(actions.len(), 0));
    let written = frame::encode_reply(&actions, &[], buffer.as_mut_slice()).unwrap();
    let (decoded, _) = frame::decode_reply(&buffer.as_slice()[..written]).unwrap();
    let described = decoded
        .iter()
        .map(|record| {
            record.action().expect("a frame the host would accept");
            json!({
                "order_id": id(record.order_id),
                "oco_group": id(record.oco_group),
                "ticker": id(record.ticker),
                "quantity": number(record.quantity),
                "trigger_price": number(record.trigger_price),
                "limit_price": number(record.limit_price),
                "tif_expiry_us": record.tif_expiry_us,
                "kind": record.kind,
                "side": record.side,
                "order_type": record.order_type,
                "time_in_force": record.time_in_force,
                "leverage": number(record.leverage),
            })
        })
        .collect::<Vec<_>>();
    (buffer.as_slice()[..written].to_vec(), json!({ "actions": described }))
}

fn fills() -> (Vec<u8>, Value) {
    let fills = [
        NtFill {
            order: raw(20),
            parent: raw(21),
            ticker: raw(1),
            fee_asset: raw(10),
            price: 98.25,
            quantity: 0.5,
            fee: 0.0625,
            time_us: 1_700_000_030_000_000,
            side: tag::SIDE_SELL,
            _pad: [0; 7],
            reserved: [0; 2],
        },
        NtFill {
            order: raw(24),
            parent: [0; 16],
            ticker: raw(2),
            fee_asset: raw(11),
            price: 5.5,
            quantity: 4.0,
            fee: 0.004,
            time_us: 1_700_000_031_000_000,
            side: tag::SIDE_BUY,
            _pad: [0; 7],
            reserved: [0; 2],
        },
    ];
    let mut buffer = frame::AlignedBuffer::with_capacity(frame::fills_len(fills.len()));
    let written = frame::encode_fills(&fills, buffer.as_mut_slice()).unwrap();
    let described = frame::decode_fills(&buffer.as_slice()[..written])
        .unwrap()
        .iter()
        .map(|record| {
            json!({
                "order": id(record.order),
                "parent": id(record.parent),
                "ticker": id(record.ticker),
                "fee_asset": id(record.fee_asset),
                "price": number(record.price),
                "quantity": number(record.quantity),
                "fee": number(record.fee),
                "time_us": record.time_us,
                "side": record.side,
            })
        })
        .collect::<Vec<_>>();
    (buffer.as_slice()[..written].to_vec(), json!({ "fills": described }))
}

#[test]
fn the_recorded_frames_are_what_this_build_writes() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frames");
    let update = std::env::var_os("UPDATE_FRAMES").is_some();
    for (name, (bytes, described)) in [
        ("step_request", step_request()),
        ("step_request_empty", step_request_empty()),
        ("step_reply", step_reply()),
        ("fills", fills()),
    ] {
        let (binary, description) = (folder.join(format!("{name}.bin")), folder.join(format!("{name}.json")));
        if update {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(&binary, &bytes).unwrap();
            std::fs::write(&description, serde_json::to_string_pretty(&described).unwrap() + "\n").unwrap();
        }
        assert!(std::fs::read(&binary).unwrap() == bytes, "{name}.bin is not what this build writes");
        let recorded: Value = serde_json::from_str(&std::fs::read_to_string(&description).unwrap()).unwrap();
        assert_eq!(recorded, described, "{name}.json is not what {name}.bin says");
    }
}

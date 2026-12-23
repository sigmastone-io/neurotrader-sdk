// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The plugin boundary's layouts, and what they promise.
//!
//! Two things are being pinned here. The **sizes** are part of the ABI: a record that changes size
//! is a version bump, and a test that fails is the reminder rather than a nuisance. And the
//! **round trips** are what make the fixed layouts safe to use in place of a codec — a field that
//! silently fails to cross would show up as a strategy behaving differently on the far side of the
//! waist, which is the hardest kind of bug to find from either end.

use chrono::{TimeZone, Utc};
use neurotrader_market_data::{AssetId, TickerId};
use uuid::Uuid;

use neurotrader_sdk::abi::record::tag;
use neurotrader_sdk::abi::{
    AbiError, MAX_LEVERAGE_LEVELS, NtAccount, NtAction, NtCandle, NtDecimal, NtFill, NtHolding, NtLiability, NtOrderView, frame,
};
use neurotrader_sdk::decimal::Decimal;
use neurotrader_sdk::quant::OHLC;
use neurotrader_sdk::trading::{
    AccountView, Action, Fill, FillReport, Holding, Liability, MarginTerms, OcoGroupId, Order, OrderId, OrderSide, OrderType, Settlement, TimeInForce,
};

fn ticker() -> TickerId {
    TickerId::from(Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888))
}

fn asset() -> AssetId {
    AssetId::from(Uuid::from_u128(0x9999_aaaa_bbbb_cccc_dddd_eeee_ffff_0000))
}

fn d(text: &str) -> Decimal {
    text.parse().expect("a decimal written in a test")
}

/// A round trip is checked on the bytes rather than with `==`.
///
/// Two reasons, and the second is the point. A record carries `NaN` in the thresholds a spot account
/// does not have, and `NaN != NaN`, so a derived equality reports two identical records as
/// different. And byte equality is the only thing a fixed layout actually promises: it is what a
/// plugin on the far side will read.
fn bytes_of<T>(values: &[T]) -> &[u8] {
    // SAFETY: every record here is `#[repr(C)]` with no uninitialized padding, so its bytes are all
    // readable, and the slice borrows `values`.
    unsafe { std::slice::from_raw_parts(values.as_ptr() as *const u8, std::mem::size_of_val(values)) }
}

/// The sizes are the contract, not an implementation detail: a plugin built against one and a host
/// against another would read every field but the first at the wrong offset.
#[test]
fn the_records_are_the_size_the_abi_says_they_are() {
    assert_eq!(size_of::<NtDecimal>(), 16);
    assert_eq!(size_of::<NtHolding>(), 64);
    assert_eq!(size_of::<NtCandle>(), 192);
    assert_eq!(size_of::<NtOrderView>(), 216);
    assert_eq!(size_of::<NtAction>(), 136);
    assert_eq!(size_of::<NtFill>(), 144);
    assert_eq!(size_of::<NtAccount>(), 200);
    assert_eq!(size_of::<NtLiability>(), 64);
    assert_eq!(size_of::<frame::StepRequestHeader>(), 16);
    assert_eq!(size_of::<frame::StepReplyHeader>(), 16);
    assert_eq!(size_of::<frame::FillsHeader>(), 16);
}

/// Every record is a whole number of 8-byte words, which is what lets the arrays sit back to back
/// in one buffer and still be read in place.
#[test]
fn every_record_is_a_multiple_of_the_buffer_alignment() {
    for size in [
        size_of::<NtHolding>(),
        size_of::<NtCandle>(),
        size_of::<NtOrderView>(),
        size_of::<NtAction>(),
        size_of::<NtFill>(),
        size_of::<NtAccount>(),
        size_of::<NtLiability>(),
        size_of::<frame::StepRequestHeader>(),
        size_of::<frame::StepReplyHeader>(),
        size_of::<frame::FillsHeader>(),
    ] {
        assert_eq!(size % frame::BUFFER_ALIGN, 0, "{} is not a whole number of words", size);
    }
}

/// The bytes of an amount are the contract a reader in another language is written against: the scale
/// in bits 16 to 23 of the first word, the sign in its top bit, then the whole number, lowest word
/// first.
#[test]
fn an_amount_is_sixteen_bytes_whose_layout_is_fixed() {
    let record = NtDecimal::new(d("-50600.01"));
    assert_eq!(
        bytes_of(&[record]),
        [0x00, 0x00, 0x02, 0x80, 0xa1, 0x35, 0x4d, 0x00, 0, 0, 0, 0, 0, 0, 0, 0],
        "5,060,001 is 0x004d35a1, at two places, negative"
    );
    assert_eq!(record.value("price"), Ok(d("-50600.01")));

    // The largest whole number fills all three words, and the smallest amount uses the whole scale.
    let largest = d("79228162514264337593543950335");
    assert_eq!(
        NtDecimal::new(largest),
        NtDecimal {
            flags: 0,
            lo: u32::MAX,
            mid: u32::MAX,
            hi: u32::MAX
        }
    );
    assert_eq!(NtDecimal::new(largest).value("amount"), Ok(largest));
    let smallest = d("0.0000000000000000000000000001");
    assert_eq!(
        NtDecimal::new(smallest),
        NtDecimal {
            flags: 28 << 16,
            lo: 1,
            mid: 0,
            hi: 0
        }
    );
    assert_eq!(NtDecimal::new(smallest).value("amount"), Ok(smallest));

    // The places a venue wrote are kept, and a zero has no sign.
    assert_eq!(
        NtDecimal::new(d("50600.00")).value("price").map(|price| price.to_string()),
        Ok("50600.00".to_owned())
    );
    assert_eq!(NtDecimal::new(d("0") * d("-1")), NtDecimal::ZERO);
    assert_eq!(NtDecimal::ZERO.value("amount"), Ok(Decimal::ZERO));
}

/// Absence is every bit of the first word, which no amount has. Any other first word that is not an
/// amount is refused, never read as the nearest thing it could mean.
#[test]
fn an_absent_amount_is_not_a_number_and_a_malformed_one_is_refused() {
    assert!(NtDecimal::ABSENT.is_absent());
    assert_eq!(NtDecimal::ABSENT.get("price"), Ok(None));
    assert_eq!(NtDecimal::optional(None), NtDecimal::ABSENT);
    assert_eq!(NtDecimal::optional(Some(d("1.5"))).get("price"), Ok(Some(d("1.5"))));
    assert_eq!(
        NtDecimal::ABSENT.value("quantity"),
        Err(AbiError::BadAmount("quantity")),
        "a required amount cannot be absent"
    );

    let beyond_the_scale = NtDecimal {
        flags: 29 << 16,
        lo: 1,
        mid: 0,
        hi: 0,
    };
    assert_eq!(beyond_the_scale.get("price"), Err(AbiError::BadAmount("price")));
    let stray_bits = NtDecimal {
        flags: 1,
        lo: 1,
        mid: 0,
        hi: 0,
    };
    assert_eq!(stray_bits.get("price"), Err(AbiError::BadAmount("price")));
    // The eight bytes of an `f64` are an amount only by accident: 50600.01 has bits in the first word that no amount has. This is a
    // check of one record and no more. What keeps a writer of the older layout out is the version of the ABI.
    let bits = 50_600.01_f64.to_bits();
    let an_f64 = NtDecimal {
        flags: bits as u32,
        lo: (bits >> 32) as u32,
        mid: 0,
        hi: 0,
    };
    assert_eq!(an_f64.get("price"), Err(AbiError::BadAmount("price")));
}

#[test]
fn a_holding_carries_both_halves_of_its_balance() {
    let mut original = Holding::new(d("1000.00000000"));
    original.freeze(d("250")).expect("the balance covers it");

    let restored = NtHolding::new(&asset(), &original).holding().expect("a record this build wrote");

    assert_eq!(restored.free(), d("750"));
    assert_eq!(restored.frozen(), d("250"));
    assert_eq!(restored.sum(), original.sum());
    assert_eq!(restored, original);
}

/// A balance below zero is not a balance. A record that carries one is malformed, and is refused
/// before an algorithm sizes an order from it.
#[test]
fn a_holding_below_zero_is_refused() {
    let mut record = NtHolding::new(&asset(), &Holding::new(d("1")));
    record.frozen = NtDecimal::new(d("-1"));
    assert_eq!(record.holding(), Err(AbiError::BadAmount("frozen balance")));
    record.frozen = NtDecimal::ABSENT;
    assert_eq!(record.holding(), Err(AbiError::BadAmount("frozen balance")));
}

#[test]
fn a_holding_knows_which_asset_it_belongs_to() {
    let record = NtHolding::new(&asset(), &Holding::new(d("1")));
    assert_eq!(record.asset_id(), asset());
}

#[test]
fn a_candle_survives_the_crossing_field_for_field() {
    let open = Utc.with_ymd_and_hms(2024, 3, 1, 0, 0, 0).unwrap();
    let close = Utc.with_ymd_and_hms(2024, 3, 1, 0, 59, 59).unwrap();
    let original = OHLC::new(
        open,
        d("100.10"),
        d("110.00"),
        d("95.05"),
        d("105.30"),
        12.5,
        close,
        1_300.0,
        42,
        6.25,
        650.0,
    );

    let record = NtCandle::new(&ticker(), &original);
    let restored = record.candle().expect("a candle built from a real one is readable");

    assert_eq!(record.ticker_id(), ticker());
    assert_eq!(restored.open_time(), open);
    assert_eq!(restored.close_time(), close);
    assert_eq!(restored.open(), d("100.1"));
    assert_eq!(restored.high(), d("110"));
    assert_eq!(restored.low(), d("95.05"));
    assert_eq!(restored.close(), d("105.3"));
    assert_eq!(restored.close().to_string(), "105.30", "with the places the venue wrote");
    assert_eq!(
        (restored.open_f64(), restored.high_f64(), restored.low_f64(), restored.close_f64()),
        (100.1, 110.0, 95.05, 105.3),
        "and each price again as the number an indicator reads"
    );
    assert_eq!((record.open_f64, record.close_f64), (100.1, 105.3));
    assert_eq!(restored, original);
    assert_eq!(restored.volume(), 12.5);
    assert_eq!(restored.quote_asset_volume(), 1_300.0);
    assert_eq!(restored.number_of_trades(), 42);
    assert_eq!(restored.taker_buy_base_asset_volume(), 6.25);
    assert_eq!(restored.taker_buy_quote_asset_volume(), 650.0);
}

/// Microseconds are the store's unit and the record's. A value that is not a representable instant
/// is what a mislabelled epoch unit looks like arriving, so it is refused rather than saturated.
#[test]
fn a_candle_whose_timestamp_is_not_an_instant_is_refused() {
    let mut record = NtCandle::new(&ticker(), &OHLC::zero());
    record.open_time_us = i64::MAX;

    assert_eq!(record.candle().unwrap_err(), AbiError::BadTimestamp(i64::MAX));
}

/// Each order type puts its prices in the two slots that name their roles, and comes back as the
/// same variant with the same numbers. `Market` carries neither.
#[test]
fn every_order_type_round_trips_through_its_two_price_slots() {
    let cases = [
        OrderType::Market,
        OrderType::Limit { price: d("101.5") },
        OrderType::StopMarket { stop_price: d("99") },
        OrderType::StopLimit {
            stop_price: d("99"),
            limit_price: d("98.5"),
        },
        OrderType::TakeProfit { trigger_price: d("120") },
        OrderType::StopLoss { trigger_price: d("80") },
    ];

    for expected in cases {
        let order = order_of(expected.clone());
        let view = NtOrderView::new(&order);
        assert_eq!(view.order_type().expect("a type this build wrote"), expected);
    }

    let market = NtOrderView::new(&order_of(OrderType::Market));
    assert!(
        market.trigger_price.is_absent() && market.limit_price.is_absent(),
        "a market order carries no price at all"
    );
    let limit = NtOrderView::new(&order_of(OrderType::Limit { price: d("101.5") }));
    assert!(limit.trigger_price.is_absent(), "a limit order has no trigger");
}

fn order_of(order_type: OrderType) -> Order {
    match order_type {
        OrderType::Market => Order::new_market_order(ticker(), OrderSide::Buy, Decimal::ONE, TimeInForce::GoodTillCanceled),
        OrderType::Limit { price } => Order::new_limit_order(ticker(), OrderSide::Buy, Decimal::ONE, price, TimeInForce::GoodTillCanceled),
        OrderType::StopMarket { stop_price } => {
            Order::new_stop_market_order(ticker(), OrderSide::Buy, Decimal::ONE, stop_price, TimeInForce::GoodTillCanceled)
        }
        OrderType::StopLimit { stop_price, limit_price } => Order::new_stop_limit_order(
            ticker(),
            OrderSide::Buy,
            Decimal::ONE,
            stop_price,
            limit_price,
            TimeInForce::GoodTillCanceled,
        ),
        OrderType::TakeProfit { trigger_price } => {
            Order::new_take_profit_order(ticker(), OrderSide::Buy, Decimal::ONE, trigger_price, TimeInForce::GoodTillCanceled)
        }
        OrderType::StopLoss { trigger_price } => {
            Order::new_stop_loss_order(ticker(), OrderSide::Buy, Decimal::ONE, trigger_price, TimeInForce::GoodTillCanceled)
        }
    }
}

/// `GoodTillDate` is the one time-in-force that carries a value, which is why the records have an
/// expiry field at all rather than a bare tag.
#[test]
fn a_good_till_date_keeps_its_date() {
    let expiry = Utc.with_ymd_and_hms(2024, 12, 31, 23, 59, 59).unwrap();
    let order = Order::new_limit_order(ticker(), OrderSide::Sell, d("2"), d("100"), TimeInForce::GoodTillDate(expiry));

    let view = NtOrderView::new(&order);

    assert_eq!(view.time_in_force().expect("a tag this build wrote"), TimeInForce::GoodTillDate(expiry));
}

/// `Day` carries no value and took the next free tag, so it crosses in both records as a bare tag.
#[test]
fn a_day_order_crosses_as_its_own_tag() {
    let order = Order::new_limit_order(ticker(), OrderSide::Buy, d("10"), d("180"), TimeInForce::Day);

    let view = NtOrderView::new(&order);
    assert_eq!(view.time_in_force, tag::TIF_DAY);
    assert_eq!(view.time_in_force().expect("a tag this build wrote"), TimeInForce::Day);

    let record = NtAction::from_action(&Action::SubmitOrder {
        initiator: Default::default(),
        order,
    });
    assert_eq!(record.time_in_force, tag::TIF_DAY);
}

#[test]
fn an_order_view_carries_its_links_and_leaves_the_absent_ones_empty() {
    let mut order = Order::new_market_order(ticker(), OrderSide::Buy, d("3"), TimeInForce::GoodTillCanceled);
    let group = OcoGroupId::new();
    order.set_oco_group(group);

    let view = NtOrderView::new(&order);

    assert_eq!(view.order_id(), *order.id());
    assert_eq!(view.ticker_id(), ticker());
    assert_eq!(view.oco(), Some(group));
    assert_eq!(view.parent_id(), None, "an order with no parent carries the all-zero id, not a stale one");
}

/// The three numbers that replace the fills: an algorithm reads what filled and what it cost, never
/// the individual executions.
#[test]
fn a_partially_filled_order_reports_what_is_left() {
    let mut order = Order::new_market_order(ticker(), OrderSide::Buy, d("10"), TimeInForce::GoodTillCanceled);
    order.fill(neurotrader_sdk::trading::Fill {
        price: d("50.25"),
        quantity: d("4"),
        fee: d("0.2"),
        fee_asset: asset(),
        timestamp: Utc::now(),
    });

    let view = NtOrderView::new(&order);

    assert_eq!(view.filled_quantity.value("filled quantity"), Ok(d("4")));
    assert_eq!(view.filled_notional.value("filled notional"), Ok(d("201")));
    assert_eq!(view.fees.value("fees"), Ok(d("0.2")));

    // The order a plugin hands its algorithm answers from those totals, exactly.
    let restored = view.order().expect("a record this build wrote");
    assert!(restored.fills().is_empty(), "the executions themselves do not cross");
    assert_eq!(restored.quantity(), d("10"));
    assert_eq!(restored.filled_quantity(), d("4"));
    assert_eq!(restored.filled_notional(), d("201"));
    assert_eq!(restored.total_fees(), d("0.2"));
    assert_eq!(restored.remaining_quantity(), d("6"));
    assert_eq!(restored.average_fill_price(), Some(50.25));
}

#[test]
fn an_untouched_order_has_no_average_price_rather_than_a_zero_one() {
    let order = Order::new_market_order(ticker(), OrderSide::Buy, d("10"), TimeInForce::GoodTillCanceled);
    let restored = NtOrderView::new(&order).order().expect("a record this build wrote");
    assert_eq!(restored.average_fill_price(), None);
    assert_eq!(restored.remaining_quantity(), d("10"));
}

/// The host mints the order id, exactly as a real broker does, so a submission carries none. What it
/// does carry is the OCO group, because grouping several submits in one batch is something only the
/// algorithm can express.
#[test]
fn a_submission_carries_its_group_but_not_an_id() {
    let group = OcoGroupId::new();
    let record = NtAction::submit(
        &ticker(),
        &OrderSide::Sell,
        &OrderType::StopLoss { trigger_price: d("90") },
        d("1.5"),
        &TimeInForce::GoodTillCanceled,
        Some(&group),
        1.0,
    );

    assert_eq!(record.order_id, neurotrader_sdk::abi::record::NO_ID);

    let Action::SubmitOrder { order, .. } = record.action().expect("a record this build wrote") else {
        panic!("a submit record must decode to a submission");
    };
    assert_eq!(order.ticker(), &ticker());
    assert_eq!(order.side(), &OrderSide::Sell);
    assert_eq!(order.quantity(), d("1.5"));
    assert_eq!(order.order_type(), &OrderType::StopLoss { trigger_price: d("90") });
    assert_eq!(order.oco_group(), Some(&group));
}

#[test]
fn a_cancel_and_a_close_name_an_order_and_nothing_else() {
    let id = OrderId::new();

    let Action::CancelOrder { order_id, .. } = NtAction::cancel(&id).action().expect("a record this build wrote") else {
        panic!("a cancel record must decode to a cancellation");
    };
    assert_eq!(order_id, id);

    let Action::CloseOrder { order_id, .. } = NtAction::close(&id).action().expect("a record this build wrote") else {
        panic!("a close record must decode to a close");
    };
    assert_eq!(order_id, id);
}

/// A plugin built against a later SDK may emit a tag this one has no name for. That is a refusal
/// with a message, never a silent reinterpretation as whichever variant happens to be zero.
#[test]
fn a_tag_this_build_does_not_know_is_refused() {
    let mut record = NtAction::cancel(&OrderId::new());
    record.kind = 200;
    assert_eq!(
        record.action().unwrap_err(),
        AbiError::UnknownTag {
            field: "action kind",
            value: 200
        }
    );

    let mut view = NtOrderView::new(&Order::new_market_order(
        ticker(),
        OrderSide::Buy,
        Decimal::ONE,
        TimeInForce::GoodTillCanceled,
    ));
    view.side = 7;
    assert_eq!(view.side(), Err(AbiError::UnknownTag { field: "side", value: 7 }));
}

/// A price slot the type needs but the record left absent is a malformed record, not an order at an
/// undefined price. The same holds for a quantity, which every submission needs.
#[test]
fn a_price_the_order_type_needs_cannot_be_absent() {
    let mut record = NtAction::submit(
        &ticker(),
        &OrderSide::Buy,
        &OrderType::Limit { price: d("10") },
        Decimal::ONE,
        &TimeInForce::GoodTillCanceled,
        None,
        1.0,
    );
    record.limit_price = NtDecimal::ABSENT;
    assert_eq!(record.action().unwrap_err(), AbiError::MissingPrice("limit"));

    record.limit_price = NtDecimal::new(d("10"));
    record.quantity = NtDecimal::ABSENT;
    assert_eq!(record.action().unwrap_err(), AbiError::BadAmount("quantity of an order"));
}

/// The view of a margin account, as a host would build it: a loan in one asset, a call standing,
/// three levels on offer.
fn margin_view() -> AccountView {
    AccountView {
        assets: d("30000.00"),
        liabilities: d("20000.00"),
        equity: d("10000.00"),
        margin_level: 1.5,
        margin_call: true,
        liquidated: false,
        borrowings: std::collections::HashMap::from([(
            asset(),
            Liability {
                borrowed: d("1"),
                interest: d("0.00100000"),
            },
        )]),
        terms: Some(MarginTerms {
            leverage_levels: vec![2.0, 3.0, 5.0],
            margin_call_level: 1.3,
            normal_level: 1.5,
            liquidation_level: 1.1,
        }),
        settlement: None,
    }
}

#[test]
fn a_step_request_round_trips_every_array_and_the_account() {
    let candles = vec![
        NtCandle::new(&ticker(), &OHLC::one()),
        NtCandle::new(&TickerId::from(Uuid::from_u128(2)), &OHLC::zero()),
    ];
    let holdings = vec![NtHolding::new(&asset(), &Holding::new(d("500")))];
    let orders = vec![NtOrderView::new(&Order::new_market_order(
        ticker(),
        OrderSide::Buy,
        Decimal::ONE,
        TimeInForce::GoodTillCanceled,
    ))];
    let view = margin_view();
    let account = NtAccount::new(&view);
    let liabilities: Vec<NtLiability> = view
        .borrowings
        .iter()
        .map(|(asset, liability)| NtLiability::new(asset, liability))
        .collect();

    let mut buffer = frame::AlignedBuffer::with_capacity(frame::request_len(candles.len(), holdings.len(), orders.len(), liabilities.len()));
    let written =
        frame::encode_request(&candles, &holdings, &orders, &account, &liabilities, buffer.as_mut_slice()).expect("the buffer was sized for it");
    assert_eq!(written, frame::request_len(2, 1, 1, 1));

    let request = frame::decode_request(buffer.as_slice()).expect("what this test just wrote");
    assert_eq!(bytes_of(request.candles), bytes_of(&candles));
    assert_eq!(bytes_of(request.holdings), bytes_of(&holdings));
    assert_eq!(bytes_of(request.orders), bytes_of(&orders));
    assert_eq!(bytes_of(std::slice::from_ref(request.account)), bytes_of(&[account]));
    assert_eq!(bytes_of(request.liabilities), bytes_of(&liabilities));
    assert_eq!(
        request.account.view(request.liabilities),
        Ok(view),
        "the view survives the crossing whole"
    );
}

/// The account record is part of every request. One that ends with the three arrays is what a host of
/// the version before this one wrote for a spot account, and it is refused: nothing of that version
/// is read.
#[test]
fn a_request_without_an_account_record_is_refused() {
    let candles = vec![NtCandle::new(&ticker(), &OHLC::one())];
    let mut buffer = frame::AlignedBuffer::with_capacity(frame::request_len(1, 0, 0, 0));
    frame::encode_request(&candles, &[], &[], &NtAccount::new(&AccountView::default()), &[], buffer.as_mut_slice())
        .expect("the buffer was sized for it");

    let arrays_only = &buffer.as_slice()[..frame::request_len(1, 0, 0, 0) - size_of::<NtAccount>()];

    assert_eq!(
        frame::decode_request(arrays_only),
        Err(AbiError::LengthMismatch {
            expected: frame::request_len(1, 0, 0, 0),
            actual: frame::request_len(1, 0, 0, 0) - size_of::<NtAccount>()
        })
    );
}

/// The spot view is what a plugin is handed when there is no margin to speak of, and every figure on
/// it has to be the one a strategy written for margin can read without misbehaving.
#[test]
fn a_spot_account_crosses_as_one() {
    let view = AccountView::default();
    let record = NtAccount::new(&view);

    assert_eq!(record.margin_account, 0);
    assert!(record.margin_call_level.is_nan(), "an absent threshold is NaN, never a plausible number");
    assert_eq!(record.view(&[]), Ok(view.clone()));
    assert!(!view.is_margin_account());
    assert!(view.offers(1.0));
    assert!(!view.offers(2.0));
    assert_eq!(view.borrowing_capacity(2.0), Decimal::ZERO);
}

/// A stock account's cash split crosses with a flag that says it is there, and an account whose
/// trades settle at once carries the flag unset and no split.
#[test]
fn settlement_crosses_and_its_absence_reads_as_none() {
    let view = AccountView {
        settlement: Some(Settlement {
            settled: d("2500.00"),
            unsettled: d("750.25"),
        }),
        ..AccountView::default()
    };

    let record = NtAccount::new(&view);
    assert_eq!(record.has_settlement, 1);
    assert_eq!(record.view(&[]), Ok(view), "the split survives the crossing");

    let at_once = NtAccount::new(&AccountView::default());
    assert_eq!(at_once.has_settlement, 0);
    assert_eq!(at_once.settled_cash, NtDecimal::ZERO);
    assert_eq!(at_once.view(&[]).expect("a record this build wrote").settlement, None);
}

/// The view is serialized where a run is saved, with its money as text, and one with no settlement
/// does not grow the field.
#[test]
fn a_view_is_written_with_its_money_as_text_and_without_an_empty_settlement() {
    // A finite margin level: JSON has no infinity, so the default spot view does not round-trip
    // through `serde_json` whatever this field does.
    let json = serde_json::to_value(margin_view()).expect("a plain view serializes");
    assert!(json.get("settlement").is_none());
    assert_eq!(json["equity"], "10000.00");
    assert_eq!(json["margin_level"], 1.5, "a ratio stays a number");

    let read: AccountView = serde_json::from_value(json).expect("a view without the field reads");
    assert_eq!(read, margin_view());
}

/// The view's helpers answer the two questions a strategy asks before placing a levered order.
#[test]
fn the_view_says_what_is_on_offer_and_how_much_can_still_be_borrowed() {
    let view = margin_view();

    assert!(view.offers(1.0), "the spot level is always on offer");
    assert!(view.offers(3.0));
    assert!(!view.offers(4.0), "a level the simulation does not list is refused");
    // Liabilities after the loan may reach equity * (leverage - 1): 10_000 * 2 = 20_000, which is
    // what is already owed, so a 3x order can borrow nothing more; a 5x one has 20_000 of room.
    assert_eq!(view.borrowing_capacity(3.0), Decimal::ZERO);
    assert_eq!(view.borrowing_capacity(5.0), d("20000"));
    assert_eq!(view.borrowing_capacity(4.0), Decimal::ZERO, "no capacity at a level not on offer");
    assert_eq!(view.liability(&asset()).borrowed, d("1"));
    assert_eq!(view.liability(&asset()).total(), d("1.001"));
    assert_eq!(view.liability(&TickerId::from(Uuid::from_u128(9)).0.into()).total(), Decimal::ZERO);
}

/// The ladder is capped so the record stays a fixed layout; a view that lists more than the record
/// holds is truncated to the first slots, which is the host's configuration validation's job to
/// prevent and this test's job to pin.
#[test]
fn the_leverage_ladder_fits_the_record() {
    let mut view = margin_view();
    view.terms.as_mut().unwrap().leverage_levels = (1..=MAX_LEVERAGE_LEVELS as u32 + 2).map(|level| level as f64 + 1.0).collect();

    let record = NtAccount::new(&view);

    assert_eq!(record.level_count as usize, MAX_LEVERAGE_LEVELS);
    assert_eq!(record.view(&[]).unwrap().terms.unwrap().leverage_levels.len(), MAX_LEVERAGE_LEVELS);
}

/// Leverage crosses in both records, and a zero there — which is what a writer that sets no level
/// leaves — reads as the spot level rather than as a refusal.
#[test]
fn leverage_crosses_in_both_records_and_a_zero_reads_as_spot() {
    let order = Order::new_market_order(ticker(), OrderSide::Sell, Decimal::ONE, TimeInForce::GoodTillCanceled).with_leverage(3.0);

    let view = NtOrderView::new(&order);
    assert_eq!(view.leverage(), 3.0);
    assert_eq!(view.order().expect("a record this build wrote").leverage(), 3.0);

    let record = NtAction::from_action(&Action::SubmitOrder {
        initiator: Default::default(),
        order,
    });
    assert_eq!(record.leverage, 3.0);
    let Action::SubmitOrder { order, .. } = record.action().expect("a record this build wrote") else {
        panic!("a submit record must decode to a submission");
    };
    assert_eq!(order.leverage(), 3.0);

    let mut older = NtOrderView::new(&Order::new_market_order(
        ticker(),
        OrderSide::Buy,
        Decimal::ONE,
        TimeInForce::GoodTillCanceled,
    ));
    older.leverage = 0.0;
    assert_eq!(older.leverage(), 1.0);
    let mut older = NtAction::cancel(&OrderId::new());
    older.kind = tag::ACTION_SUBMIT;
    older.ticker = ticker().0.into_bytes();
    older.quantity = NtDecimal::new(Decimal::ONE);
    older.leverage = 0.0;
    let Action::SubmitOrder { order, .. } = older.action().expect("a record with no level set") else {
        panic!("a submit record must decode to a submission");
    };
    assert_eq!(order.leverage(), 1.0);
}

#[test]
fn a_step_reply_round_trips_its_actions_and_its_values() {
    let actions = vec![
        NtAction::cancel(&OrderId::new()),
        NtAction::submit(
            &ticker(),
            &OrderSide::Buy,
            &OrderType::Market,
            d("2"),
            &TimeInForce::GoodTillCanceled,
            None,
            1.0,
        ),
    ];
    let indicators = vec![1.5, f64::NAN, 3.25];

    let mut buffer = frame::AlignedBuffer::with_capacity(frame::reply_len(actions.len(), indicators.len()));
    frame::encode_reply(&actions, &indicators, buffer.as_mut_slice()).expect("the buffer was sized for it");

    let (out_actions, out_values) = frame::decode_reply(buffer.as_slice()).expect("what this test just wrote");
    assert_eq!(bytes_of(out_actions), bytes_of(&actions));
    assert_eq!(out_values.len(), 3);
    assert_eq!(out_values[0], 1.5);
    assert!(out_values[1].is_nan(), "a warm-up value crosses as NaN rather than being dropped");
    assert_eq!(out_values[2], 3.25);
}

/// The order of a batch is load-bearing: a cancel emitted before its replacement is what releases
/// the collateral the replacement freezes. Encoding must not reorder it.
#[test]
fn a_reply_preserves_the_order_the_actions_were_emitted_in() {
    let cancelled = OrderId::new();
    let actions = vec![
        NtAction::cancel(&cancelled),
        NtAction::submit(
            &ticker(),
            &OrderSide::Sell,
            &OrderType::StopMarket { stop_price: d("95") },
            Decimal::ONE,
            &TimeInForce::GoodTillCanceled,
            None,
            1.0,
        ),
    ];

    let mut buffer = frame::AlignedBuffer::with_capacity(frame::reply_len(2, 0));
    frame::encode_reply(&actions, &[], buffer.as_mut_slice()).expect("the buffer was sized for it");
    let (out, _) = frame::decode_reply(buffer.as_slice()).expect("what this test just wrote");

    assert_eq!(out[0].kind, tag::ACTION_CANCEL);
    assert_eq!(out[0].order_id, cancelled.0.into_bytes());
    assert_eq!(out[1].kind, tag::ACTION_SUBMIT);
}

/// A buffer that will not fit is reported rather than overrun, and the host is told how much it
/// needs so that it grows once instead of guessing.
#[test]
fn a_buffer_too_small_is_refused_with_the_length_it_needed() {
    let candles = vec![NtCandle::new(&ticker(), &OHLC::one())];
    let needed = frame::request_len(1, 0, 0, 0);

    let mut buffer = frame::AlignedBuffer::with_capacity(needed - frame::BUFFER_ALIGN);
    let short = &mut buffer.as_mut_slice()[..needed - frame::BUFFER_ALIGN];

    assert_eq!(
        frame::encode_request(&candles, &[], &[], &NtAccount::new(&AccountView::default()), &[], short),
        Err(AbiError::LengthMismatch {
            expected: needed,
            actual: needed - frame::BUFFER_ALIGN
        })
    );
}

/// Reading a record out of a misaligned buffer is undefined behaviour, so the alignment is checked
/// rather than assumed — one comparison per call, against a fault with no symptom at the call site.
#[test]
fn a_misaligned_buffer_is_refused_rather_than_read() {
    let mut buffer = frame::AlignedBuffer::with_capacity(frame::request_len(1, 1, 1, 0));
    frame::encode_request(
        &[NtCandle::new(&ticker(), &OHLC::one())],
        &[],
        &[],
        &NtAccount::new(&AccountView::default()),
        &[],
        buffer.as_mut_slice(),
    )
    .expect("the aligned buffer works");

    let offset = &buffer.as_slice()[1..];

    assert_eq!(frame::decode_request(offset), Err(AbiError::Misaligned));
}

/// A payload whose header claims more than the buffer holds is truncated, which for a fixed layout
/// is indistinguishable from a valid one until it is read past the end.
#[test]
fn a_payload_shorter_than_its_header_claims_is_refused() {
    let candles = vec![NtCandle::new(&ticker(), &OHLC::one()), NtCandle::new(&ticker(), &OHLC::zero())];
    let mut buffer = frame::AlignedBuffer::with_capacity(frame::request_len(2, 0, 0, 0));
    frame::encode_request(&candles, &[], &[], &NtAccount::new(&AccountView::default()), &[], buffer.as_mut_slice())
        .expect("the buffer was sized for it");

    // Shorter than the arrays the header announces: the cut lands inside the second candle.
    let truncated = &buffer.as_slice()[..frame::request_len(1, 0, 0, 0) - size_of::<NtAccount>()];

    assert_eq!(
        frame::decode_request(truncated),
        Err(AbiError::LengthMismatch {
            expected: frame::request_len(2, 0, 0, 0),
            actual: frame::request_len(1, 0, 0, 0) - size_of::<NtAccount>()
        })
    );

    // Long enough for the arrays but cut inside the account record: also refused.
    let torn = &buffer.as_slice()[..frame::request_len(2, 0, 0, 0) - 8];
    assert_eq!(
        frame::decode_request(torn),
        Err(AbiError::LengthMismatch {
            expected: frame::request_len(2, 0, 0, 0),
            actual: frame::request_len(2, 0, 0, 0) - 8
        })
    );
}

/// The buffer a host reuses across a run grows to fit and keeps its alignment when it does.
#[test]
fn the_reusable_buffer_grows_and_stays_aligned() {
    let mut buffer = frame::AlignedBuffer::with_capacity(64);
    assert_eq!(buffer.as_slice().as_ptr() as usize % frame::BUFFER_ALIGN, 0);

    buffer.reserve(4096);

    assert!(buffer.capacity() >= 4096);
    assert_eq!(buffer.as_slice().as_ptr() as usize % frame::BUFFER_ALIGN, 0);
}

/// A fill report crosses whole: the order, the parent when the broker minted the order, the ticker
/// and side, and the execution itself. An absent parent is the empty id and comes back as `None`.
#[test]
fn a_fill_report_round_trips_with_and_without_its_parent() {
    let placed = OrderId::new();
    let minted = OrderId::new();
    let at = Utc.with_ymd_and_hms(2026, 10, 10, 14, 0, 0).unwrap();
    let own = FillReport {
        order: placed,
        parent: None,
        ticker: ticker(),
        side: OrderSide::Buy,
        fill: Fill {
            price: d("101.50"),
            quantity: d("0.25"),
            fee: d("0.025375"),
            fee_asset: asset(),
            timestamp: at,
        },
    };
    let child = FillReport {
        order: minted,
        parent: Some(placed),
        side: OrderSide::Sell,
        ..own.clone()
    };

    let records = [NtFill::new(&own), NtFill::new(&child)];
    assert_eq!(records[0].parent, neurotrader_sdk::abi::record::NO_ID);

    let mut buffer = frame::AlignedBuffer::with_capacity(frame::fills_len(2));
    let written = frame::encode_fills(&records, buffer.as_mut_slice()).expect("the buffer is sized for two");
    assert_eq!(written, frame::fills_len(2));
    let decoded = frame::decode_fills(&buffer.as_slice()[..written]).expect("what was just written reads back");
    assert_eq!(bytes_of(decoded), bytes_of(&records));

    let back = decoded[0].report().expect("a record this build wrote");
    assert_eq!(back.order, placed);
    assert_eq!(back.parent, None);
    assert_eq!(back.ticker, ticker());
    assert_eq!(back.side, OrderSide::Buy);
    assert_eq!(back.fill, own.fill);
    assert_eq!(back.fill.notional(), d("25.375"));
    assert_eq!(back.fill.fee_asset, asset());
    assert_eq!(back.fill.timestamp, at);
    let back = decoded[1].report().expect("a record this build wrote");
    assert_eq!(back.parent, Some(placed));
    assert_eq!(back.side, OrderSide::Sell);

    // A payload shorter than its header claims is refused rather than read past its end.
    let short = &buffer.as_slice()[..written - 8];
    assert!(matches!(frame::decode_fills(short), Err(AbiError::LengthMismatch { .. })));
}

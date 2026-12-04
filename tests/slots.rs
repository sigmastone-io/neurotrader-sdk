// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The assignment of tickers to slots, over the combinations of requirements, tickers of one
//! instrument from several venues and providers, every refusal, and filling by position.

use neurotrader_market_data::{Asset, AssetType, Catalog, Ticker};
use neurotrader_sdk::quant::algorithm::{Requirement, Role, Slot, Slots, parameter_ranges};
use serde_json::json;

const NAME: &str = "Bitcoin Dip Gold Buyer";

fn asset(class: AssetType, symbol: &str) -> &'static Asset {
    Catalog
        .get_asset_by_type_and_symbol(class, symbol)
        .unwrap_or_else(|| panic!("the catalog has no {symbol}"))
}

fn named(class: AssetType, symbol: &str) -> Requirement {
    let asset = asset(class, symbol);
    Requirement::asset(*asset.id(), asset.symbol(), asset.name())
}

/// Every ticker of one instrument, on any venue and from any provider.
fn instrument(base: (AssetType, &str), quote: (AssetType, &str)) -> Vec<Ticker> {
    let (base, quote) = (asset(base.0, base.1), asset(quote.0, quote.1));
    Catalog
        .tickers_by_instrument(base.id(), quote.id())
        .iter()
        .map(|ticker| (*ticker).clone())
        .collect()
}

/// The tickers of an instrument the catalog carries from more than one venue or provider.
fn several() -> Vec<Ticker> {
    Catalog
        .tickers()
        .iter()
        .map(|ticker| Catalog.tickers_by_instrument(ticker.base(), ticker.quote()))
        .find(|tickers| tickers.len() > 1)
        .expect("the catalog has an instrument from more than one place")
        .iter()
        .map(|ticker| (*ticker).clone())
        .collect()
}

fn one(base: (AssetType, &str), quote: (AssetType, &str)) -> Ticker {
    instrument(base, quote)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("the catalog has no {}{}", base.1, quote.1))
}

fn btc_eur() -> Ticker {
    one((AssetType::Crypto, "BTC"), (AssetType::Fiat, "EUR"))
}

fn btc_usdt() -> Ticker {
    one((AssetType::Crypto, "BTC"), (AssetType::Crypto, "USDT"))
}

fn eth_eur() -> Ticker {
    one((AssetType::Crypto, "ETH"), (AssetType::Fiat, "EUR"))
}

fn eth_usdt() -> Ticker {
    one((AssetType::Crypto, "ETH"), (AssetType::Crypto, "USDT"))
}

fn sol_eur() -> Ticker {
    one((AssetType::Crypto, "SOL"), (AssetType::Fiat, "EUR"))
}

/// A share, priced in the dollar, from whichever provider lists it first.
fn share() -> Ticker {
    let apple = Catalog
        .assets()
        .iter()
        .find(|asset| *asset.asset_type() == AssetType::Stock && asset.symbol() == "AAPL")
        .expect("the catalog has Apple");
    (*Catalog.tickers_by_base(apple.id()).first().expect("Apple has a ticker")).clone()
}

fn bitcoin_in_euro() -> Slot {
    Slot::new("signal", Role::Signal)
        .base(named(AssetType::Crypto, "BTC"))
        .quote(named(AssetType::Fiat, "EUR"))
}

fn symbols(tickers: &[Ticker]) -> Vec<&str> {
    tickers.iter().map(Ticker::symbol).collect()
}

fn refusal(slots: &Slots, tickers: &[Ticker]) -> String {
    match slots.assign(NAME, tickers) {
        Ok(assigned) => panic!("expected a refusal, got {:?}", symbols(&assigned)),
        Err(error) => error.to_string(),
    }
}

#[test]
fn with_nothing_required_the_tickers_fill_the_slots_in_the_order_given() {
    let slots = Slots::new(vec![Slot::new("signal", Role::Signal), Slot::new("traded", Role::Traded)]);
    let given = [eth_eur(), btc_eur()];
    let assigned = slots.assign(NAME, &given).unwrap();
    assert_eq!(symbols(&assigned), symbols(&given));
}

#[test]
fn a_slot_naming_its_instrument_finds_it_wherever_it_stands() {
    let slots = Slots::new(vec![Slot::new("traded", Role::Traded), bitcoin_in_euro()]);
    let given = [btc_eur(), eth_eur()];
    let assigned = slots.assign(NAME, &given).unwrap();
    // The first slot takes the earliest ticker that leaves the second fillable, which is not the
    // first one.
    assert_eq!(symbols(&assigned), vec![given[1].symbol(), given[0].symbol()]);
}

#[test]
fn with_every_side_named_the_order_does_not_matter() {
    let slots = Slots::new(vec![
        bitcoin_in_euro(),
        Slot::new("traded", Role::Traded)
            .base(named(AssetType::Crypto, "ETH"))
            .quote(named(AssetType::Crypto, "USDT")),
    ]);
    for given in [[btc_eur(), eth_usdt()], [eth_usdt(), btc_eur()]] {
        let assigned = slots.assign(NAME, &given).unwrap();
        assert_eq!(assigned[0].base(), btc_eur().base());
        assert_eq!(assigned[1].base(), eth_usdt().base());
    }
}

#[test]
fn a_named_base_takes_the_asset_priced_in_anything() {
    let slots = Slots::new(vec![Slot::new("traded", Role::Traded).base(named(AssetType::Crypto, "BTC"))]);
    for ticker in [btc_eur(), btc_usdt()] {
        assert!(slots.assign(NAME, std::slice::from_ref(&ticker)).is_ok(), "{}", ticker.symbol());
    }
}

#[test]
fn every_venue_and_provider_of_the_instrument_fills_the_slot() {
    let tickers = several();
    let (base, quote) = (Catalog.base_of(&tickers[0]).unwrap(), Catalog.quote_of(&tickers[0]).unwrap());
    let slots = Slots::new(vec![
        Slot::new("traded", Role::Traded)
            .base(Requirement::asset(*base.id(), base.symbol(), base.name()))
            .quote(Requirement::asset(*quote.id(), quote.symbol(), quote.name())),
    ]);
    for ticker in tickers {
        assert!(
            slots.assign(NAME, std::slice::from_ref(&ticker)).is_ok(),
            "{} on {}",
            ticker.symbol(),
            ticker.market()
        );
    }
}

#[test]
fn a_class_is_the_catalogs_type_for_the_asset() {
    let crypto = Slots::new(vec![Slot::new("traded", Role::Traded).base(Requirement::class(AssetType::Crypto))]);
    assert!(crypto.assign(NAME, &[eth_eur()]).is_ok());

    let fiat_quote = Slots::new(vec![
        Slot::new("traded", Role::Traded)
            .base(named(AssetType::Crypto, "BTC"))
            .quote(Requirement::class(AssetType::Fiat)),
    ]);
    assert!(fiat_quote.assign(NAME, &[btc_eur()]).is_ok());
    assert_eq!(
        refusal(&fiat_quote, &[btc_usdt()]),
        format!(
            "Algorithm Validation Error: {NAME} takes Bitcoin (BTC) priced in a fiat currency as its traded instrument; {} is priced in a crypto asset.",
            btc_usdt().symbol()
        )
    );
}

#[test]
fn a_signal_named_whole_beside_a_traded_slot_that_takes_anything() {
    let slots = Slots::new(vec![bitcoin_in_euro(), Slot::new("traded", Role::Traded)]);
    let assigned = slots.assign(NAME, &[sol_eur(), btc_eur()]).unwrap();
    assert_eq!(symbols(&assigned), vec![btc_eur().symbol(), sol_eur().symbol()]);
}

#[test]
fn another_base_asset_is_named_as_such() {
    let slots = Slots::new(vec![bitcoin_in_euro()]);
    assert_eq!(
        refusal(&slots, &[eth_eur()]),
        format!(
            "Algorithm Validation Error: {NAME} takes Bitcoin (BTC) priced in Euro (EUR) as its signal instrument; {} is another asset.",
            eth_eur().symbol()
        )
    );
}

#[test]
fn the_right_base_in_another_quote_is_named_as_such() {
    let slots = Slots::new(vec![bitcoin_in_euro()]);
    assert_eq!(
        refusal(&slots, &[btc_usdt()]),
        format!(
            "Algorithm Validation Error: {NAME} takes Bitcoin (BTC) priced in Euro (EUR) as its signal instrument; {} is priced in another currency.",
            btc_usdt().symbol()
        )
    );
}

#[test]
fn an_asset_of_another_class_is_named_by_its_class() {
    let slots = Slots::new(vec![Slot::new("traded", Role::Traded).base(Requirement::class(AssetType::Crypto))]);
    let share = share();
    assert_eq!(
        refusal(&slots, std::slice::from_ref(&share)),
        format!(
            "Algorithm Validation Error: {NAME} takes a crypto asset as its traded instrument; {} is a share.",
            share.symbol()
        )
    );
}

#[test]
fn a_slot_nothing_fills_says_what_it_takes() {
    let slots = Slots::new(vec![Slot::new("traded", Role::Traded), bitcoin_in_euro()]);
    assert_eq!(
        refusal(&slots, &[eth_eur()]),
        format!("Algorithm Validation Error: {NAME} was given no instrument for its signal role, which takes Bitcoin (BTC) priced in Euro (EUR).")
    );
    let any = Slots::new(vec![Slot::new("traded", Role::Traded)]);
    assert_eq!(
        refusal(&any, &[]),
        format!("Algorithm Validation Error: {NAME} was given no instrument for its traded role, which takes any instrument.")
    );
}

#[test]
fn more_tickers_than_slots_names_the_one_that_fills_none() {
    let slots = Slots::new(vec![
        bitcoin_in_euro(),
        Slot::new("traded", Role::Traded).base(named(AssetType::Crypto, "ETH")),
    ]);
    assert_eq!(
        refusal(&slots, &[btc_eur(), eth_eur(), sol_eur()]),
        format!(
            "Algorithm Validation Error: {NAME} has two roles and was given three instruments; {} fills none of them.",
            sol_eur().symbol()
        )
    );
    let any = Slots::new(vec![Slot::new("traded", Role::Traded)]);
    assert_eq!(
        refusal(&any, &[btc_eur(), eth_eur()]),
        format!("Algorithm Validation Error: {NAME} has one role and was given two instruments; give it one.")
    );
}

#[test]
fn two_tickers_of_one_instrument_are_refused_whatever_the_slots() {
    let tickers = several();
    let (first, second) = (tickers[0].clone(), tickers[1].clone());
    let (base, quote) = (Catalog.base_of(&first).unwrap(), Catalog.quote_of(&first).unwrap());
    let slots = Slots::new(vec![Slot::new("signal", Role::Signal), Slot::new("traded", Role::Traded)]);
    assert_eq!(
        refusal(&slots, &[first.clone(), second.clone()]),
        format!(
            "Algorithm Validation Error: {NAME} was given {} and {}, which are both {} ({}) priced in {} ({}); give it one.",
            first.symbol(),
            second.symbol(),
            base.name(),
            base.symbol(),
            quote.name(),
            quote.symbol()
        )
    );
}

#[test]
fn an_instrument_two_slots_need_is_named() {
    let slots = Slots::new(vec![
        Slot::new("signal", Role::Signal).base(named(AssetType::Crypto, "BTC")),
        Slot::new("traded", Role::Traded).base(named(AssetType::Crypto, "BTC")),
    ]);
    assert_eq!(
        refusal(&slots, &[btc_eur(), eth_eur()]),
        format!(
            "Algorithm Validation Error: {NAME} has no instrument left for its traded role, which takes Bitcoin (BTC): {} is needed by another role.",
            btc_eur().symbol()
        )
    );
}

#[test]
fn an_asset_this_build_does_not_know_asks_for_a_rebuild() {
    // A ticker on an asset id the catalog was built without, as one listed later would be.
    let mut stranger = serde_json::to_value(btc_eur()).unwrap();
    stranger["base"] = json!("0b7e6a8e-2f5a-4c39-9d5e-6f00d3b1a2c4");
    stranger["symbol"] = json!("NEWEUR");
    let stranger: Ticker = serde_json::from_value(stranger).unwrap();
    let slots = Slots::new(vec![Slot::new("traded", Role::Traded).base(Requirement::class(AssetType::Crypto))]);
    assert_eq!(
        refusal(&slots, &[stranger]),
        format!(
            "Algorithm Validation Error: {NAME} takes a crypto asset as its traded instrument, and NEWEUR is of an asset this build of {NAME} \
             does not know; build it again to read the current catalog."
        )
    );
}

#[test]
fn a_declaration_is_held_to_its_own_rules() {
    assert!(Slots::new(vec![]).assign(NAME, &[]).is_err());
    let twice = Slots::new(vec![Slot::new("traded", Role::Traded), Slot::new("traded", Role::Signal)]);
    assert!(twice.assign(NAME, &[btc_eur(), eth_eur()]).unwrap_err().to_string().contains("twice"));
    let many = Slots::new((0..9).map(|at| Slot::new(format!("slot{at}"), Role::Traded)).collect());
    assert!(many.check(NAME).is_err());
}

#[test]
fn a_declaration_reads_and_writes_as_the_specification_writes_a_side() {
    let slots = Slots::new(vec![
        bitcoin_in_euro().labelled("signal"),
        Slot::new("traded", Role::Traded).base(Requirement::class(AssetType::Crypto)),
    ]);
    let written = serde_json::to_value(&slots).unwrap();
    assert_eq!(written[0]["base"]["requires"], "asset");
    assert_eq!(written[0]["base"]["asset"]["symbol"], "BTC");
    assert_eq!(written[1]["base"], json!({ "requires": "class", "class": "crypto" }));
    assert_eq!(written[1]["quote"], json!({ "requires": "any" }));
    let read: Slots = serde_json::from_value(written).unwrap();
    assert_eq!(read, slots);

    // A side left out requires nothing.
    let bare: Slots = serde_json::from_value(json!([{ "key": "traded", "role": "traded", "label": "traded" }])).unwrap();
    assert_eq!(bare.slots()[0].base, Requirement::Any);
}

#[test]
fn the_ranges_of_a_schema_are_read_by_the_convention() {
    let schema = json!({
        "type": "object",
        "properties": {
            "window": { "type": "integer", "default": 90, "minimum": 20, "maximum": 250 },
            "fraction": { "type": "number", "default": 0.5, "minimum": 0.05, "maximum": 1.0 },
            "loose": { "type": "number", "default": 2.0 },
            "hedge": { "type": "boolean", "default": false }
        }
    });
    let ranges = parameter_ranges(&schema);
    assert_eq!(ranges.len(), 3);
    let window = ranges.iter().find(|range| range.key == "window").unwrap();
    assert!(window.integer && window.is_complete());
    assert_eq!((window.default, window.minimum, window.maximum), (Some(90.0), Some(20.0), Some(250.0)));
    assert!(ranges.iter().find(|range| range.key == "fraction").unwrap().is_complete());
    assert!(!ranges.iter().find(|range| range.key == "loose").unwrap().is_complete());
    assert!(parameter_ranges(&json!({ "type": "object" })).is_empty());
}

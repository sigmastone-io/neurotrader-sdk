// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Instrument slots: which instruments an algorithm takes, and the one rule by which the tickers it
//! is given reach them.
//!
//! An algorithm that reads more than one instrument has to know which ticker is which: the one it
//! reads a signal from and the one it trades are not interchangeable. A [`Slots`] declaration says
//! so once, as data. Each [`Slot`] has a key, a [`Role`], a label, and for the base and the quote
//! asset of its instrument a [`Requirement`]: nothing, an asset class, or one asset by its global id.
//!
//! [`Slots::assign`] is the rule every algorithm matches by, so that every algorithm refuses in the
//! same words:
//!
//! 1. A ticker may fill a slot when it meets the slot's requirement on both sides. An asset is compared by its id and a class by the catalog's type
//!    for the asset. A ticker's symbol is never read for it.
//! 2. An assignment gives every slot one ticker and every ticker one slot. Where there is none, the algorithm refuses, with a sentence naming the
//!    first slot that cannot be filled, what it requires and what it was offered.
//! 3. Where there is more than one, the order the tickers were given in decides: the first slot takes the earliest ticker that leaves the other slots
//!    fillable, then the second slot, and so on.
//!
//! With every side [`Requirement::Any`] this is filling by position. With every side naming an
//! asset the order does not matter.
//!
//! **The class of an asset is read from the catalog this library was built with.** A ticker carries
//! its assets as ids and no class. An asset listed after the library was built is not in its copy of
//! the catalog, and a slot that requires a class refuses a ticker on it with a sentence that says to
//! build the algorithm again. A slot that requires an asset compares ids, which needs no catalog.
//!
//! An algorithm declares its slots in [`Definition::slots`](crate::quant::algorithm::Definition::slots),
//! calls [`Slots::assign`] in `validate`, and takes its tickers in slot order from it in `setup`.

use std::collections::HashSet;
use std::fmt;

use neurotrader_market_data::{AssetId, AssetType, Catalog, Ticker};
use serde::{Deserialize, Serialize};

use crate::quant::algorithm::AlgorithmError;

/// The most slots a declaration may hold.
pub const MAX_SLOTS: usize = 8;

/// What an algorithm does with the instrument in a slot.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Read for a condition and never traded.
    Signal,
    /// Read, and has orders placed on it.
    Traded,
}

/// One asset, by its global id, with the symbol and the name a refusal calls it by.
///
/// The symbol and the name are written into the algorithm beside the id, so that a refusal can name
/// the asset whether or not this library's copy of the catalog holds it. Only the id is compared.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NamedAsset {
    pub id: AssetId,
    pub symbol: String,
    pub name: String,
}

impl NamedAsset {
    pub fn new(id: AssetId, symbol: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id,
            symbol: symbol.into(),
            name: name.into(),
        }
    }
}

impl fmt::Display for NamedAsset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.symbol)
    }
}

/// What one side of a slot's instrument, its base asset or its quote asset, has to be.
///
/// On the wire, tagged on `requires`: `{"requires": "any"}`, `{"requires": "class", "class":
/// "crypto"}`, `{"requires": "asset", "asset": {"id": ..., "symbol": "BTC", "name": "Bitcoin"}}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(tag = "requires", rename_all = "snake_case")]
pub enum Requirement {
    /// Nothing is required of this side.
    #[default]
    Any,
    /// The asset is of this class of the catalog.
    Class { class: AssetType },
    /// The asset is this one, by its id.
    Asset { asset: NamedAsset },
}

impl Requirement {
    pub fn class(class: AssetType) -> Self {
        Self::Class { class }
    }

    pub fn asset(id: AssetId, symbol: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Asset {
            asset: NamedAsset::new(id, symbol, name),
        }
    }

    /// What this side is called in a sentence, or `None` where it requires nothing.
    fn phrase(&self) -> Option<String> {
        match self {
            Self::Any => None,
            Self::Class { class } => Some(class_noun(*class).to_owned()),
            Self::Asset { asset } => Some(asset.to_string()),
        }
    }
}

/// One instrument an algorithm takes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Unique among the algorithm's slots.
    pub key: String,
    pub role: Role,
    /// What a refusal calls the slot: it completes "its ___ instrument" and "its ___ role", so a
    /// lowercase noun or adjective such as `signal` or `traded`.
    pub label: String,
    #[serde(default)]
    pub base: Requirement,
    #[serde(default)]
    pub quote: Requirement,
}

impl Slot {
    /// A slot that requires nothing of either side, labelled by its key.
    pub fn new(key: impl Into<String>, role: Role) -> Self {
        let key = key.into();
        Self {
            label: key.clone(),
            key,
            role,
            base: Requirement::Any,
            quote: Requirement::Any,
        }
    }

    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn base(mut self, requirement: Requirement) -> Self {
        self.base = requirement;
        self
    }

    pub fn quote(mut self, requirement: Requirement) -> Self {
        self.quote = requirement;
        self
    }

    /// What the slot takes, in words: "Bitcoin (BTC) priced in Euro (EUR)", "a crypto asset", "any
    /// instrument".
    pub fn takes(&self) -> String {
        match (self.base.phrase(), self.quote.phrase()) {
            (None, None) => "any instrument".to_owned(),
            (Some(base), None) => base,
            (Some(base), Some(quote)) => format!("{base} priced in {quote}"),
            (None, Some(quote)) => format!("an instrument priced in {quote}"),
        }
    }

    /// Why `ticker` cannot fill this slot, or `None` where it can.
    fn misfit(&self, ticker: &Ticker) -> Option<Misfit> {
        match &self.base {
            Requirement::Any => {}
            Requirement::Asset { asset } if asset.id == *ticker.base() => {}
            Requirement::Asset { .. } => return Some(Misfit::BaseAsset),
            Requirement::Class { class } => match class_of(ticker.base()) {
                Some(found) if found == *class => {}
                found => return Some(Misfit::BaseClass(found)),
            },
        }
        match &self.quote {
            Requirement::Any => {}
            Requirement::Asset { asset } if asset.id == *ticker.quote() => {}
            Requirement::Asset { .. } => return Some(Misfit::QuoteAsset),
            Requirement::Class { class } => match class_of(ticker.quote()) {
                Some(found) if found == *class => {}
                found => return Some(Misfit::QuoteClass(found)),
            },
        }
        None
    }

    fn fits(&self, ticker: &Ticker) -> bool {
        self.misfit(ticker).is_none()
    }
}

/// Why a ticker does not fill a slot. A class of `None` is an asset this library's catalog does not
/// hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Misfit {
    BaseAsset,
    BaseClass(Option<AssetType>),
    QuoteAsset,
    QuoteClass(Option<AssetType>),
}

/// An algorithm's slots, in the order its tickers are handed back in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(transparent)]
pub struct Slots(Vec<Slot>);

impl Slots {
    pub fn new(slots: Vec<Slot>) -> Self {
        Self(slots)
    }

    pub fn slots(&self) -> &[Slot] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The slot under `key`.
    pub fn get(&self, key: &str) -> Option<&Slot> {
        self.0.iter().find(|slot| slot.key == key)
    }

    /// Where the slot under `key` stands, which is where its ticker stands in what
    /// [`assign`](Self::assign) answers.
    pub fn position(&self, key: &str) -> Option<usize> {
        self.0.iter().position(|slot| slot.key == key)
    }

    /// Whether the declaration itself is one: at least one slot, at most [`MAX_SLOTS`], each key
    /// once. A fault here is the author's, not the user's.
    pub fn check(&self, algorithm: &str) -> Result<(), AlgorithmError> {
        if self.0.is_empty() {
            return Err(refusal(format!("{algorithm} declares no instrument slot.")));
        }
        if self.0.len() > MAX_SLOTS {
            return Err(refusal(format!(
                "{algorithm} declares {} instrument slots; at most {MAX_SLOTS} are allowed.",
                self.0.len()
            )));
        }
        let mut keys = HashSet::new();
        for slot in &self.0 {
            if !keys.insert(slot.key.as_str()) {
                return Err(refusal(format!("{algorithm} declares the instrument slot `{}` twice.", slot.key)));
            }
        }
        Ok(())
    }

    /// The tickers in slot order, or the refusal of the set, in a sentence that begins with the
    /// algorithm's name.
    ///
    /// Call it from `validate` to refuse a set before the run starts, and from `setup` to take the
    /// tickers: the answer is the same both times.
    pub fn assign(&self, algorithm: &str, tickers: &[Ticker]) -> Result<Vec<Ticker>, AlgorithmError> {
        self.check(algorithm)?;
        let slots = &self.0;

        // Two tickers of one instrument: the user meant one of them, and which is not for the
        // algorithm to guess.
        for (at, first) in tickers.iter().enumerate() {
            if let Some(second) = tickers[at + 1..]
                .iter()
                .find(|other| other.base() == first.base() && other.quote() == first.quote())
            {
                return Err(refusal(format!(
                    "{algorithm} was given {} and {}, which are both {}; give it one.",
                    first.symbol(),
                    second.symbol(),
                    instrument_of(first)
                )));
            }
        }

        if let Some(order) = matching(slots, tickers, slots.len()) {
            if tickers.len() == slots.len() {
                return Ok(order.into_iter().map(|at| tickers[at].clone()).collect());
            }
            // Every slot is filled and tickers are left over.
            let spare = tickers.iter().enumerate().find(|(at, _)| !order.contains(at)).map(|(_, ticker)| ticker);
            let surplus = tickers.iter().find(|ticker| !slots.iter().any(|slot| slot.fits(ticker))).or(spare);
            return Err(refusal(match surplus {
                Some(ticker) if !slots.iter().any(|slot| slot.fits(ticker)) => format!(
                    "{algorithm} has {} and was given {}; {} fills none of them.",
                    count(slots.len(), "role", "roles"),
                    count(tickers.len(), "instrument", "instruments"),
                    ticker.symbol()
                ),
                _ => format!(
                    "{algorithm} has {} and was given {}; give it {}.",
                    count(slots.len(), "role", "roles"),
                    count(tickers.len(), "instrument", "instruments"),
                    number(slots.len())
                ),
            }));
        }

        // The first slot that cannot be filled together with the slots before it.
        let failing = (0..slots.len())
            .find(|&end| matching(slots, tickers, end + 1).is_none())
            .unwrap_or(slots.len() - 1);
        let slot = &slots[failing];

        let candidates: Vec<&Ticker> = tickers.iter().filter(|ticker| slot.fits(ticker)).collect();
        if !candidates.is_empty() {
            // Something fits it, and an earlier slot needs it.
            let symbols: Vec<&str> = candidates.iter().map(|ticker| ticker.symbol()).collect();
            return Err(refusal(format!(
                "{algorithm} has no instrument left for its {} role, which takes {}: {} {} needed by another role.",
                slot.label,
                slot.takes(),
                list(&symbols),
                if symbols.len() == 1 { "is" } else { "are" }
            )));
        }

        // Nothing fits it. What it was offered: a ticker no slot takes, where there is one; then the
        // ticker in its place.
        let offered = tickers
            .iter()
            .find(|ticker| !slots.iter().any(|other| other.fits(ticker)))
            .or_else(|| tickers.get(failing).filter(|_| tickers.len() >= slots.len()));
        Err(refusal(match offered {
            Some(ticker) => {
                let why = match slot.misfit(ticker) {
                    Some(Misfit::BaseAsset) => "is another asset".to_owned(),
                    Some(Misfit::BaseClass(Some(class))) => format!("is {}", class_noun(class)),
                    Some(Misfit::QuoteAsset) => "is priced in another currency".to_owned(),
                    Some(Misfit::QuoteClass(Some(class))) => format!("is priced in {}", class_noun(class)),
                    Some(Misfit::BaseClass(None) | Misfit::QuoteClass(None)) => {
                        return Err(refusal(format!(
                            "{algorithm} takes {} as its {} instrument, and {} is of an asset this build of {algorithm} does not \
                             know; build it again to read the current catalog.",
                            slot.takes(),
                            slot.label,
                            ticker.symbol()
                        )));
                    }
                    None => "fits another role".to_owned(),
                };
                format!(
                    "{algorithm} takes {} as its {} instrument; {} {why}.",
                    slot.takes(),
                    slot.label,
                    ticker.symbol()
                )
            }
            None => format!(
                "{algorithm} was given no instrument for its {} role, which takes {}.",
                slot.label,
                slot.takes()
            ),
        }))
    }
}

/// The first assignment of the first `end` slots, by the order of the tickers: for each slot in
/// turn the earliest ticker that leaves the slots after it fillable. The positions of the tickers, in
/// slot order.
fn matching(slots: &[Slot], tickers: &[Ticker], end: usize) -> Option<Vec<usize>> {
    fn search(slots: &[Slot], tickers: &[Ticker], end: usize, taken: &mut Vec<usize>) -> bool {
        let next = taken.len();
        if next == end {
            return true;
        }
        for (at, ticker) in tickers.iter().enumerate() {
            if taken.contains(&at) || !slots[next].fits(ticker) {
                continue;
            }
            taken.push(at);
            if search(slots, tickers, end, taken) {
                return true;
            }
            taken.pop();
        }
        false
    }
    let mut taken = Vec::with_capacity(end);
    search(slots, tickers, end, &mut taken).then_some(taken)
}

/// The class of an asset, as this library's catalog has it.
fn class_of(id: &AssetId) -> Option<AssetType> {
    Catalog.get_asset_by_id(id).map(|asset| *asset.asset_type())
}

/// A ticker's instrument in words, from the catalog where it knows the assets.
fn instrument_of(ticker: &Ticker) -> String {
    match (Catalog.base_of(ticker), Catalog.quote_of(ticker)) {
        (Some(base), Some(quote)) => format!("{} ({}) priced in {} ({})", base.name(), base.symbol(), quote.name(), quote.symbol()),
        _ => "one instrument".to_owned(),
    }
}

fn class_noun(class: AssetType) -> &'static str {
    match class {
        AssetType::Fiat => "a fiat currency",
        AssetType::Crypto => "a crypto asset",
        AssetType::Stock => "a share",
        AssetType::Etf => "an exchange-traded fund",
        AssetType::Fund => "a fund",
    }
}

fn number(n: usize) -> String {
    const WORDS: [&str; 11] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    WORDS.get(n).map_or_else(|| n.to_string(), |word| (*word).to_owned())
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

fn list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn refusal(message: String) -> AlgorithmError {
    AlgorithmError::ValidationError(message)
}

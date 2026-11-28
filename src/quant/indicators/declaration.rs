// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use std::collections::HashSet;

use neurotrader_market_data::TickerId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::quant::indicators::error::IndicatorError;
use crate::quant::indicators::kind::Kind;

/// The declaration format this build reads and writes.
///
/// Bumped only when an older document would be *misread*, not when a field is added: everything
/// below is either required today or has a default that reproduces today's behaviour, so a
/// version-1 document keeps meaning what it meant. Two extensions are already foreseen and
/// deliberately not built — an `interval` on an entry (an indicator on a coarser interval than the
/// run's, which the engine's candle aggregator could already fold) and a `source` naming another
/// declared indicator (chains). Both are additive; leaving room for them costs nothing now.
///
/// Multiple outputs per indicator did not bump it, and the reasoning is worth recording. A kind that
/// had one output still has one, and a series from such a kind is still called exactly what the
/// declaration called it, so every version-1 document that resolved before resolves to the same
/// columns now. What did change is that [`OUTPUT_SEPARATOR`] joined [`SERIES_SEPARATOR`] as a
/// character a name may not contain — a *new refusal*, not a new reading. A document that used one is
/// rejected on sight instead of being quietly understood as something else, which is the outcome a
/// version check exists to produce, so raising the version would only add a second way to say no.
pub const CURRENT_VERSION: u32 = 1;

/// What an algorithm says it needs, as it comes across the plugin boundary.
///
/// This is a *declaration* and nothing more. It says which indicators exist and what feeds them; it
/// does not ask the engine to compute anything. The values are produced on the algorithm's side of
/// the wall by [`IndicatorSet`](crate::quant::indicators::IndicatorSet), which the trait drives, so
/// the strategy author writes strategy code and no plumbing.
///
/// It is JSON rather than a Rust type because algorithms are meant to become plugins, possibly not
/// written in Rust: a JSON document crosses that boundary and a `Vec<Entry>` does not.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub version: u32,
    #[serde(default)]
    pub indicators: Vec<Entry>,
}

/// One declared indicator.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The algorithm's own handle for this indicator, unique within the declaration.
    ///
    /// It is what the strategy body looks the value up by and what names the column in the run's
    /// output. Deliberately a name and not a position: reordering a declaration cannot then change
    /// which value a strategy reads.
    pub name: String,

    /// Which indicator to build. Checked against the registry before the run starts.
    pub kind: Kind,

    /// The indicator's own parameters — `{"period": 9}` and the like.
    #[serde(default = "empty_object")]
    pub params: Value,

    /// Which of the algorithm's tickers feeds it. Defaults to the first, which is the single-asset
    /// case and most of them.
    #[serde(default)]
    pub source: Source,

    /// What to call this series on a chart. Defaults to [`name`](Self::name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Which ticker an indicator is computed from.
///
/// An algorithm's tickers are not known until `initialize`, so a declaration states a *rule* rather
/// than an id — except where it genuinely means one particular ticker, which the last two forms are
/// for. Note that the symbol form carries a market: a symbol does not identify a ticker (around two
/// thousand of them collide in the catalog), so it is taken with a market or refused.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Source {
    /// `"first"` or `"all"`.
    Rule(Rule),
    /// `{"ticker_id": "…"}`.
    Ticker { ticker_id: TickerId },
    /// `{"symbol": "AAPL", "market": "XNAS"}`: the provider's symbol, exactly, and the catalog's
    /// venue code (an ISO 10383 MIC where one exists, else a lowercase code of the catalog's own).
    /// A symbol two providers serve on one venue resolves to whichever of them the algorithm reads.
    Symbol { symbol: String, market: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// The algorithm's first data source. One indicator instance.
    #[default]
    First,
    /// Every ticker the algorithm reads, one indicator instance each. Series are then named per
    /// ticker, and the strategy looks them up by name *and* ticker.
    All,
}

impl Default for Source {
    fn default() -> Self {
        Source::Rule(Rule::First)
    }
}

fn empty_object() -> Value {
    json!({})
}

impl Declaration {
    /// Parses and checks a declaration document on its own — everything that can be judged without
    /// knowing which tickers the algorithm ended up with.
    ///
    /// Resolving [`Source`] against real tickers, and therefore the rest of the checking, happens in
    /// [`IndicatorSet::build`](crate::quant::indicators::IndicatorSet::build).
    pub fn parse(document: &str) -> Result<Self, IndicatorError> {
        let declaration: Declaration = serde_json::from_str(document).map_err(|error| IndicatorError::Malformed(error.to_string()))?;
        if declaration.version != CURRENT_VERSION {
            return Err(IndicatorError::UnsupportedVersion {
                found: declaration.version,
                supported: CURRENT_VERSION,
            });
        }

        let mut seen: HashSet<&str> = HashSet::new();
        for entry in declaration.indicators.iter() {
            if entry.name.trim().is_empty() {
                return Err(IndicatorError::Entry {
                    name: entry.name.clone(),
                    reason: "an indicator needs a name".to_string(),
                });
            }
            // A series name is a declared name with an output and a ticker appended, so a declared
            // name holding either separator would be indistinguishable from one of those compounds:
            // `my.sma` cannot be told apart from the `sma` output of an entry called `my`.
            if let Some(separator) = [OUTPUT_SEPARATOR, SERIES_SEPARATOR]
                .into_iter()
                .find(|separator| entry.name.contains(*separator))
            {
                return Err(IndicatorError::Entry {
                    name: entry.name.clone(),
                    reason: format!(
                        "'{}' separates a series name into its parts and cannot appear in an indicator's name",
                        separator
                    ),
                });
            }
            if !seen.insert(entry.name.as_str()) {
                return Err(IndicatorError::DuplicateName(entry.name.clone()));
            }
            entry.kind.check(&entry.params).map_err(|error| IndicatorError::Entry {
                name: entry.name.clone(),
                reason: error.to_string(),
            })?;
        }
        Ok(declaration)
    }
}

impl Entry {
    /// The label a chart should carry, which is the declared one or the name itself.
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// What separates a declared name from the ticker it was fanned out over, in a series name.
///
/// Only [`Rule::All`] produces these; a `first` or explicit source names one series and it is
/// called exactly what the declaration called it.
pub const SERIES_SEPARATOR: char = '@';

/// What separates a declared name from the output of the indicator it names, in a series name.
///
/// Only a kind with more than one output produces these; a kind with a single unnamed output names
/// one series per ticker and it keeps the declared name. The two suffixes compose in this order — an
/// entry `bb` on a `bollinger` fanned out over two pairs gives `bb.upper@BTCEUR` and the rest — so a
/// series name reads outwards from the declaration: what was asked for, which part of it, and where
/// it was measured.
pub const OUTPUT_SEPARATOR: char = '.';

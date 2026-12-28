# neurotrader-sdk

This crate is the Rust SDK for Neurotrader algorithms. Neurotrader is a desktop application that
tests trading algorithms on historical market data and runs them on a live market. An algorithm
that does not come with the application is added to it as a plugin, which is a library that
Neurotrader loads. The SDK holds everything that such a plugin is written against, and nothing
else: the trait that an algorithm implements, the types of a candle, an order and an account, the
indicators, and the binary boundary between the plugin and the application.

The crate is for authors of algorithms. If you want to write an algorithm in Rust, start from
[neurotrader-plugin-skeleton](https://github.com/sigmastone-io/neurotrader-plugin-skeleton), which
is a complete plugin project that depends on this crate, and use this page as the reference. The
part of Neurotrader that loads a plugin and runs it is called the engine, or the host, on this
page. The engine is a separate program, and its source is not in this repository.

An algorithm implements `quant::algorithm::Adapter`. The engine hands it candles and the state of
its account; it hands back `trading::Action`s. It never simulates a fill, never decides a fee, and
never touches the disk — the host owns all of that.

```rust
use neurotrader_sdk::prelude::*;
```

## What is here

| Module | What it holds |
|---|---|
| `quant::algorithm` | `Adapter` (the trait), `Definition`, `AlgorithmId`, `Category`, `AlgorithmError` |
| `quant::indicators` | The declaration format, the indicators themselves, and `IndicatorSet` |
| `quant` | `OHLC`, `Timestamp`, `Interval`, `Bucketing`, `Schedule`/`Period` |
| `trading` | `Action`, `Order`, `Holding`, `Fill`, the order enums, and `InstrumentRules` |
| `decimal` | `Decimal`, the exact number every price, quantity and balance is |
| `determinism` | `Prng`, the generator a seeded algorithm draws from |
| `algorithm_instance` | `AlgorithmInstanceId`, the identity the host stamps on every action |
| `logging::targets` | `ALGORITHM`, the one target an algorithm logs under |

`tracing` is re-exported at the crate root so a plugin's events reach the host's subscriber rather
than a second, unconfigured one.

## What is deliberately not here

The engine's own machinery: brokers and order simulation, runners and execution contexts, the data
store and its providers, the execution journal and the run's Parquet output, the HTTP API,
configuration, and the secret store. An algorithm sees none of it, so none of it is part of the
plugin contract.

Also absent: the `Factory` that registers algorithms with a running engine, and the `builtin`
baselines. Both belong to the host.

## The shape of an algorithm

`Adapter` has four methods an algorithm is expected to write, and two more it may:

| Method | When it runs | What it is for |
|---|---|---|
| `validate` | before a run starts | refuse a configuration this strategy cannot trade |
| `setup` | once, before the first candle | resolve tickers, look up indicator handles, reset carried state |
| `step` | once per candle set | the strategy itself: candles in, actions out |
| `definition` / `parameters` | any time | what the catalog shows about this algorithm |
| `store_state` / `restore_state` | on pause and resume | what only the algorithm knows |
| `seed` | once, before `setup` | the `u64` this instance's randomness is drawn from |

`initialize` and `run` are **provided**, and they are what the engine actually calls. Each does one
thing with the declared indicators — builds them, feeds them — before handing over to `setup` and
`step`. Overriding one of those instead of implementing its required half is the way to silently
lose every indicator.

`step` is given the holdings, the orders still outstanding with the broker, and this candle set.
Open orders are supplied rather than remembered because an algorithm knows what it asked for but not
what became of it: whether an entry filled, whether a bracket is still protecting a position,
whether the collateral it froze has been given back. The broker is the only thing that knows.

Actions submitted while processing candle *t* are worked after `step` returns, so nothing can fill
on the candle that produced it. Within one batch they are worked in the order they were emitted —
which is why a resting order that has to move emits its cancel *before* the replacement, so the
collateral is released before the new order asks to freeze it.

## Indicators are declared, not computed

An algorithm returns a JSON `Declaration` from `indicators()` and reads values by `Handle`. Nothing
in the engine learns what a moving average is; the work happens on this side of the boundary, in
`IndicatorSet`, which the provided `initialize` builds and the provided `run` feeds.

```json
{
  "version": 1,
  "indicators": [
    { "name": "fast", "kind": "sma", "params": { "period": 20 } },
    { "name": "slow", "kind": "sma", "params": { "period": 50 } },
    { "name": "bb", "kind": "bollinger", "params": { "period": 20, "multiplier": 2.0 } }
  ]
}
```

It is JSON rather than a Rust type because algorithms are meant to become plugins, possibly not
written in Rust. It belongs to the *instance*, not the type: parameters can change a period, so what
an instance actually needs depends on how it was constructed.

Kinds this build knows: `sma`, `ema`, `bollinger`, `rsi`, `roc`, `macd`, `donchian`, `atr`. A name
that is not one of them is a validation failure before the run starts, not a series that silently
never appears.

One entry is one indicator but not necessarily one series. A kind with several outputs names each
`<entry>.<output>` — `bb.upper`, `bb.middle`, `bb.lower` — while a kind with one output keeps
exactly the name the declaration gave it. `source` decides which ticker feeds an entry: `"first"`
(the default), `"all"` for one instance per ticker, or a specific `{"ticker_id": …}` or
`{"symbol": …, "market": …}`.

**Warm-up belongs to the indicator.** A value is `NaN` until its window is full, never `0.0`, because
zero is a plausible value and a consumer cannot tell it apart from a real one. Test for finiteness
before you trade on it.

**Who computes them is the author's choice.** By default the set lives in the plugin and is fed there. With
`host_indicators: true` in its `Definition`, an algorithm has the engine compute the same declaration and send the
values with each step. `setup` and `step` read them in the same way. The engine can then warm the algorithm up before a
live run without asking it for a decision, and a plugin written in another language needs no indicator library. The
binary frames such a plugin reads and writes are recorded with their values in [`frames/`](frames).

## Exact amounts and the rules of an instrument

A price, a quantity, a balance and a fee are a `Decimal`: the number as the venue wrote it, with no binary
rounding. A statistic stays an `f64`: a volume, an indicator, an average. A candle offers each price in both
forms, `close()` to decide from and `close_f64()` to compute with.

```rust
let level: Decimal = "50600.01".parse()?;      // exact
let from_a_calculation = Decimal::from_f64(0.1 + 0.2);   // Some(0.30000000000000004), the number the f64 prints as
let back: f64 = level.to_f64();                 // the nearest f64
```

A venue accepts a price only on its tick and a quantity only on its step, and refuses an order under its
minimums. The host supplies these rules per ticker through `Adapter::rules` before `setup`, and the broker
holds every order to them, in a backtest as at the venue. An algorithm that keeps them sends what the broker
accepts:

```rust
fn rules(&mut self, rules: &HashMap<TickerId, InstrumentRules>) {
    self.rules = rules.clone();
}

// In `step`: sell everything the venue lets an order sell, and put a computed stop on the tick.
let rules = &self.rules[&ticker];
if let Ok(Some(quantity)) = rules.sellable(holding.free(), candle.close()) {
    let stop = rules.price(candle.close_f64() * 0.98, Rounding::Down)?;
    // ...
}
```

`sellable` floors the balance to the step and answers `None` where what is left is under a minimum, which is
the case of a remainder too small to sell. An instrument whose venue published no rule answers an operation
that needs one with an error, and assumes nothing.

## Instrument slots

An algorithm that reads more than one instrument has to know which ticker is which. It may declare
its slots in `Definition::slots`: for each a key, a `Role` (`signal`, read and never traded, or
`traded`), a label, and for the base and the quote asset a `Requirement` (`Any`, a `Class` of the
catalog, or one `Asset` by its id). `Slots::assign` is then the one rule its tickers reach the
slots by: a ticker fills a slot when it meets both requirements, every slot takes one ticker and
every ticker one slot, and where several assignments exist the order the tickers came in decides.
Call it in `validate` to refuse a set with a sentence the user can act on, and in `setup` to take
the tickers in slot order.

```rust
let slots = Slots::new(vec![
    Slot::new("signal", Role::Signal).base(Requirement::asset(bitcoin, "BTC", "Bitcoin")),
    Slot::new("traded", Role::Traded),
]);
let tickers = slots.assign("Bitcoin Dip Buyer", &tickers)?; // [signal, traded]
```

The class of an asset is read from the catalog the plugin was built with. A slot that requires a
class refuses a ticker on an asset listed after that, and says to build the algorithm again.

An algorithm with no slots declared matches its tickers by its own code, as before.

## Parameter ranges

`Definition::parameter_schema` is JSON Schema. A numeric parameter carries `default`, `minimum` and
`maximum`, the range a user could sensibly sweep; `quant::algorithm::parameter_ranges` reads them
back.

## Determinism is half the author's

The engine promises that everything it controls is a function of the data and one `u64`. It derives
a seed per instance and supplies it through `Adapter::seed` before `initialize`. An algorithm that
draws from it — see `determinism::Prng` — makes a run replayable; one that reaches for `rand::rng()`
or the clock makes it not, and nothing at this boundary can stop it.

A resumed run is handed the *same* seed again, not a fresh one, so an algorithm that keeps a
generator must save its cursor in `store_state`. Re-seeding alone would replay every draw the run
had already made.

## A whole algorithm

```rust
use std::collections::{HashMap, HashSet};

use neurotrader_sdk::prelude::*;
use neurotrader_sdk::tracing;
use serde_json::{Value, json};

const DECLARATION: &str = r#"{
  "version": 1,
  "indicators": [
    { "name": "fast", "kind": "sma", "params": { "period": 20 } },
    { "name": "slow", "kind": "sma", "params": { "period": 50 } }
  ]
}"#;

#[derive(Clone)]
pub struct Crossover {
    definition: Definition,
    indicators: IndicatorSet,
    fast: Option<Handle>,
    slow: Option<Handle>,
    ticker: Option<TickerId>,
    previously_above: bool,
}

impl Crossover {
    pub fn new() -> Self {
        Self {
            definition: Definition {
                id: AlgorithmId::from("crossover"),
                name: "SMA crossover".into(),
                description: "Buys when the fast average crosses above the slow one.".into(),
                category: HashSet::from([Category::TechnicalAnalysis]),
                parameter_schema: None,
                indicators: None,
                slots: None,
                host_indicators: false,
            },
            indicators: IndicatorSet::default(),
            fast: None,
            slow: None,
            ticker: None,
            previously_above: false,
        }
    }
}

impl Adapter for Crossover {
    fn definition(&self) -> &Definition {
        &self.definition
    }

    fn parameters(&self) -> Option<Value> {
        None
    }

    fn validate(&self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        match tickers.len() {
            1 => Ok(()),
            other => Err(AlgorithmError::ValidationError(format!("expects exactly one ticker, got {other}"))),
        }
    }

    fn indicators(&self) -> Option<&str> {
        Some(DECLARATION)
    }

    // Required of any algorithm that declares indicators: the trait has the machinery but, having
    // no fields, nowhere to put it.
    fn indicator_set(&self) -> Option<&IndicatorSet> {
        Some(&self.indicators)
    }

    fn indicator_set_mut(&mut self) -> Option<&mut IndicatorSet> {
        Some(&mut self.indicators)
    }

    fn setup(&mut self, tickers: Vec<Ticker>) -> Result<(), AlgorithmError> {
        self.ticker = tickers.first().map(|ticker| *ticker.id());
        self.fast = self.indicators.handle("fast");
        self.slow = self.indicators.handle("slow");
        self.previously_above = false;
        Ok(())
    }

    fn step(
        &mut self,
        _holdings: &HashMap<AssetId, Holding>,
        _open_orders: &[Order],
        _market: &HashMap<TickerId, OHLC>,
        _account: &AccountView,
    ) -> Vec<Action> {
        let (Some(ticker), Some(fast), Some(slow)) = (self.ticker, self.fast, self.slow) else {
            return vec![];
        };

        // NaN until both windows are full. Nothing to decide on before then.
        let (fast, slow) = (self.indicators.value(fast), self.indicators.value(slow));
        if !fast.is_finite() || !slow.is_finite() {
            return vec![];
        }

        let above = fast > slow;
        let crossed_up = above && !self.previously_above;
        self.previously_above = above;

        if !crossed_up {
            return vec![];
        }

        tracing::debug!(target: targets::ALGORITHM, "{ticker}: fast crossed above slow, buying.");
        vec![Action::SubmitOrder {
            // The host stamps the real instance id on every action it is handed.
            initiator: AlgorithmInstanceId::default(),
            order: Order::new_market_order(ticker, OrderSide::Buy, Decimal::ONE, TimeInForce::GoodTillCanceled),
        }]
    }

    // Which side of the cross we were on is the only thing the engine cannot tell us on a resume.
    // The indicators are captured and put back by the same machinery that built them.
    fn store_state(&self) -> Option<Value> {
        Some(json!({ "previously_above": self.previously_above }))
    }

    fn restore_state(&mut self, state: &Value) -> Result<(), AlgorithmError> {
        self.previously_above = state["previously_above"]
            .as_bool()
            .ok_or_else(|| AlgorithmError::ExecutionError("state is missing `previously_above`".into()))?;
        Ok(())
    }
}
```

## Logging

Log through the re-exported `tracing`, under the one target the engine filters an algorithm's events
by:

```rust
tracing::debug!(target: targets::ALGORITHM, "{}: crossed above, buying.", ticker_id);
```

Note the colon in `target:`. Written `target =` it still compiles, and quietly becomes an ordinary
event field while the event itself is filed under the module path — where the engine's filter will
not find it.

## Building

```bash
cargo build
cargo test
```

Rust 2024 edition; a toolchain of 1.85 or newer. The two git dependencies, `neurotrader-market-data`
and `id-type`, are public and fetched over HTTPS. Both are named by the tag of a release.

## Versions

A release of the SDK has the version of the release of Neurotrader that it is made for. If the SDK is
released again for the same Neurotrader, the version gets one more number at its end. This is the
SDK 0.1.0-beta.6.1, the second release for Neurotrader 0.1.0-beta.6. Each release is a tag of this
repository, and a plugin names the tag in its `Cargo.toml`:

```toml
[dependencies.neurotrader-sdk]
git = "https://github.com/sigmastone-io/neurotrader-sdk.git"
tag = "v0.1.0-beta.6.1"
```

**Build a plugin with the SDK that is made for the Neurotrader that runs it.** A plugin carries the
version of its SDK, and Neurotrader reads that version when it loads the plugin. It refuses a
plugin whose SDK was made for another release and names both versions. When you move to another
release of Neurotrader, change the tag, build the plugin again and add the new file to Neurotrader.

Neurotrader is this strict because a plugin contains the code of the SDK, the indicators included.
Suppose that a release corrects an indicator. A plugin that was built before it would still compute
the old values, and nothing in a run would show it.

The SDK may be released again before the next release of Neurotrader, for example to correct an
error message or a page of the documentation. Neurotrader 0.1.0-beta.6 loads plugins that were built
with the SDK 0.1.0-beta.6 and plugins that were built with the SDK 0.1.0-beta.6.1. Such a release never changes the value of an indicator, the result of a calculation or the plugin
interface. A change of that kind waits for the next release of Neurotrader.

### The version of the plugin interface

The plugin interface has a version of its own, `abi::ABI_VERSION`, which is 3 in this release. It
covers the functions that a plugin exports, the layout of the manifest and the layout of every
record that crosses the boundary. Neurotrader reads this number first and loads a plugin only if
the number is its own. The number follows these rules:

- It goes up with every change that would make Neurotrader or a plugin misread the other. Examples
  are a function that is added or removed, a record that changes its layout, and a promise to a
  plugin that no longer holds.
- It stays the same when something is added that an older plugin does not notice, such as an
  optional field of the manifest.
- A new number is a breaking change. It is made only together with a release of Neurotrader, and
  the changelog says so under "Breaking".
- Between two beta releases it goes up only if there is no other way.

### What may change before version 1.0

Until version 1.0, every release of Neurotrader may change the SDK, and each plugin has to be built
again for it. [CHANGELOG.md](CHANGELOG.md) lists what changed in each release. The changes that can
stop your code from compiling, or change what it does, are under the heading "Breaking".
Compatibility between releases begins with version 1.0.

## Related repositories

The SDK is one of several repositories for authors of Neurotrader algorithms. The table shows what
each of them holds.

| Repository | Contents |
|---|---|
| [neurotrader-plugin-skeleton](https://github.com/sigmastone-io/neurotrader-plugin-skeleton) | A complete plugin project in Rust that uses this crate. Copy it to start an algorithm of your own. |
| [neurotrader-sdk-python](https://github.com/sigmastone-io/neurotrader-sdk-python) | The SDK for algorithms in Python, as the package `neurotrader`. |
| [neurotrader-sdk-cpp](https://github.com/sigmastone-io/neurotrader-sdk-cpp) | The SDK for algorithms in C++. |
| [neurotrader-plugin-skeleton-cpp](https://github.com/sigmastone-io/neurotrader-plugin-skeleton-cpp) | A complete plugin project in C++. |
| [neurotrader-market-data](https://github.com/sigmastone-io/neurotrader-market-data) | The catalogue of assets, venues and tickers. This crate takes the types `Ticker` and `Asset` from it. |
| [id-type](https://github.com/sigmastone-io/id-type) | The macro behind the identifier types of this crate. |

The Python and C++ SDKs read and write the same binary records as this crate. The folder
[`frames/`](frames) holds one recorded payload of each kind, and all three SDKs are tested against
those files.

## Documentation and help

The documentation of Neurotrader is at <https://docs.neurotrader.sigmastone.io>. Three of its pages
are written for plugin authors. The tutorial
[First plugin](https://docs.neurotrader.sigmastone.io/tutorials/first-plugin/) takes you from the
skeleton to an algorithm that runs in a simulation.
[Plugin authoring](https://docs.neurotrader.sigmastone.io/developer/plugin-authoring/) describes
every part of a plugin, from parameters and indicators to tests and the build. The page
[Plugin SDK](https://docs.neurotrader.sigmastone.io/developer/plugin-sdk/) maps this crate module
by module. The API documentation of the crate itself is built from its sources with
`cargo doc --no-deps --open`.

If you find a defect in the SDK or a gap in this documentation, open an issue at
<https://github.com/sigmastone-io/neurotrader-sdk/issues>. Say which release of the SDK you built
against and what you expected to happen. A question about the application itself goes to
support@sigmastone.io. Do not report a security problem in an issue, because an issue is public.
[SECURITY.md](SECURITY.md) describes how to report one in private.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to propose a change, which rules a change follows and
what belongs in the SDK. At present we take proposals as issues, and we do not yet merge pull
requests from outside Sigmastone. Everyone who takes part is expected to follow the
[code of conduct](CODE_OF_CONDUCT.md).

## Licence

The SDK is licensed under the [Mozilla Public License 2.0](LICENSE). The licence applies file by file:
changes to the SDK's own files are shared under the same terms, while a plugin built on the SDK is
your own work and can be licensed however you choose, closed source included.

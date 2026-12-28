# Changelog

This file lists the changes of the Rust SDK for Neurotrader that an author of a plugin can notice.
A release of the SDK has the version of the release of Neurotrader that it is made for. The section
[Versions](README.md#versions) of the README explains the versions.

The changes under "Breaking" can stop your code from compiling or change what it does.

## 0.1.0-beta.6.1

This is a second release of the SDK for Neurotrader 0.1.0-beta.6. Neurotrader 0.1.0-beta.6 loads
plugins that were built with either release. Nothing changes for the code of an algorithm.

### Changed

- The SDK names its dependency `id-type` by a tag and no longer by a branch. A plugin therefore gets
  the same version of that crate whenever you build it.
- The SDK uses release 0.3.1 of the market catalogue, `neurotrader-market-data`. The assets, the
  venues and the instruments in it are the same as in release 0.3.0.

## 0.1.0-beta.6

This is the first release of the SDK that has a tag. The changes are those since the SDK that
Neurotrader 0.1.0-beta.5 was built with.

### Breaking

- The version of the plugin interface is 3. Neurotrader 0.1.0-beta.6 does not load a plugin that
  was built with an earlier SDK, and earlier releases of Neurotrader do not load a plugin that is
  built with this one. Every plugin has to be built again.
- Neurotrader compares the version of the SDK that a plugin was built with. It refuses a plugin
  whose SDK was made for another release of Neurotrader.
- A price, a quantity, a balance, a fee and a loan are a `Decimal` and no longer an `f64`. This
  concerns `Holding`, `Order`, `OrderType`, `Fill`, `Liability`, `Settlement` and the money in
  `AccountView`. Volumes, indicators, leverage, the margin level and the figures of the analysis
  tools are still `f64`.
- A price of an `OHLC` exists in two forms. `close()` returns the `Decimal` that an order is made
  from, and `close_f64()` returns the `f64` that a calculation reads. The open, the high and the
  low have the same two forms. `OHLC::new` takes decimals, and `OHLC::from_f64` takes `f64` prices.
  `OHLC::from_timestamp_micros` is removed.
- An order counts as filled when its executions add up to exactly its quantity. There is no
  tolerance any more.

### Added

- `decimal::Decimal` is the exact number behind every amount. `Decimal::from_f64` and
  `Decimal::to_f64` convert it.
- `trading::InstrumentRules` holds the price tick, the quantity step and the smallest and largest
  order of an instrument. Its operations `floor_quantity`, `price`, `is_on_tick`, `notional`,
  `sellable` and `affordable` size an order that the venue accepts.
- `Adapter::rules` hands an algorithm the rules of its instruments before `setup`, in a simulation
  and in a run at a broker.
- An analysis tool can read the input `positions`, which is what the account held and owed of each
  asset on each bar.
- `abi::SDK_VERSION` is the version of the SDK as text.

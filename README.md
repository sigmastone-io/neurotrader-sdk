# neurotrader-sdk

Everything needed to write a NeuroTrader trading algorithm, and nothing else.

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
| `trading` | `Action`, `Order`, `Holding`, `Fill`, and the order enums |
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

## Building

Two dependencies — `neurotrader-market-data` and `id-type` — are private repositories fetched over
SSH, so a working key or agent for GitHub is required. `.cargo/config.toml` sets
`git-fetch-with-cli = true` for that reason.

```bash
cargo build
```

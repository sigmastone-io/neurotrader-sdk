# Contributing to the Neurotrader SDK for Rust

This page says how you can take part in the development of the SDK. At present that means issues.
We read every issue, and we do not yet merge pull requests from outside Sigmastone. The page also
records the rules that every change to this repository follows and the checks that a change must
pass, so that a proposal can be exact about what it asks for. The last section says what belongs in
the SDK and what does not.

## Issues

An issue is the way to propose a change. Open one at
<https://github.com/sigmastone-io/neurotrader-sdk/issues> when you find a defect, when the
documentation leaves a question open, or when an algorithm of yours needs something that the SDK
does not offer.

For a defect, we need enough to see the problem ourselves. Name the commit of the SDK that you
built against, the output of `rustc --version` and your operating system. Add the smallest code
that shows the problem, and say what you expected and what happened instead. If the problem shows
only when Neurotrader runs the plugin, name the version of Neurotrader as well.

For a proposal, describe the algorithm or the situation that needs the change before you describe
the change itself. The SDK is the contract between every plugin and the application, so we add to
it only what an author cannot do without, and the situation is what lets us judge that.

Do not report a security problem in an issue, because an issue is public before a fix exists.
[SECURITY.md](SECURITY.md) describes how to report one in private. A question about the
application itself goes to support@sigmastone.io.

## Pull requests

We do not merge pull requests from outside Sigmastone at present, because the terms on which we
take code from other authors are not decided yet. The workflows of this repository also start only
on a push to it, so a pull request from a fork gets no checks. If you have found the cause of a
defect, or you know how a change should look, describe it in an issue. We then make the change
ourselves and name the issue in the commit. This section will change when the terms are decided.

## Rules of a change

The rules of this section hold for every change that we make. They will hold for contributions
from outside once pull requests are open.

A change is made on a branch that starts from `dev`, and it reaches `dev` through a pull request.
`dev` is the default branch and the only one that lasts.

The first line of a commit message says what the commit does, as a sentence without a full stop,
for example "Compute the rules of an instrument on whole numbers". A message is written in ASCII.
It therefore uses the hyphen and straight quotes, and no typographic dashes. Each commit has one
author and is signed off with `git commit -s`, which adds a `Signed-off-by` line with the name and
the address of the author. A commit carries no `Co-Authored-By` line.

Every source file starts with two SPDX lines, which name Sigmastone OÜ as the holder of the
copyright and MPL-2.0 as the licence. A new file gets the same two lines.

## Checks

A change must pass the following commands. Run them in the folder of the repository.

```bash
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo +nightly fmt --check
cargo doc --no-deps
```

The format check needs the nightly toolchain, which `rustup toolchain install nightly` installs.
The file `rustfmt.toml` uses options that the stable rustfmt does not have. The stable
`cargo fmt` prints a warning, leaves the comments as they are and still reports success, so it
looks as if it had worked. `cargo +nightly fmt` without `--check` rewrites the files.

The workflow `.github/workflows/rust.yml` builds and tests every push to this repository on Linux.

Some of the tests guard the boundary between a plugin and the application. `tests/abi.rs` fixes
the size of every record that crosses the boundary and reads each record back. When one of these
tests fails, the change alters the binary interface. Such a change needs a new `ABI_VERSION`, and
Neurotrader then refuses every plugin that was built before it, so it is made only together with
a release of Neurotrader.

The folder `frames/` holds recorded payloads of the boundary. The SDKs for Python and C++ are
tested against copies of these files, so a change to a record changes all three SDKs. The file
`frames/rules.json` is written by a script, which is run as `python frames/rules.py`. A change to
an operation of `InstrumentRules` starts in that script.

## Versions and the changelog

The README describes what a version of the SDK means, in the section
[Versions](README.md#versions). The version is in `Cargo.toml`. The first change after a release
raises it to the version of the next release of Neurotrader, because a plugin that is built from
`dev` must not state a release that does not contain its code.

A change that an author of a plugin can notice has a line in [CHANGELOG.md](CHANGELOG.md), in the
same commit. A change that can stop a plugin from compiling, or that changes what it does, is
listed there under "Breaking".

## Code style

The sources are formatted by rustfmt with the settings of `rustfmt.toml`. Code and comments are up
to 150 columns wide.

Every public item has a doc comment, and the doc comments are the specification of the plugin
contract. A doc comment says why the item is as it is and what was left out on purpose, in
complete sentences. A change to the behaviour of an item changes its doc comment in the same
commit.

## Scope

The SDK holds what the author of an algorithm needs, and nothing of the application. Brokers, the
simulation of orders, runners, the data store, the HTTP API, configuration and the secret store
belong to the engine of Neurotrader. A proposal to add one of them here will be declined. The
README lists them under "What is deliberately not here".

The same algorithm runs in a simulation, in a live run on a simulated account and in a live run
with real orders. Something that makes sense in only one of the three does not belong in the SDK.

A new required method of the trait `Adapter` breaks every plugin that exists. A proposal that adds
behaviour to the trait should therefore work as a provided method whose default keeps the present
behaviour.

The random number generator `determinism::Prng` and the derivation of its seeds are written out in
this crate. A recorded seed replays a run only as long as their arithmetic stays the same. A change
that replaces them with the code of a dependency, or that alters their constants, changes the
results of recorded runs and is out of scope.

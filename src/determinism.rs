// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Reproducibility: the one seed a run is drawn from, how a component derives its own from it, and
//! the generator every seeded component uses.
//!
//! **What the engine promises is that everything it controls is a function of the data and one
//! `u64`.** Candle order, broker fills, fee computation and indicator values are deterministic
//! outright; the two places a *choice* is made at random — which member of an OCO group fills a
//! candle that reaches both, and whatever a strategy rolls for itself — are drawn from generators
//! seeded here. A run records its [`RunSeed`] in `info.json`, so re-running the same runner over the
//! same data with the same seed is the same run.
//!
//! What it does not promise is that a *plugin* is deterministic. An algorithm can read the clock,
//! the network or a thread-local generator, and nothing at this boundary can stop it — see
//! `doc/01. neurotrader.md`, "Performance and Correctness". A seed is supplied to every instance and
//! recorded; using it is the author's side of the contract.
//!
//! # One seed, derived per component
//!
//! A run mints one seed. Every component that needs randomness takes a *derived* seed from it —
//! [`RunSeed::derive`] against a label naming the component and the instance it belongs to — rather
//! than sharing one generator. Sharing would make each component's stream depend on how many values
//! every other component happened to draw first, so adding a roll to one algorithm would change what
//! the broker did in an unrelated one, and a multi-algorithm broker's per-algorithm simulators would
//! interleave in `HashMap` order. Derivation keeps every stream a function of the run seed and the
//! label alone.
//!
//! The derivation and the generator are both written down here rather than taken from a dependency,
//! because a recorded seed only replays a run if the arithmetic behind it never moves. Neither is
//! cryptographic, and neither should be used where that matters.

use std::convert::Infallible;
use std::fmt;

use rand::RngExt as _;
use rand::rand_core::{TryRng, utils};
use serde::{Deserialize, Serialize};

/// FNV-1a's 64-bit offset basis and prime, used to fold a component label into a seed.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// SplitMix64's increment, and the two multipliers of its finalizer.
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX_1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX_2: u64 = 0x94d0_49bb_1331_11eb;

/// SplitMix64's finalizer: the avalanche step that turns a counter into a well-distributed value.
///
/// Used both to finish a derivation and as the body of [`Prng`], which is what makes a derived seed
/// and the first value drawn from it independent of each other.
const fn mix(value: u64) -> u64 {
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(SPLITMIX_MIX_1);
    z = (z ^ (z >> 27)).wrapping_mul(SPLITMIX_MIX_2);
    z ^ (z >> 31)
}

/// The seed a whole run is drawn from.
///
/// Minted when the run starts and recorded in its `info.json`, so a finished run says what it was
/// drawn from. A resumed run is handed the same one back: the components that carry a cursor restore
/// it (a broker in its snapshot, an algorithm through
/// [`store_state`](crate::quant::algorithm::Adapter::store_state)), and the seed is what everything
/// else is rebuilt from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunSeed(u64);

impl RunSeed {
    /// A fresh seed from the operating system's entropy. What a new run gets.
    pub fn mint() -> Self {
        RunSeed(rand::rng().random())
    }

    /// A specific seed — replaying a recorded run, or a test that wants a known stream.
    pub const fn new(value: u64) -> Self {
        RunSeed(value)
    }

    /// The raw value, which is what is recorded and what a plugin is handed.
    pub const fn get(&self) -> u64 {
        self.0
    }

    /// The seed one component draws from, named by a label.
    ///
    /// The label is part of the contract, not a comment: two components with the same label share a
    /// stream, and changing a label changes what that component does for every recorded seed. Use
    /// the component and the instance it belongs to — `"broker/<algorithm instance id>"`,
    /// `"algorithm/<algorithm instance id>"` — so that adding a component never disturbs another's
    /// stream.
    pub fn derive(&self, label: &str) -> u64 {
        let mut hash = FNV_OFFSET_BASIS ^ self.0;
        for byte in label.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        mix(hash)
    }

    /// A generator for the component named by `label`, which is [`derive`](Self::derive) and
    /// [`Prng::new`] in one step.
    pub fn generator(&self, label: &str) -> Prng {
        Prng::new(self.derive(label))
    }
}

impl fmt::Display for RunSeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The generator every seeded component uses: SplitMix64, whose whole state is one `u64`.
///
/// That is the reason it is here rather than one of `rand`'s. A paused run has to put its generators
/// back exactly where they were, so the state has to be something a `state.json` can hold and a
/// resumed process can rebuild bit for bit — which rules out anything whose internal layout is a
/// dependency's business. It implements `rand`'s [`Rng`](rand::Rng) through [`TryRng`], so every
/// distribution and sampling helper in that crate works with it.
///
/// It is not cryptographic and does not pretend to be: it is a fair, reproducible source of
/// simulation decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Prng {
    state: u64,
}

impl Prng {
    /// A generator at the start of the stream `seed` names.
    pub const fn new(seed: u64) -> Self {
        Prng { state: seed }
    }

    /// Where the stream stands, which is what a pause records.
    pub const fn state(&self) -> u64 {
        self.state
    }
}

impl Default for Prng {
    /// A generator on a fixed stream, which is a placeholder rather than a source of randomness: it
    /// is what a component holds until the run seeds it. It is deliberately *not* entropy — an
    /// unseeded component that quietly draws unrepeatable values is the failure this module exists
    /// to prevent, and a stream every run shares is the version of that which shows up in a test.
    fn default() -> Self {
        Prng::new(0)
    }
}

impl TryRng for Prng {
    type Error = Infallible;

    #[inline]
    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        Ok((self.try_next_u64()? >> 32) as u32)
    }

    #[inline]
    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        self.state = self.state.wrapping_add(SPLITMIX_GAMMA);
        Ok(mix(self.state))
    }

    #[inline]
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        utils::fill_bytes_via_next_word(dst, || self.try_next_u64())
    }
}

//! What a library says about itself before the host trusts anything else in it.

use serde::{Deserialize, Serialize};

use crate::quant::algorithm::Definition;

/// Everything `nt_manifest` reports: the versions the library was built against, and every algorithm
/// it publishes.
///
/// JSON rather than a record, for three reasons. It is read once per process, so nothing is paid for
/// it. It carries names, descriptions and a parameter schema, none of which a fixed layout can
/// describe. And it is the one thing a host reads out of a binary it does not yet trust, so being
/// legible to a person holding that binary is worth more than being compact.
///
/// **`algorithms` is a list**, because one library may publish several. The host walks it and
/// registers the entries one at a time; there is no enumeration call across the waist, since an
/// index-based one would add symbols, failure points and half-enumerated states to buy nothing that
/// parsing an array does not already give.
#[derive(Serialize, Deserialize, Clone)]
pub struct Manifest {
    /// The waist this library was built against. The host has already read this through
    /// `nt_abi_version` and refused a mismatch; it is repeated here so that a manifest captured to a
    /// file is self-describing.
    pub abi_version: u32,

    /// The SDK release the library was compiled with, as its crate version.
    ///
    /// Not a gate — [`abi_version`](Self::abi_version) is what decides whether a library may be
    /// loaded. This is for the registry record and for a diagnosis: two plugins disagreeing about
    /// something subtle is a very different investigation once you know one is three releases older.
    pub sdk_version: String,

    /// Every algorithm this library publishes, each with the author-chosen
    /// [`AlgorithmId`](crate::quant::algorithm::AlgorithmId) that is its durable name.
    pub algorithms: Vec<Definition>,
}

impl Manifest {
    /// The manifest for a library publishing these definitions, stamped with the versions this SDK
    /// build carries.
    pub fn new(algorithms: Vec<Definition>) -> Self {
        Self {
            abi_version: super::ABI_VERSION,
            sdk_version: env!("CARGO_PKG_VERSION").to_owned(),
            algorithms,
        }
    }
}

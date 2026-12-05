// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What a library says about itself before the host trusts anything else in it.

use serde::{Deserialize, Serialize};

use crate::analysis::ToolDefinition;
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
    /// The library's own name: the plugin's Cargo package name, as `export_algorithms!` reads it from
    /// `CARGO_PKG_NAME` at the author's crate root.
    ///
    /// This names the *library*, where [`AlgorithmId`](crate::quant::algorithm::AlgorithmId) names
    /// each algorithm in it. The host keeps one directory per library under its storage and refuses a
    /// second upload under a name it already holds, so the name is what an author collides on and
    /// what they are asked to override. It is a package name rather than a file name because a file
    /// is renamed by anyone who copies it, and because the file stem differs per platform
    /// (`libfoo.so`, `foo.dll`) for the one library.
    ///
    /// Absent from manifests written before this field existed, so a host reading one of those sees
    /// the empty string and falls back to the file stem.
    #[serde(default)]
    pub name: String,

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

    /// Every analysis tool this library publishes, each with the author-chosen
    /// [`ToolId`](crate::analysis::ToolId) that is its durable name.
    ///
    /// Beside the algorithms rather than in a manifest of its own, because a library is loaded once
    /// and trusted once. Absent from a manifest written before this field existed, and left out of
    /// one that has no tools, so that a library publishing only algorithms writes the same bytes it
    /// always did and a host built before the field reads it unchanged.
    ///
    /// The list is all that crosses so far: no method calls a tool across the waist yet, so a host
    /// can show what a library offers and cannot run it. See [`analysis`](crate::analysis).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDefinition>,
}

impl Manifest {
    /// The manifest for the library `name` publishing these definitions, stamped with the versions
    /// this SDK build carries.
    pub fn new(name: impl Into<String>, algorithms: Vec<Definition>) -> Self {
        Self {
            name: name.into(),
            abi_version: super::ABI_VERSION,
            sdk_version: env!("CARGO_PKG_VERSION").to_owned(),
            algorithms,
            tools: Vec::new(),
        }
    }

    /// The same manifest, publishing these tools as well.
    pub fn with_tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }
}

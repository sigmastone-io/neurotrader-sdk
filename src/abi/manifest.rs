// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! What a library says about itself before the host trusts anything else in it.

use serde::{Deserialize, Serialize};

use crate::analysis::{Input, ToolDefinition};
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

    /// The SDK release the library was compiled with, [`SDK_VERSION`](super::SDK_VERSION) of its build.
    ///
    /// The second gate, after [`abi_version`](Self::abi_version). A library carries the SDK's
    /// indicators and its arithmetic, compiled in. If a later release corrects one of them, a library
    /// built before it keeps the old values without a word, and no record shows the difference. A
    /// host therefore refuses a library whose SDK was made for another release of Neurotrader, and
    /// says which two versions met.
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
    /// [`export_plugin!`](crate::export_plugin) fills it, and a host runs what it lists through the
    /// tool methods of [`abi::tool`](crate::abi::tool).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDefinition>,

    /// The inputs this build of the SDK hands to a tool, by the names a declaration spells them with.
    ///
    /// The input vocabulary is wider than what crosses the waist, and what crosses it has grown
    /// without a new waist: an input is one more named array, and one more run of words behind a
    /// bar. A library built before an input crossed cannot decode it, and a tool in it that declares
    /// the input would be handed nothing, or would misread a bar. Nothing else the library says
    /// tells such a build from a later one, so it says here what it decodes, and a host refuses a
    /// tool that declares more ([`hands`](Self::hands)).
    ///
    /// Names and not [`Input`]s, so that a host reads the manifest of a later build that hands over
    /// an input the host has no name for. Left out of a manifest that has no tools, as
    /// [`tools`](Self::tools) is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_inputs: Vec<String>,
}

impl Manifest {
    /// The manifest for the library `name` publishing these definitions, stamped with the versions
    /// this SDK build carries.
    pub fn new(name: impl Into<String>, algorithms: Vec<Definition>) -> Self {
        Self {
            name: name.into(),
            abi_version: super::ABI_VERSION,
            sdk_version: super::SDK_VERSION.to_owned(),
            algorithms,
            tools: Vec::new(),
            tool_inputs: Vec::new(),
        }
    }

    /// The same manifest, publishing these tools as well, and saying which inputs this build hands
    /// to them.
    pub fn with_tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tool_inputs = if tools.is_empty() {
            Vec::new()
        } else {
            super::tool::HANDED.iter().map(|input| input.as_str().to_owned()).collect()
        };
        self.tools = tools;
        self
    }

    /// Whether the build this manifest is of hands `input` to a tool.
    ///
    /// A manifest written before [`tool_inputs`](Self::tool_inputs) existed has no list, and is of
    /// a build that handed over what crossed the waist until then
    /// ([`HANDED_BEFORE_THE_LIST`](super::tool::HANDED_BEFORE_THE_LIST)).
    pub fn hands(&self, input: Input) -> bool {
        if self.tool_inputs.is_empty() {
            super::tool::HANDED_BEFORE_THE_LIST.contains(&input)
        } else {
            self.tool_inputs.iter().any(|name| name == input.as_str())
        }
    }
}

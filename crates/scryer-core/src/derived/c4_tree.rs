//! The C4 tree derived from the code instead of authored: containers from
//! packaging, components from modules, claims from test descriptions, placed
//! by test level. `scryer-extract` builds it; this is its shape and what a
//! reader needs to tell it apart from the authored model.

use crate::c4_model::ScryModel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where a claim sits in the tree, decided by where its test lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaimLevel {
    /// Acceptance/e2e: nests under the system.
    System,
    /// Integration at a deployable's boundary: nests under its container.
    Container,
    /// Unit: nests under its component.
    Component,
}

/// One behaviour test read as a claim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedClaim {
    /// The id the claim carries in the tree's models.
    pub id: String,
    /// The node the claim nests under.
    pub node_id: String,
    pub level: ClaimLevel,
    /// Project-relative test file.
    pub file: String,
    pub line: u32,
    /// The test's code identifier (fn/method name, or the `it` string).
    pub identifier: String,
    /// The claim text, concern tags stripped.
    pub description: String,
    /// Trailing `[tag]`s, in order of appearance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub concerns: Vec<String>,
    /// Why the behaviour is this one, as markdown: the test's doc after its
    /// claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
    /// The name a JUnit report gives this test.
    pub junit_name: String,
    /// A todo/skip stub: the claim is written but not yet implemented.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub planned: bool,
}

/// The derived tree in the two layers a reader of the authored model expects:
/// `committed` holds every implemented claim, `planned` adds the stubs, so the
/// diff between them is exactly the todo list.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedTree {
    /// Hash of the inputs it was derived from (file mtimes and sizes); equal
    /// fingerprints mean the tree is current.
    pub fingerprint: u64,
    pub committed: ScryModel,
    pub planned: ScryModel,
    pub claims: Vec<DerivedClaim>,
    /// Product file → the innermost component that holds it.
    #[serde(default)]
    pub file_nodes: BTreeMap<String, String>,
    /// A container or component id → the file whose module doc is its
    /// description (or would be, when it has none yet).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub doc_files: BTreeMap<String, String>,
    /// Product files no test reaches by import, directly or transitively.
    #[serde(default)]
    pub dark_files: Vec<String>,
    /// What the declared styles (from `structure.toml`) say the code breaks.
    #[serde(default)]
    pub style_violations: Vec<DerivedViolation>,
    /// Components no style asks for a layer: a container's files outside
    /// its source root (build scripts, tool configs, examples, benches) and
    /// components named after an orphan test file. They still count for
    /// cycles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_exempt: Vec<String>,
    /// A container id → its tooling: source files no entry point reaches
    /// (scripts, tool configs). No component holds them and they are never
    /// dark.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tooling: BTreeMap<String, Vec<String>>,
    /// A container id → the test-only projects that depend on it (a .NET
    /// test project referencing its csproj, a test crate): where a test of
    /// its code builds and runs. A container no test project depends on has
    /// nowhere for such a test to go.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub test_projects: BTreeMap<String, Vec<String>>,
    /// What `structure.toml` declares that the tree cannot hold: a
    /// relationship end naming no node, or relating a node to its own
    /// parent or child. Reading the project fails on any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structure_problems: Vec<String>,
}

/// One style violation, charged to the node whose code has to move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedViolation {
    pub node_id: String,
    pub file: String,
    pub kind: String,
    pub detail: String,
}

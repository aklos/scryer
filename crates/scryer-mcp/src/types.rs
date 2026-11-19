//! The request type of every MCP tool, field by field: what each tool's
//! advertised schema is generated from.

use serde::Deserialize;

/// Which layer of the derived tree a read returns.
#[derive(Debug, Clone, Copy, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Layer {
    /// Every claim, todo stubs included (default).
    #[default]
    Plan,
    /// Only claims whose tests are written.
    Committed,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ReadModelRequest {
    pub project: Option<String>,
    /// Node id to read as a full subtree; omit for the overview down to components.
    pub node: Option<String>,
    /// "plan" (default, todo stubs included) or "committed".
    #[serde(default)]
    pub layer: Layer,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct LocateRequest {
    pub project: Option<String>,
    /// Project-relative file to look up.
    pub file: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct SearchModelRequest {
    pub project: Option<String>,
    /// Text to find; space-separated terms must ALL match on the node (name, description, technology, claims, labels).
    pub query: String,
    /// Optional kind filter: "person", "system", "container", "component", or "symbol".
    pub kind: Option<String>,
    /// "plan" (default, todo stubs included) or "committed".
    #[serde(default)]
    pub layer: Layer,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct OrientRequest {
    pub project: Option<String>,
    /// The task in 3-5 words, which names your session where the developer
    /// follows it; give this, `files`, or both.
    pub task: Option<String>,
    /// Project-relative files the task touches.
    pub files: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct IngestReportRequest {
    pub project: Option<String>,
    /// The report file, absolute or project-relative.
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct GetTestRadiusRequest {
    pub project: Option<String>,
    /// Project-relative files changed; omit for this session's edits.
    #[serde(default)]
    pub files: Option<Vec<String>>,
    /// Set one runner's test command: `[*.rs] template` for the files its globs
    /// match, or a bare template for the rest; {names} {files} {report}.
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ProbeRequest {
    pub project: Option<String>,
    /// The test's JUnit name, as locate and orient list it.
    pub test: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct CloseProbeRequest {
    pub project: Option<String>,
    /// The test the probe was opened on.
    pub test: String,
    /// How many deliberate breaks you tried in total, survivors included.
    pub probes: u32,
    /// One entry per break the test did NOT catch, saying what you changed; empty means every break was caught.
    #[serde(default)]
    pub survivors: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct CommentsRequest {
    pub project: Option<String>,
    /// A project-relative file, a node id or a node name: the threads on that node and the nodes above it. Omit for every thread in the project.
    pub on: Option<String>,
    /// Also list addressed threads (default: open ones only).
    #[serde(default)]
    pub include_addressed: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct CommentRequest {
    pub project: Option<String>,
    /// The thread to reply to. Omit to open a new thread `on` a node.
    pub thread: Option<String>,
    /// For a new thread: a project-relative file, a node id or a node name.
    pub on: Option<String>,
    /// What you say: the question, or what you did and where.
    pub text: String,
    /// true marks the thread addressed (only once the ask is done); false reopens it. Omit for a plain reply.
    pub addressed: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct DecideRequest {
    pub project: Option<String>,
    /// Record to amend or delete; omit to add.
    pub id: Option<String>,
    #[serde(default)]
    pub delete: bool,
    pub title: Option<String>,
    /// Files, dirs or globs it is about.
    #[serde(default)]
    pub applies: Option<Vec<String>>,
    pub context: Option<String>,
    pub decision: Option<String>,
    pub consequences: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ShowRequest {
    pub project: Option<String>,
    /// The node: a node id, a project-relative file or a node name.
    pub node: String,
    /// "map" or "wiki"; omit to keep the view the developer is in.
    pub view: Option<String>,
    /// What to highlight once there: claims on the node (id or statement), "description", or other nodes.
    #[serde(default)]
    pub flash: Vec<String>,
    /// One line the developer sees beside your session's name.
    pub note: Option<String>,
}

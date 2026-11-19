//! What each derived claim's evidence says, never written by a tool:
//! `proven` (green, and neither the test nor the code it exercises has
//! changed since), `stale` (shown as outdated: it ran, and the test or code
//! changed since), `unproven` (no report has covered it, nor the proven claim
//! it rewords), `failing` (red), `planned` (a todo stub). Probing is a
//! separate axis: a surviving break marks a crosshair, every break caught a
//! double check. Health counts roll the states up the derived tree.

use crate::c4_tree::{DerivedClaim, DerivedTree};
use crate::c4_model::Kind;
use crate::evidence::{ConcernGap, CoverageCache, TestOutcome};
use crate::evidence::{
    predecessor, ClaimProbeStatus, ClaimTestStatus, MutantTally, MutationCache, TestStatusCache,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaimState {
    Proven,
    Stale,
    /// No report ever covered the claim, nor a proven claim it rewords: a
    /// new test is unproven, not outdated, until its first run.
    Unproven,
    Failing,
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProbeMark {
    /// A deliberate break survived: the test would not notice that bug.
    Crosshair,
    /// Every break tried was caught.
    DoubleCheck,
}

/// One claim's derived status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimStatus {
    pub resp_id: String,
    pub node_id: String,
    pub state: ClaimState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeMark>,
    /// The last recorded outcome, when a report ever covered the claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<TestOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<u64>,
    /// The wording the claim last passed as, when it now says something
    /// else: its test was reworded since (see [`predecessor`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proven_as: Option<String>,
}

/// Health counters over one scope — a node's own content, or its subtree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedCounts {
    pub claims: u32,
    pub proven: u32,
    pub stale: u32,
    #[serde(default)]
    pub unproven: u32,
    pub failing: u32,
    pub planned: u32,
    /// Components with code and not one claim in their subtree.
    pub untested_components: u32,
    pub surviving_mutants: u32,
    pub style_violations: u32,
    /// Product files no test reaches by import.
    pub dark_files: u32,
}

impl DerivedCounts {
    fn merge(&mut self, o: &DerivedCounts) {
        self.claims += o.claims;
        self.proven += o.proven;
        self.stale += o.stale;
        self.unproven += o.unproven;
        self.failing += o.failing;
        self.planned += o.planned;
        self.untested_components += o.untested_components;
        self.surviving_mutants += o.surviving_mutants;
        self.style_violations += o.style_violations;
        self.dark_files += o.dark_files;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeStatus {
    pub own: DerivedCounts,
    pub subtree: DerivedCounts,
    /// A mutation tool's verdict on this node's own files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeMark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dark_files: Vec<String>,
    /// Concern → how many lines of this node's own files only claims from
    /// elsewhere tagged with it run (see [`file_concern_gaps`]). Empty
    /// without current per-test coverage.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub concern_gaps: BTreeMap<String, u32>,
}

/// The derived tree's status: per claim, per node, and in total. `tests` and
/// `probes` are the lists the Tests lens reads today, keyed by derived claim
/// id; `nodes`/`totals` mirror get_health's per-node and rollup shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedStatus {
    pub claims: Vec<ClaimStatus>,
    pub tests: Vec<ClaimTestStatus>,
    pub probes: Vec<ClaimProbeStatus>,
    pub nodes: BTreeMap<String, NodeStatus>,
    pub totals: DerivedCounts,
}

/// The concern gaps of `file`, held by `node`, against its current content
/// hash: lines only claims from elsewhere tagged with a concern run. A claim
/// on `node` or below it is the file's own.
pub fn file_concern_gaps(
    tree: &DerivedTree,
    cache: &CoverageCache,
    file: &str,
    node: &str,
    current_hash: &str,
) -> Vec<ConcernGap> {
    let parent: HashMap<&str, &str> =
        tree.planned.nodes.iter().filter_map(|n| Some((n.id.as_str(), n.parent_id.as_deref()?))).collect();
    let claims: HashMap<&str, &DerivedClaim> = tree.claims.iter().map(|c| (c.id.as_str(), c)).collect();
    let is_own = |id: &str| {
        let Some(c) = claims.get(id) else { return false };
        let mut at = c.node_id.as_str();
        loop {
            if at == node {
                return true;
            }
            match parent.get(at) {
                Some(p) => at = p,
                None => return false,
            }
        }
    };
    let concerns_of =
        |id: &str| claims.get(id).map(|c| crate::concerns::concern_tags(&c.concerns)).unwrap_or_default();
    cache.concern_gaps(file, current_hash, &is_own, &concerns_of)
}

/// Each node's concern gaps over the files it holds: node → concern → lines.
/// `hash_of` gives a file's current content hash, `None` when unreadable.
pub fn node_concern_gaps(
    tree: &DerivedTree,
    cache: &CoverageCache,
    hash_of: &mut dyn FnMut(&str) -> Option<String>,
) -> BTreeMap<String, BTreeMap<String, u32>> {
    let mut out: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    for file in cache.executable.keys() {
        let Some(node) = tree.file_nodes.get(file) else { continue };
        let Some(hash) = hash_of(file) else { continue };
        for gap in file_concern_gaps(tree, cache, file, node, &hash) {
            *out.entry(node.clone()).or_default().entry(gap.concern).or_default() += gap.lines.len() as u32;
        }
    }
    out
}

/// Is a record taken at `recorded_at` with these anchor fingerprints still
/// true of the code for this claim? The caller decides how hard to look.
pub type Freshness<'a> = dyn FnMut(&str, &BTreeMap<String, String>, u64) -> bool + 'a;

fn mark(t: &MutantTally) -> Option<ProbeMark> {
    if t.survived > 0 {
        Some(ProbeMark::Crosshair)
    } else if t.caught > 0 {
        Some(ProbeMark::DoubleCheck)
    } else {
        None
    }
}

fn worst(a: Option<ProbeMark>, b: Option<ProbeMark>) -> Option<ProbeMark> {
    match (a, b) {
        (Some(ProbeMark::Crosshair), _) | (_, Some(ProbeMark::Crosshair)) => Some(ProbeMark::Crosshair),
        (Some(m), _) | (_, Some(m)) => Some(m),
        _ => None,
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The names a claim answers to in a mutation report: its JUnit name (suite
/// path joined by spaces, as Stryker spells it), its leaf, its identifier.
fn claim_names(c: &DerivedClaim) -> Vec<String> {
    let leaf = c.junit_name.rsplit(" > ").next().unwrap_or(&c.junit_name);
    vec![norm(&c.junit_name.replace(" > ", " ")), norm(leaf), norm(&c.identifier)]
}

/// The names a reported test could mean: whole, or its last `.`/`::` segment
/// (Stryker.NET and nextest report qualified names).
fn reported_names(name: &str) -> Vec<String> {
    let mut out = vec![norm(name)];
    if !name.contains(' ') {
        if let Some(last) = name.rsplit(['.', ':']).next() {
            out.push(norm(last));
        }
    }
    out
}

pub fn compute_derived_status(
    tree: &DerivedTree,
    cache: &TestStatusCache,
    mutations: &MutationCache,
    fresh: &mut Freshness,
) -> DerivedStatus {
    let mut out = DerivedStatus::default();

    // Mutation results per test, attributed to the one claim the name picks.
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for c in &tree.claims {
        let mut names = claim_names(c);
        names.dedup();
        for n in names {
            by_name.entry(n).or_default().push(c.id.as_str());
        }
    }
    let mut claim_mutants: HashMap<&str, MutantTally> = HashMap::new();
    for (name, tally) in &mutations.tests {
        let hit = reported_names(name).into_iter().find_map(|n| match by_name.get(&n) {
            Some(ids) if ids.len() == 1 => Some(ids[0]),
            _ => None,
        });
        if let Some(id) = hit {
            let t = claim_mutants.entry(id).or_default();
            t.caught += tally.caught;
            t.survived += tally.survived;
        }
    }

    let live: std::collections::HashSet<&str> = tree.claims.iter().map(|c| c.id.as_str()).collect();
    let is_live = |id: &str| live.contains(id);
    let mut own: HashMap<&str, DerivedCounts> = HashMap::new();
    for c in &tree.claims {
        let record = cache.results.iter().find(|r| r.resp_id == c.id);
        // A claim that never ran may be a reworded one: its old record
        // remembers what it passed as.
        let pred = match record {
            None if !c.planned => predecessor(&cache.results, &is_live, &c.file, &c.description),
            _ => None,
        };
        let proven_as = match record {
            _ if c.planned => None,
            Some(r) => r.proven_as.as_ref(),
            None => pred.and_then(|p| p.proven_as.as_ref()),
        }
        .filter(|p| p.statement != c.description)
        .map(|p| p.statement.clone());
        let current = record.filter(|r| !r.fingerprints.is_empty() && fresh(&c.id, &r.fingerprints, r.recorded_at));
        let state = if c.planned {
            ClaimState::Planned
        } else {
            match current {
                None if record.is_none() && pred.is_none() => ClaimState::Unproven,
                None => ClaimState::Stale,
                Some(r) if r.outcome == TestOutcome::Passed => ClaimState::Proven,
                Some(_) => ClaimState::Failing,
            }
        };
        if let Some(r) = record {
            out.tests.push(ClaimTestStatus {
                resp_id: c.id.clone(),
                outcome: r.outcome,
                cases: r.cases,
                stale: current.is_none(),
                recorded_at: r.recorded_at,
            });
        }
        let probe_record = cache.probes.iter().find(|p| p.resp_id == c.id && p.probes > 0);
        let mut probe = None;
        if let Some(p) = probe_record {
            let live = !p.fingerprints.is_empty() && fresh(&c.id, &p.fingerprints, p.recorded_at);
            out.probes.push(ClaimProbeStatus {
                resp_id: c.id.clone(),
                probes: p.probes,
                survived: p.survived,
                survivors: p.survivors.clone(),
                stale: !live,
                recorded_at: p.recorded_at,
                source: None,
            });
            if live {
                probe = Some(if p.survived > 0 { ProbeMark::Crosshair } else { ProbeMark::DoubleCheck });
            }
        }
        let mutants = claim_mutants.get(c.id.as_str());
        if let (Some(t), None) = (mutants, probe_record) {
            // The lens shows mutation results like a probe round, as of ingest.
            out.probes.push(ClaimProbeStatus {
                resp_id: c.id.clone(),
                probes: t.caught + t.survived,
                survived: t.survived,
                survivors: Vec::new(),
                stale: false,
                recorded_at: mutations.ingested_at,
                source: Some("mutation".into()),
            });
        }
        probe = worst(probe, mutants.and_then(mark));
        let counts = own.entry(c.node_id.as_str()).or_default();
        counts.claims += 1;
        match state {
            ClaimState::Proven => counts.proven += 1,
            ClaimState::Stale => counts.stale += 1,
            ClaimState::Unproven => counts.unproven += 1,
            ClaimState::Failing => counts.failing += 1,
            ClaimState::Planned => counts.planned += 1,
        }
        out.claims.push(ClaimStatus {
            resp_id: c.id.clone(),
            node_id: c.node_id.clone(),
            state,
            probe,
            outcome: record.map(|r| r.outcome),
            recorded_at: record.map(|r| r.recorded_at),
            proven_as,
        });
    }

    let mut node_probe: HashMap<&str, MutantTally> = HashMap::new();
    for (file, tally) in &mutations.files {
        let Some(node) = tree.file_nodes.get(file) else { continue };
        own.entry(node.as_str()).or_default().surviving_mutants += tally.survived;
        let t = node_probe.entry(node.as_str()).or_default();
        t.caught += tally.caught;
        t.survived += tally.survived;
    }
    // A container with no style chosen breaks nothing; only code breaking a
    // declared style counts.
    for v in tree.style_violations.iter().filter(|v| v.kind != "unstyled") {
        own.entry(v.node_id.as_str()).or_default().style_violations += 1;
    }
    let mut dark: HashMap<&str, Vec<String>> = HashMap::new();
    for f in &tree.dark_files {
        if let Some(node) = tree.file_nodes.get(f) {
            own.entry(node.as_str()).or_default().dark_files += 1;
            dark.entry(node.as_str()).or_default().push(f.clone());
        }
    }

    // Roll up children-first: a node's subtree is its own plus its children's.
    let nodes = &tree.planned.nodes;
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for n in nodes {
        if let Some(p) = n.parent_id.as_deref() {
            children.entry(p).or_default().push(n.id.as_str());
        }
    }
    fn subtree<'a>(
        id: &'a str,
        own: &HashMap<&str, DerivedCounts>,
        children: &HashMap<&'a str, Vec<&'a str>>,
        memo: &mut HashMap<&'a str, DerivedCounts>,
    ) -> DerivedCounts {
        if let Some(c) = memo.get(id) {
            return c.clone();
        }
        let mut total = own.get(id).cloned().unwrap_or_default();
        for child in children.get(id).into_iter().flatten() {
            total.merge(&subtree(child, own, children, memo));
        }
        memo.insert(id, total.clone());
        total
    }
    let mut memo: HashMap<&str, DerivedCounts> = HashMap::new();
    for n in nodes.iter().filter(|n| n.kind == Kind::Component) {
        if subtree(&n.id, &own, &children, &mut memo).claims == 0 {
            own.entry(n.id.as_str()).or_default().untested_components = 1;
        }
    }
    memo.clear();
    for n in nodes {
        let o = own.get(n.id.as_str()).cloned().unwrap_or_default();
        out.totals.merge(&o);
        out.nodes.insert(
            n.id.clone(),
            NodeStatus {
                subtree: subtree(&n.id, &own, &children, &mut memo),
                own: o,
                probe: node_probe.get(n.id.as_str()).and_then(mark),
                dark_files: dark.remove(n.id.as_str()).unwrap_or_default(),
                concern_gaps: BTreeMap::new(),
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::c4_tree::{ClaimLevel, DerivedViolation};
    use crate::evidence::{ClaimRecord, ProbeRecord};
    use crate::c4_model::{Node, ScryModel};

    fn node(id: &str, kind: Kind, parent: Option<&str>) -> Node {
        Node {
            id: id.into(),
            kind,
            name: id.into(),
            parent_id: parent.map(Into::into),
            external: None,
            technology: None,
            description: None,
            claims: Vec::new(),
            properties: Vec::new(),
            icon: None,
            position: None,
            style: None,
            layer: None,
            exercised_by: Vec::new(),
            tooling: None,
            as_layer: Default::default(),
        }
    }

    fn claim(id: &str, node: &str, planned: bool) -> DerivedClaim {
        DerivedClaim {
            id: id.into(),
            node_id: node.into(),
            level: ClaimLevel::Component,
            file: "src/a.rs".into(),
            line: 1,
            identifier: id.into(),
            description: id.into(),
            concerns: Vec::new(),
            decisions: None,
            junit_name: id.into(),
            planned,
        }
    }

    fn record(id: &str, outcome: TestOutcome, fp: &str) -> ClaimRecord {
        ClaimRecord {
            resp_id: id.into(),
            outcome,
            cases: 1,
            recorded_at: 100,
            fingerprints: BTreeMap::from([(format!("test:{id}|src/a.rs|{id}"), fp.to_string())]),
            millis: BTreeMap::new(),
            proven_as: None,
        }
    }

    fn tree() -> DerivedTree {
        let mut m = ScryModel::new();
        m.nodes.push(node("sys", Kind::System, None));
        m.nodes.push(node("app", Kind::Container, Some("sys")));
        m.nodes.push(node("core", Kind::Component, Some("app")));
        m.nodes.push(node("bare", Kind::Component, Some("app")));
        DerivedTree {
            structure_problems: Vec::new(),
            fingerprint: 1,
            committed: m.clone(),
            planned: m,
            claims: vec![
                claim("green", "core", false),
                claim("edited", "core", false),
                claim("red", "core", false),
                claim("unrun", "core", false),
                claim("todo", "core", false),
            ]
            .into_iter()
            .map(|mut c| {
                c.planned = c.id == "todo";
                c
            })
            .collect(),
            doc_files: Default::default(),
            file_nodes: BTreeMap::from([
                ("src/a.rs".to_string(), "core".to_string()),
                ("src/b.rs".to_string(), "bare".to_string()),
            ]),
            dark_files: vec!["src/b.rs".into()],
            style_violations: vec![DerivedViolation {
                node_id: "bare".into(),
                file: "src/b.rs".into(),
                kind: "layer".into(),
                detail: "x".into(),
            }],
            layer_exempt: Vec::new(),
            tooling: Default::default(),
            test_projects: Default::default(),
        }
    }

    /// Counts each node's concern gaps by concern over the files it holds, a claim on the node or below it being its own.
    #[test]
    fn counts_each_nodes_concern_gaps() {
        use crate::evidence::FileLines;
        let mut t = tree();
        // `bare` holds src/b.rs; core's [auth] claim runs lines 2-3 of it,
        // and bare's own claim runs line 2.
        t.planned.nodes.push(node("bare-inner", Kind::Component, Some("bare")));
        let mut auth = claim("login", "core", false);
        auth.concerns = vec!["Auth".into()];
        t.claims.push(auth);
        t.claims.push(claim("own", "bare-inner", false));
        let fl = |lines: &[u32]| BTreeMap::from([("src/b.rs".to_string(), FileLines { hash: "h".into(), lines: lines.to_vec() })]);
        let mut cache = CoverageCache::default();
        cache.executable.insert("src/b.rs".into(), FileLines { hash: "h".into(), lines: vec![1, 2, 3] });
        cache.claims.insert("login".into(), fl(&[2, 3]));
        cache.claims.insert("own".into(), fl(&[2]));
        let gaps = node_concern_gaps(&t, &cache, &mut |_| Some("h".into()));
        assert_eq!(gaps, BTreeMap::from([("bare".to_string(), BTreeMap::from([("auth".to_string(), 1)]))]));
        assert!(node_concern_gaps(&t, &cache, &mut |_| Some("changed".into())).is_empty(), "outdated coverage has no gaps");
    }

    /// Each state is reachable: a current green verdict is proven, an edited
    /// test or code stale, a red verdict failing, a claim no report covered
    /// unproven, a todo stub planned whatever its record says.
    #[test]
    fn every_state_follows_from_report_and_fingerprints() {
        let cache = TestStatusCache {
            results: vec![
                record("green", TestOutcome::Passed, "h1"),
                record("edited", TestOutcome::Passed, "old"),
                record("red", TestOutcome::Failed, "h1"),
                record("todo", TestOutcome::Passed, "h1"),
            ],
            ..Default::default()
        };
        // The working tree hashes every anchor to "h1".
        let mut fresh = |_: &str, fp: &BTreeMap<String, String>, _: u64| fp.values().all(|v| v == "h1");
        let s = compute_derived_status(&tree(), &cache, &MutationCache::default(), &mut fresh);
        let state = |id: &str| s.claims.iter().find(|c| c.resp_id == id).unwrap().state;
        assert_eq!(state("green"), ClaimState::Proven);
        assert_eq!(state("edited"), ClaimState::Stale);
        assert_eq!(state("red"), ClaimState::Failing);
        assert_eq!(state("unrun"), ClaimState::Unproven);
        assert_eq!(state("todo"), ClaimState::Planned);
        assert_eq!(s.tests.len(), 4, "the Tests lens lists every recorded verdict");
        assert!(s.tests.iter().find(|t| t.resp_id == "edited").unwrap().stale);

        let core = &s.nodes["core"].own;
        assert_eq!((core.claims, core.proven, core.stale, core.unproven, core.failing, core.planned), (5, 1, 1, 1, 1, 1));
        assert_eq!(s.nodes["bare"].own.untested_components, 1, "code and no claims");
        assert_eq!(s.nodes["core"].own.untested_components, 0);
        assert_eq!(s.nodes["bare"].own.style_violations, 1);
        assert_eq!(s.nodes["bare"].dark_files, vec!["src/b.rs".to_string()]);
        let app = &s.nodes["app"].subtree;
        assert_eq!((app.claims, app.untested_components, app.dark_files), (5, 1, 1));
        assert_eq!(s.totals, s.nodes["sys"].subtree);
    }

    /// If no report ever covered a claim and it rewords no proven one, then it reads as unproven, not outdated.
    #[test]
    fn a_claim_no_report_covered_is_unproven() {
        let state = |cache: &TestStatusCache| {
            let mut fresh = |_: &str, _: &BTreeMap<String, String>, _: u64| false;
            let s = compute_derived_status(&tree(), cache, &MutationCache::default(), &mut fresh);
            let st = s.claims.iter().find(|c| c.resp_id == "unrun").unwrap().state;
            (st, s.nodes["core"].own.unproven)
        };
        // With no records at all, every claim but the todo stub never ran.
        assert_eq!(state(&TestStatusCache::default()), (ClaimState::Unproven, 4), "never ran");
        let ran = TestStatusCache { results: vec![record("unrun", TestOutcome::Failed, "old")], ..Default::default() };
        assert_eq!(state(&ran).0, ClaimState::Stale, "ran once, changed since");
        let moved = TestStatusCache { results: vec![proven("gone", "src/a.rs", "unrun")], ..Default::default() };
        assert_eq!(state(&moved).0, ClaimState::Stale, "the same claim, proven under another id");
    }

    fn proven(id: &str, file: &str, statement: &str) -> ClaimRecord {
        ClaimRecord {
            proven_as: Some(crate::evidence::ProvenAs { file: file.into(), statement: statement.into() }),
            ..record(id, TestOutcome::Passed, "h1")
        }
    }

    /// When a claim's test was reworded since it passed, carries the wording
    /// it passed as; a claim that still reads as it passed carries none.
    #[test]
    fn a_reworded_claim_carries_the_wording_it_passed_as() {
        let mut t = tree();
        t.claims[3].description = "answers exactly one".into(); // "unrun", renamed
        let cache = TestStatusCache {
            results: vec![proven("green", "src/a.rs", "green"), proven("gone", "src/a.rs", "answers one")],
            ..Default::default()
        };
        let mut fresh = |_: &str, _: &BTreeMap<String, String>, _: u64| true;
        let s = compute_derived_status(&t, &cache, &MutationCache::default(), &mut fresh);
        let was = |id: &str| s.claims.iter().find(|c| c.resp_id == id).unwrap().proven_as.clone();
        assert_eq!(was("unrun").as_deref(), Some("answers one"));
        assert_eq!(s.claims.iter().find(|c| c.resp_id == "unrun").unwrap().state, ClaimState::Stale, "until it runs");
        assert_eq!(was("green"), None);
        assert_eq!(was("todo"), None, "a todo stub has nothing to diff");
    }

    /// If the only orphaned record shares under half its words with the
    /// claim, or was proven in another test file, pairs the claim with
    /// nothing.
    #[test]
    fn an_unlike_or_elsewhere_record_is_no_predecessor() {
        let mut t = tree();
        t.claims[3].description = "answers exactly one".into();
        let mut fresh = |_: &str, _: &BTreeMap<String, String>, _: u64| true;
        for gone in [proven("gone", "src/a.rs", "rejects a stale token"), proven("gone", "src/z.rs", "answers one")] {
            let cache = TestStatusCache { results: vec![gone], ..Default::default() };
            let s = compute_derived_status(&t, &cache, &MutationCache::default(), &mut fresh);
            assert_eq!(s.claims.iter().find(|c| c.resp_id == "unrun").unwrap().proven_as, None);
        }
    }

    /// When a probe survived, or a mutation report's surviving mutant was
    /// covered by the claim's test, the claim carries a crosshair; when every
    /// break was caught, a double check; a stale probe marks nothing.
    #[test]
    fn probes_and_mutants_mark_the_probed_axis() {
        let probe = |id: &str, survived: u32, fp: &str| ProbeRecord {
            resp_id: id.into(),
            probes: 3,
            survived,
            survivors: Vec::new(),
            recorded_at: 100,
            fingerprints: BTreeMap::from([("k".to_string(), fp.to_string())]),
        };
        let cache = TestStatusCache {
            probes: vec![probe("green", 1, "h1"), probe("red", 0, "h1"), probe("edited", 0, "old")],
            ..Default::default()
        };
        let mutations = MutationCache {
            files: BTreeMap::from([(
                "src/a.rs".to_string(),
                MutantTally { caught: 4, survived: 2, survivors: Vec::new() },
            )]),
            tests: BTreeMap::from([
                ("crate::tests::unrun".to_string(), MutantTally { caught: 2, survived: 0, survivors: Vec::new() }),
                ("todo".to_string(), MutantTally { caught: 1, survived: 1, survivors: Vec::new() }),
            ]),
            ingested_at: 0,
        };
        let mut fresh = |_: &str, fp: &BTreeMap<String, String>, _: u64| fp.values().all(|v| v == "h1");
        let s = compute_derived_status(&tree(), &cache, &mutations, &mut fresh);
        let probe_of = |id: &str| s.claims.iter().find(|c| c.resp_id == id).unwrap().probe;
        assert_eq!(probe_of("green"), Some(ProbeMark::Crosshair));
        assert_eq!(probe_of("red"), Some(ProbeMark::DoubleCheck));
        assert_eq!(probe_of("edited"), None, "a stale probe proves nothing");
        assert_eq!(probe_of("unrun"), Some(ProbeMark::DoubleCheck), "matched by qualified name");
        assert_eq!(probe_of("todo"), Some(ProbeMark::Crosshair));
        let lens = s.probes.iter().find(|p| p.resp_id == "unrun").unwrap();
        assert_eq!((lens.probes, lens.survived, lens.source.as_deref()), (2, 0, Some("mutation")));
        assert_eq!(s.nodes["core"].probe, Some(ProbeMark::Crosshair));
        assert_eq!(s.nodes["core"].own.surviving_mutants, 2);
        assert_eq!(s.totals.surviving_mutants, 2);
    }
}

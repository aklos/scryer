//! The read side of the MCP: the derived C4 tree by layer (overview or one
//! node's subtree), search over it, and per file its node chain, claims and
//! where its new todo stubs go — singly (`locate`) or for a whole task
//! (`orient`).

use crate::derived;
use crate::helpers::*;
use crate::server::ScryerServer;
use crate::types::*;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, Content},
    tool, tool_router, ErrorData as McpError,
};
use scryer_core::{Kind, ModelRef, Node, ScryModel};
use std::collections::HashSet;

/// Minimum Jaro–Winkler similarity for a query term to count as a fuzzy match
/// on a field word. Short terms are held to a stricter bar so a 3–4 char term
/// can't fan out across half the model on prefix similarity alone.
const FUZZY_THRESHOLD_LONG: f64 = 0.82;
const FUZZY_THRESHOLD_SHORT: f64 = 0.90;

fn fuzzy_threshold(term: &str) -> f64 {
    if term.chars().count() <= 4 {
        FUZZY_THRESHOLD_SHORT
    } else {
        FUZZY_THRESHOLD_LONG
    }
}

/// Best similarity of `term` against one (already lowercased) field. Substring
/// containment is the exact signal preserved from the original search and scores
/// 1.0; otherwise the score is the best Jaro–Winkler similarity of `term`
/// against any alphanumeric word in the field. Returns `(score, exact)`.
fn term_field_score(term: &str, field_lower: &str) -> (f64, bool) {
    if field_lower.contains(term) {
        return (1.0, true);
    }
    let best = field_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| strsim::jaro_winkler(term, w))
        .fold(0.0_f64, f64::max);
    (best, false)
}

/// Score a node's searchable `fields` against the query `terms`. Returns `None`
/// unless every term clears its threshold somewhere on the node (AND). On a hit,
/// returns the summed best-per-term score (the ranking key — exact matches pull
/// it up) and the per-field match report for the fields that contributed.
fn score_node(
    fields: &[(&str, String)],
    terms: &[String],
) -> Option<(f64, Vec<serde_json::Value>)> {
    let lowered: Vec<String> = fields.iter().map(|(_, v)| v.to_lowercase()).collect();
    // Best (score, exact) seen on each field across all terms, for reporting.
    let mut field_best: Vec<(f64, bool)> = vec![(0.0, false); fields.len()];
    let mut total = 0.0;
    for term in terms {
        let mut term_best = 0.0_f64;
        for (i, fl) in lowered.iter().enumerate() {
            let (s, exact) = term_field_score(term, fl);
            if s > field_best[i].0 {
                field_best[i] = (s, exact);
            }
            term_best = term_best.max(s);
        }
        if term_best < fuzzy_threshold(term) {
            return None; // this term matched nothing — node fails the AND
        }
        total += term_best;
    }
    let matched: Vec<serde_json::Value> = fields
        .iter()
        .enumerate()
        .filter(|(i, _)| field_best[*i].0 >= FUZZY_THRESHOLD_LONG)
        .map(|(i, (where_, v))| {
            let (s, exact) = field_best[i];
            serde_json::json!({
                "in": where_,
                "text": v,
                "match": if exact { "exact" } else { "fuzzy" },
                "score": (s * 100.0).round() / 100.0,
            })
        })
        .collect();
    Some((total, matched))
}

/// The architecture overview: the model tree down to components (symbols
/// excluded) with claim/property counts. Always small enough to read
/// whole, so an unqualified `read_model` can never bury the agent's context.
fn overview_payload(model: &ScryModel) -> serde_json::Value {
    serde_json::json!({
        "version": model.version,
        "view": "overview",
        "nodeCount": model.nodes.len(),
        "linkCount": model.links.len(),
        // The concerns the claims are tagged with, each with its claim
        // count: the tree's cross-cutting vocabulary.
        "concerns": concern_counts(model),
        "overview": outline_tree(model, false),
    })
}

/// Each concern slug the model's claims carry → how many claims carry it.
fn concern_counts(model: &ScryModel) -> std::collections::BTreeMap<&str, usize> {
    let mut counts = std::collections::BTreeMap::new();
    for slug in model.nodes.iter().flat_map(|n| &n.claims).flat_map(|r| &r.concerns) {
        *counts.entry(slug.as_str()).or_default() += 1;
    }
    counts
}

/// Full detail of one node's subtree: the node, its descendants (including
/// symbols), the links among them, external links + the partner nodes for
/// context, the references its children may link to, and the subtree's slice of
/// the source map + boundaries. `Err` if the node id is unknown.
fn subtree_payload(model: &ScryModel, node_id: &str) -> Result<serde_json::Value, String> {
    if !model.nodes.iter().any(|n| n.id == node_id) {
        return Err(format!("Node '{}' not found", node_id));
    }

    let mut subtree_ids: HashSet<String> = HashSet::new();
    subtree_ids.insert(node_id.to_string());
    let mut frontier = vec![node_id.to_string()];
    while let Some(id) = frontier.pop() {
        for child in model.nodes.iter().filter(|n| n.parent_id.as_deref() == Some(&id)) {
            if subtree_ids.insert(child.id.clone()) {
                frontier.push(child.id.clone());
            }
        }
    }

    let subtree_nodes: Vec<&Node> = model
        .nodes
        .iter()
        .filter(|n| subtree_ids.contains(&n.id))
        .collect();

    let internal_links: Vec<_> = model
        .links
        .iter()
        .filter(|l| subtree_ids.contains(&l.src) && subtree_ids.contains(&l.dst))
        .collect();

    let external_links: Vec<_> = model
        .links
        .iter()
        .filter(|l| {
            let s = subtree_ids.contains(&l.src);
            let d = subtree_ids.contains(&l.dst);
            (s && !d) || (!s && d)
        })
        .collect();

    let mut context_ids: HashSet<&str> = HashSet::new();
    for l in &external_links {
        if !subtree_ids.contains(&l.src) {
            context_ids.insert(l.src.as_str());
        }
        if !subtree_ids.contains(&l.dst) {
            context_ids.insert(l.dst.as_str());
        }
    }
    let context_nodes: Vec<serde_json::Value> = model
        .nodes
        .iter()
        .filter(|n| context_ids.contains(n.id.as_str()))
        .map(|n| {
            serde_json::json!({
                "id": n.id,
                "name": n.name,
                "kind": kind_str(&n.kind),
            })
        })
        .collect();

    // Source map is keyed by claim id (entries for any claim
    // owned by a subtree node) or by a schema node id (entries for any schema
    // node in the subtree).
    let subtree_resp_ids: HashSet<&str> = subtree_nodes
        .iter()
        .flat_map(|n| n.claims.iter())
        .map(|r| r.id.as_str())
        .collect();
    let source_map: serde_json::Map<String, serde_json::Value> = model
        .source_map
        .iter()
        .filter(|(k, _)| subtree_resp_ids.contains(k.as_str()) || subtree_ids.contains(k.as_str()))
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap_or(serde_json::Value::Null)))
        .collect();

    // Attached tests (claim → test locations), scoped like the source map.
    let test_map: serde_json::Map<String, serde_json::Value> = model
        .test_map
        .iter()
        .filter(|(k, _)| subtree_resp_ids.contains(k.as_str()))
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap_or(serde_json::Value::Null)))
        .collect();

    // Boundaries are keyed by node id.
    let boundaries: serde_json::Map<String, serde_json::Value> = model
        .boundaries
        .iter()
        .filter(|(k, _)| subtree_ids.contains(k.as_str()))
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap_or(serde_json::Value::Null)))
        .collect();

    // References available to this node's children: the partners of the node's
    // OWN links. Links are same-level, so a child may only link to a node this
    // node already links to.
    let references_for_children: Vec<serde_json::Value> = model
        .links
        .iter()
        .filter_map(|l| {
            let (other, direction) = if l.src == node_id {
                (&l.dst, "outgoing")
            } else if l.dst == node_id {
                (&l.src, "incoming")
            } else {
                return None;
            };
            let n = model.nodes.iter().find(|n| &n.id == other)?;
            Some(serde_json::json!({
                "id": n.id,
                "name": n.name,
                "kind": kind_str(&n.kind),
                "direction": direction,
                "label": l.label,
            }))
        })
        .collect();

    Ok(serde_json::json!({
        "node": subtree_nodes.iter().find(|n| n.id == node_id),
        "descendants": subtree_nodes.iter().filter(|n| n.id != node_id).collect::<Vec<_>>(),
        "internalLinks": internal_links,
        "externalLinks": external_links,
        "contextNodes": context_nodes,
        "referencesForChildren": references_for_children,
        "sourceMap": source_map,
        "testMap": test_map,
        "boundaries": boundaries,
    }))
}

/// Normalize a request path to the tree's convention: project-relative,
/// `/`-separated. An absolute path inside the project is accepted.
fn normalize_project_rel(model_ref: &ModelRef, path: &str) -> String {
    let mut file = path.replace('\\', "/");
    let root = model_ref.project_path().to_string_lossy().replace('\\', "/");
    if let Some(rest) = file.strip_prefix(root.as_str()) {
        file = rest.trim_start_matches('/').to_string();
    }
    file.trim_start_matches("./").to_string()
}

/// Load the derived tree, or the error result to answer with.
pub(crate) fn load_or_err(model_ref: &ModelRef) -> Result<derived::Loaded, CallToolResult> {
    derived::load(model_ref).map_err(|e| {
        CallToolResult::error(vec![Content::text(format!(
            "Could not derive the tree for {model_ref}: {e}"
        ))])
    })
}

fn layer_of(tree: &scryer_core::derived_tree::DerivedTree, layer: Layer) -> &ScryModel {
    match layer {
        Layer::Plan => &tree.planned,
        Layer::Committed => &tree.committed,
    }
}

/// Claims listed per file in `orient`; the rest are counted.
const ORIENT_CLAIMS_PER_FILE: usize = 12;
/// Files `orient` looks up; the rest are named for `locate`.
const ORIENT_FILES: usize = 10;
/// The ceiling on `orient`'s whole answer. It is read on every coding task, so
/// it is a pointer into the tree, never the tree itself.
const ORIENT_MAX_CHARS: usize = 4000;

pub(crate) fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// Serialize `orient`'s payload within [`ORIENT_MAX_CHARS`]: shed the per-file
/// claim lists from the last file backwards, then the matches, until it fits —
/// each shed list is replaced by a count so nothing is silently missing.
fn fit_orient(mut payload: serde_json::Value) -> String {
    let len = |p: &serde_json::Value| serde_json::to_string(p).map(|s| s.len()).unwrap_or(0);
    let nfiles = payload["files"].as_array().map_or(0, Vec::len);
    for i in (0..nfiles).rev() {
        if len(&payload) <= ORIENT_MAX_CHARS {
            break;
        }
        let f = &mut payload["files"][i];
        let n = f["claims"].as_array().map_or(0, Vec::len)
            + f["moreClaims"].as_str().and_then(|m| m.split(' ').next()?.parse::<usize>().ok()).unwrap_or(0);
        if let Some(obj) = f.as_object_mut() {
            if obj.remove("claims").is_some() {
                obj.insert("moreClaims".into(), serde_json::json!(format!("{n} claims — locate {{file}}")));
            }
            obj.remove("description");
        }
    }
    if len(&payload) > ORIENT_MAX_CHARS {
        if let Some(obj) = payload.as_object_mut() {
            if let Some(m) = obj.remove("matches") {
                let ids: Vec<&str> = m.as_array().into_iter().flatten().filter_map(|n| n["id"].as_str()).collect();
                obj.insert("matches".into(), serde_json::json!(ids));
            }
        }
    }
    let mut text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
    if text.len() > ORIENT_MAX_CHARS {
        text = clip(&text, ORIENT_MAX_CHARS);
    }
    text
}

/// How many open comment threads a file entry lists.
const COMMENTS_SHOWN: usize = 3;

/// One open thread in a line: its id, where it is, what it asks, and how
/// far the conversation got.
pub(crate) fn thread_line(t: &scryer_core::comments::Thread) -> String {
    let first = t.events.first().map(|e| e.text.as_str()).unwrap_or("");
    let replies = t.events.len().saturating_sub(1);
    let tail = if replies == 0 { String::new() } else { format!(" ({replies} repl{})", if replies == 1 { "y" } else { "ies" }) };
    format!("{} on {}: {}{tail}", t.id, t.anchor, clip(first, 160))
}

/// What the tree says about one file: its node chain, layer, module
/// description, claims and where new stubs go.
pub(crate) fn file_report(loaded: &derived::Loaded, file: &str, claims_cap: Option<usize>) -> serde_json::Value {
    let tree = &loaded.tree;
    let model = &tree.planned;
    let node = derived::file_node(tree, model, file);
    let claims = derived::file_claims(tree, node, file);
    let shown = claims_cap.unwrap_or(claims.len());
    let more = claims.len().saturating_sub(shown);
    let style = derived::style_guidance(loaded, node, file);
    let threads = node.map(|n| loaded.open_threads_on(&n.id)).unwrap_or_default();
    let mut v = serde_json::json!({
        "file": file,
        "node": node.map(|n| n.id.clone()),
        "path": node.map(|n| derived::chain(model, &n.id)),
        "layer": node.and_then(|n| n.layer.clone()),
        "style": style.rule,
        "violations": style.violations,
        "tooling": style.tooling,
        "description": node.and_then(|n| n.description.clone()),
        "probe": node.and_then(|n| loaded.node_probe(&n.id)),
        "claims": claims.iter().take(shown).map(|c| loaded.claim_line(c)).collect::<Vec<_>>(),
        "moreClaims": (more > 0).then(|| format!("{more} more — locate {{file}}")),
        "stubs": derived::stub_file(tree, node, file),
        "decisions": node
            .map(|n| derived::decisions_over(model, &n.id, file).into_iter().map(derived::decision_line).collect::<Vec<_>>())
            .unwrap_or_default(),
        "comments": threads.iter().take(COMMENTS_SHOWN).map(|t| thread_line(t)).collect::<Vec<_>>(),
        "moreComments": (threads.len() > COMMENTS_SHOWN)
            .then(|| format!("{} more open — comments {{on}}", threads.len() - COMMENTS_SHOWN)),
    });
    // Current per-test coverage says it by line; without it, imports say
    // whether any test reaches the file at all.
    use scryer_core::coverage::{line_ranges, FileCoverage};
    let coverage = if node.is_some() { loaded.file_coverage(file) } else { FileCoverage::Unknown };
    let untested = match &coverage {
        FileCoverage::Current { claims, .. } => *claims == 0,
        _ => tree.dark_files.iter().any(|f| f == file),
    };
    match &coverage {
        FileCoverage::Current { uncovered, executable, claims } if *claims > 0 && !uncovered.is_empty() => {
            v["coverage"] = serde_json::json!(format!(
                "{} of {executable} lines run by no claim: {}",
                uncovered.len(),
                clip(&line_ranges(uncovered), 160)
            ));
        }
        FileCoverage::Outdated => {
            v["coverage"] = serde_json::json!("outdated: the file changed since its coverage run");
        }
        _ => {}
    }
    if let Some(n) = node {
        let gaps = loaded.concern_gaps(file, &n.id);
        if !gaps.is_empty() {
            v["concernGaps"] = serde_json::json!(gaps);
        }
    }
    if node.is_none() {
        v["note"] = serde_json::json!("No container or component holds this file — not product code.");
    } else if untested && v.get("stubs").is_some_and(|s| !s.is_null()) {
        // Asked for, unlike the read overlay, which stays silent on it.
        v["untested"] = serde_json::json!(
            "No running test reaches this file. Before changing it, write the claim for what it should do as a todo test in `stubs`."
        );
    } else if untested {
        v["untested"] = serde_json::json!(
            "No running test reaches this file, and no test project depends on its project, so a test written for it would never run. Tell the developer before changing it: add a test project that references it, or move the logic into a tested project."
        );
    }
    strip_fields_compact(&mut v);
    v
}

/// Add to a file's report what other sessions have at stake in it: their
/// uncommitted edits and the todo tests they own there, each with how to
/// reach them. `me` is the caller's own session, never named.
pub(crate) fn add_sessions(report: &mut serde_json::Value, loaded: &derived::Loaded, r: &ModelRef, file: &str, me: Option<&str>) {
    let todo_now: Vec<String> =
        loaded.tree.claims.iter().filter(|c| c.planned && c.file == file).map(|c| c.junit_name.clone()).collect();
    let lines: Vec<String> =
        scryer_core::session::stakes_in_file(r, file, me, &todo_now).iter().map(|s| s.line()).collect();
    if !lines.is_empty() {
        report["sessions"] = serde_json::json!(lines);
    }
}

#[tool_router(router = tool_router_read, vis = "pub(crate)")]
impl ScryerServer {
    #[tool(
        description = "Read the C4 tree derived from the code: containers from packaging, components from \
         modules, claims from behaviour-test descriptions nested by test level. With no `node`: \
         the overview down to components with counts. With a `node` id: its subtree with \
         claims, links, test map and boundaries. `layer: \"committed\"` leaves out todo stubs."
    )]
    fn read_model(
        &self,
        Parameters(req): Parameters<ReadModelRequest>,
    ) -> Result<CallToolResult, McpError> {
        let model_ref = resolve_model_ref(req.project.as_deref())?;
        let loaded = match load_or_err(&model_ref) {
            Ok(t) => t,
            Err(e) => return Ok(e),
        };
        let model = layer_of(&loaded.tree, req.layer);

        // Above this serialized size a subtree risks blowing the agent's
        // context, so it degrades to a child skeleton instead of dumping.
        const DETAIL_LIMIT: usize = 50_000;

        let Some(node_id) = req.node.as_deref() else {
            let payload = overview_payload(model);
            return Ok(CallToolResult::success(vec![Content::text(
                serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string()),
            )]));
        };

        let mut payload = match subtree_payload(model, node_id) {
            Ok(p) => p,
            Err(e) => return Ok(CallToolResult::error(vec![Content::text(e)])),
        };
        strip_fields_compact(&mut payload);
        let detail = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
        if detail.len() <= DETAIL_LIMIT {
            return Ok(CallToolResult::success(vec![Content::text(detail)]));
        }

        // Subtree too big: return its direct-child skeleton so the agent can
        // drill into a specific child rather than swallowing the whole thing.
        let children: Vec<serde_json::Value> = model
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(node_id))
            .map(|n| {
                let mut v = serde_json::json!({
                    "id": n.id,
                    "name": n.name,
                    "kind": kind_str(&n.kind),
                    "nResp": n.claims.len(),
                    "nProps": n.properties.len(),
                });
                strip_fields_compact(&mut v);
                v
            })
            .collect();
        let note = format!(
            "Subtree '{}' is ~{} KB — too large to return whole. Listed its direct children; \
             call read_model with one of their ids to drill in, or search_model to find a node.",
            node_id,
            detail.len() / 1024
        );
        let payload = serde_json::json!({
            "view": "overview",
            "node": node_id,
            "note": note,
            "children": children,
        });
        Ok(CallToolResult::success(vec![Content::text(
            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string()),
        )]))
    }

    #[tool(
        description = "Search the derived tree by free text: space-separated terms must ALL match somewhere on \
         the node (name, module description, technology, claims, property labels), as substring \
         or close edit-distance. Ranked, each hit with id, kind, breadcrumb, `score` and matched \
         fields. Optional `kind` filter; top 50. Then read_model `{node}` into a hit."
    )]
    fn search_model(
        &self,
        Parameters(req): Parameters<SearchModelRequest>,
    ) -> Result<CallToolResult, McpError> {
        let model_ref = resolve_model_ref(req.project.as_deref())?;
        let loaded = match load_or_err(&model_ref) {
            Ok(t) => t,
            Err(e) => return Ok(e),
        };
        let model = layer_of(&loaded.tree, req.layer);

        let kind_filter = match req.kind.as_deref() {
            Some(k) => Some(parse_kind(k)?),
            None => None,
        };
        let terms: Vec<String> = req.query.split_whitespace().map(|t| t.to_lowercase()).collect();
        if terms.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text("Empty query.")]));
        }

        const CAP: usize = 50;
        // Collect every matching node with its rank score, then sort and cap —
        // fuzzy matches mean node order is no longer a good proxy for relevance.
        let mut scored: Vec<(f64, serde_json::Value)> = Vec::new();
        for n in &model.nodes {
            if kind_filter.as_ref().is_some_and(|k| &n.kind != k) {
                continue;
            }
            let Some((score, matched)) = score_node(&node_fields(n), &terms) else {
                continue;
            };
            scored.push((
                score,
                serde_json::json!({
                    "id": n.id,
                    "kind": kind_str(&n.kind),
                    "path": breadcrumb(model, &n.id),
                    "score": (score * 100.0).round() / 100.0,
                    "matched": matched,
                }),
            ));
        }

        let truncated = scored.len() > CAP;
        // Stable sort by descending score keeps tree order for ties.
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let results: Vec<serde_json::Value> = scored.into_iter().take(CAP).map(|(_, v)| v).collect();

        let payload = serde_json::json!({
            "query": req.query,
            "hits": results.len(),
            "truncated": truncated,
            "results": results,
        });
        Ok(CallToolResult::success(vec![Content::text(
            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string()),
        )]))
    }

    #[tool(
        description = "Look up one project-relative `file`: its node chain, its layer when the container \
         declares a style in .scryer/structure.toml, the module description, every claim that \
         speaks for it (the tests in it, then its component's) with status, test level and JUnit \
         name, the test file where new todo stubs go, and a `link` that opens the node in the \
         developer's app. A structural violation is fixed by moving code, never by changing \
         the style. The single-file form of orient."
    )]
    pub(crate) fn locate(
        &self,
        Parameters(req): Parameters<LocateRequest>,
    ) -> Result<CallToolResult, McpError> {
        let model_ref = resolve_model_ref(req.project.as_deref())?;
        let loaded = match load_or_err(&model_ref) {
            Ok(t) => t,
            Err(e) => return Ok(e),
        };
        let tree = &loaded.tree;
        let file = normalize_project_rel(&model_ref, &req.file);
        let mut payload = file_report(&loaded, &file, Some(0));
        add_sessions(&mut payload, &loaded, &model_ref, &file, self.session_id(&model_ref).as_deref());
        let node = derived::file_node(tree, &tree.planned, &file);
        let claims: Vec<serde_json::Value> = derived::file_claims(tree, node, &file)
            .into_iter()
            .map(|c| {
                serde_json::json!({
                    "claim": c.description,
                    "status": loaded.claim_status(c),
                    "level": derived::test_level(c.level),
                    "test": c.junit_name,
                    "at": format!("{}:{}", c.file, c.line),
                    "concerns": c.concerns,
                    "decisions": c.decisions,
                })
            })
            .collect();
        if let Some(obj) = payload.as_object_mut() {
            obj.remove("moreClaims");
            obj.insert("claims".into(), serde_json::json!(claims));
            if let Some(n) = node {
                obj.insert("link".into(), serde_json::json!(self.node_link(&model_ref, &n.id, &n.name)));
            }
        }
        strip_fields_compact(&mut payload);
        Ok(CallToolResult::success(vec![Content::text(
            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string()),
        )]))
    }

    #[tool(
        description = "The front door for a coding task: pass the `task` in 3-5 words (it names your session \
         where the developer follows it) and/or the \
         project-relative `files` it touches. Returns, capped at ~4k chars: per file its node \
         chain, layer, module description, one line per claim with status, `stubs` — the test \
         file where each claim you will satisfy goes as a todo test before you build; per task \
         the best-matching nodes. Name claims in \
         the domain's plain words; a cross-cutting concern is a trailing [tag]."
    )]
    fn orient(
        &self,
        Parameters(req): Parameters<OrientRequest>,
    ) -> Result<CallToolResult, McpError> {
        let model_ref = resolve_model_ref(req.project.as_deref())?;
        let task = req.task.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let files: Vec<String> = req.files.unwrap_or_default();
        if task.is_none() && files.is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(
                "Give `task` (a few words) and/or `files` — orient scopes the tree to what you are \
                 about to do. For the whole tree use read_model.",
            )]));
        }
        // The latest task this session orients on titles it.
        let me = self.session_id(&model_ref);
        if let (Some(task), Some(sid)) = (task, me.as_deref()) {
            let _ = scryer_core::session::record_task(&model_ref, sid, task);
        }
        let loaded = match load_or_err(&model_ref) {
            Ok(t) => t,
            Err(e) => return Ok(e),
        };
        let tree = &loaded.tree;

        let mut files_out: Vec<serde_json::Value> = files
            .iter()
            .take(ORIENT_FILES)
            .map(|f| {
                let file = normalize_project_rel(&model_ref, f);
                let mut report = file_report(&loaded, &file, Some(ORIENT_CLAIMS_PER_FILE));
                add_sessions(&mut report, &loaded, &model_ref, &file, me.as_deref());
                report
            })
            .collect();
        if files.len() > ORIENT_FILES {
            files_out.push(serde_json::json!({
                "note": format!("{} more file(s) not looked up — locate them individually", files.len() - ORIENT_FILES),
            }));
        }

        // Task → best-matching nodes. Lenient scoring (unlike search_model's
        // strict AND): a task sentence carries filler words, so a node ranks by
        // the terms it DOES clear — at least one required — plus a coverage
        // bonus, so multi-term matches outrank one-word coincidences.
        let mut matches_out: Vec<serde_json::Value> = Vec::new();
        if let Some(t) = task {
            let model = &tree.planned;
            let terms: Vec<String> = t.split_whitespace().map(|w| w.to_lowercase()).collect();
            let mut scored: Vec<(f64, &Node)> = Vec::new();
            for n in model.nodes.iter().filter(|n| n.kind != Kind::Symbol) {
                let fields: Vec<String> = node_fields(n).into_iter().map(|(_, v)| v.to_lowercase()).collect();
                let (mut total, mut cleared) = (0.0_f64, 0usize);
                for term in &terms {
                    let best = fields.iter().map(|fl| term_field_score(term, fl).0).fold(0.0_f64, f64::max);
                    if best >= fuzzy_threshold(term) {
                        total += best;
                        cleared += 1;
                    }
                }
                if cleared > 0 {
                    scored.push((total + cleared as f64, n));
                }
            }
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            for (_, n) in scored.iter().take(3) {
                let planned = tree.claims.iter().filter(|c| c.node_id == n.id && c.planned).count();
                let mut v = serde_json::json!({
                    "id": n.id,
                    "kind": kind_str(&n.kind),
                    "path": breadcrumb(model, &n.id),
                    "claims": n.claims.len(),
                    "planned": (planned > 0).then_some(planned),
                });
                strip_fields_compact(&mut v);
                matches_out.push(v);
            }
        }

        let mut payload = serde_json::json!({ "files": files_out, "matches": matches_out });
        // Keys serialize sorted, so these lead and the cap's clip never
        // reaches them.
        let project = model_ref.project_path();
        if let Some(note) = scryer_core::agent_setup::setup_nudge(project, self.detected()) {
            payload["agentSetup"] = serde_json::json!(note);
        }
        if let Some(open) = scryer_extract::claim_files::migration_open_items(project).filter(|n| *n > 0) {
            payload["authoredModel"] = serde_json::json!(format!(
                "a migration from the old authored model is unfinished: {} lists {open} open item(s) to judge \
                 against the code with the developer, as the scryer skill's migration section says",
                scryer_extract::claim_files::MIGRATION_CHECKLIST
            ));
        } else if model_ref.dir().join("model.scry").is_file() {
            payload["authoredModel"] = serde_json::json!(
                "this project still has an authored model (.scryer/model.scry) from before claims lived in \
                 tests; once the developer's work is committed, `scryer-mcp migrate` moves it into the code"
            );
        }
        strip_fields_compact(&mut payload);
        Ok(CallToolResult::success(vec![Content::text(fit_orient(payload))]))
    }
}

/// A node's searchable fields, tagged by where they live.
fn node_fields(n: &Node) -> Vec<(&'static str, String)> {
    let mut fields: Vec<(&str, String)> = vec![("name", n.name.clone())];
    if let Some(d) = &n.description {
        fields.push(("description", d.clone()));
    }
    if let Some(t) = &n.technology {
        fields.push(("technology", t.clone()));
    }
    for r in &n.claims {
        fields.push(("claim", r.statement.clone()));
    }
    for p in &n.properties {
        fields.push(("property", p.label.clone()));
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fixture::*;

    fn orient(dir: &tempfile::TempDir, task: Option<&str>, files: &[&str]) -> CallToolResult {
        orient_as(&ScryerServer::new(), dir, task, files)
    }

    fn orient_as(server: &ScryerServer, dir: &tempfile::TempDir, task: Option<&str>, files: &[&str]) -> CallToolResult {
        server
            .orient(Parameters(OrientRequest {
                project: project_arg(dir),
                task: task.map(str::to_string),
                files: Some(files.iter().map(|f| f.to_string()).collect()),
            }))
            .unwrap()
    }

    /// For a file, orient gives its node chain, module description, each
    /// claim with its status, and the test file where new stubs go; for a
    /// task, the nodes it matches.
    #[test]
    fn orient_reports_each_file_and_the_task_matches() {
        let dir = project();
        let out = json_of(&orient(&dir, Some("persist text"), &["crates/notes/src/draft.rs", "crates/notes/src/sync.rs"]));
        let draft = &out["files"][0];
        assert_eq!(draft["path"], "notes / notes / draft", "{out}");
        assert_eq!(draft["description"], "Holds the user's draft.");
        let claims: Vec<&str> = draft["claims"].as_array().unwrap().iter().filter_map(|c| c.as_str()).collect();
        assert!(claims.iter().any(|c| c.starts_with("[unproven] When a save fails, keeps the draft [persistence]")), "{claims:?}");
        assert!(claims.iter().any(|c| c.starts_with("[planned] Merges two drafts")), "{claims:?}");
        assert_eq!(draft["stubs"], "crates/notes/src/draft.rs", "Rust unit tests go in the file's own test module");
        assert_eq!(out["files"][1]["stubs"], "crates/notes/src/sync.rs");
        assert!(out["matches"].as_array().unwrap().iter().any(|m| m["path"].as_str().unwrap().ends_with("store")), "{out}");
        for gone in ["pending", "drift", "rules", "phase", "state"] {
            assert!(out.get(gone).is_none(), "orient no longer carries {gone}");
        }
    }

    /// For a file on a styled layer, orient gives the rule its layer is held to and the violations the check charges to it; for a file of a tooling container, that it is held to no style rules.
    #[test]
    fn orient_gives_a_files_style_rule_and_violations() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "Cargo.toml", "[package]\nname = \"ledger\"\nversion = \"0.1.0\"\n");
        write(d, "src/lib.rs", "pub mod domain;\npub mod infrastructure;\n");
        write(d, "src/domain/mod.rs", "pub mod money;\n");
        write(d, "src/domain/money.rs", "pub fn add(a: u32) -> u32 { crate::infrastructure::db::open(); a }\n");
        write(d, "src/infrastructure/mod.rs", "pub mod db;\n");
        write(d, "src/infrastructure/db.rs", "pub fn open() {}\n");
        write(d, "package.json", "{\"name\": \"web\"}\n");
        write(d, "demo/remotion.config.ts", "export default {};\n");
        write(d, "demo/film.tsx", "export const Film = 1;\n");
        write(d, ".scryer/structure.toml", "[containers.ledger]\nstyle = \"library\"\n\n[containers.demo]\ntooling = true\n");
        let out = json_of(&orient(&dir, None, &["src/domain/money.rs", "demo/film.tsx"]));
        let (money, film) = (&out["files"][0], &out["files"][1]);
        assert_eq!(money["style"], "domain (library) may import: domain", "{out}");
        let violations = money["violations"].as_array().unwrap();
        assert_eq!(violations.len(), 1, "{out}");
        assert!(violations[0].as_str().unwrap().starts_with("breaks the style: "), "{out}");
        assert_eq!(film["tooling"], "tooling: not held to style rules", "{out}");
        assert!(film.get("style").is_none() && film.get("violations").is_none(), "{out}");
    }

    /// However many files and claims are asked about, orient's answer stays
    /// under its cap, with what it shed counted rather than dropped silently.
    #[test]
    fn orient_stays_under_its_cap() {
        let dir = project();
        let tests: String = (0..60)
            .map(|i| format!("    /// When request number {i} arrives with a long enough description to take room, answers it\n    #[test]\n    fn t{i}() {{}}\n"))
            .collect();
        write(dir.path(), "crates/notes/src/big.rs", &format!("pub fn big() {{}}\n#[cfg(test)]\nmod tests {{\n{tests}}}\n"));
        let files: Vec<String> = (0..10).map(|_| "crates/notes/src/big.rs".to_string()).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let text = text_of(&orient(&dir, Some("answer requests"), &files));
        assert!(text.len() <= ORIENT_MAX_CHARS, "{} chars", text.len());
        assert!(text.contains("claims — locate {file}"), "{text}");
    }

    /// While the project still holds an authored model, orient names
    /// `scryer-mcp migrate` as the way to move it into the code, ahead of
    /// anything its cap could shed.
    #[test]
    fn orient_names_the_migration_while_an_authored_model_remains() {
        let dir = project();
        assert!(json_of(&orient(&dir, Some("persist text"), &[])).get("authoredModel").is_none());
        write(dir.path(), ".scryer/model.scry", "{}");
        let files: Vec<&str> = vec!["crates/notes/src/draft.rs"; 10];
        let text = text_of(&orient(&dir, Some("persist text"), &files));
        assert!(text.starts_with(r#"{"authoredModel":"#), "{text}");
        assert!(text.contains("scryer-mcp migrate"), "{text}");
    }

    /// If a detected tool lacks scryer's skill or hooks, then orient names `scryer-mcp setup on` ahead of anything its cap could shed.
    #[test]
    fn orient_nudges_toward_setup() {
        let dir = project();
        assert!(json_of(&orient(&dir, Some("persist text"), &[])).get("agentSetup").is_none());
        let server = ScryerServer::with_detected(&[scryer_core::agent_integration::Tool::ClaudeCode]);
        let files: Vec<&str> = vec!["crates/notes/src/draft.rs"; 10];
        let text = text_of(&orient_as(&server, &dir, Some("persist text"), &files));
        assert!(text.starts_with(r#"{"agentSetup":"#), "{text}");
        assert!(text.contains("Claude Code lacks scryer's hooks and skill") && text.contains("scryer-mcp setup on"), "{text}");
    }

    /// When a tool first runs in a project without `.scryer/`, gives it the gitignore that keeps scryer's caches out of commits.
    #[test]
    fn a_first_call_gives_scryer_dir_its_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", "[package]\nname = \"fresh\"\nversion = \"0.1.0\"\n");
        write(dir.path(), "src/lib.rs", "//! Adds numbers.\npub fn add() {}\n");
        assert!(!orient(&dir, Some("add numbers"), &["src/lib.rs"]).is_error.unwrap_or(false));
        let ignore = std::fs::read_to_string(dir.path().join(".scryer/.gitignore")).unwrap();
        assert_eq!(ignore, scryer_core::agent_integration::gitignore_text());
    }

    /// While a migration checklist has open items, orient names it as the
    /// work that finishes the migration.
    #[test]
    fn orient_names_an_unfinished_migration() {
        let dir = project();
        write(dir.path(), ".scryer/model.scry", "{}");
        write(dir.path(), ".scryer/migration.md", "# Migration checklist\n\n- [x] done\n- [ ] a\n- [ ] b\n");
        let out = json_of(&orient(&dir, Some("finish the migration"), &[]));
        let note = out["authoredModel"].as_str().unwrap();
        assert!(note.contains(".scryer/migration.md lists 2 open item(s)"), "{note}");
        assert!(!note.contains("scryer-mcp migrate"), "the mechanical pass already ran: {note}");
    }

    /// locate on a test file lists the claims written in it with their
    /// level, status and JUnit name; on a file no node holds it says so.
    #[test]
    fn locate_lists_a_files_claims_with_their_tests() {
        let dir = project();
        let server = ScryerServer::new();
        let at = |file: &str| {
            json_of(
                &server
                    .locate(Parameters(LocateRequest { project: project_arg(&dir), file: file.into() }))
                    .unwrap(),
            )
        };
        let it = at("crates/notes/tests/roundtrip.rs");
        let claim = &it["claims"][0];
        assert_eq!(claim["claim"], "Saves and reloads a draft unchanged", "{it}");
        assert_eq!(claim["level"], "integration");
        assert_eq!(claim["test"], "roundtrip");
        assert_eq!(claim["status"], "unproven", "no report has covered it yet");
        let abs = format!("{}/crates/notes/src/draft.rs", dir.path().display());
        assert_eq!(at(&abs)["file"], "crates/notes/src/draft.rs", "an absolute path is accepted");
        assert!(at("README.md")["note"].as_str().unwrap().contains("No container or component"));
    }

    /// Gives the file's node as a markdown link that opens the app there, for the agent to hand the developer.
    #[test]
    fn locate_gives_a_link_that_opens_the_app_at_the_node() {
        let dir = project();
        let out = json_of(
            &ScryerServer::new()
                .locate(Parameters(LocateRequest { project: project_arg(&dir), file: "crates/notes/src/draft.rs".into() }))
                .unwrap(),
        );
        let link = out["link"].as_str().unwrap();
        assert!(link.starts_with("[draft](scryer://show?project="), "{link}");
        let url = link.trim_start_matches("[draft](").trim_end_matches(')');
        let (project, d) = scryer_core::app_view::parse_link(url).unwrap();
        assert_eq!(project, dir.path());
        assert_eq!(Some(d.node.as_str()), out["node"].as_str());
    }

    /// When no running test reaches a file, says so and asks for the claim first.
    #[test]
    fn an_untested_file_asks_for_the_claim_first() {
        let dir = project();
        let at = |file: &str| {
            json_of(
                &ScryerServer::new()
                    .locate(Parameters(LocateRequest { project: project_arg(&dir), file: file.into() }))
                    .unwrap(),
            )
        };
        let sync = at("crates/notes/src/sync.rs");
        assert!(sync["untested"].as_str().unwrap().contains("todo test"), "{sync}");
        assert!(at("crates/notes/src/draft.rs").get("untested").is_none(), "its own tests reach it");
        let out = json_of(&orient(&dir, None, &["crates/notes/src/sync.rs"]));
        assert!(out["files"][0]["untested"].is_string(), "{out}");
    }

    /// If no test project references a .NET file's project, then names no stub file and says a test there would never run; with one, the stub goes in it.
    #[test]
    fn a_dotnet_file_no_test_project_reaches_gets_no_stub() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "src/Core/Core.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\"></Project>");
        write(d, "src/Core/Grid.cs", "namespace Core;\npublic class Grid { public int Size() => 1; }\n");
        write(d, "src/Game/Game.csproj", "<Project Sdk=\"Godot.NET.Sdk/4.3.0\"></Project>");
        write(d, "src/Game/Sweeper.cs", "namespace Game;\npublic class Sweeper { public int Dig() => 1; }\n");
        write(
            d,
            "tests/Core.Tests/Core.Tests.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><ProjectReference Include=\"../../src/Core/Core.csproj\" /></ItemGroup></Project>",
        );
        let at = |file: &str| {
            json_of(&ScryerServer::new().locate(Parameters(LocateRequest { project: project_arg(&dir), file: file.into() })).unwrap())
        };
        let game = at("src/Game/Sweeper.cs");
        assert!(game.get("stubs").is_none_or(|s| s.is_null()), "{game}");
        assert!(game["untested"].as_str().unwrap().contains("no test project"), "{game}");
        assert_eq!(at("src/Core/Grid.cs")["stubs"], "tests/Core.Tests/GridTests.cs");
    }

    fn ingest_fixture_coverage(dir: &tempfile::TempDir) {
        write_coverage_report(dir);
        let lcov = std::fs::read_to_string(dir.path().join("coverage.lcov")).unwrap();
        scryer_extract::test_status::ingest_coverage_report(&ModelRef::ProjectLocal(dir.path().into()), &lcov).unwrap();
    }

    /// When coverage is current, lists a file's lines no claim runs, and a file no claim runs is untested.
    #[test]
    fn current_coverage_lists_the_lines_no_claim_runs() {
        let dir = project();
        ingest_fixture_coverage(&dir);
        let at = |file: &str| {
            json_of(
                &ScryerServer::new()
                    .locate(Parameters(LocateRequest { project: project_arg(&dir), file: file.into() }))
                    .unwrap(),
            )
        };
        let draft = at("crates/notes/src/draft.rs");
        assert_eq!(draft["coverage"], "1 of 2 lines run by no claim: 3", "{draft}");
        assert!(draft.get("untested").is_none());
        let store = at("crates/notes/src/store/mod.rs");
        assert!(store.get("coverage").is_none() && store.get("untested").is_none(), "fully run: {store}");
        assert!(at("crates/notes/src/sync.rs")["untested"].is_string(), "only an unmatched test ran it");
    }

    /// If a file changed since its coverage run, then says its coverage is outdated.
    #[test]
    fn a_changed_file_has_outdated_coverage() {
        let dir = project();
        ingest_fixture_coverage(&dir);
        let path = dir.path().join("crates/notes/src/draft.rs");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}\npub fn later() {{}}\n")).unwrap();
        let draft = json_of(
            &ScryerServer::new()
                .locate(Parameters(LocateRequest { project: project_arg(&dir), file: "crates/notes/src/draft.rs".into() }))
                .unwrap(),
        );
        assert!(draft["coverage"].as_str().unwrap().starts_with("outdated"), "{draft}");
    }

    /// When only tagged claims from elsewhere run a file's lines, names the concern gap and asks for the claim here.
    #[test]
    fn names_a_concern_gap() {
        let dir = project();
        ingest_fixture_coverage(&dir);
        let at = |file: &str| {
            json_of(
                &ScryerServer::new()
                    .locate(Parameters(LocateRequest { project: project_arg(&dir), file: file.into() }))
                    .unwrap(),
            )
        };
        let store = at("crates/notes/src/store/mod.rs");
        assert_eq!(
            store["concernGaps"],
            serde_json::json!([
                "[persistence] line 3: only draft's [persistence] claims run it; write the [persistence] claim here"
            ]),
            "{store}"
        );
        assert!(at("crates/notes/src/draft.rs").get("concernGaps").is_none(), "its own claim runs it");
    }

    /// When a claim's test carries decisions, locate lists them with the claim.
    #[test]
    fn locate_lists_a_claims_decisions() {
        let dir = project();
        write(
            dir.path(),
            "crates/notes/tests/roundtrip.rs",
            "/// Saves and reloads a draft unchanged\n///\n/// Byte for byte: a normalised draft reads as an edit.\n#[test]\nfn roundtrip() {}\n",
        );
        let server = ScryerServer::new();
        let it = json_of(
            &server
                .locate(Parameters(LocateRequest { project: project_arg(&dir), file: "crates/notes/tests/roundtrip.rs".into() }))
                .unwrap(),
        );
        assert_eq!(it["claims"][0]["decisions"], "Byte for byte: a normalised draft reads as an edit.", "{it}");
    }

    /// read_model reads the derived tree: the overview has the crate and its
    /// components, and the committed layer leaves the todo stub out.
    #[test]
    fn read_model_reads_the_derived_tree_by_layer() {
        let dir = project();
        let server = ScryerServer::new();
        let read = |node: Option<String>, layer: Layer| {
            json_of(&server.read_model(Parameters(ReadModelRequest { project: project_arg(&dir), node, layer })).unwrap())
        };
        let text = read(None, Layer::Plan).to_string();
        assert!(text.contains("\"draft\"") && text.contains("\"store\""), "{text}");
        let tree = derived::load(&ModelRef::ProjectLocal(dir.path().to_path_buf())).unwrap().tree;
        let draft = tree.planned.nodes.iter().find(|n| n.name == "draft").unwrap().id.clone();
        let count = |layer| read(Some(draft.clone()), layer)["node"]["claims"].as_array().unwrap().len();
        assert_eq!(count(Layer::Plan), 2);
        assert_eq!(count(Layer::Committed), 1);
    }

    /// search_model finds a node by its claims' words.
    #[test]
    fn search_model_finds_nodes_by_claim_text() {
        let dir = project();
        let out = json_of(
            &ScryerServer::new()
                .search_model(Parameters(SearchModelRequest {
                    project: project_arg(&dir),
                    query: "merges drafts".into(),
                    kind: Some("component".into()),
                    layer: Layer::Plan,
                }))
                .unwrap(),
        );
        assert_eq!(out["results"][0]["path"], "notes / notes / draft", "{out}");
    }

    /// When no node is named, read_model returns the tree down to components, each with its claim count in place of its claims.
    #[test]
    #[ignore]
    fn read_model_without_a_node_outlines_to_components() {
        todo!()
    }

    /// When a node is named, read_model returns its descendants, the links inside its subtree, and the links crossing its edge with the node at their far end.
    #[test]
    #[ignore]
    fn read_model_of_a_node_returns_its_subtree_and_crossing_links() {
        todo!()
    }

    /// When a query term is a near spelling of a word on a node, search_model finds the node, ranked below an exact match.
    #[test]
    #[ignore]
    fn search_model_finds_a_near_spelling_below_an_exact_match() {
        todo!()
    }

    /// If any query term matches nothing on a node, then search_model leaves the node out.
    #[test]
    #[ignore]
    fn search_model_requires_every_term_to_match() {
        todo!()
    }
}

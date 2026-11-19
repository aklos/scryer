//! Architecture decision records: one markdown file each under
//! `docs/decisions/`, read into the tree and placed on the node they are
//! about. A record says what went wrong or forced a choice, what was chosen,
//! and what it costs; its `applies` globs name the files it is about, and it
//! sits on the lowest node holding them all. [domain]
//!
//! A record is prose no test checks, so it goes out of date silently: its
//! `checked` field is the fingerprint of the code it covers when it was last
//! written or confirmed, and a record whose code has changed since reads as
//! outdated until someone confirms, amends or deletes it.
//!
//! ```markdown
//! ---
//! applies:
//!   - src/Game/play/Swimmer.cs
//! checked: 3f9a0c1d2b4e5f60
//! ---
//! # The swimmer is not solid to the water
//!
//! ## Context
//! ...
//! ## Decision
//! ...
//! ## Consequences
//! ...
//! ```

use crate::code_map::anchors::fnv1a64_continue;
use scryer_core::{Decision, ScryModel};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Where the records live, project-relative.
pub const DECISIONS_DIR: &str = "docs/decisions";

/// Whether a project file is a decision record.
pub fn is_decision_file(rel: &str) -> bool {
    rel.strip_prefix(DECISIONS_DIR)
        .and_then(|r| r.strip_prefix('/'))
        .is_some_and(|name| !name.contains('/') && name.ends_with(".md") && !name.eq_ignore_ascii_case("README.md"))
}

/// A record as written, before it is placed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecisionDoc {
    pub title: String,
    pub applies: Vec<String>,
    pub context: String,
    pub decision: String,
    pub consequences: String,
    /// The fingerprint of the code it covers when it was last written or
    /// confirmed (`code_print`); none on a record never checked against it.
    pub checked: Option<String>,
}

/// One file's fingerprint, line endings normalized so a CRLF/LF round-trip
/// never reads as a change.
pub fn file_print(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for line in text.lines() {
        h = fnv1a64_continue(h, line.strip_suffix('\r').unwrap_or(line).as_bytes());
        h = fnv1a64_continue(h, b"\n");
    }
    format!("{h:016x}")
}

/// The fingerprint of the code `applies` covers, over `file_prints`
/// (product file → `file_print`): none when it covers no file.
pub fn code_print(applies: &[String], file_prints: &BTreeMap<String, String>) -> Option<String> {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut any = false;
    for (file, print) in file_prints.iter().filter(|(f, _)| applies.iter().any(|g| covers(g, f))) {
        any = true;
        h = fnv1a64_continue(h, file.as_bytes());
        h = fnv1a64_continue(h, print.as_bytes());
    }
    any.then(|| format!("{h:016x}"))
}

/// Reads a record. A file that isn't in the template still reads: its first
/// `# ` heading (else the file name) is the title, and text outside the
/// three sections is the decision.
pub fn parse(stem: &str, text: &str) -> DecisionDoc {
    let mut doc = DecisionDoc::default();
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        let mut in_applies = false;
        for l in lines.by_ref() {
            let t = l.trim();
            if t == "---" {
                break;
            }
            if let Some(rest) = t.strip_prefix("applies:") {
                let rest = rest.trim();
                in_applies = rest.is_empty();
                if let Some(inline) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                    doc.applies.extend(inline.split(',').map(unquote).filter(|g| !g.is_empty()));
                } else if !rest.is_empty() {
                    doc.applies.push(unquote(rest));
                }
            } else if let Some(rest) = t.strip_prefix("checked:") {
                in_applies = false;
                doc.checked = Some(unquote(rest)).filter(|c| !c.is_empty());
            } else if let (true, Some(item)) = (in_applies, t.strip_prefix("- ")) {
                doc.applies.push(unquote(item));
            } else if !t.is_empty() {
                in_applies = false;
            }
        }
    }
    let mut section: Option<&str> = None;
    let mut parts: HashMap<&str, Vec<&str>> = HashMap::new();
    for l in lines {
        if let Some(h) = l.strip_prefix("# ") {
            if doc.title.is_empty() {
                doc.title = h.trim().to_string();
                continue;
            }
        }
        if let Some(h) = l.strip_prefix("## ") {
            let key = h.trim().to_ascii_lowercase();
            if let Some(k) = ["context", "decision", "consequences"].into_iter().find(|k| key == *k) {
                section = Some(k);
                continue;
            }
        }
        parts.entry(section.unwrap_or("decision")).or_default().push(l);
    }
    let body = |k: &str| parts.get(k).map(|ls| ls.join("\n").trim().to_string()).unwrap_or_default();
    doc.context = body("context");
    doc.decision = body("decision");
    doc.consequences = body("consequences");
    if doc.title.is_empty() {
        doc.title = title_from_stem(stem);
    }
    doc
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string()
}

/// `0007-swimmer-not-solid` → `Swimmer not solid`.
fn title_from_stem(stem: &str) -> String {
    let words = stem.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-').replace(['-', '_'], " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_else(|| stem.to_string())
}

/// Writes a record in the template, so a parse reads back what was rendered.
pub fn render(doc: &DecisionDoc) -> String {
    let mut out = String::from("---\napplies:\n");
    for g in &doc.applies {
        out.push_str(&format!("  - {g}\n"));
    }
    if let Some(c) = &doc.checked {
        out.push_str(&format!("checked: {c}\n"));
    }
    out.push_str(&format!("---\n\n# {}\n", doc.title.trim()));
    for (heading, text) in [("Context", &doc.context), ("Decision", &doc.decision), ("Consequences", &doc.consequences)] {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n## {heading}\n\n{}\n", text.trim()));
        }
    }
    out
}

/// Whether `glob` covers `file`: a glob match, or the file inside a
/// directory the glob names.
pub fn covers(glob: &str, file: &str) -> bool {
    let dir = glob.trim_end_matches("/**").trim_end_matches('/');
    file.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
        || glob::Pattern::new(glob).is_ok_and(|p| p.matches_with(file, glob::MatchOptions { require_literal_separator: true, ..Default::default() }))
}

/// Places each record (`file` → text) on the lowest node holding every
/// product file its `applies` covers, through `file_nodes` (product file →
/// innermost node) and the model's parent links. A record covering no
/// product file sits on the system. One whose `checked` print differs from
/// its code's now, over `file_prints`, is outdated.
pub fn place(
    records: &BTreeMap<String, String>,
    file_nodes: &BTreeMap<String, String>,
    file_prints: &BTreeMap<String, String>,
    model: &ScryModel,
) -> Vec<Decision> {
    let parent: HashMap<&str, &str> =
        model.nodes.iter().filter_map(|n| Some((n.id.as_str(), n.parent_id.as_deref()?))).collect();
    let system = model.nodes.iter().find(|n| n.parent_id.is_none() && n.kind == scryer_core::Kind::System);
    let chain = |id: &str| -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut at = id;
        while let Some(p) = parent.get(at) {
            out.push(p.to_string());
            at = p;
        }
        out.reverse();
        out
    };
    records
        .iter()
        .map(|(file, text)| {
            let stem = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".md").to_string();
            let doc = parse(&stem, text);
            let mut nodes: BTreeSet<&str> = BTreeSet::new();
            let mut unmatched = Vec::new();
            for g in &doc.applies {
                let hit: Vec<&str> =
                    file_nodes.iter().filter(|(f, _)| covers(g, f)).map(|(_, n)| n.as_str()).collect();
                if hit.is_empty() {
                    unmatched.push(g.clone());
                }
                nodes.extend(hit);
            }
            // The lowest common ancestor: the longest prefix every chain shares.
            let chains: Vec<Vec<String>> = nodes.iter().map(|n| chain(n)).collect();
            let home = chains
                .first()
                .map(|first| {
                    let shared = (0..first.len()).take_while(|&i| chains.iter().all(|c| c.get(i) == first.get(i))).count();
                    first[..shared].last().cloned()
                })
                .flatten()
                .or_else(|| system.map(|s| s.id.clone()))
                .unwrap_or_default();
            let outdated = code_print(&doc.applies, file_prints).is_some_and(|now| doc.checked.as_ref() != Some(&now));
            Decision {
                id: stem,
                file: file.clone(),
                title: doc.title,
                applies: doc.applies,
                context: doc.context,
                decision: doc.decision,
                consequences: doc.consequences,
                node_id: home,
                covers: nodes.iter().map(|n| n.to_string()).collect(),
                unmatched,
                outdated,
            }
        })
        .collect()
}

/// The id a new record titled `title` takes beside `existing` ids: the next
/// number, four digits, then the title's words.
pub fn next_id(title: &str, existing: &[String]) -> String {
    let n = existing.iter().filter_map(|id| id.split('-').next()?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .take(8)
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() { format!("{n:04}") } else { format!("{n:04}-{slug}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scryer_core::{Kind, Node};

    fn node(id: &str, kind: Kind, parent: Option<&str>) -> Node {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "kind": kind, "parentId": parent,
        }))
        .unwrap()
    }

    /// Reads a record's title, applies globs and its three sections, and renders one that reads back the same.
    #[test]
    fn reads_a_record_and_writes_one_that_reads_back_the_same() {
        let text = "---\napplies:\n  - src/play/Swimmer.cs\n  - \"src/kit/**\"\n---\n\n# Not solid to the water\n\n## Context\n\nSolid bodies left holes.\n\n## Decision\n\nTrade momentum instead.\n\n## Consequences\n\nBuoyancy is faked.\n";
        let mut doc = parse("0007-not-solid", text);
        assert_eq!(doc.title, "Not solid to the water");
        assert_eq!(doc.applies, vec!["src/play/Swimmer.cs", "src/kit/**"]);
        assert_eq!((doc.context.as_str(), doc.decision.as_str(), doc.consequences.as_str()), ("Solid bodies left holes.", "Trade momentum instead.", "Buoyancy is faked."));
        assert_eq!(parse("0007-not-solid", &render(&doc)), doc);
        doc.checked = Some("3f9a0c1d2b4e5f60".into());
        assert_eq!(parse("0007-not-solid", &render(&doc)), doc, "the code print it was checked against reads back");
        let loose = parse("0003-one-store", "---\napplies: [a.rs, b.rs]\n---\nJust one store.\n");
        assert_eq!((loose.title.as_str(), loose.applies.len(), loose.decision.as_str()), ("One store", 2, "Just one store."));
    }

    /// Places a record on the lowest node holding every file it applies to, on the system when it covers none, and names the globs that match nothing.
    #[test]
    fn places_a_record_on_the_lowest_node_holding_its_files() {
        let mut model = ScryModel::new();
        model.nodes = vec![
            node("sys", Kind::System, None),
            node("game", Kind::Container, Some("sys")),
            node("play", Kind::Component, Some("game")),
            node("swim", Kind::Component, Some("play")),
            node("fish", Kind::Component, Some("play")),
        ];
        let files: BTreeMap<String, String> = [("src/play/Swimmer.cs", "swim"), ("src/play/Fish.cs", "fish")]
            .map(|(f, n)| (f.to_string(), n.to_string()))
            .into();
        let rec = |applies: &str| format!("---\napplies: [{applies}]\n---\n# T\n");
        let records: BTreeMap<String, String> = [
            ("docs/decisions/0001-one.md", rec("src/play/Swimmer.cs")),
            ("docs/decisions/0002-both.md", rec("src/play/Swimmer.cs, src/play/Fish.cs")),
            ("docs/decisions/0003-dir.md", rec("src/play")),
            ("docs/decisions/0004-gone.md", rec("src/old/**")),
        ]
        .map(|(f, t)| (f.to_string(), t))
        .into();
        let placed = place(&records, &files, &BTreeMap::new(), &model);
        let home: Vec<&str> = placed.iter().map(|d| d.node_id.as_str()).collect();
        assert_eq!(home, vec!["swim", "play", "play", "sys"]);
        assert_eq!(placed[3].unmatched, vec!["src/old/**"]);
        assert_eq!(placed[0].id, "0001-one");
        assert_eq!(placed[1].covers, vec!["fish", "swim"], "the nodes below its home that inherit it");
    }

    /// When the code a record covers changes after it was checked, it is outdated; a record never checked against its code is outdated too, and one covering no code never is.
    #[test]
    fn marks_a_record_outdated_once_its_code_changes() {
        let mut model = ScryModel::new();
        model.nodes = vec![node("sys", Kind::System, None), node("sweep", Kind::Component, Some("sys"))];
        let files: BTreeMap<String, String> = [("src/Sweeper.cs".to_string(), "sweep".to_string())].into();
        let prints = |text: &str| -> BTreeMap<String, String> { [("src/Sweeper.cs".to_string(), file_print(text))].into() };
        let applies = vec!["src/Sweeper.cs".to_string()];
        let then = code_print(&applies, &prints("mine.lit = true;\n")).unwrap();
        let rec = |checked: &str| format!("---\napplies: [src/Sweeper.cs]\n{checked}---\n# A dug mine comes loose lit\n");
        let records: BTreeMap<String, String> = [
            ("docs/decisions/0001-checked.md".to_string(), rec(&format!("checked: {then}\n"))),
            ("docs/decisions/0002-never.md".to_string(), rec("")),
            ("docs/decisions/0003-wide.md".to_string(), "# Project-wide\n".to_string()),
        ]
        .into();
        let outdated = |p: &BTreeMap<String, String>| place(&records, &files, p, &model).iter().map(|d| d.outdated).collect::<Vec<_>>();
        assert_eq!(outdated(&prints("mine.lit = true;\r\n")), vec![false, true, false], "unchanged code, CRLF or not");
        assert_eq!(outdated(&prints("mine.lit = false;\n")), vec![true, true, false]);
    }

    /// Numbers a new record after the highest existing one and names it by its title.
    #[test]
    fn numbers_a_new_record_after_the_highest() {
        assert_eq!(next_id("Swimmer is not solid!", &["0002-a".into(), "0010-b".into()]), "0011-swimmer-is-not-solid");
        assert_eq!(next_id("x", &[]), "0001-x");
        assert!(is_decision_file("docs/decisions/0001-x.md") && !is_decision_file("docs/decisions/README.md") && !is_decision_file("docs/x.md"));
    }
}

//! The command-line side of scryer-mcp: the status line, the CI gate, the
//! claim lint, the derived-data export, agent-integration setup, and the
//! one-shot migration of an authored model into the code.
//!
//! Everything but `migrate` reads the C4 tree derived from the code and each
//! claim's derived status. The project is found by walking up from the cwd (or
//! an explicit path argument) to the first directory holding `.scryer/`; the
//! first hit ends the walk, so a nested project never reports its parent's.
//! `status` and `statusline` exit 0 on every legal invocation, so they are
//! safe to call from prompts; `check` and `lint` are gates and exit non-zero
//! on findings.

use scryer_core::derived_tree::{ClaimState, DerivedCounts, DerivedStatus, DerivedTree};
use scryer_core::ModelRef;
use std::path::{Path, PathBuf};

pub(crate) fn run_status(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut json = false;
    let mut start: Option<PathBuf> = None;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            _ if !a.starts_with('-') && start.is_none() => start = Some(PathBuf::from(a)),
            other => {
                eprintln!("unknown argument '{other}'\nusage: scryer-mcp status [--json] [path]");
                std::process::exit(2);
            }
        }
    }
    let start = match start {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    let status = find_project(&start).and_then(|p| derived_status(&p).ok());
    match status {
        Some((_, s)) if json => println!("{}", status_json(&s.totals)),
        Some((_, s)) => println!("{}", status_line(&s.totals)),
        None if json => println!("{}", serde_json::json!({ "project": false })),
        None => println!("scryer: no project (searched up from {})", start.display()),
    }
    Ok(())
}

/// `scryer-mcp statusline` — the Claude Code statusline command. Claude Code
/// invokes it on conversation updates with a session JSON blob on stdin and
/// shows the first stdout line under the prompt. Prints NOTHING when no
/// project is found (a blank segment, not an error), and always exits 0. Also
/// callable from a user's own statusline script — stdin is only read when it
/// is piped, and an empty/foreign payload falls back to the process cwd.
pub(crate) fn run_statusline() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{IsTerminal, Read};
    let mut input = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    let start = match statusline_start_dir(&input).or_else(|| std::env::current_dir().ok()) {
        Some(d) => d,
        None => return Ok(()),
    };
    let Some(project) = find_project(&start) else { return Ok(()) };
    if let Ok((tree, status)) = derived_status(&project) {
        let r = ModelRef::ProjectLocal(project);
        let landing = statusline_session(&input).map(|id| {
            let entries = scryer_core::session::read_session(&r, &id);
            scryer_core::derived_tree::landing(&[(id, entries)], &tree, &status, 0)
        });
        println!("{}", session_line(landing.as_ref().and_then(|l| l.sessions.first())));
    }
    Ok(())
}

/// The harness's session id, from Claude Code's statusline payload.
pub(crate) fn statusline_session(input: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(input).ok()?;
    v["session_id"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Where to start the project walk, from Claude Code's statusline payload:
/// the workspace's project dir first (stable across `cd`), then its current
/// dir, then the event cwd. None when stdin wasn't that payload.
pub(crate) fn statusline_start_dir(input: &str) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(input).ok()?;
    ["/workspace/project_dir", "/workspace/current_dir", "/cwd"]
        .iter()
        .find_map(|p| v.pointer(p).and_then(|d| d.as_str()))
        .map(PathBuf::from)
}

/// Walk up from `start` to the first directory containing `.scryer/`. The
/// first hit ends the walk — an empty `.scryer` is not a reason to keep
/// climbing into a parent project (same rule as the hook client's discovery).
/// The home directory's `~/.scryer/` is global settings, never a project.
pub(crate) fn find_project(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start.to_path_buf());
    while let Some(d) = dir {
        if scryer_core::resolve_project(&d).is_some() {
            return Some(d);
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    None
}

/// The project a command run in `cwd` works on: the nearest directory holding
/// `.scryer/` at or above it, else `cwd` itself — a project scryer has not
/// written into yet.
pub(crate) fn working_project(cwd: PathBuf) -> PathBuf {
    find_project(&cwd).unwrap_or(cwd)
}

fn derived_status(project: &Path) -> Result<(DerivedTree, DerivedStatus), String> {
    scryer_extract::test_status::derived_status(&ModelRef::ProjectLocal(project.to_path_buf()))
}

/// The project a gate runs on — the nearest `.scryer/` above the path
/// argument (or the cwd), else that directory itself, since a repo can be
/// checked before scryer ever wrote there — and the flags given.
fn gate_project(args: &[String], usage: &str) -> Result<(PathBuf, Vec<String>), Box<dyn std::error::Error>> {
    let mut flags = Vec::new();
    let mut start: Option<PathBuf> = None;
    for a in args {
        if a.starts_with('-') {
            flags.push(a.clone());
        } else if start.is_none() {
            start = Some(PathBuf::from(a));
        } else {
            eprintln!("unexpected argument '{a}'\nusage: {usage}");
            std::process::exit(2);
        }
    }
    let start = match start {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    Ok((find_project(&start).unwrap_or(start), flags))
}

/// `scryer-mcp migrate [path]`: move an authored model into the code once —
/// claims into test descriptions, statements into module docs, untested
/// claims into todo stubs, container names and styles into structure.toml.
/// Prints each write; a second run prints nothing to do.
pub(crate) fn run_migrate(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (project, _) = gate_project(args, "scryer-mcp migrate [path]")?;
    let report = match scryer_extract::claim_files::migrate(&project) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("migrate: {e}");
            std::process::exit(2);
        }
    };
    let section = |title: &str, rows: &[String]| {
        if !rows.is_empty() {
            println!("{title} ({}):", rows.len());
            for r in rows {
                println!("  {r}");
            }
        }
    };
    section("test descriptions", &report.described);
    section("module docs", &report.documented);
    section("todo stubs", &report.stubbed);
    section("structure.toml", &report.structure);
    section("left as they are", &report.skipped);
    if !report.wrote_anything() {
        println!("nothing to migrate: the code already says it all");
    }
    if let Some(list) = &report.checklist {
        println!("review: {list} lists each write to confirm and each claim left; an agent session can work through it");
    }
    Ok(())
}

/// One test description that breaks the claim grammar.
pub(crate) struct LintFinding {
    pub at: String,
    pub code: &'static str,
    pub message: &'static str,
    pub description: String,
}

/// Every claim in the tree whose description breaks the EARS grammar.
pub(crate) fn lint_tree(tree: &DerivedTree) -> Vec<LintFinding> {
    let mut out = Vec::new();
    for c in &tree.claims {
        for issue in scryer_core::ears::lint(&c.description) {
            out.push(LintFinding {
                at: format!("{}:{}", c.file, c.line),
                code: issue.code,
                message: issue.message,
                description: c.description.clone(),
            });
        }
    }
    out
}

fn lint_line(f: &LintFinding) -> String {
    format!("{}: {}: {} — \"{}\"", f.at, f.code, f.message, f.description)
}

/// `scryer-mcp lint [path]` — lint every behaviour test's description as an
/// EARS claim. Exit 0 clean, 1 findings, 2 when the tree cannot be derived.
pub(crate) fn run_lint(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "scryer-mcp lint [path]";
    let (project, flags) = gate_project(args, USAGE)?;
    if let Some(f) = flags.first() {
        eprintln!("unknown argument '{f}'\nusage: {USAGE}");
        std::process::exit(2);
    }
    let tree = match scryer_extract::derived_tree::derived_tree(&project) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("scryer lint: {e}");
            std::process::exit(2);
        }
    };
    let findings = lint_tree(&tree);
    if findings.is_empty() {
        println!("scryer lint: {} claim(s), clean", tree.claims.len());
        return Ok(());
    }
    for f in &findings {
        println!("{}", lint_line(f));
    }
    println!("scryer lint: {} finding(s) in {} claim(s)", findings.len(), tree.claims.len());
    std::process::exit(1);
}

/// What `check` gates on beyond what always fails it.
#[derive(Default)]
pub(crate) struct Gates {
    pub stale: bool,
    pub mutants: bool,
}

/// `scryer-mcp export [--project dir]` — refresh the derivation and print it
/// as one JSON document in the shapes the app's commands return: `tree`
/// (the derived tree), `status` (each claim's derived status, rolled up),
/// `structure` (structure.toml with its defaults), `sessions` (each session
/// log, newest first) and `layout` (the diagram placements the tree's nodes
/// carry, by node id). Exit 2 when there is no project or it cannot be
/// derived.
pub(crate) fn run_export(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "scryer-mcp export [--project dir]";
    let mut start: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.len()) {
            ("--project", n) if n > 0 && start.is_none() => start = it.next().map(PathBuf::from),
            (other, _) => {
                eprintln!("unknown argument '{other}'\nusage: {USAGE}");
                std::process::exit(2);
            }
        }
    }
    let start = match start {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    let Some(project) = find_project(&start) else {
        eprintln!("scryer export: no project (no .scryer/ at or above {})", start.display());
        std::process::exit(2);
    };
    match export(&project) {
        Ok(doc) => println!("{doc}"),
        Err(e) => {
            eprintln!("scryer export: {e}");
            std::process::exit(2);
        }
    }
    Ok(())
}

pub(crate) fn export(project: &Path) -> Result<serde_json::Value, String> {
    let (tree, status) = derived_status(project)?;
    let s = scryer_extract::derived_tree::read_structure(project)?;
    let structure = serde_json::json!({
        "system": { "name": s.system.name, "persons": s.system.persons, "externals": s.system.externals },
        "levels": { "e2e": s.levels.e2e, "integration": s.levels.integration },
        "containers": s.containers.iter().map(|(key, c)| {
            (key.clone(), serde_json::json!({ "name": c.name, "style": c.style, "layers": c.layers }))
        }).collect::<serde_json::Map<_, _>>(),
    });
    let r = ModelRef::ProjectLocal(project.to_path_buf());
    let sessions: Vec<serde_json::Value> = scryer_core::derived_tree::sessions_since(&r, 0)
        .into_iter()
        .map(|(id, entries)| serde_json::json!({ "id": id, "entries": entries }))
        .collect();
    let layout: serde_json::Map<_, _> = tree
        .planned
        .nodes
        .iter()
        .filter_map(|n| n.position.as_ref().map(|p| (n.id.clone(), serde_json::json!({ "x": p.x, "y": p.y }))))
        .collect();
    Ok(serde_json::json!({
        "tree": tree,
        "status": status,
        "structure": structure,
        "sessions": sessions,
        "layout": layout,
    }))
}

/// `scryer-mcp template export <node> [--project dir]` prints the template
/// of the subtree at `<node>` (a node id, a container's directory, or a
/// node's name) as JSON; `scryer-mcp template import <file> [--project dir]`
/// scaffolds one into the project, or into the directory when it is none
/// yet, and prints what it wrote; `--as <dir>` lands a one-container
/// template in another directory. Exit 2 when either cannot be done.
pub(crate) fn run_template(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "scryer-mcp template export <node> [--project dir]\n       scryer-mcp template import <file> [--as dir] [--project dir]";
    let fail = |msg: String| -> ! {
        eprintln!("{msg}");
        std::process::exit(2);
    };
    let (verb, rest) = args.split_first().unwrap_or_else(|| fail(format!("usage: {USAGE}")));
    let mut start: Option<PathBuf> = None;
    let mut target: Option<&String> = None;
    let mut at: Option<&String> = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.len()) {
            ("--project", n) if n > 0 && start.is_none() => start = it.next().map(PathBuf::from),
            ("--as", n) if n > 0 && at.is_none() && verb == "import" => at = it.next(),
            (other, _) if !other.starts_with("--") && target.is_none() => target = Some(a),
            (other, _) => fail(format!("unknown argument '{other}'\nusage: {USAGE}")),
        }
    }
    let target = target.unwrap_or_else(|| fail(format!("usage: {USAGE}")));
    let start = match start {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    match verb.as_str() {
        "export" => {
            let project = find_project(&start)
                .unwrap_or_else(|| fail(format!("scryer template: no project (no .scryer/ at or above {})", start.display())));
            match export_template(&project, target) {
                Ok(t) => println!("{}", serde_json::to_string_pretty(&t)?),
                Err(e) => fail(format!("scryer template: {e}")),
            }
        }
        "import" => {
            let text = std::fs::read_to_string(target).unwrap_or_else(|e| fail(format!("scryer template: {target}: {e}")));
            let template: scryer_extract::template::Template =
                serde_json::from_str(&text).unwrap_or_else(|e| fail(format!("scryer template: {target}: {e}")));
            let template = match at {
                Some(dir) => template.moved(dir).unwrap_or_else(|e| fail(format!("scryer template: {e}"))),
                None => template,
            };
            let project = find_project(&start).unwrap_or(start);
            match scryer_extract::claim_writing::scaffold(&project, &template) {
                Ok(out) => println!("{}", serde_json::to_string_pretty(&out)?),
                Err(e) => fail(format!("scryer template: {e}")),
            }
        }
        other => fail(format!("unknown template command '{other}'\nusage: {USAGE}")),
    }
    Ok(())
}

pub(crate) fn export_template(project: &Path, node: &str) -> Result<scryer_extract::template::Template, String> {
    let tree = scryer_extract::derived_tree::derived_tree(project)?;
    let structure = scryer_extract::derived_tree::read_structure(project)?;
    scryer_extract::template::template_of(&tree, &structure, node)
}

/// `scryer-mcp check [--fail-on-outdated] [--fail-on-mutants] [path]` — the CI
/// gate. Exit 0 clean, 1 findings, 2 when the tree cannot be derived. Failing
/// claims, style violations and lint errors always fail it; outdated claims and
/// surviving mutants fail it when asked, and are reported as notes otherwise.
pub(crate) fn run_check(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "scryer-mcp check [--fail-on-outdated] [--fail-on-mutants] [path]";
    let (project, flags) = gate_project(args, USAGE)?;
    let mut gates = Gates::default();
    for f in &flags {
        match f.as_str() {
            // `--fail-on-stale` is the flag's name from before "outdated".
            "--fail-on-outdated" | "--fail-on-stale" => gates.stale = true,
            "--fail-on-mutants" => gates.mutants = true,
            other => {
                eprintln!("unknown argument '{other}'\nusage: {USAGE}");
                std::process::exit(2);
            }
        }
    }
    let (tree, status) = match derived_status(&project) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("scryer check: {e}");
            std::process::exit(2);
        }
    };
    let report = check_report(&tree, &status, &gates);
    if report.failures.is_empty() {
        println!("scryer check: clean ({})", project.display());
    } else {
        println!("scryer check: {} finding(s)", report.failures.len());
        for f in &report.failures {
            println!("- {f}");
        }
    }
    for n in &report.notes {
        println!("note: {n}");
    }
    if !report.failures.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

pub(crate) struct CheckReport {
    /// Findings that fail the gate.
    pub failures: Vec<String>,
    /// Non-gating observations, named so a pass never hides what it skipped.
    pub notes: Vec<String>,
}

/// The longest description a card shows whole, as the app caps an edit.
const DESCRIPTION_MAX: usize = 200;

pub(crate) fn check_report(tree: &DerivedTree, status: &DerivedStatus, gates: &Gates) -> CheckReport {
    use scryer_core::derived_tree::ProbeMark;
    let mut failures = Vec::new();
    let mut notes = Vec::new();
    let at = |id: &str| {
        tree.claims
            .iter()
            .find(|c| c.id == id)
            .map(|c| format!("{}:{} \"{}\"", c.file, c.line, c.description))
            .unwrap_or_else(|| id.to_string())
    };
    let in_state = |state: ClaimState| status.claims.iter().filter(move |c| c.state == state);

    for c in in_state(ClaimState::Failing) {
        failures.push(format!("failing: {}", at(&c.resp_id)));
    }
    // Outdated and unproven claims both lack a verdict on the code as it is;
    // one gate covers both.
    for (state, word, fix) in [
        (ClaimState::Stale, "outdated", "re-run it"),
        (ClaimState::Unproven, "unproven", "run it"),
    ] {
        let found: Vec<String> = in_state(state).map(|c| at(&c.resp_id)).collect();
        if gates.stale {
            failures.extend(found.iter().map(|s| format!("{word}: {s} — {fix} and ingest the report")));
        } else if !found.is_empty() {
            notes.push(format!("{} {word} claim(s) (not gating — pass --fail-on-outdated)", found.len()));
        }
    }
    // A surviving mutant marks the code a mutation run broke (per node), or
    // the test a probe or Stryker named (per claim).
    let survivors: Vec<String> = status
        .nodes
        .iter()
        .filter(|(_, n)| n.probe == Some(ProbeMark::Crosshair))
        .map(|(id, _)| crate::helpers::breadcrumb(&tree.planned, id))
        .chain(status.claims.iter().filter(|c| c.probe == Some(ProbeMark::Crosshair)).map(|c| at(&c.resp_id)))
        .collect();
    if gates.mutants {
        failures.extend(survivors.iter().map(|s| format!("surviving mutant: {s}")));
    } else if !survivors.is_empty() {
        notes.push(format!(
            "{} place(s) with a surviving mutant or break (not gating — pass --fail-on-mutants)",
            survivors.len()
        ));
    }
    // A container with no style chosen breaks nothing: a decision still to
    // make, named in the notes. Only code breaking a declared style fails.
    let mut unstyled = Vec::new();
    for v in &tree.style_violations {
        if v.kind == "unstyled" {
            unstyled.push(crate::helpers::breadcrumb(&tree.planned, &v.node_id));
        } else {
            failures.push(format!("structural: {} ({})", v.detail, v.file));
        }
    }
    if !unstyled.is_empty() {
        notes.push(format!(
            "no style chosen yet for {} (not gating — declare one in structure.toml once the code has a shape)",
            unstyled.join(", ")
        ));
    }
    failures.extend(lint_tree(tree).iter().map(|f| format!("lint: {}", lint_line(f))));
    // A description is the line a card shows; what runs longer stays in the
    // doc below it, read in the code.
    let long: Vec<String> = tree
        .planned
        .nodes
        .iter()
        .filter(|n| n.kind != scryer_core::Kind::Symbol)
        .filter(|n| n.description.as_deref().is_some_and(|d| d.chars().count() > DESCRIPTION_MAX))
        .map(|n| crate::helpers::breadcrumb(&tree.planned, &n.id))
        .collect();
    if !long.is_empty() {
        notes.push(format!(
            "{} description(s) over {DESCRIPTION_MAX} characters (not gating — keep the first paragraph to one card line; detail goes in the doc below it): {}",
            long.len(),
            long.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    let planned = in_state(ClaimState::Planned).count();
    if planned > 0 {
        notes.push(format!("{planned} todo test(s) — work to do or a test body to write, not a failure"));
    }
    if status.claims.is_empty() {
        notes.push("no claims: no behaviour test carries a description yet".into());
    }
    CheckReport { failures, notes }
}

/// `scryer-mcp setup [on|off]`: switch agent integration for the project on
/// or off, or with no argument print what is installed. The project is the
/// nearest directory holding `.scryer/` above the cwd, else the cwd itself.
/// `on` registers this very binary.
pub(crate) fn run_setup(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use scryer_core::agent_setup;
    let project = working_project(std::env::current_dir()?);
    let detected = agent_setup::detect_tools();
    let status = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => agent_setup::setup_status(&project, &detected),
        ["on"] => {
            let binary = std::env::current_exe()?.canonicalize()?.to_string_lossy().to_string();
            agent_setup::setup_on(&project, &detected, &binary)?
        }
        ["off"] => agent_setup::setup_off(&project, &detected)?,
        _ => {
            eprintln!("usage: scryer-mcp setup [on|off]");
            std::process::exit(2);
        }
    };
    print!("{}", agent_setup::render_setup_status(&status));
    Ok(())
}

/// The ambient one-liner: claims by status, then surviving mutants when there
/// are any. "scryer: 120 proven · 3 outdated · 0 failing · 2 todo", with
/// "· 4 unproven" after proven when tests that never ran are there.
pub(crate) fn status_line(t: &DerivedCounts) -> String {
    let unproven = if t.unproven > 0 { format!(" · {} unproven", t.unproven) } else { String::new() };
    let mut line = format!(
        "scryer: {} proven{unproven} · {} outdated · {} failing · {} todo",
        t.proven, t.stale, t.failing, t.planned
    );
    if t.surviving_mutants > 0 {
        line.push_str(&format!(
            " · {} surviving mutant{}",
            t.surviving_mutants,
            if t.surviving_mutants == 1 { "" } else { "s" }
        ));
    }
    line
}

/// The statusline for one agent session: what it changed, by status — the
/// claims it newly proved, the ones failing in its runs or that it broke,
/// and the todo tests it wrote that still don't pass. Stale is left out:
/// what a session edits reads stale until its tests run again, which is the
/// work under way, not news. Todo tests already there are not its own.
/// "scryer: 4 proven · 0 failing · 2 todo".
pub(crate) fn session_line(s: Option<&scryer_core::derived_tree::LandingSession>) -> String {
    let Some(s) = s else { return "scryer: nothing yet this session".to_string() };
    let failing = s.newly_stale_or_failing.iter().filter(|c| c.state == ClaimState::Failing).count();
    let mut line = format!(
        "scryer: {} proven · {} failing · {} todo",
        s.newly_proven.len(),
        failing,
        s.newly_planned.len()
    );
    if s.surviving_mutants > 0 {
        line.push_str(&format!(
            " · {} surviving mutant{}",
            s.surviving_mutants,
            if s.surviving_mutants == 1 { "" } else { "s" }
        ));
    }
    line
}

fn status_json(t: &DerivedCounts) -> String {
    let mut v = serde_json::to_value(t).unwrap_or_default();
    v["statusLine"] = serde_json::json!(status_line(t));
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fixture::{project, write};

    /// The walk stops at the FIRST `.scryer` — a nested project must never
    /// report its parent's — and finds it from a deep subdirectory.
    #[test]
    fn find_project_stops_at_the_nearest_scryer_dir() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path();
        let inner = outer.join("apps/web");
        std::fs::create_dir_all(outer.join(".scryer")).unwrap();
        std::fs::create_dir_all(inner.join(".scryer")).unwrap();
        std::fs::create_dir_all(inner.join("src/deep")).unwrap();

        assert_eq!(find_project(&inner.join("src/deep")).unwrap(), inner);
        assert_eq!(find_project(&outer.join("docs")).as_deref(), Some(outer));
    }

    #[test]
    fn statusline_start_dir_prefers_project_dir() {
        let full = serde_json::json!({
            "cwd": "/c",
            "workspace": { "current_dir": "/b", "project_dir": "/a" },
        })
        .to_string();
        assert_eq!(statusline_start_dir(&full), Some(PathBuf::from("/a")));
        let cwd_only = serde_json::json!({ "cwd": "/c" }).to_string();
        assert_eq!(statusline_start_dir(&cwd_only), Some(PathBuf::from("/c")));
        assert_eq!(statusline_start_dir(""), None);
        assert_eq!(statusline_start_dir("not json"), None);
    }

    /// When the status line is printed, counts claims by status, and names surviving mutants only if there are some.
    #[test]
    fn the_status_line_counts_claims_by_status() {
        let mut t = DerivedCounts { proven: 3, stale: 2, failing: 1, planned: 4, ..Default::default() };
        assert_eq!(status_line(&t), "scryer: 3 proven · 2 outdated · 1 failing · 4 todo");
        t.surviving_mutants = 2;
        assert!(status_line(&t).ends_with(" · 2 surviving mutants"));
        let dir = project();
        let (_, s) = derived_status(dir.path()).unwrap();
        assert_eq!(status_line(&s.totals), "scryer: 0 proven · 3 unproven · 0 outdated · 0 failing · 1 todo");
    }

    /// When the statusline is given a session, counts only what that session changed: a todo test already in the code its edits reach is not its own, and stale claims are left out.
    #[test]
    fn the_statusline_counts_only_this_sessions_claims() {
        let dir = project();
        let r = ModelRef::ProjectLocal(dir.path().to_path_buf());
        scryer_core::session::record_touch(&r, "s1", "crates/notes/src/draft.rs").unwrap();
        let (tree, status) = derived_status(dir.path()).unwrap();
        let line = |id: &str| {
            let entries = scryer_core::session::read_session(&r, id);
            let l = scryer_core::derived_tree::landing(&[(id.to_string(), entries)], &tree, &status, 0);
            session_line(l.sessions.first())
        };
        assert_eq!(line("s1"), "scryer: 0 proven · 0 failing · 0 todo");
        assert_eq!(line("s2"), "scryer: nothing yet this session");
        let payload = serde_json::json!({ "session_id": "s1", "cwd": "/c" }).to_string();
        assert_eq!(statusline_session(&payload).as_deref(), Some("s1"));
        assert_eq!(statusline_session("not json"), None);
    }

    /// With no report ingested, claims are unproven: a note by default, a
    /// failure under --fail-on-outdated. A todo test is never a failure, and
    /// neither is a container with no style chosen: both are notes.
    #[test]
    fn check_gates_stale_claims_only_when_asked() {
        let dir = project();
        let (tree, status) = derived_status(dir.path()).unwrap();
        let lenient = check_report(&tree, &status, &Gates::default());
        let structural = |r: &CheckReport| r.failures.iter().filter(|f| f.starts_with("structural: ")).count();
        assert_eq!(structural(&lenient), 0, "the unstyled crate is no failure: {:?}", lenient.failures);
        assert!(lenient.failures.is_empty(), "{:?}", lenient.failures);
        assert!(lenient.notes.iter().any(|n| n.starts_with("no style chosen yet")), "{:?}", lenient.notes);
        assert!(lenient.notes.iter().any(|n| n.contains("3 unproven")), "{:?}", lenient.notes);
        assert!(lenient.notes.iter().any(|n| n.contains("1 todo test")), "{:?}", lenient.notes);
        let strict = check_report(&tree, &status, &Gates { stale: true, mutants: false });
        assert_eq!(strict.failures.iter().filter(|f| f.starts_with("unproven: ")).count(), 3, "{:?}", strict.failures);
    }

    /// When the status line is printed, names unproven claims only if there are some.
    #[test]
    fn the_status_line_names_unproven_claims_only_when_there_are_some() {
        let mut t = DerivedCounts { proven: 3, stale: 2, failing: 1, planned: 4, ..Default::default() };
        assert!(!status_line(&t).contains("unproven"));
        t.unproven = 5;
        assert_eq!(status_line(&t), "scryer: 3 proven · 5 unproven · 2 outdated · 1 failing · 4 todo");
    }

    /// A description that breaks the claim grammar fails check and lint.
    #[test]
    fn check_and_lint_fail_on_a_malformed_claim() {
        let dir = project();
        write(
            dir.path(),
            "crates/notes/src/sync.rs",
            "pub fn sync() {}\n#[cfg(test)]\nmod tests {\n    /// Retries the sync when the network drops\n    #[test]\n    fn retries() {}\n}\n",
        );
        let (tree, status) = derived_status(dir.path()).unwrap();
        let lint = lint_tree(&tree);
        assert_eq!(lint.len(), 1);
        assert_eq!(lint[0].code, "trailing-condition");
        assert!(lint[0].at.starts_with("crates/notes/src/sync.rs:"));
        let report = check_report(&tree, &status, &Gates::default());
        assert!(
            report.failures.iter().any(|f| f.starts_with("lint: ") && f.contains("trailing-condition")),
            "{:?}",
            report.failures
        );
    }
}

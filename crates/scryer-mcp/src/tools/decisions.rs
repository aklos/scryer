//! Decision records over MCP: an agent adds, amends or deletes the project's
//! ADRs under `docs/decisions/` with `decide`, where the developer sees and
//! can delete them, instead of keeping a design rule in its own memory.

use crate::helpers::*;
use crate::server::ScryerServer;
use crate::types::*;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, Content},
    tool, tool_router, ErrorData as McpError,
};
use scryer_extract::derivation::decisions::{parse, DecisionDoc, DECISIONS_DIR};

fn error(text: impl Into<String>) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::error(vec![Content::text(text.into())]))
}

/// The record a `decide` call writes: `req`'s fields over what `current`
/// holds, so an amendment names only what changes.
fn merged(req: &DecideRequest, current: DecisionDoc) -> DecisionDoc {
    DecisionDoc {
        title: req.title.clone().unwrap_or(current.title),
        applies: req.applies.clone().unwrap_or(current.applies),
        context: req.context.clone().unwrap_or(current.context),
        decision: req.decision.clone().unwrap_or(current.decision),
        consequences: req.consequences.clone().unwrap_or(current.consequences),
        checked: current.checked,
    }
}

#[tool_router(router = tool_router_decisions, vis = "pub(crate)")]
impl ScryerServer {
    #[tool(
        description = "Record trouble no test can check as a record the developer sees and can delete: \
         `context` what went wrong, `decision` what was chosen, `consequences` its cost, `applies` its files. \
         Never what the code does: that is a test. orient marks it outdated once its code changes. `id` \
         alone confirms it, with fields amends, with `delete` removes it."
    )]
    fn decide(&self, Parameters(req): Parameters<DecideRequest>) -> Result<CallToolResult, McpError> {
        let model_ref = resolve_model_ref(req.project.as_deref())?;
        let project = model_ref.project_path();
        if req.delete {
            let Some(id) = req.id.as_deref() else { return error("`delete` needs the `id` of the record") };
            return match scryer_extract::claim_files::delete_decision(project, id) {
                Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!("Deleted decision {id}."))])),
                Err(e) => error(e),
            };
        }
        let current = match req.id.as_deref() {
            Some(id) => match std::fs::read_to_string(project.join(DECISIONS_DIR).join(format!("{id}.md"))) {
                Ok(text) => parse(id, &text),
                Err(_) => return error(format!("no decision '{id}'; omit `id` to add one")),
            },
            None => DecisionDoc::default(),
        };
        let confirm = req.id.is_some()
            && [&req.title, &req.context, &req.decision, &req.consequences].iter().all(|f| f.is_none())
            && req.applies.is_none();
        let doc = merged(&req, current);
        if doc.decision.trim().is_empty() {
            return error("say what was decided in `decision`");
        }
        match scryer_extract::claim_files::save_decision(project, req.id.as_deref(), &doc) {
            Ok(id) if confirm => Ok(CallToolResult::success(vec![Content::text(format!(
                "Confirmed decision {id} against its code as it is now."
            ))])),
            Ok(id) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Recorded decision {id} in {DECISIONS_DIR}/{id}.md."
            ))])),
            Err(e) => error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fixture::*;

    fn locate_json(dir: &tempfile::TempDir, file: &str) -> serde_json::Value {
        json_of(&ScryerServer::new().locate(Parameters(LocateRequest { project: project_arg(dir), file: file.into() })).unwrap())
    }

    fn decide(dir: &tempfile::TempDir, args: serde_json::Value) -> CallToolResult {
        let mut args = args;
        args["project"] = serde_json::json!(dir.path().to_string_lossy());
        ScryerServer::new().decide(Parameters(serde_json::from_value(args).unwrap())).unwrap()
    }

    /// When an agent records a decision, it is written where the developer sees it and locate lists it on the files it applies to; amended, only the fields given change; deleted, it is gone.
    #[test]
    fn records_amends_and_deletes_a_decision() {
        let dir = project();
        let out = decide(&dir, serde_json::json!({
            "title": "Drafts are append-only",
            "applies": ["crates/notes/src/draft.rs"],
            "context": "Rewriting a draft in place lost edits on a crash.",
            "decision": "Never rewrite a draft; append a new revision.",
        }));
        assert_eq!(out.is_error, Some(false), "{out:?}");
        let file = dir.path().join("docs/decisions/0001-drafts-are-append-only.md");
        assert!(file.exists());
        let located = locate_json(&dir, "crates/notes/src/draft.rs");
        assert!(located["decisions"][0].as_str().unwrap().starts_with("0001-drafts-are-append-only: Drafts are append-only — Never rewrite"), "{located}");
        decide(&dir, serde_json::json!({ "id": "0001-drafts-are-append-only", "consequences": "Old revisions pile up." }));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Old revisions pile up.") && text.contains("Never rewrite a draft"), "{text}");
        decide(&dir, serde_json::json!({ "id": "0001-drafts-are-append-only", "delete": true }));
        assert!(!file.exists());
        assert!(decide(&dir, serde_json::json!({ "title": "Empty" })).is_error == Some(true), "a decision must say what was decided");
    }

    /// When the code a decision covers changes, locate says the decision is outdated before its title; confirmed by its id alone, it reads as current again.
    #[test]
    fn flags_a_decision_outdated_until_confirmed() {
        let dir = project();
        let draft = "crates/notes/src/draft.rs";
        decide(&dir, serde_json::json!({ "title": "Drafts are append-only", "applies": [draft], "decision": "Never rewrite a draft." }));
        let line = |dir: &tempfile::TempDir| locate_json(dir, draft)["decisions"][0].as_str().unwrap().to_string();
        assert!(line(&dir).starts_with("0001-"), "just written, it is current");
        let path = dir.path().join(draft);
        let code = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{code}\npub fn rewrite() {{}}\n")).unwrap();
        assert!(line(&dir).starts_with("[outdated: its code changed since"), "{}", line(&dir));
        let out = decide(&dir, serde_json::json!({ "id": "0001-drafts-are-append-only" }));
        assert!(format!("{out:?}").contains("Confirmed decision 0001-drafts-are-append-only"), "{out:?}");
        assert!(line(&dir).starts_with("0001-"), "{}", line(&dir));
        assert!(std::fs::read_to_string(dir.path().join("docs/decisions/0001-drafts-are-append-only.md")).unwrap().contains("Never rewrite a draft."));
    }
}

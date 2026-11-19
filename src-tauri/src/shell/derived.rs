//! The derived tree's own commands: every claim's status, the landing view,
//! the activity feed, and writing claims back into the code.

fn model_ref(cwd: &str) -> scryer_core::ModelRef {
    scryer_core::ModelRef::ProjectLocal(std::path::PathBuf::from(cwd))
}

/// Every claim's status, per-node health counts and the Tests lens lists.
#[tauri::command]
pub(crate) async fn get_derived_status(cwd: String) -> Result<scryer_core::derived_tree::DerivedStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scryer_extract::test_status::derived_status(&model_ref(&cwd)).map(|(_, status)| status)
    })
    .await
    .map_err(|e| format!("derived-status task failed: {e}"))?
}

/// What each agent session active since `since` (unix seconds) is doing and
/// did, across the project's live git worktrees.
#[tauri::command]
pub(crate) async fn get_landing(cwd: String, since: u64) -> Result<scryer_core::derived_tree::Landing, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scryer_extract::landing::landing_across_worktrees(std::path::Path::new(&cwd), since)
    })
    .await
    .map_err(|e| format!("landing task failed: {e}"))?
}

/// HEAD's commits along first parents, newest first, `limit` after `skip`.
#[tauri::command]
pub(crate) async fn get_history(cwd: String, skip: usize, limit: usize) -> Result<Vec<scryer_extract::activity::Commit>, String> {
    tauri::async_runtime::spawn_blocking(move || scryer_extract::activity::history(std::path::Path::new(&cwd), skip, limit))
        .await
        .map_err(|e| format!("history task failed: {e}"))?
}

/// What `sha` changed in the model against `parent`. Derives each commit
/// once, so a commit not read before takes seconds.
#[tauri::command]
pub(crate) async fn get_commit_diff(
    cwd: String,
    sha: String,
    parent: Option<String>,
) -> Result<scryer_core::model_diff::ModelDiff, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scryer_extract::activity::commit_diff(std::path::Path::new(&cwd), &sha, parent.as_deref())
    })
    .await
    .map_err(|e| format!("commit diff task failed: {e}"))?
}

/// What the working tree changed in the model against HEAD.
#[tauri::command]
pub(crate) async fn get_uncommitted_diff(cwd: String) -> Result<scryer_core::model_diff::ModelDiff, String> {
    tauri::async_runtime::spawn_blocking(move || scryer_extract::activity::uncommitted_diff(std::path::Path::new(&cwd)))
        .await
        .map_err(|e| format!("uncommitted diff task failed: {e}"))?
}

/// Each of the project's git worktrees against its base branch: the claims
/// its changes reach, readiness to merge, and where worktrees overlap.
#[tauri::command]
pub(crate) async fn get_worktrees(cwd: String) -> Result<scryer_core::worktree::Worktrees, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scryer_extract::worktrees::worktrees_overview(std::path::Path::new(&cwd))
    })
    .await
    .map_err(|e| format!("worktrees task failed: {e}"))?
}

/// The project's live git worktrees, its main checkout first: path, branch,
/// and whether it is the one open. Cheap: no checkout is derived.
#[tauri::command]
pub(crate) fn list_worktrees(cwd: String) -> Vec<serde_json::Value> {
    let canon = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let here = canon(std::path::Path::new(&cwd));
    scryer_core::worktree::list_worktrees(std::path::Path::new(&cwd))
        .into_iter()
        .map(|w| {
            let path = canon(&w.path);
            serde_json::json!({ "path": path.display().to_string(), "branch": w.branch, "current": path == here })
        })
        .collect()
}

/// Reword a claim: edits its test's description in the file. Returns the file.
#[tauri::command]
pub(crate) fn edit_claim_text(cwd: String, resp_id: String, text: String) -> Result<String, String> {
    scryer_extract::claim_files::edit_claim_text(std::path::Path::new(&cwd), &resp_id, &text)
}

/// Add a claim to a node: writes a todo stub into its test file. Returns the file.
#[tauri::command]
pub(crate) fn add_claim_stub(cwd: String, node_id: String, text: String) -> Result<String, String> {
    scryer_extract::claim_files::write_claim_stub(std::path::Path::new(&cwd), &node_id, &text)
}

/// Rename a node above code level: sets its readable name in
/// `.scryer/structure.toml`.
#[tauri::command]
pub(crate) fn rename_node(cwd: String, node_id: String, name: String) -> Result<(), String> {
    scryer_extract::claim_files::rename_node(std::path::Path::new(&cwd), &node_id, &name)
}

/// Describe a container or component: rewrites its module doc's first
/// paragraph. Returns the file.
#[tauri::command]
pub(crate) fn edit_node_description(cwd: String, node_id: String, text: String) -> Result<String, String> {
    scryer_extract::claim_files::edit_node_description(std::path::Path::new(&cwd), &node_id, &text)
}

/// Write a decision record under `docs/decisions/`: amend `id`, or number a
/// new one when it is null. Returns the id.
#[tauri::command]
pub(crate) fn save_decision(
    cwd: String,
    id: Option<String>,
    title: String,
    applies: Vec<String>,
    context: String,
    decision: String,
    consequences: String,
) -> Result<String, String> {
    let doc = scryer_extract::derivation::decisions::DecisionDoc { title, applies, context, decision, consequences, checked: None };
    scryer_extract::claim_files::save_decision(std::path::Path::new(&cwd), id.as_deref(), &doc)
}

/// Delete a decision record.
#[tauri::command]
pub(crate) fn delete_decision(cwd: String, id: String) -> Result<(), String> {
    scryer_extract::claim_files::delete_decision(std::path::Path::new(&cwd), &id)
}

/// Every comment thread in the project, open ones first, across its live
/// worktrees.
#[tauri::command]
pub(crate) fn list_comments(cwd: String) -> Vec<scryer_core::comments::Thread> {
    scryer_core::comments::threads(std::path::Path::new(&cwd))
}

/// Open a thread on a node, written by the person at the app.
#[tauri::command]
pub(crate) fn open_comment(
    cwd: String,
    node_id: String,
    anchor: String,
    text: String,
) -> Result<scryer_core::comments::Thread, String> {
    use scryer_core::comments::{open_thread, Author};
    open_thread(std::path::Path::new(&cwd), &node_id, &anchor, Author::Human, &text)
}

/// Reply to a thread from the app; `status` closes ("addressed") or reopens
/// ("open") it.
#[tauri::command]
pub(crate) fn reply_comment(
    cwd: String,
    thread: String,
    text: String,
    status: Option<scryer_core::comments::ThreadStatus>,
) -> Result<scryer_core::comments::Thread, String> {
    use scryer_core::comments::{reply, Author};
    reply(std::path::Path::new(&cwd), &thread, Author::Human, &text, status)
}

/// Delete a comment the person at the app wrote; its thread's opening
/// comment takes the thread with it.
#[tauri::command]
pub(crate) fn delete_comment(cwd: String, thread: String, event: String) -> Result<(), String> {
    use scryer_core::comments::{delete, Author};
    delete(std::path::Path::new(&cwd), &thread, &event, Author::Human)
}

#[cfg(test)]
mod tests {
    fn write(dir: &std::path::Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The commands round-trip through the files: a stub added to a
    /// component shows as planned in the status, a reworded claim reads back
    /// reworded, and the landing view lists a session that touched it.
    #[test]
    fn claim_commands_round_trip_through_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "Cargo.toml", "[package]\nname = \"core\"\nversion = \"0.1.0\"\n");
        write(d, "src/lib.rs", "pub mod draft;\n");
        write(d, "src/draft.rs", "pub fn save() {}\n#[cfg(test)]\nmod tests {\n    /// Saves\n    #[test]\n    fn saves() {}\n}\n");
        let cwd = d.to_string_lossy().to_string();
        let tree = scryer_extract::derived_tree::derived_tree(d).unwrap();
        let draft = tree.planned.nodes.iter().find(|n| n.name == "draft").unwrap().id.clone();

        assert_eq!(super::add_claim_stub(cwd.clone(), draft, "When offline, queues it".into()).unwrap(), "src/draft.rs");
        let status = tauri::async_runtime::block_on(super::get_derived_status(cwd.clone())).unwrap();
        let tree = scryer_extract::derived_tree::derived_tree(d).unwrap();
        let stub = tree.claims.iter().find(|c| c.description == "When offline, queues it").unwrap();
        let state = status.claims.iter().find(|c| c.resp_id == stub.id).unwrap().state;
        assert_eq!(state, scryer_core::derived_tree::ClaimState::Planned);

        let saves = tree.claims.iter().find(|c| c.identifier == "saves").unwrap().id.clone();
        super::edit_claim_text(cwd.clone(), saves, "When asked, saves".into()).unwrap();
        let source = std::fs::read_to_string(d.join("src/draft.rs")).unwrap();
        assert!(source.contains("/// When asked, saves\n"));

        let r = scryer_core::ModelRef::ProjectLocal(d.to_path_buf());
        scryer_core::session::record_touch(&r, "sess-1", "src/draft.rs").unwrap();
        let landing = tauri::async_runtime::block_on(super::get_landing(cwd, 0)).unwrap();
        assert_eq!(landing.sessions.len(), 1);
        assert!(landing.sessions[0].still_planned.iter().chain(&landing.sessions[0].newly_planned).any(|c| c.statement == "When offline, queues it"));
    }
}

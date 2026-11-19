//! The connect-time instructions every client loads: the claim grammar, the
//! test levels, and the loop.

/// Connect-time instructions: always loaded, so one paragraph — the claim
/// grammar and the test levels an agent needs before it writes a stub, and the
/// loop. Tool descriptions carry the rest where it is used. The README's
/// suggested CLAUDE.md text is this paragraph.
pub(crate) const INSTRUCTIONS: &str = "\
Scryer reads this project's architecture from its code: containers from packaging, components from \
modules, claims from behaviour tests. A component is one job behind one entry file, in one layer: \
name it for its job, never its layer, and in a styled container end its module doc's first \
paragraph with its layer (`[domain]`). A behaviour test's description is an EARS claim about the code \
it tests, subject dropped, condition first: `<verb> <object>` when always true; `When <trigger>, \
<response>`; `While <state>, <response>`; `If <unwanted condition>, then <response>`. One pattern \
and one response per test; a cross-cutting concern is a trailing `[tag]`. The test's level is the \
claim's level: an e2e test claims for the whole system, an integration test at a deployable's \
boundary for its container, a unit test for its component — write a claim at the level it speaks \
for. Before building, `orient {task, files}` — the task in 3-5 words, which names your session \
where the developer follows it — and write each claim you will satisfy as a todo test in the file \
orient names; a todo test is work to do. Run only what `get_test_radius` names, then \
`ingest_test_report`. A surviving probe (`open_probe`) is a finding: strengthen the test. An open \
comment thread on code you work on is an ask: reply with `comment`, and mark it addressed only when \
it is done. Behaviour is a claim, never a `decide`; record trouble no test can check \
with `decide`, never in your memory; respect the ones orient lists, but check an outdated one \
against the code first. A `.scryer/migration.md` is an unfinished move from an old authored model: finishing \
it means working through its checklist as the skill says. Every \
tool takes an optional absolute `project`, defaulting to the working directory. The `scryer` skill, \
when installed, has the full loop with examples.";

/// The instructions for a server working in `project`: [`INSTRUCTIONS`], and
/// when a `detected` agent CLI there lacks scryer's skill or hooks, the setup
/// nudge after them — for clients that never call `orient`.
pub(crate) fn instructions_for(project: Option<&std::path::Path>, detected: &[scryer_core::agent_integration::Tool]) -> String {
    match project.and_then(|p| scryer_core::agent_setup::setup_nudge(p, detected)) {
        Some(note) => format!("{INSTRUCTIONS} Note: {note}."),
        None => INSTRUCTIONS.to_string(),
    }
}

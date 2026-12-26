//! Panel sources over real Git-backed fixture corpora, through the same
//! `serve_plugin_tool_call_with_host` entry point the `orbit-tool` subcommand
//! serves. Orbit's own conformance run can only reach the no-corpus state, so
//! rows, empty states and the task callbacks are pinned here.

use orbit_research_core::{Error, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tempfile::TempDir;

use crate::acceptance_cache;
use crate::panel::{Limits, VERBS, serve, serve_with};
use crate::plugin::{
    OrbitCliTaskHost, TaskHost, TaskRef, TaskState, serve_plugin_tool_call_with_host,
};

const SCHEMA: &[u8] = include_bytes!("../../../orbit-research-core/tests/fixtures/schema.json");

const ASSESSMENTS: [&str; 4] = [
    "  - {date: 2026-09-05, research: R001, revision: 1, verdict: inconclusive, strength: anecdote}",
    "  - {date: 2026-09-06, research: R001, revision: 1, verdict: supports, strength: suggestive}",
    "  - {date: 2026-09-14, research: R001, revision: 2, verdict: supports, strength: suggestive}",
    "  - {date: 2026-09-15, research: R002, revision: 2, verdict: refutes, strength: strong, note: Control failed in the rerun.}",
];

/// An in-memory `orbit.task.show` + `orbit.task.artifact.get` stand-in. Only
/// artifact reads are meaningful to the panels; everything else is unused.
#[derive(Default)]
struct ArtifactHost {
    artifacts: BTreeMap<String, Value>,
    failing: bool,
    /// Tasks whose read fails while every other read succeeds.
    unreadable: BTreeSet<String>,
    reads: Mutex<Vec<String>>,
}

impl ArtifactHost {
    /// `task` stores an acceptance of `research` as it is committed in `root`.
    fn accepted(root: &Path, task: &str, research: &str) -> Self {
        let mut host = Self::default();
        host.artifacts.insert(
            task.into(),
            acceptance(research, &readme_blob(root, research)),
        );
        host
    }
}

impl TaskHost for ArtifactHost {
    fn list_by_tag(&self, _: &str, _: &str) -> Result<Vec<TaskRef>> {
        Err(Error::Internal("a panel never lists tasks".into()))
    }

    fn create(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: &[String],
        _: &[String],
    ) -> Result<TaskRef> {
        Err(Error::Internal("a panel never creates tasks".into()))
    }

    fn task_state(&self, _: &str) -> Result<TaskState> {
        Err(Error::Internal("a panel never reads task state".into()))
    }

    fn get_artifact(&self, id: &str, path: &str) -> Result<Option<Value>> {
        assert_eq!(path, "research-acceptance.json");
        self.reads.lock().expect("reads").push(id.into());
        if self.failing || self.unreadable.contains(id) {
            return Err(Error::Internal("simulated callback refusal".into()));
        }
        Ok(self.artifacts.get(id).cloned())
    }

    fn put_artifact(&self, _: &Path, _: &str, _: &str) -> Result<()> {
        Err(Error::Internal("a panel never writes artifacts".into()))
    }
}

/// A Git-backed corpus holding exactly `records` (corpus-relative path, text).
fn corpus_with(records: &[(String, String)]) -> TempDir {
    let temp = tempfile::tempdir().expect("temporary corpus");
    let root = temp.path();
    fs::create_dir(root.join("_scripts")).expect("schema directory");
    fs::write(root.join("_scripts/schema.json"), SCHEMA).expect("fixture schema");
    for dir in ["questions", "hypotheses", "theories", "research"] {
        fs::create_dir(root.join(dir)).expect("record directory");
        fs::write(root.join(dir).join(".gitkeep"), "").expect("keep directory");
    }
    for (path, text) in records {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("record directory")).expect("record directory");
        fs::write(path, text).expect("fixture record");
    }
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .expect("run fixture Git");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "panel-tests@example.invalid"]);
    git(&["config", "user.name", "Panel tests"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "fixture"]);
    temp
}

fn question(
    id: &str,
    slug: &str,
    title: &str,
    status: &str,
    tags: &str,
    answered_by: &str,
) -> (String, String) {
    (
        format!("questions/{id}-{slug}.md"),
        format!(
            "---\nid: {id}\nslug: {slug}\ntitle: {title}\nstatus: {status}\ntags: {tags}\nderived_from: []\ncreated: 2026-09-01\nupdated: 2026-09-12\nanswered_by: {answered_by}\n---\nBody.\n"
        ),
    )
}

fn result(
    id: &str,
    slug: &str,
    status: &str,
    tests: &str,
    derived: &str,
    orbit: Option<(&str, &str)>,
) -> (String, String) {
    let orbit = orbit.map_or(String::new(), |(task, run)| {
        format!("orbit:\n  task: {task}\n  run: {run}\n")
    });
    (
        format!("research/{id}-{slug}/README.md"),
        format!(
            "---\nid: {id}\nslug: {slug}\ntitle: Result {slug}\nstatus: {status}\ntags: []\nderived_from: {derived}\ncreated: 2026-09-02\nupdated: 2026-09-15\ntests: {tests}\n{orbit}---\nBody.\n"
        ),
    )
}

/// Three questions (two open), two hypotheses (one with two results that
/// disagree on its current revision), three results (two delivered).
fn research_corpus() -> TempDir {
    let long = "Why does the macOS runner flake on the cache warm-up step only when the workspace \
        was restored from an older snapshot";
    let records = [
        question("Q001", "flaky-ci", "Why does CI flake on macOS", "open", "[ci, evidence]", "[]"),
        question("Q002", "retries", "Do retries help", "answered", "[logic]", "[R001]"),
        question("Q003", "long", long, "open", "[]", "[]"),
        (
            "hypotheses/H001-retries-hide-it.md".to_owned(),
            format!(
                "---\nid: H001\nslug: retries-hide-it\ntitle: Retries hide the flake\nstatus: inconclusive\ntags: [ci]\nderived_from: [Q001]\ncreated: 2026-09-03\nupdated: 2026-09-15\nrevision: 2\nassessments:\n{}\n---\nBody.\n",
                ASSESSMENTS.join("\n")
            ),
        ),
        (
            "hypotheses/H002-warm-up.md".to_owned(),
            "---\nid: H002\nslug: warm-up\ntitle: Cache warm-up dominates\nstatus: open\ntags: []\n\
                derived_from: [Q003]\ncreated: 2026-09-03\nupdated: 2026-09-03\nrevision: 1\n\
                assessments: []\n---\nBody.\n".to_owned(),
        ),
        result("R001", "baseline", "done", "[H001]", "[Q002]", Some(("ORB-1", "jrun-1"))),
        result("R002", "rerun", "done", "[H001]", "[Q001]", Some(("ORB-2", "jrun-2"))),
        result("R003", "warm", "planned", "[H002]", "[Q003]", None),
    ];
    corpus_with(&records)
}

/// The artifact `accept` stores: the full `Acceptance`, as `assess` reads it.
fn acceptance(research: &str, blob: &str) -> Value {
    json!({
        "research_id": research,
        "commit": "c".repeat(40),
        "blob": blob,
        "run_id": "jrun-1",
        "artifact_digests": {},
    })
}

/// The Git blob of a committed research README, as `accept` records it.
fn readme_blob(root: &Path, research: &str) -> String {
    let directory = fs::read_dir(root.join("research"))
        .expect("research directory")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| name.starts_with(research))
        .expect("research item");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", &format!("HEAD:research/{directory}/README.md")])
        .output()
        .expect("rev-parse blob");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

/// What `workspace prepare-operations` leaves: the state directory and its
/// layout marker. The cache is used only inside it.
fn prepare_state(root: &Path) -> std::path::PathBuf {
    let state = root.join("_data/orbit-research-operations");
    fs::create_dir_all(&state).expect("state directory");
    fs::write(
        state.join(".layout"),
        "{\"layout_version\":1,\"state_path\":\"_data/orbit-research-operations\"}\n",
    )
    .expect("layout marker");
    state
}

fn panel(verb: &str, root: &Path, host: &dyn TaskHost) -> Value {
    let reply = serve(verb, json!({}), root, host);
    assert_eq!(reply["ok"], true, "{verb}: {reply}");
    reply["output"].clone()
}

fn panel_with(verb: &str, root: &Path, host: &dyn TaskHost, limits: Limits) -> Value {
    let reply = serve_with(verb, json!({}), root, host, limits);
    assert_eq!(reply["ok"], true, "{verb}: {reply}");
    reply["output"].clone()
}

fn rows(output: &Value) -> &Vec<Value> {
    output
        .as_array()
        .expect("a table output is an array of rows")
}

#[test]
fn open_questions_lists_open_questions_with_tags_and_linked_tasks() {
    let temp = research_corpus();
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    assert_eq!(
        output,
        json!([
            // Same update date, so the higher id leads.
            {"id": "Q003",
             "question": "Why does the macOS runner flake on the cache warm-up step only when the \
                 workspa…",
             "tags": null, "tasks": null, "updated": "2026-09-12"},
            {"id": "Q001", "question": "Why does CI flake on macOS", "tags": "ci, evidence",
             "tasks": "ORB-1, ORB-2", "updated": "2026-09-12"},
        ])
    );
}

#[test]
fn hypotheses_show_every_revision_and_never_collapse_disagreeing_results() {
    let temp = research_corpus();
    let output = panel("hypotheses", temp.path(), &ArtifactHost::default());
    assert_eq!(
        output,
        json!([
            {"id": "H001", "name": "Retries hide the flake", "research": "R001",
             "revision": "2 (current, disputed)", "status": "inconclusive",
             "verdict": "supports (suggestive)", "when": "2026-09-14"},
            {"id": "H001", "name": "Retries hide the flake", "research": "R002",
             "revision": "2 (current, disputed)", "status": "inconclusive",
             "verdict": "refutes (strong)", "when": "2026-09-15"},
            // R001 first said inconclusive, then supports, on revision 1:
            // only its latest verdict on that revision is shown.
            {"id": "H001", "name": "Retries hide the flake", "research": "R001",
             "revision": "1 (superseded)", "status": "inconclusive",
             "verdict": "supports (suggestive)", "when": "2026-09-06"},
            {"id": "H002", "name": "Cache warm-up dominates", "research": null,
             "revision": "1 (current)", "status": "open", "verdict": "not assessed", "when": null},
        ])
    );
}

#[test]
fn agreeing_results_on_one_revision_are_not_marked_disputed() {
    let records = [
        question("Q001", "q", "Q", "open", "[]", "[]"),
        (
            "hypotheses/H001-h.md".to_owned(),
            "---\nid: H001\nslug: h\ntitle: H\nstatus: supported\ntags: []\nderived_from: [Q001]\n\
                created: 2026-09-03\nupdated: 2026-09-15\nrevision: 1\nassessments:\n  - {date: \
                2026-09-05, research: R001, revision: 1, verdict: supports, strength: strong}\n  - \
                {date: 2026-09-06, research: R002, revision: 1, verdict: supports, strength: \
                anecdote}\n---\nBody.\n"
                .to_owned(),
        ),
        result("R001", "a", "done", "[H001]", "[Q001]", None),
        result("R002", "b", "done", "[H001]", "[Q001]", None),
    ];
    let temp = corpus_with(&records);
    let output = panel("hypotheses", temp.path(), &ArtifactHost::default());
    let revisions: Vec<_> = rows(&output)
        .iter()
        .map(|row| row["revision"].clone())
        .collect();
    assert_eq!(revisions, [json!("1 (current)"), json!("1 (current)")]);
}

#[test]
fn corpus_health_reports_validity_revision_and_counts_by_status() {
    let temp = research_corpus();
    let head = String::from_utf8(
        Command::new("git")
            .arg("-C")
            .arg(temp.path())
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("HEAD")
            .stdout,
    )
    .expect("utf-8");
    assert_eq!(
        panel("corpus-health", temp.path(), &ArtifactHost::default()),
        json!({
            "Corpus": "Valid",
            "Hypotheses": "2 (1 open, 1 inconclusive)",
            "Questions": "3 (2 open, 1 answered)",
            "Records": 8,
            "Results": "3 (1 planned, 2 done)",
            "Revision": &head.trim()[..12],
            "Tags": 3,
            "Theories": "0",
        })
    );
}

#[test]
fn awaiting_acceptance_omits_accepted_results_and_lists_the_rest() {
    let temp = research_corpus();
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    assert_eq!(
        panel("awaiting-acceptance", temp.path(), &host),
        json!([{"id": "R002", "result": "Result rerun",
                "status": "awaiting acceptance", "task": "ORB-2", "updated": "2026-09-15"}])
    );
    // R003 is only reserved: no task or run, so it is never read.
    assert_eq!(*host.reads.lock().expect("reads"), ["ORB-1", "ORB-2"]);
}

#[test]
fn awaiting_acceptance_never_calls_an_unread_result_accepted() {
    let temp = research_corpus();
    let host = ArtifactHost {
        failing: true,
        ..ArtifactHost::default()
    };
    assert_eq!(
        panel("awaiting-acceptance", temp.path(), &host),
        json!([
            {"id": "R001", "reason": "task unreadable", "result": "Result baseline",
             "status": "acceptance unknown", "task": "ORB-1", "updated": "2026-09-15"},
            {"id": "R002", "reason": "task unreadable", "result": "Result rerun",
             "status": "acceptance unknown", "task": "ORB-2", "updated": "2026-09-15"},
        ])
    );
}

#[test]
fn awaiting_acceptance_flags_an_artifact_that_names_another_result() {
    let temp = research_corpus();
    let mut host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    host.artifacts.insert(
        "ORB-2".into(),
        acceptance("R001", &readme_blob(temp.path(), "R001")),
    );
    let output = panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(rows(&output).len(), 1, "{output}");
    assert_eq!(output[0]["status"], "acceptance names another result");
}

#[test]
fn awaiting_acceptance_stops_calling_back_after_repeated_failures() {
    let mut records = Vec::new();
    for number in 1..=6 {
        records.push(result(
            &format!("R{number:03}"),
            &format!("r{number}"),
            "done",
            "[]",
            "[]",
            Some((&format!("ORB-{number}"), &format!("jrun-{number}"))),
        ));
    }
    let temp = corpus_with(&records);
    let host = ArtifactHost {
        failing: true,
        ..ArtifactHost::default()
    };
    let output = panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(rows(&output).len(), 6);
    assert!(
        rows(&output)
            .iter()
            .all(|row| row["status"] == "acceptance unknown")
    );
    assert_eq!(host.reads.lock().expect("reads").len(), 3);
}

#[test]
fn awaiting_acceptance_reads_the_working_tree_like_every_other_panel() {
    let temp = research_corpus();
    let path = temp.path().join("research/R003-warm/README.md");
    let text = fs::read_to_string(&path).expect("R003");
    fs::write(
        &path,
        text.replace(
            "---\nBody",
            "orbit:\n  task: ORB-3\n  run: jrun-3\n---\nBody",
        ),
    )
    .expect("uncommitted edit");
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    let output = panel("awaiting-acceptance", temp.path(), &host);
    // The delivery is only in the working tree, which `check`, `list` and the
    // other panels read too, so this panel counts it.
    let ids: Vec<&str> = rows(&output)
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert_eq!(ids, ["R002", "R003"], "{output}");
    assert!(
        host.reads
            .lock()
            .expect("reads")
            .contains(&"ORB-3".to_owned())
    );
}

#[test]
fn an_empty_corpus_gets_one_intentional_status_row_per_table() {
    let temp = corpus_with(&[]);
    let host = ArtifactHost::default();
    assert_eq!(
        panel("open-questions", temp.path(), &host),
        json!([{"status": "No questions captured yet. Capture one with `orbit-research research \
            capture`."}])
    );
    assert_eq!(
        panel("awaiting-acceptance", temp.path(), &host),
        json!([{"status": "No delivered results yet. A result appears here once its investigation \
            run commits it."}])
    );
    assert_eq!(
        panel("hypotheses", temp.path(), &host),
        json!([{"status": "No hypotheses yet. Create one with `orbit-research research create \
            --kind H`."}])
    );
    let health = panel("corpus-health", temp.path(), &host);
    assert_eq!(health["Corpus"], "Valid");
    assert_eq!(health["Records"], 0);
    assert_eq!(health["Questions"], "0");
    assert!(host.reads.lock().expect("reads").is_empty());
}

#[test]
fn a_corpus_without_open_questions_or_pending_results_says_so() {
    let records = [
        question("Q001", "done", "Done", "answered", "[]", "[R001]"),
        result(
            "R001",
            "a",
            "done",
            "[]",
            "[Q001]",
            Some(("ORB-1", "jrun-1")),
        ),
    ];
    let temp = corpus_with(&records);
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    assert_eq!(
        panel("open-questions", temp.path(), &host),
        json!([{"status": "No open questions. The only question is answered or dropped."}])
    );
    assert_eq!(
        panel("awaiting-acceptance", temp.path(), &host),
        json!([{"status": "Nothing awaiting acceptance. The only delivered result is accepted."}])
    );
}

#[test]
fn a_workspace_without_a_corpus_shows_a_short_message_not_an_error() {
    let temp = tempfile::tempdir().expect("empty workspace");
    let message = "This workspace has no research corpus. The plugin reads the workspace root as \
        the corpus, and `orbit-research workspace init` refuses a non-empty directory, so a \
        research corpus needs its own new, empty directory: create it with `orbit-research \
        workspace init <dir>` and register that directory as an Orbit workspace.";
    for verb in ["open-questions", "awaiting-acceptance", "hypotheses"] {
        assert_eq!(
            panel(verb, temp.path(), &ArtifactHost::default()),
            json!([{"status": message}]),
            "{verb}"
        );
    }
    assert_eq!(
        panel("corpus-health", temp.path(), &ArtifactHost::default()),
        json!({"Status": "No research corpus in this workspace", "Detail": message})
    );
}

#[test]
fn an_invalid_corpus_names_the_problem_without_a_raw_error_dump() {
    // Q002 without Q001: the whole-corpus numbering rule refuses the snapshot.
    let records = [question("Q002", "gap", "Gap", "open", "[]", "[]")];
    let temp = corpus_with(&records);
    let host = ArtifactHost::default();
    let table = panel("open-questions", temp.path(), &host);
    let message = table[0]["status"].as_str().expect("status message");
    let path = temp.path().display();
    assert_eq!(
        message,
        format!(
            "The research corpus at {path} cannot be read: questions/Q002-gap.md: id: Q002 leaves a gap: expected Q001 next (ids run from 001 with no gaps). Run `orbit-research research check --corpus {path}` for the full list."
        )
    );
    let health = panel("corpus-health", temp.path(), &host);
    assert_eq!(health["Corpus"], "Invalid");
    assert_eq!(health["Detail"], message);
}

#[test]
fn every_panel_gives_the_same_unavailable_answer_for_a_schema_failure() {
    let long_title = "x".repeat(300);
    let mut records = vec![
        question("Q001", "one", &long_title, "bogus", "[]", "[]"),
        question("Q002", "two", "Two", "bogus", "[]", "[]"),
    ];
    records.push(result(
        "R001",
        "r",
        "done",
        "[]",
        "[]",
        Some(("ORB-1", "jrun-1")),
    ));
    let temp = corpus_with(&records);
    let host = ArtifactHost::default();
    let path = temp.path().display();
    let expected = format!(
        "The research corpus at {path} cannot be read: questions/Q001-one.md: status: \"bogus\" is not allowed; allowed values: open, answered, dropped. 1 more problem not shown. Run `orbit-research research check --corpus {path}` for the full list."
    );
    for verb in ["open-questions", "awaiting-acceptance", "hypotheses"] {
        let output = panel(verb, temp.path(), &host);
        let message = output[0]["status"].as_str().expect("status");
        assert_eq!(message, expected, "{verb}");
        // Never a JSON dump cut mid-token.
        assert!(
            !message.contains('{') && !message.contains("oneOf"),
            "{verb}: {message}"
        );
    }
    assert_eq!(
        panel("corpus-health", temp.path(), &host),
        json!({"Corpus": "Invalid", "Detail": expected})
    );
    assert!(host.reads.lock().expect("reads").is_empty());
}

#[test]
fn a_very_long_problem_is_cut_at_a_word_with_an_ellipsis() {
    let slug = "a-slug-long-enough-to-push-the-first-problem-past-the-\
                width-of-the-panel-and-then-some-more-words";
    let temp = corpus_with(&[question("Q001", slug, "One", "bogus", "[]", "[]")]);
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    let message = output[0]["status"].as_str().expect("status");
    let path = temp.path().display();
    assert!(
        message.contains(&format!(
            "… Run `orbit-research research check --corpus {path}`"
        )),
        "{message}"
    );
    // Cut between words, so the last kept word is whole.
    assert!(
        message.contains(&format!(
            "questions/Q001-{slug}.md: status: \"bogus\" is not allowed;"
        )),
        "{message}"
    );
}

#[test]
fn every_cell_is_a_flat_scalar_and_every_table_column_is_stable() {
    let temp = research_corpus();
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    for verb in VERBS {
        let output = panel(verb, temp.path(), &host);
        let objects: Vec<&Value> = match &output {
            Value::Array(rows) => rows.iter().collect(),
            object => vec![object],
        };
        for object in objects {
            let keys: Vec<&String> = object.as_object().expect("row object").keys().collect();
            let mut sorted = keys.clone();
            sorted.sort();
            // Orbit re-parses this reply without insertion order, so alphabetical
            // order is the order the dashboard shows.
            assert_eq!(keys, sorted, "{verb}");
            for (key, cell) in object.as_object().expect("row object") {
                assert!(
                    cell.is_string() || cell.is_number() || cell.is_null(),
                    "{verb}.{key} is not a flat scalar: {cell}"
                );
            }
        }
        if let Value::Array(rows) = &output {
            let columns: Vec<_> = rows[0].as_object().expect("row").keys().collect();
            assert!(
                rows.iter().all(|row| row
                    .as_object()
                    .expect("row")
                    .keys()
                    .eq(columns.iter().copied())),
                "{verb}: every row has the same columns"
            );
        }
    }
}

#[test]
fn dates_are_plain_calendar_dates_and_titles_are_one_line() {
    let temp = research_corpus();
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    for row in rows(&output) {
        let updated = row["updated"].as_str().expect("date");
        assert_eq!(updated.len(), 10, "{updated}");
        let question = row["question"].as_str().expect("question");
        assert!(
            question.chars().count() <= 80 && !question.contains('\n'),
            "{question}"
        );
    }
}

#[test]
fn panel_verbs_route_through_the_plugin_envelope_with_any_namespace_spelling() {
    let temp = research_corpus();
    let host = ArtifactHost::default();
    for tool in [
        "open-questions",
        "research.open-questions",
        "orbit.research.open-questions",
    ] {
        let request = json!({
            "schema_version": 1,
            "tool": tool,
            "input": {},
            "context": {"workspace_root": temp.path().to_string_lossy()},
        });
        let mut output = Vec::new();
        serve_plugin_tool_call_with_host(
            Cursor::new(request.to_string().into_bytes()),
            &mut output,
            &host,
        )
        .expect("serve panel call");
        let reply: Value = serde_json::from_slice(&output).expect("JSON reply");
        assert_eq!(reply["ok"], true, "{tool}: {reply}");
        assert_eq!(reply["output"][0]["id"], "Q003", "{tool}");
    }
}

#[test]
fn panel_tools_refuse_unknown_input_and_never_write() {
    let temp = research_corpus();
    let head = || {
        Command::new("git")
            .arg("-C")
            .arg(temp.path())
            .args(["status", "--porcelain", "--untracked-files=all"])
            .output()
            .expect("status")
            .stdout
    };
    for verb in VERBS {
        let reply = serve(
            verb,
            json!({"unexpected": true}),
            temp.path(),
            &ArtifactHost::default(),
        );
        assert_eq!(reply["ok"], false, "{verb}");
        assert_eq!(reply["error"]["code"], "invalid_request", "{verb}");
        panel(verb, temp.path(), &ArtifactHost::default());
    }
    assert!(head().is_empty(), "panel reads leave the corpus untouched");
}

#[test]
fn conformance_goldens_match_the_no_corpus_output() {
    let temp = tempfile::tempdir().expect("empty workspace");
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.orbit-plugin/tests/conformance");
    for verb in VERBS {
        let text = fs::read_to_string(directory.join(format!("{verb}.yaml"))).expect("golden");
        let golden: Value = serde_yaml::from_str(&text).expect("golden YAML");
        let cases = golden["tests"].as_array().expect("cases");
        let expected = cases[0]["expect"]["output"].clone();
        assert_eq!(
            panel(verb, temp.path(), &ArtifactHost::default()),
            expected,
            "{verb}"
        );
        let refused = serve(
            verb,
            cases[1]["input"].clone(),
            temp.path(),
            &ArtifactHost::default(),
        );
        assert_eq!(
            refused["error"]["code"], cases[1]["expect"]["error"]["code"],
            "{verb}"
        );
    }
}

#[test]
fn open_question_tasks_sort_numerically_and_are_capped() {
    let mut records = vec![question("Q001", "q", "Q", "open", "[]", "[]")];
    for (number, task) in ["ORB-9", "ORB-10", "ORB-2", "ORB-1", "ORB-100"]
        .iter()
        .enumerate()
    {
        records.push(result(
            &format!("R{:03}", number + 1),
            &format!("r{}", number + 1),
            "done",
            "[]",
            "[Q001]",
            Some((task, "jrun")),
        ));
    }
    let temp = corpus_with(&records);
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    assert_eq!(output[0]["tasks"], "ORB-1, ORB-2, ORB-9, +2 more");

    // At the cap exactly nothing is summarized; one task is just that task.
    let mut records = vec![question("Q001", "q", "Q", "open", "[]", "[]")];
    for (number, task) in ["ORB-10", "ORB-9", "ORB-2"].iter().enumerate() {
        records.push(result(
            &format!("R{:03}", number + 1),
            &format!("r{}", number + 1),
            "done",
            "[]",
            "[Q001]",
            Some((task, "jrun")),
        ));
    }
    let temp = corpus_with(&records);
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    assert_eq!(output[0]["tasks"], "ORB-2, ORB-9, ORB-10");
}

#[test]
fn open_questions_are_newest_first_with_ties_by_id_descending() {
    let dated = |id: &str, updated: &str| {
        let (path, text) = question(id, "q", "Q", "open", "[]", "[]");
        (
            path,
            text.replace("updated: 2026-09-12", &format!("updated: {updated}")),
        )
    };
    let records = [
        dated("Q001", "2026-09-20"),
        dated("Q002", "2026-09-12"),
        dated("Q003", "2026-09-30"),
        dated("Q004", "2026-09-20"),
    ];
    let temp = corpus_with(&records);
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    let ids: Vec<_> = rows(&output).iter().map(|row| row["id"].clone()).collect();
    assert_eq!(ids, ["Q003", "Q004", "Q001", "Q002"]);
}

#[test]
fn an_unreadable_task_and_a_changed_result_each_say_why() {
    let temp = research_corpus();
    let mut host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    // ORB-2 accepted R002 as it was before someone edited it.
    host.artifacts.insert(
        "ORB-2".into(),
        acceptance("R002", "0000000000000000000000000000000000000000"),
    );
    let output = panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(output[0]["id"], "R002");
    assert_eq!(output[0]["status"], "result changed since accepted");
    // No row is unknown, so there is no `reason` column at all.
    assert!(output[0].get("reason").is_none(), "{output}");
}

#[test]
fn accepted_results_are_remembered_in_a_prepared_state_directory() {
    let temp = research_corpus();
    let state = prepare_state(temp.path());
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    let first = panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(first[0]["id"], "R002");
    assert_eq!(*host.reads.lock().expect("reads"), ["ORB-1", "ORB-2"]);
    let entries: Vec<_> = fs::read_dir(state.join("acceptance"))
        .expect("cache directory")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");

    // Orbit is now unreachable: R001 stays accepted from the cache without a
    // call, while R002 was never accepted and is reported unknown.
    let down = ArtifactHost {
        failing: true,
        ..ArtifactHost::default()
    };
    let second = panel("awaiting-acceptance", temp.path(), &down);
    assert_eq!(rows(&second).len(), 1, "{second}");
    assert_eq!(second[0]["id"], "R002");
    assert_eq!(second[0]["status"], "acceptance unknown");
    assert_eq!(*down.reads.lock().expect("reads"), ["ORB-2"]);
    // Nothing else appeared in the state directory.
    let mut names: Vec<_> = fs::read_dir(&state)
        .expect("state")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .collect();
    names.sort();
    assert_eq!(names, [".layout", "acceptance"]);
}

#[test]
fn nothing_is_cached_outside_a_prepared_state_directory() {
    let temp = research_corpus();
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    panel("awaiting-acceptance", temp.path(), &host);
    // The panel must not create the directory: an unprepared corpus would
    // then refuse `workspace prepare-operations` for a non-empty target.
    assert!(!temp.path().join("_data").exists());
    panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(
        *host.reads.lock().expect("reads"),
        ["ORB-1", "ORB-2", "ORB-1", "ORB-2"]
    );
}

#[test]
fn the_cache_cannot_make_a_changed_or_forged_result_look_accepted() {
    let temp = research_corpus();
    let state = prepare_state(temp.path());
    let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
    panel("awaiting-acceptance", temp.path(), &host);
    let cache = state.join("acceptance");
    let entry = fs::read_dir(&cache)
        .expect("cache")
        .next()
        .expect("one entry")
        .expect("entry")
        .path();

    // 1. The README changes and is committed: the key's blob no longer
    //    matches, and the stored acceptance names the old blob.
    let readme = temp.path().join("research/R001-baseline/README.md");
    let text = fs::read_to_string(&readme).expect("README");
    fs::write(&readme, format!("{text}\nEdited after acceptance.\n")).expect("edit");
    for args in [
        ["add", "."].as_slice(),
        ["commit", "-q", "-m", "edit"].as_slice(),
    ] {
        let status = Command::new("git")
            .arg("-C")
            .arg(temp.path())
            .args(args)
            .status()
            .expect("git");
        assert!(status.success());
    }
    let after = panel("awaiting-acceptance", temp.path(), &host);
    let statuses: Vec<_> = rows(&after)
        .iter()
        .map(|row| (row["id"].clone(), row["status"].clone()))
        .collect();
    assert_eq!(
        statuses,
        [
            (json!("R002"), json!("awaiting acceptance")),
            (json!("R001"), json!("result changed since accepted")),
        ]
    );

    // 2. An entry whose content disagrees with its name is a miss, and so is
    //    junk, an oversized file or a symlink.
    let forged = fs::read_to_string(&entry)
        .expect("entry")
        .replace("ORB-1", "ORB-9");
    for content in [forged, "not json".to_owned(), "x".repeat(10_000)] {
        fs::write(&entry, content).expect("overwrite entry");
        let down = ArtifactHost {
            failing: true,
            ..ArtifactHost::default()
        };
        let output = panel("awaiting-acceptance", temp.path(), &down);
        assert_eq!(rows(&output).len(), 2, "{output}");
    }
    #[cfg(unix)]
    {
        let target = temp.path().join("target.json");
        fs::write(
            &target,
            format!(
                "{{\"research_id\":\"R001\",\"task\":\"ORB-1\",\"blob\":\"{}\"}}",
                readme_blob(temp.path(), "R001")
            ),
        )
        .expect("target");
        let linked = cache.join(format!(
            "R001-ORB-1-{}.json",
            readme_blob(temp.path(), "R001")
        ));
        std::os::unix::fs::symlink(&target, &linked).expect("symlink");
        let down = ArtifactHost {
            failing: true,
            ..ArtifactHost::default()
        };
        let output = panel("awaiting-acceptance", temp.path(), &down);
        assert_eq!(
            rows(&output).len(),
            2,
            "a symlinked entry is ignored: {output}"
        );
    }
}

#[test]
fn a_symlinked_state_directory_is_never_written_through() {
    #[cfg(unix)]
    {
        let temp = research_corpus();
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        fs::create_dir(temp.path().join("_data")).expect("_data");
        std::os::unix::fs::symlink(
            elsewhere.path(),
            temp.path().join("_data/orbit-research-operations"),
        )
        .expect("symlink");
        fs::write(elsewhere.path().join(".layout"), "{}").expect("marker");
        let host = ArtifactHost::accepted(temp.path(), "ORB-1", "R001");
        panel("awaiting-acceptance", temp.path(), &host);
        assert!(!elsewhere.path().join("acceptance").exists());
    }
}

// ---- Acceptance bar, cache symlinks, limits, cap and ordering -------------

/// `count` delivered results, `R001..`, each on its own task `ORB-<n>`.
fn delivered_corpus(count: usize) -> TempDir {
    let records: Vec<_> = (1..=count)
        .map(|number| {
            result(
                &format!("R{number:03}"),
                &format!("r{number}"),
                "done",
                "[]",
                "[]",
                Some((&format!("ORB-{number}"), &format!("jrun-{number}"))),
            )
        })
        .collect();
    corpus_with(&records)
}

/// A stand-in `orbit` that records its pid and then hangs.
#[cfg(unix)]
fn hung_orbit(directory: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let pids = directory.join("pids");
    let script = directory.join("orbit");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ >> '{}'\nexec sleep 60\n",
            pids.display()
        ),
    )
    .expect("stub orbit");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("executable");
    (script, pids)
}

fn process_is_running(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .output()
        .expect("kill -0")
        .status
        .success()
}

#[test]
fn a_partial_artifact_is_unknown_and_never_cached() {
    let temp = research_corpus();
    let state = prepare_state(temp.path());
    let blob = readme_blob(temp.path(), "R001");
    for partial in [
        // What the panel used to accept: no commit and no run id.
        json!({"research_id": "R001", "blob": blob}),
        json!({"research_id": "R001", "blob": blob, "commit": "c".repeat(40)}),
        json!({"research_id": "R001", "blob": 7, "commit": "c", "run_id": "r"}),
        json!("accepted"),
        json!([]),
    ] {
        let mut host = ArtifactHost::default();
        host.artifacts.insert("ORB-1".into(), partial.clone());
        host.artifacts.insert(
            "ORB-2".into(),
            acceptance("R002", &readme_blob(temp.path(), "R002")),
        );
        let output = panel("awaiting-acceptance", temp.path(), &host);
        assert_eq!(
            output,
            json!([{"id": "R001", "reason": "artifact unreadable", "result": "Result baseline",
                    "status": "acceptance unknown", "task": "ORB-1", "updated": "2026-09-15"}]),
            "{partial}"
        );
        // R002's well-formed acceptance is cached; the partial one never is.
        let entries: Vec<_> = fs::read_dir(state.join("acceptance"))
            .expect("cache directory")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("name")
            })
            .collect();
        assert_eq!(entries.len(), 1, "{partial}: {entries:?}");
        assert!(entries[0].starts_with("R002-ORB-2-"), "{entries:?}");
    }
}

#[test]
fn the_panel_and_assess_agree_on_what_a_readable_acceptance_is() {
    use crate::acceptance::decode_value;
    let blob = "b".repeat(40);
    let full = acceptance("R001", &blob);
    assert!(decode_value("R001", "ORB-1", full).is_ok());
    let partial = json!({"research_id": "R001", "blob": blob});
    assert!(decode_value("R001", "ORB-1", partial).is_err());
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_directory_is_neither_read_nor_written_through() {
    let temp = research_corpus();
    let state = prepare_state(temp.path());
    let blob = readme_blob(temp.path(), "R001");
    // A well-formed entry sitting where the symlink points.
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    fs::write(
        elsewhere.path().join(format!("R001-ORB-1-{blob}.json")),
        format!("{{\"research_id\":\"R001\",\"task\":\"ORB-1\",\"blob\":\"{blob}\"}}"),
    )
    .expect("forged entry");
    std::os::unix::fs::symlink(elsewhere.path(), state.join("acceptance")).expect("symlink");

    assert!(
        !acceptance_cache::is_accepted(temp.path(), "R001", "ORB-1", &blob),
        "a symlinked cache directory must not be read"
    );
    acceptance_cache::record(
        temp.path(),
        "R002",
        "ORB-2",
        &readme_blob(temp.path(), "R002"),
    );
    let written: Vec<_> = fs::read_dir(elsewhere.path())
        .expect("target")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(
        written.len(),
        1,
        "nothing is written through it: {written:?}"
    );

    // Through the panel: R001 is not hidden by the forged entry.
    let down = ArtifactHost {
        failing: true,
        ..ArtifactHost::default()
    };
    let output = panel("awaiting-acceptance", temp.path(), &down);
    assert_eq!(rows(&output).len(), 2, "{output}");
}

#[cfg(unix)]
#[test]
fn a_hung_orbit_is_killed_and_the_panel_still_answers_within_its_budget() {
    let temp = delivered_corpus(5);
    let stubs = tempfile::tempdir().expect("stub directory");
    let (orbit, pids) = hung_orbit(stubs.path());
    let host = OrbitCliTaskHost::with_orbit(orbit.to_string_lossy());
    let limits = Limits {
        per_call: Duration::from_millis(500),
        budget: Duration::from_secs(10),
        ..Limits::default()
    };
    let started = Instant::now();
    let output = panel_with("awaiting-acceptance", temp.path(), &host, limits);
    // Three calls hang, each killed at 500 ms; the rest are not attempted.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    let reasons: Vec<_> = rows(&output)
        .iter()
        .map(|row| row["reason"].clone())
        .collect();
    assert_eq!(reasons, vec![json!("orbit call timed out"); 5], "{output}");
    assert!(
        rows(&output)
            .iter()
            .all(|row| row["status"] == "acceptance unknown")
    );
    let pids = fs::read_to_string(pids).expect("pids");
    let pids: Vec<_> = pids.lines().collect();
    // A child killed before its shell wrote a pid leaves none, so under load
    // fewer than three may be recorded; none may still be running.
    assert!(!pids.is_empty() && pids.len() <= 3, "{pids:?}");
    assert!(
        pids.iter().all(|pid| !process_is_running(pid)),
        "every hung child was killed: {pids:?}"
    );
}

#[cfg(unix)]
#[test]
fn the_time_budget_bounds_the_whole_panel_not_just_each_call() {
    let temp = delivered_corpus(4);
    let stubs = tempfile::tempdir().expect("stub directory");
    let (orbit, _) = hung_orbit(stubs.path());
    let host = OrbitCliTaskHost::with_orbit(orbit.to_string_lossy());
    let limits = Limits {
        per_call: Duration::from_secs(30),
        budget: Duration::from_millis(500),
        ..Limits::default()
    };
    let started = Instant::now();
    let output = panel_with("awaiting-acceptance", temp.path(), &host, limits);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(rows(&output).len(), 4);
    assert!(
        rows(&output)
            .iter()
            .all(|row| row["reason"] == "time budget exceeded"),
        "{output}"
    );
}

#[test]
fn a_missing_orbit_is_named_once_instead_of_as_unreadable_tasks() {
    let temp = delivered_corpus(4);
    let host = OrbitCliTaskHost::with_orbit("/nonexistent/orbit-for-panel-test");
    let output = panel("awaiting-acceptance", temp.path(), &host);
    assert_eq!(rows(&output).len(), 4, "{output}");
    for row in rows(&output) {
        assert_eq!(row["status"], "acceptance unknown", "{output}");
        assert_eq!(row["reason"], "orbit not available", "{output}");
    }
}

#[test]
fn a_failing_orbit_still_says_task_unreadable() {
    let temp = research_corpus();
    let down = ArtifactHost {
        failing: true,
        ..ArtifactHost::default()
    };
    let output = panel("awaiting-acceptance", temp.path(), &down);
    assert!(
        rows(&output)
            .iter()
            .all(|row| row["reason"] == "task unreadable"),
        "{output}"
    );
}

#[test]
fn rows_are_ordered_by_state_then_id() {
    let temp = delivered_corpus(4);
    let mut host = ArtifactHost::default();
    // R001 cannot be read; R002 changed since accepted; R003 never accepted;
    // R004 changed too.
    host.unreadable.insert("ORB-1".into());
    host.artifacts.insert(
        "ORB-2".into(),
        acceptance("R002", "0000000000000000000000000000000000000000"),
    );
    host.artifacts.insert(
        "ORB-4".into(),
        acceptance("R004", "1111111111111111111111111111111111111111"),
    );
    let output = panel("awaiting-acceptance", temp.path(), &host);
    let order: Vec<_> = rows(&output)
        .iter()
        .map(|row| (row["id"].clone(), row["status"].clone()))
        .collect();
    assert_eq!(
        order,
        [
            (json!("R003"), json!("awaiting acceptance")),
            (json!("R002"), json!("result changed since accepted")),
            (json!("R004"), json!("result changed since accepted")),
            (json!("R001"), json!("acceptance unknown")),
        ]
    );
    // One row has a reason, so the column is on every row.
    assert!(
        rows(&output).iter().all(|row| row.get("reason").is_some()),
        "{output}"
    );
    assert_eq!(output[3]["reason"], "task unreadable");
    assert!(output[0]["reason"].is_null());
}

#[test]
fn every_table_is_capped_with_a_last_row_that_says_how_many_are_left() {
    let limits = Limits {
        max_rows: 3,
        ..Limits::default()
    };
    // Open questions: 5 open.
    let questions: Vec<_> = (1..=5)
        .map(|number| question(&format!("Q{number:03}"), "q", "Q", "open", "[]", "[]"))
        .collect();
    let temp = corpus_with(&questions);
    let host = ArtifactHost::default();
    let output = panel_with("open-questions", temp.path(), &host, limits);
    assert_eq!(rows(&output).len(), 4, "{output}");
    assert_eq!(
        output[3],
        json!({"question": format!(
            "+2 more not shown; use `orbit-research research list --corpus {}`",
            temp.path().display()
        )})
    );
    assert_eq!(output[2]["id"], "Q003");

    // Hypotheses: 4 with one row each.
    let hypotheses: Vec<_> = (1..=4)
        .map(|number| {
            (
                format!("hypotheses/H{number:03}-h.md"),
                format!(
                    "---\nid: H{number:03}\nslug: h\ntitle: H\nstatus: open\ntags: []\n\
                    derived_from: []\ncreated: 2026-09-03\nupdated: 2026-09-03\nrevision: 1\n\
                    assessments: []\n---\nBody.\n"
                ),
            )
        })
        .collect();
    let temp = corpus_with(&hypotheses);
    let output = panel_with("hypotheses", temp.path(), &host, limits);
    assert_eq!(rows(&output).len(), 4, "{output}");
    assert!(
        output[3]["name"].as_str().is_some_and(|text| text
            .starts_with("+1 more not shown; use `orbit-research research list --corpus ")),
        "{output}"
    );

    // Awaiting acceptance: 5 delivered, none accepted.
    let temp = delivered_corpus(5);
    let output = panel_with("awaiting-acceptance", temp.path(), &host, limits);
    assert_eq!(rows(&output).len(), 4, "{output}");
    assert!(
        output[3]["result"]
            .as_str()
            .is_some_and(|text| text.starts_with("+2 more not shown;")),
        "{output}"
    );
    // At the cap exactly, nothing is summarized.
    let output = panel_with(
        "awaiting-acceptance",
        delivered_corpus(3).path(),
        &host,
        limits,
    );
    assert_eq!(rows(&output).len(), 3);
}

#[test]
fn the_default_cap_is_two_hundred_rows() {
    let questions: Vec<_> = (1..=205)
        .map(|number| question(&format!("Q{number:03}"), "q", "Q", "open", "[]", "[]"))
        .collect();
    let temp = corpus_with(&questions);
    let output = panel("open-questions", temp.path(), &ArtifactHost::default());
    assert_eq!(rows(&output).len(), 201);
    assert!(
        output[200]["question"].as_str().is_some_and(|text| text
            .starts_with("+5 more not shown; use `orbit-research research list --corpus ")),
        "{}",
        output[200]
    );
}

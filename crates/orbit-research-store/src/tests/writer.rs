use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use std::{fs, thread};
use tempfile::TempDir;

use crate::Error;
use crate::corpus::Corpus;
use crate::edit::{Assessment, Edit};
use crate::writer::{WriteMode, WriteOutcome};

const SCHEMA: &[u8] = include_bytes!("fixtures/schema.json");

const HYPOTHESIS: &str = "---\nid: H001\ntitle: Claim\nstatus: open\ntags: [x]\nderived_from: []\n\
    created: 2026-01-01\nupdated: 2026-01-01\nrevision: 1\nassessments: []\n---\n\n## The claim\n\n\
    Original statement.\n";

pub(super) fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git should be installed");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

pub(super) fn fixture() -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("_scripts")).unwrap();
    fs::write(root.join("_scripts/schema.json"), SCHEMA).unwrap();
    for directory in ["questions", "hypotheses", "theories", "research"] {
        fs::create_dir(root.join(directory)).unwrap();
    }
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "tests@example.invalid"]);
    git(root, &["config", "user.name", "Writer tests"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "fixture"]);
    temp
}

fn reserve_q(corpus: &Corpus, key: &str, title: &str, body: &str) -> crate::writer::Reservation {
    corpus
        .reserve(key, "Q", title, body, vec!["capture".into()], vec![])
        .unwrap()
}

#[test]
fn q_capture_is_persisted_in_a_canonical_commit() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let parent = git(temp.path(), &["rev-parse", "HEAD"]);
    let reservation = reserve_q(&corpus, "capture-1", "A question", "What happened?");

    assert_eq!(reservation.id, "Q001");
    assert_eq!(reservation.path, "questions/Q001-a-question.md");
    assert_ne!(reservation.commit, parent);
    assert_eq!(reservation.commit, git(temp.path(), &["rev-parse", "HEAD"]));
    assert!(git(temp.path(), &["log", "-1", "--format=%B"]).contains("Orbit-Research-Request:"));
    let snapshot = corpus.snapshot().unwrap();
    assert_eq!(snapshot.records.len(), 1);
    assert_eq!(snapshot.records[0].id, "Q001");
    assert_eq!(
        snapshot.records[0].body.trim_start(),
        "# Q001 — A question\n\n## The question\n\nWhat happened?\n"
    );
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn retry_returns_same_reservation_and_different_content_is_refused() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "retry-key", "Retry me", "first");
    let second = reserve_q(&corpus, "retry-key", "Retry me", "first");
    assert_eq!(first.id, second.id);
    assert_eq!(first.path, second.path);
    assert_eq!(first.commit, second.commit);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "2");

    let error = corpus
        .reserve(
            "retry-key",
            "Q",
            "Retry me",
            "changed",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("already used for different content"),
        "{message}"
    );
    assert!(message.contains("omit the request key"), "{message}");
    assert!(message.contains("choose a new key"), "{message}");
}

#[test]
fn an_unusable_request_key_is_invalid_input_with_a_plain_range() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    for key in [String::new(), "k".repeat(257)] {
        let error = corpus
            .reserve(&key, "Q", "Keyed", "body", vec![], vec![])
            .unwrap_err();
        assert!(
            matches!(error, orbit_research_common::Error::InvalidInput(_)),
            "{error:?}"
        );
        assert!(error.to_string().contains("1-256 bytes"), "{error}");
        assert!(!error.to_string().contains('\u{2013}'), "{error}");
    }
}

#[test]
fn sequential_requests_get_distinct_ids_and_commits() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "one", "First", "one");
    let second = reserve_q(&corpus, "two", "Second", "two");
    assert_eq!(first.id, "Q001");
    assert_eq!(second.id, "Q002");
    assert_ne!(first.commit, second.commit);
    assert_eq!(corpus.snapshot().unwrap().records.len(), 2);
}

#[test]
fn concurrent_requests_are_serialized_and_get_distinct_ids() {
    let temp = fixture();
    let root = Arc::new(PathBuf::from(temp.path()));
    let mut workers = Vec::new();
    for (key, title) in [("parallel-a", "Parallel A"), ("parallel-b", "Parallel B")] {
        let root = Arc::clone(&root);
        workers.push(thread::spawn(move || {
            let corpus = Corpus::open(&root).unwrap();
            reserve_q(&corpus, key, title, "parallel body")
        }));
    }
    let first = workers.remove(0).join().unwrap();
    let second = workers.remove(0).join().unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(
        [first.id.as_str(), second.id.as_str()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        ["Q001", "Q002"].into_iter().collect()
    );
    assert_eq!(
        Corpus::open(&root)
            .unwrap()
            .snapshot()
            .unwrap()
            .records
            .len(),
        2
    );
}

#[test]
fn dirty_checkout_is_rejected_without_clobbering_existing_edits() {
    let temp = fixture();
    fs::write(temp.path().join("notes.txt"), "baseline\n").unwrap();
    git(temp.path(), &["add", "notes.txt"]);
    git(temp.path(), &["commit", "-q", "-m", "notes"]);
    fs::write(temp.path().join("notes.txt"), "Daniel's existing edit\n").unwrap();
    let before = fs::read_to_string(temp.path().join("notes.txt")).unwrap();

    let corpus = Corpus::open(temp.path()).unwrap();
    let error = corpus
        .reserve("dirty", "Q", "Should fail", "body", vec![], vec![])
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("clean corpus integration checkout"),
        "{message}"
    );
    // The refusal lists what is dirty, in `git status --porcelain` form.
    assert!(
        message.contains("\n   M notes.txt") || message.contains("\n  M notes.txt"),
        "{message}"
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("notes.txt")).unwrap(),
        before
    );
    assert_eq!(corpus.snapshot().unwrap().records.len(), 0);
}

#[test]
fn the_dirty_path_list_is_capped_and_explains_plugin_scratch() {
    let temp = fixture();
    for number in 0..13 {
        fs::write(temp.path().join(format!("stray-{number:02}.txt")), "x").unwrap();
    }
    fs::create_dir(temp.path().join(".orbit-research-tmp")).unwrap();
    fs::write(
        temp.path()
            .join(".orbit-research-tmp/research-acceptance-1.json"),
        "{}",
    )
    .unwrap();
    let corpus = Corpus::open(temp.path()).unwrap();
    let message = corpus
        .reserve("dirty", "Q", "Should fail", "body", vec![], vec![])
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("14 paths with uncommitted changes"),
        "{message}"
    );
    assert!(message.contains("?? .orbit-research-tmp/"), "{message}");
    assert!(message.contains("+4 more"), "{message}");
    assert!(message.contains("stray-08.txt"), "{message}");
    assert!(!message.contains("stray-12.txt"), "{message}");
    assert!(
        message.contains("workspace prepare-operations"),
        "{message}"
    );
}

#[test]
fn r_reservation_creates_stub_manifest_and_canonical_layout() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let reservation = corpus
        .reserve(
            "research-1",
            "R",
            "A study",
            "Question under study",
            vec!["lab".into()],
            vec![],
        )
        .unwrap();
    assert_eq!(reservation.id, "R001");
    let root = temp.path().join("research/R001-a-study");
    assert_eq!(
        fs::read_to_string(root.join("data/manifest.json")).unwrap(),
        "{\"inputs\":[]}\n"
    );
    assert!(root.join("code").is_dir());
    assert!(root.join("artifacts").is_dir());
    let snapshot = corpus.snapshot().unwrap();
    assert_eq!(snapshot.records[0].kind, "R");
    assert_eq!(snapshot.records[0].id, "R001");
}

fn revision_fixture() -> TempDir {
    let temp = fixture();
    for directory in ["questions", "hypotheses", "theories", "research"] {
        fs::write(temp.path().join(directory).join(".gitkeep"), "").unwrap();
    }
    fs::write(
        temp.path().join("questions/Q001-original.md"),
        "---\nid: Q001\ntitle: Original\nstatus: open\ntags: [initial]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []\n---\nQuestion text.\n",
    )
    .unwrap();
    git(temp.path(), &["add", "."]);
    git(temp.path(), &["commit", "-q", "-m", "question fixture"]);
    temp
}

#[test]
fn valid_question_edit_updates_content_and_preserves_frozen_path() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    let revision = corpus
        .revise_question(
            "Q001",
            &old,
            Some("A changed title"),
            Some("A changed question body."),
            Some(vec!["updated".into()]),
        )
        .unwrap();

    assert_eq!(revision.id, "Q001");
    assert_eq!(revision.path, "questions/Q001-original.md");
    assert_eq!(
        git(temp.path(), &["diff", "HEAD^", "--name-only"]),
        revision.path
    );
    let record = &corpus.snapshot().unwrap().records[0];
    assert_eq!(record.path, revision.path);
    assert_eq!(record.metadata["title"], "A changed title");
    assert_eq!(record.metadata["slug"], "original");
    assert_eq!(record.metadata["tags"], serde_json::json!(["updated"]));
    assert!(record.body.contains("A changed question body."));
}

#[test]
fn stale_blob_is_refused_before_writing() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    corpus
        .revise_question(
            "Q001",
            &old,
            Some("First edit"),
            Some("body"),
            Some(vec!["one".into()]),
        )
        .unwrap();
    let error = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Stale edit"),
            Some("body"),
            Some(vec!["two".into()]),
        )
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("Q001 has changed since you read it"),
        "{message}"
    );
    assert!(
        message.contains("run `research show --id Q001` again and use its `git_blob`"),
        "{message}"
    );
    let record = &corpus.snapshot().unwrap().records[0];
    assert_eq!(record.metadata["title"], "First edit");
    assert!(!git(temp.path(), &["status", "--porcelain"]).contains("Q001"));
}

#[test]
fn only_questions_are_editable() {
    let temp = revision_fixture();
    fs::write(
        temp.path().join("hypotheses/H001-h.md"),
        "---\nid: H001\ntitle: H\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nrevision: 1\nassessments: []\n---\nH\n",
    )
    .unwrap();
    fs::write(
        temp.path().join("theories/T001-t.md"),
        "---\nid: T001\ntitle: T\nstatus: active\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nclaims: []\nsupersedes: []\n---\nT\n",
    )
    .unwrap();
    git(temp.path(), &["add", "."]);
    git(temp.path(), &["commit", "-q", "-m", "more records"]);
    let corpus = Corpus::open(temp.path()).unwrap();
    for id in ["H001", "T001"] {
        let error = corpus
            .revise_question(id, "unused", Some("Edit"), Some("body"), Some(vec![]))
            .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("revise-question edits questions only")
                && message.contains(&format!("edit it with `research revise --id {id}`")),
            "{id}: {message}"
        );
        assert!(
            matches!(error, orbit_research_common::Error::InvalidInput(_)),
            "{id}: {error:?}"
        );
    }
}

#[test]
fn linked_worktree_cannot_revise_canonical_question() {
    let temp = revision_fixture();
    let linked_parent = tempfile::tempdir().expect("worktree parent");
    let linked = linked_parent.path().join("linked");
    git(
        temp.path(),
        &[
            "worktree",
            "add",
            "--detach",
            linked.to_str().expect("path"),
        ],
    );
    let corpus = Corpus::open(&linked).expect("linked corpus");
    let blob = corpus.snapshot().expect("snapshot").records[0]
        .git_blob
        .clone();
    let error = corpus
        .revise_question("Q001", &blob, Some("Changed"), Some("Text"), Some(vec![]))
        .expect_err("linked revision must refuse");
    assert!(error.to_string().contains("primary integration checkout"));
    assert!(git(&linked, &["status", "--porcelain"]).is_empty());
}

#[test]
fn hypothesis_revision_is_a_plain_yaml_integer() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).expect("corpus");
    let reservation = corpus
        .reserve(
            "hypothesis",
            "H",
            "A hypothesis",
            "Statement",
            vec![],
            vec![],
        )
        .expect("reserve hypothesis");
    let text = fs::read_to_string(temp.path().join(reservation.path)).expect("record");
    let frontmatter = text.split("---").nth(1).expect("frontmatter");
    let yaml: serde_yaml::Value = serde_yaml::from_str(frontmatter).expect("plain YAML");
    assert_eq!(yaml["revision"].as_u64(), Some(1));
    assert!(!text.contains("$serde_json"));
}

#[cfg(unix)]
fn install_failing_pre_commit(root: &Path) -> PathBuf {
    install_pre_commit(
        root,
        "#!/bin/sh\necho hook-refusal-stdout\necho hook-refusal-marker >&2\nexit 1\n",
    )
}

#[cfg(unix)]
fn install_pre_commit(root: &Path, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let hooks = root.join(".git/test-hooks");
    fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    fs::write(&hook, script).unwrap();
    let mut permissions = fs::metadata(&hook).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).unwrap();
    git(root, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    hook
}

#[cfg(unix)]
#[test]
fn failed_question_commit_rolls_back_and_identical_retry_succeeds() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    let original = fs::read(temp.path().join("questions/Q001-original.md")).unwrap();
    let hook = install_failing_pre_commit(temp.path());

    let error = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Retryable edit"),
            Some("Body with trailing spaces.  "),
            Some(vec!["retry".into()]),
        )
        .unwrap_err();
    assert!(error.to_string().contains("hook-refusal-marker"), "{error}");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert_eq!(
        fs::read(temp.path().join("questions/Q001-original.md")).unwrap(),
        original
    );

    fs::remove_file(hook).unwrap();
    let revision = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Retryable edit"),
            Some("Body with trailing spaces.  "),
            Some(vec!["retry".into()]),
        )
        .unwrap();
    assert_eq!(revision.commit, git(temp.path(), &["rev-parse", "HEAD"]));
    assert!(
        fs::read_to_string(temp.path().join(&revision.path))
            .unwrap()
            .contains("Retryable edit")
    );
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[cfg(unix)]
#[test]
fn failed_capture_reports_hook_output_and_leaves_clean_corpus_for_other_writes() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let hook = install_failing_pre_commit(temp.path());
    let head = git(temp.path(), &["rev-parse", "HEAD"]);

    let error = corpus
        .reserve(
            "hook-refused",
            "Q",
            "Refused question",
            "body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    assert!(error.to_string().contains("hook-refusal-marker"), "{error}");
    assert!(error.to_string().contains("hook-refusal-stdout"), "{error}");
    assert!(
        error
            .to_string()
            .contains("repeat the same command to try again"),
        "{error}"
    );
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
    assert!(git(temp.path(), &["diff", "--cached", "--name-only"]).is_empty());
    assert!(
        fs::read_dir(temp.path().join("questions"))
            .unwrap()
            .next()
            .is_none()
    );
    assert!(read_intent_path(temp.path()).is_none());
    assert_eq!(corpus.snapshot().unwrap().records.len(), 0);

    fs::remove_file(hook).unwrap();
    let other = reserve_q(&corpus, "other-write", "Other question", "other");
    assert_eq!(other.id, "Q001");
    let retry = reserve_q(&corpus, "hook-refused", "Refused question", "body");
    assert_eq!(retry.id, "Q002");
    assert_eq!(
        reserve_q(&corpus, "hook-refused", "Refused question", "body").commit,
        retry.commit
    );
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[cfg(unix)]
#[test]
fn failed_research_reservation_rolls_back_readme_and_manifest() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let hook = install_failing_pre_commit(temp.path());
    let error = corpus
        .reserve(
            "hook-refused-r",
            "R",
            "Refused study",
            "question",
            vec![],
            vec![],
        )
        .unwrap_err();
    assert!(error.to_string().contains("hook-refusal-marker"), "{error}");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert_eq!(corpus.snapshot().unwrap().records.len(), 0);

    fs::remove_file(hook).unwrap();
    let reservation = corpus
        .reserve(
            "hook-refused-r",
            "R",
            "Refused study",
            "question",
            vec![],
            vec![],
        )
        .unwrap();
    assert_eq!(reservation.id, "R001");
    assert_eq!(corpus.snapshot().unwrap().records.len(), 1);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn failed_add_rolls_back_even_when_the_index_is_locked() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let lock = temp.path().join(".git/index.lock");
    fs::write(&lock, "external lock").unwrap();

    let error = corpus
        .reserve(
            "add-refused",
            "Q",
            "Refused add",
            "body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("git add failed"), "{error}");
    assert!(error.contains("The write was rolled back"), "{error}");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert!(read_intent_path(temp.path()).is_none());
    assert_eq!(fs::read_to_string(lock).unwrap(), "external lock");
}

#[cfg(unix)]
#[test]
fn failed_commit_preserves_a_hooks_conflicting_staged_edit() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    install_pre_commit(
        temp.path(),
        "#!/bin/sh\nset -eu\nblob=$(printf 'external staged edit' | git hash-object -w --stdin)\ngit update-index --cacheinfo \"100644,$blob,questions/Q001-refused-question.md\"\nexit 1\n",
    );

    let error = corpus
        .reserve(
            "hook-conflict",
            "Q",
            "Refused question",
            "body",
            vec![],
            vec![],
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("conflicting edits"), "{error}");
    assert_eq!(
        git(
            temp.path(),
            &["show", ":questions/Q001-refused-question.md"]
        ),
        "external staged edit"
    );
    assert!(read_intent_path(temp.path()).is_some());
}

#[test]
fn conflicting_edit_after_crash_before_commit_is_preserved_and_refused() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    // Simulate a crash after files were written and before the commit:
    // an unfinished intent, its bytes unstaged in the working tree.
    corpus
        .revise_question(
            "Q001",
            &old,
            Some("Pending edit"),
            Some("body"),
            Some(vec!["retry".into()]),
        )
        .unwrap();
    clear_reservation_result(temp.path());
    git(temp.path(), &["reset", "--soft", "HEAD^"]);
    git(
        temp.path(),
        &["reset", "-q", "--", "questions/Q001-original.md"],
    );

    let path = temp.path().join("questions/Q001-original.md");
    let conflicting = b"external edit with exact bytes  \n\n";
    fs::write(&path, conflicting).unwrap();
    let error = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Pending edit"),
            Some("body"),
            Some(vec!["retry".into()]),
        )
        .unwrap_err();
    assert!(error.to_string().contains("conflicting"), "{error}");
    assert_eq!(fs::read(path).unwrap(), conflicting);
}

fn read_intent_path(root: &Path) -> Option<PathBuf> {
    fs::read_dir(root.join(".git/orbit-research-writer"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
}

fn clear_reservation_result(root: &Path) -> PathBuf {
    let intent_path = read_intent_path(root).unwrap();
    let mut intent: serde_json::Value =
        serde_json::from_slice(&fs::read(&intent_path).unwrap()).unwrap();
    intent["reservation"] = serde_json::Value::Null;
    fs::write(&intent_path, serde_json::to_vec(&intent).unwrap()).unwrap();
    intent_path
}

#[test]
fn retry_recovers_question_committed_before_receipt_was_saved() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "recover-q-success", "Recovery", "exact body");
    clear_reservation_result(temp.path());

    let recovered = reserve_q(&corpus, "recover-q-success", "Recovery", "exact body");
    assert_eq!(recovered.id, first.id);
    assert_eq!(recovered.path, first.path);
    assert_eq!(recovered.commit, first.commit);
    assert_eq!(recovered.request_digest, first.request_digest);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn retry_recovers_research_committed_before_receipt_was_saved() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = corpus
        .reserve(
            "recover-r-success",
            "R",
            "Recovery study",
            "question",
            vec!["recovery".into()],
            vec![],
        )
        .unwrap();
    clear_reservation_result(temp.path());

    let recovered = corpus
        .reserve(
            "recover-r-success",
            "R",
            "Recovery study",
            "question",
            vec!["recovery".into()],
            vec![],
        )
        .unwrap();
    assert_eq!(recovered.id, first.id);
    assert_eq!(recovered.path, first.path);
    assert_eq!(recovered.commit, first.commit);
    assert_eq!(recovered.request_digest, first.request_digest);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn retry_recovers_commit_buried_under_a_later_commit() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "buried-commit", "Buried", "exact body");
    clear_reservation_result(temp.path());
    // A later, unrelated commit lands on top before the intent finished.
    fs::write(temp.path().join("notes.txt"), "later\n").unwrap();
    git(temp.path(), &["add", "notes.txt"]);
    git(temp.path(), &["commit", "-q", "-m", "later commit"]);

    let recovered = reserve_q(&corpus, "buried-commit", "Buried", "exact body");
    assert!(recovered.replayed);
    assert_eq!(recovered.id, first.id);
    assert_eq!(recovered.commit, first.commit);
    assert_ne!(recovered.commit, git(temp.path(), &["rev-parse", "HEAD"]));
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "3");
    assert_eq!(corpus.snapshot().unwrap().records.len(), 1);
}

#[test]
fn stale_intent_without_commit_on_clean_advanced_tree_runs_as_new() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    // Manufacture an unfinished intent that never produced a commit,
    // as a previous build or a manual `git reset --hard` would leave it.
    reserve_q(&corpus, "stale-intent", "Stale question", "body");
    clear_reservation_result(temp.path());
    git(temp.path(), &["reset", "--hard", "-q", "HEAD^"]);
    // `reset --hard` removes the now-empty record directory with the file.
    for directory in ["questions", "hypotheses", "theories", "research"] {
        fs::create_dir_all(temp.path().join(directory)).unwrap();
    }
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    // Another write advances HEAD and takes the first ID.
    let other = reserve_q(&corpus, "advancing-write", "Advancing", "other");
    assert_eq!(other.id, "Q001");

    // A Git setting that hides untracked files must not make the tree clean.
    git(temp.path(), &["config", "status.showUntrackedFiles", "no"]);
    let note = temp.path().join("pending.txt");
    fs::write(&note, "external edit").unwrap();
    let error = corpus
        .reserve(
            "stale-intent",
            "Q",
            "Stale question",
            "body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("manual reconciliation"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), "external edit");
    fs::remove_file(note).unwrap();

    let fresh = reserve_q(&corpus, "stale-intent", "Stale question", "body");
    assert_eq!(fresh.id, "Q002");
    assert_eq!(corpus.snapshot().unwrap().records.len(), 2);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn crash_after_files_written_before_commit_is_completed_by_retry() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "crash-before-commit", "Crashed", "exact body");
    let bytes = fs::read(temp.path().join(&first.path)).unwrap();
    // Simulate the crash: unfinished intent, files written, no commit.
    clear_reservation_result(temp.path());
    git(temp.path(), &["reset", "--soft", "HEAD^"]);
    git(temp.path(), &["reset", "-q", "--", &first.path]);

    let recovered = reserve_q(&corpus, "crash-before-commit", "Crashed", "exact body");
    assert_eq!(recovered.id, first.id);
    assert_eq!(recovered.path, first.path);
    assert_eq!(fs::read(temp.path().join(&first.path)).unwrap(), bytes);
    assert_eq!(corpus.snapshot().unwrap().records.len(), 1);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());

    let replayed = reserve_q(&corpus, "crash-before-commit", "Crashed", "exact body");
    assert_eq!(replayed.commit, recovered.commit);
}

#[test]
fn portable_reservation_and_revision_retry_after_receipt_loss() {
    let research = fixture();
    let corpus = Corpus::open(research.path()).unwrap();
    let first = corpus
        .reserve(
            "portable-research",
            "R",
            "Portable study",
            "question",
            vec![],
            vec![],
        )
        .unwrap();
    let intent_path = research.path().join(".git/orbit-research-writer");
    let intent = fs::read_dir(intent_path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .unwrap();
    let intent: serde_json::Value = serde_json::from_slice(&fs::read(intent).unwrap()).unwrap();
    assert_eq!(intent["path"], "research/R001-portable-study/README.md");
    assert_eq!(intent["files"][0]["path"], intent["path"]);
    assert_eq!(
        intent["files"][1]["path"],
        "research/R001-portable-study/data/manifest.json"
    );
    assert!(
        research
            .path()
            .join("research/R001-portable-study/data/manifest.json")
            .is_file()
    );
    clear_reservation_result(research.path());
    let retried = corpus
        .reserve(
            "portable-research",
            "R",
            "Portable study",
            "question",
            vec![],
            vec![],
        )
        .unwrap();
    assert_eq!(retried.commit, first.commit);
    assert_eq!(git(research.path(), &["rev-list", "--count", "HEAD"]), "2");

    let questions = revision_fixture();
    let corpus = Corpus::open(questions.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    let first = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Portable edit"),
            Some("new body"),
            Some(vec![]),
        )
        .unwrap();
    let intent_path = clear_reservation_result(questions.path());
    let intent: serde_json::Value =
        serde_json::from_slice(&fs::read(intent_path).unwrap()).unwrap();
    assert_eq!(intent["path"], "questions/Q001-original.md");
    assert_eq!(intent["files"][0]["path"], intent["path"]);
    let retried = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Portable edit"),
            Some("new body"),
            Some(vec![]),
        )
        .unwrap();
    assert_eq!(retried.commit, first.commit);
    assert_eq!(git(questions.path(), &["rev-list", "--count", "HEAD"]), "3");
    assert!(
        fs::read_to_string(questions.path().join(&first.path))
            .unwrap()
            .contains("new body")
    );
}

#[test]
fn retry_normalizes_older_revision_intent_paths() {
    let questions = revision_fixture();
    let corpus = Corpus::open(questions.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    let first = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Portable edit"),
            Some("new body"),
            Some(vec![]),
        )
        .unwrap();
    let intent_path = clear_reservation_result(questions.path());
    let mut intent: serde_json::Value =
        serde_json::from_slice(&fs::read(&intent_path).unwrap()).unwrap();
    let native_path = "questions\\Q001-original.md";
    intent["path"] = native_path.into();
    intent["files"][0]["path"] = native_path.into();
    fs::write(&intent_path, serde_json::to_vec(&intent).unwrap()).unwrap();

    let retried = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Portable edit"),
            Some("new body"),
            Some(vec![]),
        )
        .unwrap();
    assert_eq!(retried.commit, first.commit);
    assert_eq!(retried.path, "questions/Q001-original.md");
    let intent: serde_json::Value =
        serde_json::from_slice(&fs::read(intent_path).unwrap()).unwrap();
    assert_eq!(intent["path"], retried.path);
    assert_eq!(intent["files"][0]["path"], retried.path);
}

#[test]
fn retry_refuses_unrelated_staged_path() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    reserve_q(&corpus, "unrelated-staged", "Own record", "body");
    clear_reservation_result(temp.path());
    git(temp.path(), &["reset", "--soft", "HEAD^"]);
    fs::write(temp.path().join("unrelated.txt"), "external staged edit\n").unwrap();
    git(temp.path(), &["add", "--", "unrelated.txt"]);

    let error = corpus
        .reserve(
            "unrelated-staged",
            "Q",
            "Own record",
            "body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Unrelated staged changes appeared; refusing commit"
    );
    assert_eq!(
        git(temp.path(), &["show", ":unrelated.txt"]),
        "external staged edit"
    );
}

#[test]
fn reservation_recovery_compares_exact_record_bytes() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let reservation = reserve_q(&corpus, "recover-q", "Recovery", "exact body");
    clear_reservation_result(temp.path());

    let path = temp.path().join(&reservation.path);
    let mut changed = fs::read(&path).unwrap();
    changed.extend_from_slice(b"  \n");
    fs::write(&path, &changed).unwrap();
    git(temp.path(), &["add", "--", &reservation.path]);
    git(temp.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let error = corpus
        .reserve(
            "recover-q",
            "Q",
            "Recovery",
            "exact body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    assert!(error.to_string().contains("content differs"));
    assert_eq!(fs::read(path).unwrap(), changed);
}

#[test]
fn research_reservation_recovery_validates_the_exact_manifest_bytes() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let reservation = corpus
        .reserve(
            "recover-r",
            "R",
            "Recovery study",
            "question",
            vec!["recovery".into()],
            vec![],
        )
        .unwrap();
    clear_reservation_result(temp.path());

    let directory = Path::new(&reservation.path).parent().unwrap();
    let manifest_relative = directory.join("data/manifest.json");
    let manifest = temp.path().join(&manifest_relative);
    let changed = b"{\"inputs\":[]}  \n";
    fs::write(&manifest, changed).unwrap();
    git(
        temp.path(),
        &["add", "--", manifest_relative.to_str().unwrap()],
    );
    git(temp.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let error = corpus
        .reserve(
            "recover-r",
            "R",
            "Recovery study",
            "question",
            vec!["recovery".into()],
            vec![],
        )
        .unwrap_err();
    assert!(error.to_string().contains("manifest"));
    assert_eq!(fs::read(manifest).unwrap(), changed);
}

#[test]
fn retry_preserves_conflicting_index_even_when_working_file_matches_intent() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    // Simulate a crash before the receipt was saved: unfinished intent,
    // HEAD back at the intent's parent, its bytes staged.
    corpus
        .revise_question(
            "Q001",
            &old,
            Some("Pending edit"),
            Some("body"),
            Some(vec![]),
        )
        .unwrap();
    clear_reservation_result(temp.path());
    git(temp.path(), &["reset", "--soft", "HEAD^"]);
    let relative = "questions/Q001-original.md";
    let path = temp.path().join(relative);
    let intended = fs::read(&path).unwrap();
    fs::write(&path, "external staged edit\n").unwrap();
    git(temp.path(), &["add", "--", relative]);
    fs::write(&path, intended).unwrap();
    let error = corpus
        .revise_question(
            "Q001",
            &old,
            Some("Pending edit"),
            Some("body"),
            Some(vec![]),
        )
        .unwrap_err();
    assert!(error.to_string().contains("Staged path"), "{error}");
    assert_eq!(
        git(temp.path(), &["show", ":questions/Q001-original.md"]),
        "external staged edit"
    );
}

#[test]
fn older_research_intent_without_file_list_recovers_original_receipt() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = corpus
        .reserve("legacy-r", "R", "Legacy study", "question", vec![], vec![])
        .unwrap();
    let intent_path = clear_reservation_result(temp.path());
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&intent_path).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("files");
    fs::write(&intent_path, serde_json::to_vec(&value).unwrap()).unwrap();
    let retry = corpus
        .reserve("legacy-r", "R", "Legacy study", "question", vec![], vec![])
        .unwrap();
    assert_eq!(retry.commit, first.commit);
    assert_eq!(retry.id, first.id);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn malformed_intent_is_reported_and_preserved_without_reallocation() {
    let temp = fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let first = reserve_q(&corpus, "damaged", "Question", "body");
    let path = clear_reservation_result(temp.path());
    fs::write(&path, b"{\"request_digest\":").unwrap();
    let error = corpus
        .reserve(
            "damaged",
            "Q",
            "Question",
            "body",
            vec!["capture".into()],
            vec![],
        )
        .unwrap_err();
    assert!(error.to_string().contains("Incomplete write intent"));
    assert!(error.to_string().contains(path.to_str().unwrap()));
    assert_eq!(fs::read(&path).unwrap(), b"{\"request_digest\":");
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), first.commit);
}

/// A hypothesis and a delivered research result that tests it.
fn hypothesis_fixture() -> TempDir {
    let temp = revision_fixture();
    fs::write(temp.path().join("hypotheses/H001-claim.md"), HYPOTHESIS).unwrap();
    let research = temp.path().join("research/R001-study");
    fs::create_dir_all(research.join("data")).unwrap();
    fs::write(
        research.join("README.md"),
        "---\nid: R001\ntitle: Study\nstatus: done\ntags: []\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\ntests: [H001]\n---\n\n## Result\n\nThe run succeeded but its controls failed.\n",
    )
    .unwrap();
    fs::write(research.join("data/manifest.json"), "{\"inputs\":[]}\n").unwrap();
    git(temp.path(), &["add", "."]);
    git(temp.path(), &["commit", "-q", "-m", "hypothesis fixture"]);
    temp
}

fn blob(corpus: &Corpus, id: &str) -> String {
    corpus
        .snapshot()
        .unwrap()
        .records
        .into_iter()
        .find(|record| record.id == id)
        .unwrap()
        .git_blob
}

fn metadata(corpus: &Corpus, id: &str) -> serde_json::Value {
    corpus
        .snapshot()
        .unwrap()
        .records
        .into_iter()
        .find(|record| record.id == id)
        .unwrap()
        .metadata
}

fn statement(body: &str) -> Edit {
    Edit {
        body: Some(body.into()),
        ..Edit::default()
    }
}

fn assessment(verdict: &str) -> Assessment {
    Assessment {
        research: "R001".into(),
        revision: 1,
        verdict: verdict.into(),
        strength: "suggestive".into(),
        note: Some("controls failed".into()),
    }
}

#[test]
fn primary_revise_commits_a_hypothesis_revision_bump() {
    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let outcome = corpus
        .revise(
            "H001",
            &blob(&corpus, "H001"),
            &statement("## The claim\n\nSharper."),
        )
        .unwrap();
    let WriteOutcome::Primary(reservation) = outcome else {
        panic!("primary checkout must write in primary mode");
    };
    assert_eq!(reservation.commit, git(temp.path(), &["rev-parse", "HEAD"]));
    assert_eq!(metadata(&corpus, "H001")["revision"], 2);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn stale_revise_refuses_untouched_and_identical_retry_adopts() {
    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = blob(&corpus, "H001");
    let first = corpus.revise("H001", &old, &statement("First.")).unwrap();
    let head = git(temp.path(), &["rev-parse", "HEAD"]);
    let before = fs::read(temp.path().join("hypotheses/H001-claim.md")).unwrap();

    let error = corpus
        .revise("H001", &old, &statement("Second."))
        .unwrap_err();
    assert!(matches!(error, Error::Conflict(_)), "{error}");
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert_eq!(
        fs::read(temp.path().join("hypotheses/H001-claim.md")).unwrap(),
        before
    );

    let retried = corpus.revise("H001", &old, &statement("First.")).unwrap();
    let mut retried = serde_json::to_value(&retried).unwrap();
    assert_eq!(retried["replayed"], true);
    retried.as_object_mut().unwrap().remove("replayed");
    assert_eq!(retried, serde_json::to_value(&first).unwrap());
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
}

#[test]
fn a_request_repeated_after_the_record_went_back_is_a_new_write() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let tag = |blob: &str, tag: &str| {
        corpus
            .revise_question("Q001", blob, None, None, Some(vec![tag.into()]))
            .unwrap()
    };
    // Start from bytes the writer rendered, so going back reproduces them.
    let start = tag(&blob(&corpus, "Q001"), "a").git_blob;
    let first = tag(&start, "x");
    assert!(!first.replayed);

    // An identical retry while the record still holds that write replays it.
    let retried = tag(&start, "x");
    assert!(retried.replayed);
    assert_eq!(retried.commit, first.commit);

    // An ordinary write takes the record back to the starting bytes.
    assert_eq!(tag(&first.git_blob, "a").git_blob, start);

    // The first request again starts from the same blob, so it has the same
    // key. It must change the record, not answer with the undone write.
    let again = tag(&start, "x");
    assert!(!again.replayed);
    assert_ne!(again.commit, first.commit);
    assert_eq!(again.commit, git(temp.path(), &["rev-parse", "HEAD"]));
    assert_eq!(metadata(&corpus, "Q001")["tags"], serde_json::json!(["x"]));
    assert_eq!(blob(&corpus, "Q001"), again.git_blob);
    assert!(tag(&start, "x").replayed);
}

#[test]
fn primary_revise_leaves_research_results_to_their_run() {
    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let error = corpus
        .revise("R001", &blob(&corpus, "R001"), &statement("Rewritten."))
        .unwrap_err();
    assert!(matches!(error, Error::Refused(_)), "{error}");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn assess_requires_acceptance_and_appends_in_order() {
    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let head = git(temp.path(), &["rev-parse", "HEAD"]);
    let error = corpus
        .assess(
            "H001",
            &blob(&corpus, "H001"),
            &assessment("supports"),
            |snapshot| {
                Err(Error::Invalid(format!(
                    "{} has no acceptance record",
                    snapshot.records[0].id
                )))
            },
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("no acceptance record"),
        "{error}"
    );
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());

    corpus
        .assess(
            "H001",
            &blob(&corpus, "H001"),
            &assessment("inconclusive"),
            |_| Ok(()),
        )
        .unwrap();
    let first = metadata(&corpus, "H001")["assessments"][0].clone();
    corpus
        .assess(
            "H001",
            &blob(&corpus, "H001"),
            &assessment("refutes"),
            |_| Ok(()),
        )
        .unwrap();
    let after = metadata(&corpus, "H001");
    let entries = after["assessments"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], first);
    assert_eq!(entries[0]["verdict"], "inconclusive");
    assert_eq!(entries[1]["verdict"], "refutes");
    assert_eq!(after["status"], "refuted");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn assess_refuses_a_revision_the_hypothesis_never_had() {
    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let mut future = assessment("supports");
    future.revision = 2;
    let error = corpus
        .assess("H001", &blob(&corpus, "H001"), &future, |_| Ok(()))
        .unwrap_err();
    assert!(error.to_string().contains("has no revision 2"), "{error}");
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn an_unchanged_revision_commits_nothing_and_says_so() {
    let temp = revision_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = corpus.snapshot().unwrap().records[0].git_blob.clone();
    let first = corpus
        .revise_question("Q001", &old, None, Some("A fresh body."), None)
        .unwrap();
    assert!(first.changed);
    let commits = git(temp.path(), &["rev-list", "--count", "HEAD"]);
    // A different request (the blob moved) that asks for what is already there.
    let again = corpus
        .revise_question("Q001", &first.git_blob, None, Some("A fresh body."), None)
        .unwrap();
    assert!(!again.changed);
    assert_eq!(again.commit, first.commit);
    assert_eq!(again.git_blob, first.git_blob);
    assert_eq!(git(temp.path(), &["rev-list", "--count", "HEAD"]), commits);
    assert_eq!(serde_json::to_value(&again).unwrap()["changed"], false);
}

#[cfg(unix)]
#[test]
fn writer_lock_rejects_symlinks_and_creates_private_regular_files() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("outside");
    let link = temp.path().join("lock");
    symlink(&target, &link).unwrap();
    assert!(lock_at(&link).is_err());
    assert!(!target.exists());
    std::fs::remove_file(&link).unwrap();
    let lock = lock_at(&link).unwrap();
    assert!(lock.metadata().unwrap().is_file());
    assert_eq!(lock.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    drop(lock);
    assert!(lock_at(temp.path()).is_err());

    // A second name for someone else's file is locked but never written.
    fs::write(&target, b"keep").unwrap();
    fs::remove_file(&link).unwrap();
    fs::hard_link(&target, &link).unwrap();
    drop(lock_at(&link).unwrap());
    assert_eq!(fs::read(&target).unwrap(), b"keep");
}

#[cfg(unix)]
fn lock_at(path: &Path) -> crate::Result<fs::File> {
    crate::writer::exclusive_lock(path, WriteMode::Primary, crate::writer::LOCK_DEADLINE)
}

#[test]
fn a_contended_primary_write_times_out_naming_the_holder_and_succeeds_after_release() {
    let temp = hypothesis_fixture();
    let mut corpus = Corpus::open(temp.path()).unwrap();
    assert_eq!(corpus.lock_deadline, crate::writer::LOCK_DEADLINE);
    corpus.lock_deadline = Duration::from_millis(30);
    let old = blob(&corpus, "H001");
    let head = git(temp.path(), &["rev-parse", "HEAD"]);
    let state = temp.path().join(".git/orbit-research-writer");
    fs::create_dir_all(&state).unwrap();
    let holder =
        crate::writer::exclusive_lock(&state.join("lock"), WriteMode::Primary, Duration::ZERO)
            .unwrap();
    let entries = || fs::read_dir(&state).unwrap().count();
    let saved = entries();
    let edit = Edit {
        title: Some("Sharper claim".into()),
        ..Edit::default()
    };
    let reserve = || corpus.reserve("held", "Q", "Held", "body", vec![], vec![]);
    let revise = || corpus.revise("H001", &old, &edit);
    let assess = || corpus.assess("H001", &old, &assessment("inconclusive"), |_| Ok(()));

    for error in [
        reserve().unwrap_err(),
        revise().unwrap_err(),
        corpus
            .revise_question("H001", &old, Some("Other"), None, None)
            .unwrap_err(),
        assess().unwrap_err(),
    ] {
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("after waiting 30ms"), "{message}");
        assert!(message.contains("Retry the same request"), "{message}");
        // Windows denies reads of a locked file, so the record is unix-only.
        #[cfg(unix)]
        assert!(
            message.contains(&format!("process {} (primary write)", std::process::id())),
            "{message}"
        );
    }
    assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    assert_eq!(entries(), saved, "no intent saved");

    holder.unlock().expect("holder releases lock");
    drop(holder);
    assert!(!reserve().unwrap().replayed);
    assert!(reserve().unwrap().replayed);
    assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[cfg(unix)]
#[test]
fn primary_writer_requires_an_ordinary_journal_directory() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = hypothesis_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();
    let old = blob(&corpus, "H001");
    let head = git(temp.path(), &["rev-parse", "HEAD"]);
    let journal = temp.path().join(".git/orbit-research-writer");
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("keep"), b"existing").unwrap();
    let edit = Edit {
        title: Some("Sharper claim".into()),
        ..Edit::default()
    };
    let assert_refused = || {
        for error in [
            corpus
                .reserve("journal", "Q", "Journal", "body", vec![], vec![])
                .unwrap_err(),
            corpus.revise("H001", &old, &edit).unwrap_err(),
            corpus
                .assess("H001", &old, &assessment("inconclusive"), |_| Ok(()))
                .unwrap_err(),
        ] {
            assert!(matches!(error, Error::Refused(_)), "{error:?}");
            assert!(
                error.to_string().contains("not an ordinary directory"),
                "{error}"
            );
        }
        assert_eq!(git(temp.path(), &["rev-parse", "HEAD"]), head);
        assert!(git(temp.path(), &["status", "--porcelain"]).is_empty());
    };

    symlink(outside.path(), &journal).unwrap();
    assert_refused();
    assert_eq!(fs::read_link(&journal).unwrap(), outside.path());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    assert_eq!(fs::read(outside.path().join("keep")).unwrap(), b"existing");

    fs::remove_file(&journal).unwrap();
    let missing = outside.path().join("missing");
    symlink(&missing, &journal).unwrap();
    assert_refused();
    assert!(!missing.exists());

    fs::remove_file(&journal).unwrap();
    fs::write(&journal, b"existing").unwrap();
    assert_refused();
    assert_eq!(fs::read(&journal).unwrap(), b"existing");

    fs::remove_file(&journal).unwrap();
    reserve_q(&corpus, "journal", "Journal", "body");
    assert_eq!(
        fs::metadata(&journal).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[cfg(unix)]
#[test]
fn atomic_replace_refuses_symlink_without_touching_target() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target");
    let link = temp.path().join("record");
    fs::write(&target, b"keep").unwrap();
    symlink(&target, &link).unwrap();
    assert!(crate::writer::atomic_write(&link, b"replacement", true).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"keep");
}

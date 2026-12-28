use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

use crate::corpus::Corpus;

const SCHEMA: &[u8] = include_bytes!("fixtures/schema.json");

const OPEN: &str = "title: T\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\n\
    updated: 2026-01-01\nanswered_by: []";

fn command(root: &Path, args: &[&str]) -> String {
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

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn record(root: &Path, relative: &str, frontmatter: &str, body: &str) {
    write(root, relative, &format!("---\n{frontmatter}\n---\n{body}"));
}

fn start_fixture() -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("_scripts")).unwrap();
    fs::write(root.join("_scripts/schema.json"), SCHEMA).unwrap();
    for directory in ["questions", "hypotheses", "theories", "research"] {
        fs::create_dir(root.join(directory)).unwrap();
    }
    temp
}

fn finish_fixture(temp: &TempDir) {
    let root = temp.path();
    command(root, &["init", "-q"]);
    command(root, &["config", "user.email", "tests@example.invalid"]);
    command(root, &["config", "user.name", "Corpus tests"]);
    command(root, &["add", "."]);
    command(root, &["commit", "-q", "-m", "fixture"]);
}

fn init_repository(root: &Path) {
    command(root, &["init", "-q"]);
}

#[test]
fn reports_unborn_head_with_corpus_path_and_workspace_guidance() {
    let temp = start_fixture();
    init_repository(temp.path());

    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    assert!(message.contains("Corpus has no commits"), "{message}");
    assert!(
        message.contains(&temp.path().display().to_string()),
        "{message}"
    );
    assert!(message.contains("rerunning workspace init"), "{message}");
    assert!(!message.contains("ambiguous argument 'HEAD'"), "{message}");
}

#[test]
fn reports_missing_corpus_contract_with_path() {
    let temp = tempfile::tempdir().unwrap();
    let error = match Corpus::open(temp.path()) {
        Ok(_) => panic!("missing schema must be rejected"),
        Err(error) => error,
    };
    let message = error.to_string();
    assert!(
        message.contains(&temp.path().display().to_string()),
        "{message}"
    );
    assert!(
        message.contains("_scripts/schema.json is missing"),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "`orbit-research workspace init {}`",
            temp.path().canonicalize().unwrap().display()
        )),
        "{message}"
    );
    assert!(!message.contains("No such file or directory"), "{message}");
}

#[test]
fn reports_non_git_corpus_with_path() {
    let temp = start_fixture();
    let error = match Corpus::open(temp.path()) {
        Ok(_) => panic!("non-Git corpus must be rejected"),
        Err(error) => error,
    };
    let message = error.to_string();
    assert!(
        message.contains(&temp.path().display().to_string()),
        "{message}"
    );
    assert!(message.contains("not a Git repository"), "{message}");
    assert!(!message.contains("not a git repository"), "{message}");
}

fn canonical_fixture() -> TempDir {
    let temp = start_fixture();
    let root = temp.path();
    record(
        root,
        "questions/Q001-why.md",
        "id: Q001\ntitle: Why\nstatus: answered\ntags: [logic, evidence]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-02\nanswered_by: [H001, R001]",
        "Question body.",
    );
    record(
        root,
        "hypotheses/H001-answer.md",
        "id: H001\ntitle: Answer\nstatus: supported\ntags: [evidence]\nderived_from: [Q001]\ncreated: 2026-01-01\nupdated: 2026-01-02\nrevision: 1\nassessments: []",
        "Hypothesis body.",
    );
    record(
        root,
        "theories/T001-model.md",
        "id: T001\ntitle: Model\nstatus: active\ntags: [logic]\nderived_from: [H001]\ncreated: 2026-01-01\nupdated: 2026-01-02\nclaims: [H001]\nsupersedes: []",
        "Theory body.",
    );
    record(
        root,
        "research/R001-run/README.md",
        "id: R001\ntitle: Run\nstatus: done\ntags: [measurement]\nderived_from: [Q001]\ncreated: 2026-01-01\nupdated: 2026-01-02\ntests: [H001]",
        "Research body.",
    );
    finish_fixture(&temp);
    temp
}

#[test]
fn reads_all_record_kinds_and_content_provenance() {
    let temp = canonical_fixture();
    let snapshot = Corpus::open(temp.path()).unwrap().snapshot().unwrap();

    assert_eq!(snapshot.records.len(), 4);
    assert_eq!(
        snapshot
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        ["H001", "Q001", "R001", "T001"]
    );
    assert_eq!(snapshot.tags, ["evidence", "logic", "measurement"]);
    assert_eq!(
        snapshot.revision,
        command(temp.path(), &["rev-parse", "HEAD"])
    );

    let question = snapshot
        .records
        .iter()
        .find(|record| record.id == "Q001")
        .unwrap();
    assert_eq!(question.kind, "Q");
    assert_eq!(question.path, "questions/Q001-why.md");
    assert_eq!(question.metadata["title"], "Why");
    assert_eq!(question.body, "Question body.");
    assert_eq!(question.content_sha256.len(), 64);
    assert_eq!(
        question.git_blob,
        command(temp.path(), &["hash-object", "--", "questions/Q001-why.md"])
    );

    let research = snapshot
        .records
        .iter()
        .find(|record| record.id == "R001")
        .unwrap();
    assert_eq!(research.kind, "R");
    assert_eq!(research.path, "research/R001-run/README.md");
    assert_eq!(research.body, "Research body.");
}

#[test]
fn rejects_duplicate_record_ids() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-first.md",
        "id: Q001\ntitle: First\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "one",
    );
    record(
        temp.path(),
        "questions/Q001-second.md",
        "id: Q001\ntitle: Second\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "two",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains(
            "questions/Q001-second.md: id: Q001 is already used by questions/Q001-first.md"
        ),
        "{message}"
    );
}

#[test]
fn rejects_missing_references() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-missing.md",
        "id: Q001\ntitle: Missing\nstatus: answered\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: [R999]",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(error.to_string().contains(
        "questions/Q001-missing.md: answered_by: references R999, which is not in the corpus"
    ));
}

#[test]
fn rejects_an_indirect_missing_lineage_reference_without_panicking() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-one.md",
        "id: Q001\ntitle: One\nstatus: open\ntags: [x]\nderived_from: [Q002]\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "one",
    );
    record(
        temp.path(),
        "questions/Q002-two.md",
        "id: Q002\ntitle: Two\nstatus: open\ntags: [x]\nderived_from: [Q999]\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "two",
    );
    finish_fixture(&temp);

    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(error.to_string().contains(
        "questions/Q002-two.md: derived_from: references Q999, which is not in the corpus"
    ));
}

#[test]
fn rejects_lineage_cycles() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-one.md",
        "id: Q001\ntitle: One\nstatus: open\ntags: [x]\nderived_from: [Q002]\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "one",
    );
    record(
        temp.path(),
        "questions/Q002-two.md",
        "id: Q002\ntitle: Two\nstatus: open\ntags: [x]\nderived_from: [Q001]\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "two",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("derived_from: Q001 derives from itself through a cycle")
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlink_outside_corpus() {
    use std::os::unix::fs::symlink;

    let temp = start_fixture();
    let outside = tempfile::NamedTempFile::new().unwrap();
    fs::write(outside.path(), "outside").unwrap();
    symlink(outside.path(), temp.path().join("questions/Q001-escape.md")).unwrap();
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(error.to_string().contains("Corpus symlink refused"));
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_schema_file_or_directory_before_opening_the_corpus() {
    use std::os::unix::fs::symlink;

    for (symlink_directory, missing_schema) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let temp = start_fixture();
        finish_fixture(&temp);
        let outside = tempfile::tempdir().expect("external schema directory");
        if !missing_schema {
            fs::write(outside.path().join("schema.json"), SCHEMA).expect("external schema bytes");
        }
        if symlink_directory {
            fs::remove_dir_all(temp.path().join("_scripts"))
                .expect("remove internal schema directory");
            symlink(outside.path(), temp.path().join("_scripts"))
                .expect("schema directory symlink");
        } else {
            fs::remove_file(temp.path().join("_scripts/schema.json"))
                .expect("remove internal schema");
            symlink(
                outside.path().join("schema.json"),
                temp.path().join("_scripts/schema.json"),
            )
            .expect("schema file symlink");
        }
        let error = match Corpus::open(temp.path()) {
            Ok(_) => panic!("schema contract must not be read through a symlink"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("Corpus symlink refused"));
    }
}

#[cfg(unix)]
#[test]
fn writer_rechecks_schema_symlinks_after_the_corpus_is_opened() {
    use std::os::unix::fs::symlink;

    let temp = canonical_fixture();
    let corpus = Corpus::open(temp.path()).expect("open canonical fixture");
    let outside = tempfile::NamedTempFile::new().expect("external schema file");
    fs::write(outside.path(), SCHEMA).expect("external schema bytes");
    fs::remove_file(temp.path().join("_scripts/schema.json")).expect("remove internal schema");
    symlink(outside.path(), temp.path().join("_scripts/schema.json")).expect("schema file symlink");
    let before = command(temp.path(), &["rev-parse", "HEAD"]);
    let error = corpus
        .reserve(
            "unsafe-schema",
            "Q",
            "Another question",
            "Why?",
            vec![],
            vec![],
        )
        .expect_err("writer must refuse the schema symlink");
    assert!(error.to_string().contains("Corpus symlink refused"));
    assert_eq!(command(temp.path(), &["rev-parse", "HEAD"]), before);
    assert_eq!(
        fs::read(outside.path()).expect("external schema preserved"),
        SCHEMA
    );
    assert_eq!(
        corpus
            .snapshot()
            .expect("canonical records preserved")
            .records
            .len(),
        4
    );
}

#[test]
fn rejects_invalid_frontmatter() {
    let temp = start_fixture();
    write(temp.path(), "questions/Q001-invalid.md", "plain markdown");
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    assert!(
        message.starts_with("questions/Q001-invalid.md: missing frontmatter"),
        "{message}"
    );
}

#[test]
fn accepts_a_frozen_slug_when_the_title_changes() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-original-title.md",
        "id: Q001\ntitle: A later title\nslug: original-title\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "body",
    );
    finish_fixture(&temp);
    let snapshot = Corpus::open(temp.path()).unwrap().snapshot().unwrap();
    assert_eq!(snapshot.records[0].path, "questions/Q001-original-title.md");
}

#[test]
fn rejects_a_slug_that_disagrees_with_the_filename_or_title() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-wrong-slug.md",
        "id: Q001\ntitle: Expected title\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains(
            "questions/Q001-wrong-slug.md: title: the title gives the path slug \"\
            expected-title\" but the path uses \"wrong-slug\""
        ),
        "{message}"
    );
    assert!(message.contains("add `slug: wrong-slug`"), "{message}");
}

#[test]
fn rejects_gaps_in_ids_per_record_kind() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q002-second.md",
        "id: Q002\ntitle: Second\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: []",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("questions/Q002-second.md: id: Q002 leaves a gap: expected Q001 next")
    );
}

#[test]
fn rejects_references_to_the_wrong_record_kind() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-question.md",
        "id: Q001\ntitle: Question\nstatus: answered\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nanswered_by: [Q001]",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("answered_by: references Q001, a question record; expected H or R")
    );
}

#[test]
fn rejects_assessment_references_and_revisions_outside_the_hypothesis() {
    let temp = start_fixture();
    record(
        temp.path(),
        "hypotheses/H001-hypothesis.md",
        "id: H001\ntitle: Hypothesis\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nrevision: 1\nassessments:\n  - date: 2026-01-01\n    research: H001\n    revision: 1\n    verdict: supports\n    strength: strong",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("assessments[0].research: references H001, a hypothesis record; expected R")
    );

    let temp = start_fixture();
    record(
        temp.path(),
        "hypotheses/H001-hypothesis.md",
        "id: H001\ntitle: Hypothesis\nstatus: open\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\nrevision: 1\nassessments:\n  - date: 2026-01-01\n    research: R001\n    revision: 2\n    verdict: supports\n    strength: strong",
        "body",
    );
    record(
        temp.path(),
        "research/R001-study/README.md",
        "id: R001\ntitle: Study\nstatus: done\ntags: [x]\nderived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\ntests: []",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    assert!(error.to_string().contains(
        "assessments[0].revision: is against revision 2, beyond the hypothesis's revision 1"
    ));
}

#[test]
fn committed_snapshot_ignores_worktree_edits_and_uses_committed_blob_ids() {
    let temp = canonical_fixture();
    let path = "questions/Q001-why.md";
    let committed_body = Corpus::open(temp.path())
        .unwrap()
        .snapshot()
        .unwrap()
        .records
        .into_iter()
        .find(|record| record.id == "Q001")
        .unwrap()
        .body;
    fs::write(
        temp.path().join(path),
        "---\nid: Q001\ntitle: Dirty\n---\nUncommitted replacement.\n",
    )
    .unwrap();

    let snapshot = Corpus::open(temp.path())
        .unwrap()
        .committed_snapshot()
        .unwrap();
    let question = snapshot
        .records
        .iter()
        .find(|record| record.id == "Q001")
        .unwrap();
    assert_eq!(question.body, committed_body);
    assert_eq!(question.metadata["title"], "Why");
    assert_eq!(
        question.git_blob,
        command(temp.path(), &["rev-parse", &format!("HEAD:{path}")])
    );
}

#[test]
fn published_distinguishes_invalid_refs_from_valid_non_ancestors() {
    let temp = canonical_fixture();
    let corpus = Corpus::open(temp.path()).unwrap();

    assert!(
        corpus
            .published("HEAD", "refs/heads/does-not-exist")
            .is_err()
    );

    let unrelated = command(
        temp.path(),
        &["commit-tree", "HEAD^{tree}", "-m", "unrelated root"],
    );
    assert!(!corpus.published(&unrelated, "HEAD").unwrap());
}

fn issues(error: orbit_research_common::Error) -> Vec<orbit_research_common::CorpusIssue> {
    match error {
        orbit_research_common::Error::Corpus(issues) => issues,
        other => panic!("expected structured corpus problems, got {other}"),
    }
}

#[test]
fn a_bad_enum_value_names_the_file_field_value_and_allowed_values() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-t.md",
        &format!(
            "id: Q001\n{}",
            OPEN.replace("status: open", "status: bogus")
        ),
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let issues = issues(error);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].path, "questions/Q001-t.md");
    assert_eq!(issues[0].field.as_deref(), Some("status"));
    assert_eq!(
        issues[0].message,
        "\"bogus\" is not allowed; allowed values: open, answered, dropped"
    );
}

#[test]
fn schema_failures_never_dump_json_regexes_or_oneof() {
    let temp = start_fixture();
    record(
        temp.path(),
        "questions/Q001-t.md",
        "id: X1\ntitle: T\nstatus: open\ntags: [x, \"\"]\nderived_from: [nope]\ncreated: yesterday\nupdated: 2026-01-01\nanswered_by: []\nextra: 1",
        "body",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    for raw in ["oneOf", "^[", "$\"", "{\"", "does not match"] {
        assert!(!message.contains(raw), "{raw} leaked: {message}");
    }
    assert!(
        message.contains("id: \"X1\" is not a record id; expected an id like Q001"),
        "{message}"
    );
    assert!(message.contains("tags[1]: must not be empty"), "{message}");
    assert!(
        message.contains("derived_from[0]: \"nope\" is not a record id"),
        "{message}"
    );
    assert!(
        message.contains("created: \"yesterday\" is not a date; expected YYYY-MM-DD"),
        "{message}"
    );
    assert!(
        message.contains("extra: is not a field of this kind of record; remove it"),
        "{message}"
    );
}

#[test]
fn yaml_errors_name_the_file_and_the_file_line() {
    let temp = start_fixture();
    write(
        temp.path(),
        "questions/Q001-t.md",
        "---\nid: [unclosed\n---\nbody",
    );
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let message = error.to_string();
    assert!(
        message.starts_with("questions/Q001-t.md: frontmatter is not valid YAML:"),
        "{message}"
    );
    // The bad bracket opens on the file's second line, the first below `---`.
    assert!(message.contains("line 3"), "{message}");
}

#[test]
fn every_problem_is_reported_in_one_pass_and_the_text_form_is_capped() {
    let temp = start_fixture();
    for number in 1..=25 {
        record(
            temp.path(),
            &format!("questions/Q{number:03}-t.md"),
            &format!(
                "id: Q{number:03}\n{}",
                OPEN.replace("status: open", "status: bogus")
            ),
            "body",
        );
    }
    write(temp.path(), "questions/Q026-t.md", "no frontmatter");
    finish_fixture(&temp);
    let error = Corpus::open(temp.path()).unwrap().snapshot().unwrap_err();
    let text = error.to_string();
    let all = issues(error);
    assert_eq!(all.len(), 26);
    assert!(text.starts_with("26 problems in the corpus:"), "{text}");
    // Header, 20 problems and the `+N more` line.
    assert_eq!(text.lines().count(), 22, "{text}");
    assert!(text.contains("+6 more"), "{text}");
}

#[test]
fn a_bad_record_name_and_a_bad_file_are_reported_together() {
    let temp = start_fixture();
    write(temp.path(), "questions/Q1-short.md", "x");
    write(temp.path(), "questions/Q001-t.md", "no frontmatter");
    finish_fixture(&temp);
    let all = issues(Corpus::open(temp.path()).unwrap().snapshot().unwrap_err());
    let paths: Vec<&str> = all.iter().map(|issue| issue.path.as_str()).collect();
    assert_eq!(paths, ["questions/Q1-short.md", "questions/Q001-t.md"]);
    assert!(
        all[0].message.contains("use Q001-short-slug.md"),
        "{:?}",
        all[0]
    );
}

#[test]
fn a_missing_owner_directory_is_named() {
    let temp = start_fixture();
    fs::remove_dir(temp.path().join("theories")).unwrap();
    command(temp.path(), &["init", "-q"]);
    command(temp.path(), &["config", "user.email", "t@example.invalid"]);
    command(temp.path(), &["config", "user.name", "t"]);
    command(temp.path(), &["add", "."]);
    command(
        temp.path(),
        &["commit", "-q", "--allow-empty", "-m", "fixture"],
    );
    let message = Corpus::open(temp.path())
        .unwrap()
        .snapshot()
        .unwrap_err()
        .to_string();
    assert!(
        message.starts_with("theories/: the directory is missing; create it"),
        "{message}"
    );
}

#[test]
fn a_result_directory_without_its_readme_is_named_beside_the_readable_records() {
    let temp = canonical_fixture();
    let root = temp.path();
    fs::create_dir(root.join("research/R002-half-made")).unwrap();
    fs::write(root.join("research/R003-not-a-directory"), "x").unwrap();
    let all = issues(Corpus::open(root).unwrap().snapshot().unwrap_err());
    let found: Vec<(&str, &str)> = all
        .iter()
        .map(|issue| (issue.path.as_str(), issue.message.as_str()))
        .collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, "research/R002-half-made/README.md");
    assert!(found[0].1.starts_with("the file is missing"), "{found:?}");
    assert_eq!(found[1].0, "research/R003-not-a-directory/README.md");
    assert!(found[1].1.contains("is a file"), "{found:?}");
}

#[test]
fn ignores_non_record_files_but_rejects_malformed_record_candidates() {
    let temp = canonical_fixture();
    let root = temp.path();
    write(root, "research/README.md", "Index of results.");
    write(root, "hypotheses/HOWTO.md", "How to write a hypothesis.");
    command(root, &["add", "."]);
    command(root, &["commit", "-q", "-m", "index files"]);
    let corpus = Corpus::open(root).unwrap();
    assert_eq!(corpus.snapshot().unwrap().records.len(), 4);
    assert_eq!(corpus.committed_snapshot().unwrap().records.len(), 4);

    write(root, "research/R1-foo/README.md", "x");
    command(root, &["add", "."]);
    command(root, &["commit", "-q", "-m", "mistyped record"]);
    for error in [
        corpus.snapshot().unwrap_err(),
        corpus.committed_snapshot().unwrap_err(),
    ] {
        let all = issues(error);
        let paths: Vec<&str> = all.iter().map(|issue| issue.path.as_str()).collect();
        assert_eq!(paths, ["research/R1-foo"], "{all:?}");
        assert!(all[0].message.contains("is not a record name"), "{all:?}");
    }
}

#[cfg(unix)]
#[test]
fn regular_file_open_refuses_link_swapped_after_path_check() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("record");
    let target = temp.path().join("outside");
    std::fs::write(&path, "original").unwrap();
    std::fs::write(&target, "outside").unwrap();
    assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
    std::fs::remove_file(&path).unwrap();
    symlink(&target, &path).unwrap();
    assert!(crate::corpus::read_regular(&path).is_err());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "outside");
}

//! What a person at a terminal or a script in a pipe reads: help, output modes
//! and errors.

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_orbit-research");

fn command() -> Command {
    let mut command = Command::new(BINARY);
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Research fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Research fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid");
    command
}

fn run(args: &[&str]) -> Output {
    command().args(args).output().expect("run orbit-research")
}

fn run_with_env(args: &[&str], key: &str, value: &str) -> Output {
    command()
        .args(args)
        .env(key, value)
        .output()
        .expect("run orbit-research with environment")
}

fn initialize(corpus: &Path) {
    let output = run(&[
        "workspace",
        "init",
        corpus.to_str().expect("UTF-8 fixture path"),
    ]);
    assert_success(&output);
}

fn unborn_corpus() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temporary corpus");
    initialize(&temp.path().join("corpus"));
    let corpus = temp.path().join("corpus");
    std::fs::remove_dir_all(corpus.join(".git")).expect("remove fixture repository");
    let output = Command::new("git")
        .args([
            "-C",
            corpus.to_str().expect("UTF-8 fixture path"),
            "init",
            "-q",
        ])
        .output()
        .expect("initialize unborn fixture repository");
    assert_success(&output);
    temp
}

fn create_question(corpus: &Path) {
    let output = run(&[
        "--format",
        "json",
        "research",
        "create",
        "--corpus",
        corpus.to_str().expect("UTF-8 fixture path"),
        "--kind",
        "Q",
        "--title",
        "Terminal output contract",
        "--body",
        "Full record body for terminal detail.",
        "--request-key",
        "terminal-ux-fixture",
    ]);
    assert_success(&output);
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "expected success, got {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn assert_exit(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn parse_json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|error| {
        panic!(
            "expected JSON ({error}), got: {}",
            String::from_utf8_lossy(bytes)
        )
    })
}

fn assert_structured_error(output: &Output, expected_exit: i32) {
    assert_exit(output, expected_exit);
    assert!(output.stdout.is_empty(), "errors must not leak to stdout");
    let error = parse_json(&output.stderr);
    assert!(error["error"]["code"].is_string(), "{error:#}");
    assert!(error["error"]["message"].is_string(), "{error:#}");
}

fn assert_plain_error(output: &Output, expected_exit: i32) {
    assert_exit(output, expected_exit);
    assert!(output.stdout.is_empty(), "errors must not leak to stdout");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.trim().is_empty(),
        "plain error must explain the failure"
    );
    assert!(
        serde_json::from_slice::<Value>(&output.stderr).is_err(),
        "plain mode emitted a JSON error: {stderr}"
    );
    assert!(
        !stderr.contains("\u{1b}["),
        "plain error contained ANSI: {stderr:?}"
    );
}

#[test]
fn bare_invocation_prints_human_help_to_stdout() {
    let output = run(&[]);
    assert_success(&output);
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Usage:"), "{stdout}");
    assert!(stdout.contains("research"), "{stdout}");
    assert!(!stdout.trim_start().starts_with('{'), "{stdout}");
}

#[test]
fn help_flags_and_nested_command_help_are_documented_successes() {
    for args in [
        &["-h"][..],
        &["--help"][..],
        &["workspace", "--help"][..],
        &["workspace", "init", "--help"][..],
        &["workspace", "prepare-operations", "--help"][..],
        &["research", "--help"][..],
        &["research", "list", "--help"][..],
        &["research", "show", "--help"][..],
        &["research", "check", "--help"][..],
        &["research", "create", "--help"][..],
        &["research", "capture", "--help"][..],
        &["research", "revise", "--help"][..],
        &["research", "assess", "--help"][..],
        &["research", "revise-question", "--help"][..],
        &["research", "work-links", "--help"][..],
        &["research", "plan", "--help"][..],
        &["mcp", "--help"][..],
        &["orbit-tool", "--help"][..],
        &["resource", "--help"][..],
        &["--format", "json", "research", "plan", "--help"][..],
    ] {
        let output = run(args);
        assert_success(&output);
        assert!(
            output.stderr.is_empty(),
            "help wrote to stderr for {args:?}"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("Usage:"),
            "missing usage for {args:?}: {stdout}"
        );
        assert!(
            stdout.contains("--help"),
            "missing help flag for {args:?}: {stdout}"
        );
    }
}

#[test]
fn version_flags_print_the_package_version() {
    for flag in ["--version", "-V"] {
        let output = run(&[flag]);
        assert_success(&output);
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains(env!("CARGO_PKG_VERSION")),
            "{flag}: {stdout}"
        );
    }
}

#[test]
fn resource_version_option_is_not_confused_with_cli_version_help() {
    let output = run(&["resource", "--version", "1"]);
    assert_success(&output);
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("name: research-loop"), "{stdout}");
    assert!(stdout.contains("orbit-research research list"), "{stdout}");
}

#[test]
fn usage_errors_are_plain_by_default_and_exit_two() {
    for args in [&["not-a-command"][..], &["research", "create"][..]] {
        assert_plain_error(&run(args), 2);
    }
}

#[test]
fn explicit_json_usage_error_is_structured_and_exits_two() {
    assert_structured_error(&run(&["--format", "json", "not-a-command"]), 2);
}

#[test]
fn operational_errors_follow_the_selected_output_contract() {
    let temp = tempfile::tempdir().expect("tempdir");
    let missing = temp.path().join("missing-corpus");
    let corpus = missing.to_str().expect("UTF-8 fixture path");

    assert_plain_error(&run(&["research", "list", "--corpus", corpus]), 1);
    assert_structured_error(
        &run(&["--format", "json", "research", "list", "--corpus", corpus]),
        1,
    );
}

#[test]
fn corpus_diagnostics_are_actionable_for_unborn_missing_and_non_git_paths() {
    let temp = unborn_corpus();
    let corpus = temp.path().join("corpus");
    let corpus_text = corpus.to_str().expect("UTF-8 fixture path");

    for args in [
        vec!["research", "check", "--corpus", corpus_text],
        vec!["research", "list", "--corpus", corpus_text],
        vec![
            "research",
            "create",
            "--corpus",
            corpus_text,
            "--kind",
            "Q",
            "--title",
            "Unborn",
            "--body",
            "body",
            "--request-key",
            "unborn",
        ],
    ] {
        let mut command_args = vec!["--format", "json"];
        command_args.extend(args);
        let output = run(&command_args);
        assert_structured_error(&output, 1);
        let error = parse_json(&output.stderr);
        let message = error["error"]["message"].as_str().expect("error message");
        assert!(message.contains("Corpus has no commits"), "{message}");
        assert!(message.contains(corpus_text), "{message}");
        assert!(!message.contains("ambiguous argument 'HEAD'"), "{message}");
    }

    let missing_schema = temp.path().join("missing-schema");
    std::fs::create_dir(&missing_schema).expect("missing-schema fixture");
    let output = run(&[
        "--format",
        "json",
        "research",
        "list",
        "--corpus",
        missing_schema.to_str().expect("UTF-8 fixture path"),
    ]);
    assert_structured_error(&output, 1);
    let error = parse_json(&output.stderr);
    let message = error["error"]["message"].as_str().expect("error message");
    assert!(
        message.contains("_scripts/schema.json is missing"),
        "{message}"
    );
    assert!(
        message.contains("`orbit-research workspace init "),
        "{message}"
    );

    let non_git = temp.path().join("non-git");
    std::fs::create_dir(&non_git).expect("non-git fixture");
    std::fs::create_dir(non_git.join("_scripts")).expect("non-git schema directory");
    std::fs::copy(
        corpus.join("_scripts/schema.json"),
        non_git.join("_scripts/schema.json"),
    )
    .expect("non-git schema");
    let output = run(&[
        "--format",
        "json",
        "research",
        "list",
        "--corpus",
        non_git.to_str().expect("UTF-8 fixture path"),
    ]);
    assert_structured_error(&output, 1);
    let error = parse_json(&output.stderr);
    let message = error["error"]["message"].as_str().expect("error message");
    assert!(message.contains("not a Git repository"), "{message}");
    assert!(
        message.contains(non_git.to_str().expect("UTF-8 fixture path")),
        "{message}"
    );
}

#[test]
fn piped_list_is_headerless_plain_text_and_explicit_json_is_canonical() {
    let temp = tempfile::tempdir().expect("tempdir");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    let corpus = corpus.to_str().expect("UTF-8 fixture path");

    let plain = run(&["research", "list", "--corpus", corpus]);
    assert_success(&plain);
    assert!(plain.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&plain.stdout);
    assert!(stdout.contains("Q001"), "{stdout}");
    assert!(
        !stdout.starts_with("ID\t"),
        "pipe output has a header: {stdout}"
    );
    assert!(
        !stdout.contains("\u{1b}["),
        "pipe output contained ANSI: {stdout:?}"
    );

    let json = run(&["--format", "json", "research", "list", "--corpus", corpus]);
    assert_success(&json);
    assert!(json.stderr.is_empty());
    let value = parse_json(&json.stdout);
    assert!(value.is_object(), "canonical list response: {value:#}");
    assert!(
        value["records"].is_array(),
        "canonical list response: {value:#}"
    );
}

#[test]
fn research_show_returns_the_complete_record_in_json_and_human_modes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    let corpus = corpus.to_str().expect("UTF-8 fixture path");

    let json = run(&[
        "--format", "json", "research", "show", "--corpus", corpus, "--id", "Q001",
    ]);
    assert_success(&json);
    assert!(json.stderr.is_empty());
    let record = parse_json(&json.stdout);
    assert_eq!(record["id"], "Q001");
    assert_eq!(record["metadata"]["title"], "Terminal output contract");
    assert_eq!(record["path"], "questions/Q001-terminal-output-contract.md");
    let body = record["body"].as_str().expect("record body string");
    assert!(body.contains("# Q001 — Terminal output contract"), "{body}");
    assert!(
        body.contains("Full record body for terminal detail."),
        "{body}"
    );

    let human = run(&["research", "show", "--corpus", corpus, "--id", "Q001"]);
    assert_success(&human);
    assert!(human.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&human.stdout);
    for expected in [
        "Q001",
        "Terminal output contract",
        "questions/Q001-terminal-output-contract.md",
        "Full record body for terminal detail.",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?}: {stdout}");
    }
}

#[test]
fn empty_human_list_has_no_data_and_writes_a_diagnostic() {
    let temp = tempfile::tempdir().expect("tempdir");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);

    let output = run(&[
        "research",
        "list",
        "--corpus",
        corpus.to_str().expect("UTF-8 fixture path"),
    ]);
    assert_success(&output);
    assert!(output.stdout.is_empty(), "empty list emitted data");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.trim().is_empty(), "empty list needs a diagnostic");
    assert!(
        !stderr.contains("\u{1b}["),
        "diagnostic contained ANSI: {stderr:?}"
    );
}

#[test]
fn empty_work_links_does_not_claim_that_the_corpus_has_no_records() {
    let temp = tempfile::tempdir().expect("temporary corpus");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    for format in ["auto", "table", "json", "ndjson"] {
        let output = run(&[
            "--format",
            format,
            "research",
            "work-links",
            "--corpus",
            corpus.to_str().expect("UTF-8 fixture path"),
        ]);
        assert_success(&output);
        match format {
            "auto" | "table" => {
                assert!(output.stdout.is_empty(), "{format}: {output:?}");
                assert_eq!(output.stderr, b"No work links found.\n");
            }
            "json" => {
                assert!(output.stderr.is_empty(), "{format}: {output:?}");
                assert_eq!(
                    parse_json(&output.stdout),
                    serde_json::json!({"links": [], "next": null, "total": 0})
                );
            }
            "ndjson" => {
                assert!(output.stderr.is_empty(), "{format}: {output:?}");
                assert!(output.stdout.is_empty());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn format_environment_is_optional_and_explicit_auto_takes_precedence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    let args = [
        "research",
        "list",
        "--corpus",
        corpus.to_str().expect("UTF-8 fixture path"),
    ];

    let from_environment = run_with_env(&args, "ORBIT_RESEARCH_FORMAT", "json");
    assert_success(&from_environment);
    assert!(parse_json(&from_environment.stdout).is_object());

    let explicit = run_with_env(
        &["--format", "auto", "research", "list", "--corpus", args[3]],
        "ORBIT_RESEARCH_FORMAT",
        "json",
    );
    assert_success(&explicit);
    assert!(
        serde_json::from_slice::<Value>(&explicit.stdout).is_err(),
        "explicit auto did not override environment: {}",
        String::from_utf8_lossy(&explicit.stdout)
    );
    assert!(String::from_utf8_lossy(&explicit.stdout).contains("Q001"));
}

fn corpus_arg(corpus: &Path) -> &str {
    corpus.to_str().expect("UTF-8 fixture path")
}

#[test]
fn show_prints_metadata_before_the_body_and_replays_say_so() {
    let temp = tempfile::tempdir().expect("temporary corpus");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    let output = run(&[
        "research",
        "show",
        "--corpus",
        corpus_arg(&corpus),
        "--id",
        "Q001",
    ]);
    assert_success(&output);
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let position = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {text}"))
    };
    assert!(text.starts_with("id: Q001\nkind: Q\ntitle: Terminal output contract\nstatus: open\n"));
    assert!(position("git_blob:") < position("body:"));
    assert!(position("updated:") < position("body:"));
    assert!(
        text.trim_end()
            .ends_with("Full record body for terminal detail.")
    );

    // The same capture again is a replay, and says so in both forms.
    let capture = |format: &str| {
        run(&[
            "--format",
            format,
            "research",
            "capture",
            "--corpus",
            corpus_arg(&corpus),
            "--text",
            "Replay me",
            "--request-key",
            "replay",
        ])
    };
    let first = capture("json");
    assert_success(&first);
    let first = parse_json(&first.stdout);
    assert!(
        first["git_blob"]
            .as_str()
            .is_some_and(|blob| !blob.is_empty())
    );
    assert!(first.get("replayed").is_none());
    let again = capture("auto");
    assert_success(&again);
    let again = String::from_utf8(again.stdout).expect("UTF-8");
    assert!(again.contains("replayed: true\n"), "{again}");
    assert!(again.contains(&format!(
        "git_blob: {}",
        first["git_blob"].as_str().expect("blob")
    )));
}

#[test]
fn revise_without_fields_is_refused_and_resource_has_no_trailing_blank_line() {
    let temp = tempfile::tempdir().expect("temporary corpus");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    create_question(&corpus);
    let output = run(&[
        "research",
        "revise",
        "--corpus",
        corpus_arg(&corpus),
        "--id",
        "Q001",
        "--expected-blob",
        "unused",
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Nothing to change"),
        "{output:?}"
    );

    let output = run(&["resource"]);
    assert_success(&output);
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(text.ends_with('\n') && !text.ends_with("\n\n"), "{text:?}");
}

#[test]
fn a_table_is_whole_and_a_page_says_how_to_go_on() {
    let temp = tempfile::tempdir().expect("tempdir");
    let corpus = temp.path().join("corpus");
    initialize(&corpus);
    for number in 1..=60 {
        std::fs::write(
            corpus.join(format!("questions/Q{number:03}-question-{number}.md")),
            format!(
                "---\nid: Q{number:03}\ntitle: Question {number}\nstatus: open\ntags: []\n\
                 derived_from: []\ncreated: 2026-01-01\nupdated: 2026-01-01\n\
                 answered_by: []\n---\n\nWhy?\n"
            ),
        )
        .expect("question");
    }
    let corpus = corpus.to_str().expect("UTF-8 path");
    let list = |format: &str, more: &[&str]| {
        let args = [
            &["--format", format, "research", "list", "--corpus", corpus],
            more,
        ];
        let output = run(&args.concat());
        assert_success(&output);
        (
            String::from_utf8(output.stdout).expect("UTF-8"),
            String::from_utf8(output.stderr).expect("UTF-8"),
        )
    };

    let (rows, notice) = list("auto", &[]);
    assert_eq!(rows.lines().count(), 60);
    assert!(rows.starts_with("Q001\t"), "{rows}");
    assert_eq!(notice, "");

    let (rows, notice) = list("auto", &["--limit", "2"]);
    assert_eq!(rows.lines().count(), 2);
    let next = "Showing 2 of 60; continue with --after 2026-01-01:Q059.\n";
    assert_eq!(notice, next);
    let (rows, _) = list("auto", &["--limit", "2", "--after", "2026-01-01:Q059"]);
    assert!(rows.starts_with("Q058\t"), "{rows}");

    let (lines, notice) = list("ndjson", &[]);
    assert_eq!(lines.lines().count(), 50);
    assert!(notice.starts_with("Showing 50 of 60;"), "{notice}");
    let (json, notice) = list("json", &[]);
    assert_eq!(parse_json(json.as_bytes())["next"], "2026-01-01:Q011");
    assert_eq!(notice, "");
}

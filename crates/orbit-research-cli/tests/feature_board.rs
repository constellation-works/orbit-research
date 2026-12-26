//! The feature board lists every design by its permanent id and refuses an id or
//! a project folder that breaks STD-06 R18.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

/// One fixture repository named `house`, reused by every case.
struct Repo {
    temp: TempDir,
    script: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let name = "scripts/generate-feature-board.py";
        let script = temp.path().join(name);
        fs::create_dir(temp.path().join("scripts")).expect("scripts directory");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(name);
        fs::copy(source, &script).expect("copy the generator");
        fs::write(
            temp.path().join("constellation.toml"),
            "[workspace]\nname = \"house\"\n",
        )
        .expect("workspace name");
        Self { temp, script }
    }

    /// Run the generator over only `designs`; the board it wrote, or its refusal.
    fn board(&self, designs: &[(&str, Option<&str>)], vision: bool) -> Result<String, String> {
        let root = self.temp.path();
        let docs = root.join("docs/design");
        if docs.exists() {
            fs::remove_dir_all(&docs).expect("clear the designs");
        }
        for (folder, id) in designs {
            design(root, folder, *id);
            if vision && folder.starts_with("0-") {
                fs::write(docs.join(folder).join("3_vision.md"), "").expect("vision");
            }
        }
        let out = Command::new("python3")
            .arg(&self.script)
            .output()
            .expect("run the generator");
        if out.status.success() {
            Ok(fs::read_to_string(docs.join("FEATURES.md")).expect("board"))
        } else {
            Err(String::from_utf8(out.stderr).expect("UTF-8 refusal"))
        }
    }
}

/// Write a design folder's entry doc, with `id` as its frontmatter line or without one.
fn design(root: &Path, folder: &str, id: Option<&str>) {
    let dir = root.join("docs/design").join(folder);
    fs::create_dir_all(&dir).expect("design folder");
    let id = id.map_or_else(String::new, |id| format!("id: {id}\n"));
    fs::write(
        dir.join("1_overview.md"),
        format!("---\ntitle: {folder}\n{id}owner: claude\nstage: building\nnext: ship\n---\n"),
    )
    .expect("entry document");
}

#[test]
fn the_board_lists_designs_by_id_and_refuses_ids_and_project_folders_that_break_r18() {
    let repo = Repo::new();
    let listed = repo
        .board(
            &[
                ("0-house", Some("DS-00")),
                ("alpha", Some("DS-100")),
                ("beta", Some("DS-99")),
                ("_archived/old", Some("DS-01")),
            ],
            true,
        )
        .expect("accepted designs");
    let by_id = listed.split("## By id").nth(1).expect("the view by id");
    let ids: Vec<_> = by_id
        .lines()
        .filter_map(|line| line.strip_prefix("| DS-"))
        .collect();
    assert_eq!(
        ids,
        [
            "00 | [0-house](0-house/1_overview.md) | building |",
            "01 | [_archived/old](_archived/old/1_overview.md) | archived |",
            "99 | [beta](beta/1_overview.md) | building |",
            "100 | [alpha](alpha/1_overview.md) | building |",
        ],
        "every design once, in number order"
    );
    let stages = listed.split("## By id").next().expect("the view by stage");
    assert!(!stages.contains("_archived"), "{stages}");

    // A repository with no project design is allowed (R18 binds one that keeps it).
    repo.board(&[("alpha", Some("DS-01"))], false)
        .expect("accepted designs");

    // A slug ending in `ds` before `-nn` carries no id token, so it is accepted.
    repo.board(&[("records-01", Some("DS-01"))], false)
        .expect("accepted designs");

    for (designs, vision, refusal) in [
        (&[("alpha", None)][..], true, "missing id"),
        (&[("alpha", Some("DS-1"))], true, "malformed id"),
        (&[("alpha", Some("DS-010"))], true, "malformed id"),
        (&[("alpha", Some("AD-01"))], true, "malformed id"),
        (&[("alpha", Some("DS-0\u{ff11}"))], true, "malformed id"),
        (&[("alpha", Some("DS-01\nid: DS-02"))], true, "repeated id"),
        (
            &[("ds-05-alpha", Some("DS-05"))],
            true,
            "stays out of the folder's name",
        ),
        (
            &[("ds-01-alpha", Some("DS-05"))],
            true,
            "stays out of the folder's name",
        ),
        (
            &[("alpha", Some("DS-01")), ("beta", Some("DS-01"))],
            true,
            "DS-01 is already alpha's",
        ),
        (
            &[("alpha", Some("DS-01")), ("_archived/old", Some("DS-01"))],
            true,
            "DS-01 is already alpha's",
        ),
        (&[("0-home", Some("DS-00"))], true, "folder must be 0-house"),
        (&[("house", Some("DS-00"))], true, "folder must be 0-house"),
        (&[("0-house", Some("DS-01"))], true, "must be DS-00"),
        (&[("0-house", Some("DS-00"))], false, "needs 3_vision.md"),
    ] {
        let error = repo.board(designs, vision).expect_err("a refusal");
        assert!(error.contains(refusal), "{designs:?}: {error}");
        assert!(!error.contains("Traceback"), "{designs:?}: {error}");
    }

    // A repository that has not said its name is told which file is missing.
    fs::remove_file(repo.temp.path().join("constellation.toml")).expect("remove the name");
    let error = repo
        .board(&[("0-house", Some("DS-00"))], true)
        .expect_err("a refusal");
    assert!(error.contains("constellation.toml: missing"), "{error}");
    assert!(!error.contains("Traceback"), "{error}");
}

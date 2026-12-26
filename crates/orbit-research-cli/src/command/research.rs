//! Research command argument projection.

use orbit_research_core::Application;
use orbit_research_core::application::Operation;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use crate::parse::{ModeArg, PlanShape, ResearchOperation, WriterMode};

/// Convert parsed CLI arguments into the Core operation boundary.
///
/// This keeps file input and operation naming in the command layer while Core
/// remains responsible for validation, persistence, and backend authority.
pub(crate) fn prepare(operation: ResearchOperation) -> Result<(PathBuf, Operation, Value), String> {
    match operation {
        ResearchOperation::Show { corpus, id } => Ok((corpus, Operation::Show, json!({"id": id}))),
        ResearchOperation::List {
            corpus,
            kind,
            status,
            tag,
            page,
        } => Ok((
            corpus,
            Operation::List,
            given([
                ("kind", json!(kind)),
                ("status", json!(status)),
                ("tag", json!(tag)),
                ("after", json!(page.after)),
                ("limit", json!(page.limit)),
            ]),
        )),
        ResearchOperation::Check { corpus } => Ok((corpus, Operation::Check, json!({}))),
        ResearchOperation::WorkLinks {
            corpus,
            research_id,
            page,
        } => Ok((
            corpus,
            Operation::WorkLinks,
            given([
                ("research_id", json!(research_id)),
                ("after", json!(page.after)),
                ("limit", json!(page.limit)),
            ]),
        )),
        ResearchOperation::Create {
            corpus,
            kind,
            title,
            body,
            request_key,
            tags,
            derived_from,
            status,
            mode,
        } => {
            let mut input = json!({
                "kind": kind,
                "title": title,
                "body": body,
                "request_key": request_key,
                "tags": tags,
                "derived_from": derived_from,
            });
            if let Some(status) = status {
                input["status"] = json!(status);
            }
            Ok((corpus, Operation::Create, with_mode(input, &mode)))
        }
        ResearchOperation::Capture {
            corpus,
            text,
            tags,
            request_key,
            mode,
        } => {
            let mut input = json!({"text": text, "tags": tags});
            if let Some(key) = request_key {
                input["request_key"] = json!(key);
            }
            Ok((corpus, Operation::Capture, with_mode(input, &mode)))
        }
        ResearchOperation::Revise {
            corpus,
            id,
            expected_blob,
            title,
            body,
            body_file,
            tags,
            clear_tags,
            status,
            tests,
            orbit_task,
            orbit_run,
            manifest_file,
            mode,
        } => {
            let mut input = json!({"id": id, "expected_blob": expected_blob});
            let body = match body_file {
                Some(path) => Some(read(&path)?),
                None => body,
            };
            for (field, value) in [("title", title), ("body", body), ("status", status)] {
                if let Some(value) = value {
                    input[field] = json!(value);
                }
            }
            if clear_tags {
                input["tags"] = json!([]);
            }
            for (field, values) in [("tags", tags), ("tests", tests)] {
                if !values.is_empty() {
                    input[field] = json!(values);
                }
            }
            if orbit_task.is_some() || orbit_run.is_some() {
                input["orbit"] = json!({"task": orbit_task, "run": orbit_run});
            }
            if let Some(path) = manifest_file {
                input["manifest"] = serde_json::from_str(&read(&path)?)
                    .map_err(|error| format!("{} is not JSON: {error}", path.display()))?;
            }
            Ok((corpus, Operation::Revise, with_mode(input, &mode)))
        }
        ResearchOperation::Assess {
            corpus,
            id,
            expected_blob,
            research,
            revision,
            verdict,
            strength,
            note,
            mode,
        } => {
            let mut input = json!({
                "id": id,
                "expected_blob": expected_blob,
                "research": research,
                "revision": revision,
                "verdict": verdict,
                "strength": strength,
            });
            if let Some(note) = note {
                input["note"] = json!(note);
            }
            Ok((corpus, Operation::Assess, with_mode(input, &mode)))
        }
        ResearchOperation::ReviseQuestion {
            corpus,
            id,
            expected_blob,
            title,
            body,
            tags,
            clear_tags,
            mode,
        } => {
            // Only the fields the caller named are sent; the rest keep their values.
            let mut input = json!({"id": id, "expected_blob": expected_blob});
            for (field, value) in [("title", title), ("body", body)] {
                if let Some(value) = value {
                    input[field] = json!(value);
                }
            }
            if clear_tags || !tags.is_empty() {
                input["tags"] = json!(tags);
            }
            Ok((corpus, Operation::ReviseQuestion, with_mode(input, &mode)))
        }
        ResearchOperation::Plan {
            corpus,
            shape,
            research_id,
            objective,
            unit,
            contributions,
        } => {
            let input = match shape {
                PlanShape::Investigation => json!({
                    "shape": "investigation",
                    "research_id": research_id,
                    "objective": objective.ok_or_else(|| {
                        "--objective is required for --shape investigation".to_owned()
                    })?,
                }),
                PlanShape::Contribution => json!({
                    "shape": "contribution",
                    "research_id": research_id,
                    "unit": unit
                        .ok_or_else(|| "--unit is required for --shape contribution".to_owned())?,
                    "objective": objective.ok_or_else(|| {
                        "--objective is required for --shape contribution".to_owned()
                    })?,
                }),
                PlanShape::Synthesis => json!({
                    "shape": "synthesis",
                    "research_id": research_id,
                    "units": contributions,
                }),
            };
            Ok((corpus, Operation::Plan, input))
        }
    }
}

/// Run `operation`. A person reading a table gets a whole listing unless they ask
/// for a page of it.
pub(crate) fn run(
    application: &Application,
    operation: Operation,
    input: Value,
    human: bool,
) -> orbit_research_core::Result<Value> {
    let paged = input.get("after").is_some() || input.get("limit").is_some();
    if human && !paged {
        application.execute_whole(operation, input)
    } else {
        application.execute(operation, input)
    }
}

/// An input that holds only the fields the caller named.
fn given<const FIELDS: usize>(fields: [(&str, Value); FIELDS]) -> Value {
    fields
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// `auto` leaves the mode to detection; a named mode becomes an assertion.
fn with_mode(mut input: Value, mode: &ModeArg) -> Value {
    match mode.mode {
        WriterMode::Auto => (),
        WriterMode::Primary => input["mode"] = json!("primary"),
        WriterMode::Worktree => input["mode"] = json!("worktree"),
    }
    input
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))
}

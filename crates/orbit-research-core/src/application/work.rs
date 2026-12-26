//! Drafts Orbit tasks without creating another task engine or scheduling state.

use orbit_research_common::Record;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Error, Research as Corpus, Result};

/// A drafted Orbit task, shaped for `orbit.task.add`: the caller (or the
/// plugin's `link` tool) supplies these fields verbatim.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskDraft {
    /// The task title.
    #[schemars(length(min = 1))]
    pub title: String,
    /// What the task asks for.
    #[schemars(length(min = 1))]
    pub description: String,
    /// The conditions the finished work must meet.
    pub acceptance_criteria: Vec<String>,
    /// The corpus paths the task owns.
    pub context_files: Vec<String>,
}

/// Selects what `plan` drafts. Each shape carries only the fields it needs.
#[derive(Debug, Clone)]
pub enum PlanShape {
    /// One task owns the complete investigation, including its result summary.
    Investigation {
        /// What the work should find out or deliver.
        objective: String,
    },
    /// Parallel contributors own only their own code/artifact paths.
    Contribution {
        /// The name of the contributor's own part.
        unit: String,
        /// What the work should find out or deliver.
        objective: String,
    },
    /// Reconciles completed contributions into the shared summary.
    Synthesis {
        /// The completed contributions to reconcile.
        units: Vec<String>,
    },
}

impl Corpus {
    /// Draft an Orbit task for `research_id` in the given shape. Read-only:
    /// creates nothing, in the corpus or in Orbit.
    pub fn plan(&self, research_id: &str, shape: PlanShape) -> Result<TaskDraft> {
        let snapshot = self.store.committed_snapshot()?;
        let record = find_research(&snapshot.records, research_id, "planning work")?;
        let directory = research_directory(record)?;
        match shape {
            PlanShape::Investigation { objective } => {
                if objective.trim().is_empty() {
                    return Err(Error::InvalidInput(
                        "A work objective is required: say what the work should find out or \
                            deliver"
                            .into(),
                    ));
                }
                if record.metadata["status"] == "done" {
                    return Err(Error::InvalidInput(format!(
                        "{research_id} is already done and its result is delivered, so another investigation would redo it. Reserve a new research item derived from {research_id} for follow-up work"
                    )));
                }
                Ok(TaskDraft {
                    title: format!("Investigate {research_id}: {}", short_objective(&objective)),
                    description: format!(
                        "{objective}\n\nWork only within {directory}/. Preserve scripts/notebooks in code/ and output evidence in artifacts/. Bind the result to the executing Orbit task/run. Preserve failed controls and uncertainty; execution success is not scientific support. Do not edit other records or hypothesis assessments."
                    ),
                    acceptance_criteria: vec![
                        format!(
                            "{path} documents Question, Method, Result, Limitations and Next",
                            path = record.path
                        ),
                        format!(
                            "{directory}/data/manifest.json is reconciled with the delivered \
                            artifacts"
                        ),
                        "The published result is bound to the executing Orbit task/run and passes \
                            validate"
                            .into(),
                    ],
                    context_files: investigation_scope(&directory),
                })
            }
            PlanShape::Contribution { unit, objective } => {
                checked_unit(&unit)?;
                if objective.trim().is_empty() {
                    return Err(Error::InvalidInput(
                        "A work objective is required: say what the work should find out or \
                            deliver"
                            .into(),
                    ));
                }
                let code = format!("{directory}/code/{unit}");
                let artifacts = format!("{directory}/artifacts/{unit}");
                Ok(TaskDraft {
                    title: format!(
                        "Contribute {unit} to {research_id}: {}",
                        short_objective(&objective)
                    ),
                    description: format!(
                        "{objective}\n\nWork within {code}/ and {artifacts}/ only. Read {path} for context; do not edit it or the shared data/manifest.json. Preserve scripts and notebooks as source artifacts; the app treats their contents as opaque.",
                        path = record.path
                    ),
                    acceptance_criteria: vec![
                        format!(
                            "{artifacts}/findings.md documents Question, Method, Result, Limitations and Next for {unit}"
                        ),
                        format!("{artifacts}/manifest.json records input/output digests"),
                        format!(
                            "No edits outside {code}/ and {artifacts}/, and no change to hypothesis assessments"
                        ),
                    ],
                    context_files: contribution_scope(&directory, &unit),
                })
            }
            PlanShape::Synthesis { units } => {
                if units.is_empty() {
                    return Err(Error::InvalidInput(
                        "Synthesis needs at least one contributing work unit; name the completed \
                            units to reconcile"
                            .into(),
                    ));
                }
                let mut inputs = Vec::new();
                let mut unique = std::collections::BTreeSet::new();
                for unit in &units {
                    if !unique.insert(unit) {
                        return Err(Error::InvalidInput(format!(
                            "Work unit \"{unit}\" is listed more than once; list each unit once"
                        )));
                    }
                    checked_unit(unit)?;
                    inputs.push(format!("{directory}/artifacts/{unit}/findings.md"));
                }
                let committed = self.store.committed_paths()?;
                for (unit, input) in units.iter().zip(&inputs) {
                    if !committed.contains(input) {
                        return Err(Error::InvalidInput(format!(
                            "There is no contribution named {unit} for {research_id}: {input} is not committed. Merge that contribution before planning the synthesis, or check the unit name"
                        )));
                    }
                }
                let manifest = format!("{directory}/data/manifest.json");
                let context_files = synthesis_scope(record, &directory);
                Ok(TaskDraft {
                    title: format!("Synthesize {research_id} from {}", units.join(", ")),
                    description: format!(
                        "Synthesize the completed contributions from {} into {}. Preserve conflicting evidence, failed controls and limitations; execution success is not scientific support. Reconcile data/manifest.json and retain all contribution source and artifacts. Do not rewrite H/T assessments without a separate explicit assessment task.",
                        inputs.join(", "),
                        record.path
                    ),
                    acceptance_criteria: vec![
                        format!(
                            "{path} reconciles all listed contributions into the canonical Question, Method, Result, Limitations and Next",
                            path = record.path
                        ),
                        format!(
                            "{manifest} is reconciled and retains all contribution source and \
                            artifacts"
                        ),
                        "Publication evidence is bound to the final commit, record blob and \
                            artifact digests"
                            .into(),
                    ],
                    context_files,
                })
            }
        }
    }
}

/// The reserved research item `research_id`, or an error that says whether the
/// id is unknown or names another kind of record, and how to reserve an item.
pub(crate) fn find_research<'a>(
    records: &'a [Record],
    research_id: &str,
    purpose: &str,
) -> Result<&'a Record> {
    const RESERVE: &str =
        "reserve one with `research create --kind R --status planned` and use the id it returns";
    match records.iter().find(|record| record.id == research_id) {
        Some(record) if record.kind == "R" => Ok(record),
        Some(record) => Err(Error::InvalidInput(format!(
            "{research_id} is a {} record, not a research item; {purpose} needs an R id, so {RESERVE}",
            match record.kind.as_str() {
                "Q" => "question",
                "H" => "hypothesis",
                "T" => "theory",
                other => other,
            }
        ))),
        None => Err(Error::NotFound(format!(
            "{research_id} is not a reserved research item in the corpus; {RESERVE}"
        ))),
    }
}

pub(crate) fn research_directory(record: &Record) -> Result<String> {
    Ok(std::path::Path::new(&record.path)
        .parent()
        .ok_or_else(|| Error::Invalid("Missing research directory".into()))?
        .to_string_lossy()
        .into_owned())
}

fn checked_unit(unit: &str) -> Result<()> {
    if unit.is_empty()
        || unit.len() > 80
        || unit.starts_with('-')
        || unit.ends_with('-')
        || unit.contains("--")
        || !unit
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(Error::InvalidInput(format!(
            "Work unit \"{unit}\" is not a valid name; use lowercase letters, digits and single hyphens, at most 80 characters, like data-prep"
        )));
    }
    Ok(())
}

/// The task scope each plan shape drafts. `plan` and `link` both read these, so
/// the scope `link` accepts is by construction the scope `plan` emits.
fn investigation_scope(directory: &str) -> Vec<String> {
    vec![format!("dir:{directory}")]
}

fn contribution_scope(directory: &str, unit: &str) -> Vec<String> {
    vec![
        format!("dir:{directory}/code/{unit}"),
        format!("dir:{directory}/artifacts/{unit}"),
    ]
}

fn synthesis_scope(record: &Record, directory: &str) -> Vec<String> {
    vec![
        format!("file:{}", record.path),
        format!("file:{directory}/data/manifest.json"),
    ]
}

/// The task scope a link may carry for `record`: the default (the research
/// directory) when `supplied` is absent, otherwise `supplied` only when it
/// equals a scope `plan` derives for this record, for some valid shape and unit.
/// A contribution's unit is read back from its own `code/` path and the whole
/// scope re-derived from it, so a mismatched pair, an invalid unit name or any
/// path outside the reserved research directory never matches.
pub(crate) fn resolve_link_scope(
    record: &Record,
    research_id: &str,
    supplied: Option<&[String]>,
) -> Result<Vec<String>> {
    let directory = research_directory(record)?;
    let investigation = investigation_scope(&directory);
    let Some(supplied) = supplied else {
        return Ok(investigation);
    };
    let synthesis = synthesis_scope(record, &directory);
    let contribution = supplied
        .first()
        .and_then(|first| first.strip_prefix(&format!("dir:{directory}/code/")))
        .filter(|unit| checked_unit(unit).is_ok())
        .map(|unit| contribution_scope(&directory, unit));
    if supplied == investigation
        || supplied == synthesis
        || contribution.is_some_and(|derived| supplied == derived)
    {
        return Ok(supplied.to_vec());
    }
    Err(Error::InvalidInput(format!(
        "`context_files` {supplied:?} is not a task scope `plan` drafts for {research_id}; link never widens or changes it. Pass the `context_files` of a `plan` for this research item (the investigation scope {investigation:?}, a contribution's [\"dir:{directory}/code/<unit>\", \"dir:{directory}/artifacts/<unit>\"] for one valid unit, or the synthesis scope {synthesis:?}), or omit `context_files` to use {investigation:?}"
    )))
}

/// The objective's first line, cut at a word boundary, for use in a task title.
fn short_objective(objective: &str) -> String {
    const MAX: usize = 60;
    let line = objective
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= MAX {
        return line.to_owned();
    }
    let head: String = line.chars().take(MAX).collect();
    let words = head
        .rsplit_once(' ')
        .map_or(head.as_str(), |(words, _)| words);
    format!("{}…", words.trim_end_matches([',', ';', ':', '-', ' ']))
}

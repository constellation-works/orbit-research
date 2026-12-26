use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

use crate::output::OutputMode;

#[derive(Debug, Parser)]
#[command(
    name = "orbit-research",
    version,
    about = "Capture questions, organize research, and coordinate work through Orbit.",
    after_help = "Start here:\n\
        \x20 orbit-research workspace init ./observatory\n\
        \x20 orbit-research research list --corpus ./observatory\n\n\
        Use --format json for scripts. Run <COMMAND> --help for details."
)]
pub(crate) struct Cli {
    /// Output format: tables in a terminal, plain text in pipes by default.
    #[arg(
        long = "format",
        global = true,
        value_enum,
        env = "ORBIT_RESEARCH_FORMAT",
        default_value = "auto"
    )]
    pub(crate) format: OutputMode,
    /// Shorthand for --format json.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    #[command(subcommand)]
    pub(crate) command: Command,
}

impl Cli {
    pub(crate) fn try_parse_checked_from(args: &[std::ffi::OsString]) -> Result<Self, clap::Error> {
        let mut matches = Self::protocol_command().try_get_matches_from(args)?;
        let cli = <Self as clap::FromArgMatches>::from_arg_matches_mut(&mut matches)?;
        if let Command::Research { operation } = &cli.command
            && let ResearchOperation::Plan {
                shape,
                objective,
                unit,
                contributions,
                ..
            } = &**operation
        {
            for (present, flag, allowed) in [
                (
                    objective.is_some(),
                    "--objective",
                    *shape != PlanShape::Synthesis,
                ),
                (unit.is_some(), "--unit", *shape == PlanShape::Contribution),
                (
                    !contributions.is_empty(),
                    "--contribution",
                    *shape == PlanShape::Synthesis,
                ),
            ] {
                if present && !allowed {
                    let shape = match shape {
                        PlanShape::Investigation => "investigation",
                        PlanShape::Contribution => "contribution",
                        PlanShape::Synthesis => "synthesis",
                    };
                    return Err(Self::plan_error(format!(
                        "{flag} cannot be used with --shape {shape}"
                    )));
                }
            }
        }
        Ok(cli)
    }

    /// The command with the global output flags hidden from the two protocol
    /// subcommands, whose stdout is JSON-RPC or a plugin reply, never formatted.
    fn protocol_command() -> clap::Command {
        let mut command = Self::command();
        // Global flags reach subcommands when the command is built.
        command.build();
        for name in ["mcp", "orbit-tool"] {
            command = command.mut_subcommand(name, |subcommand| {
                subcommand.mut_args(|arg| {
                    if matches!(arg.get_id().as_str(), "format" | "json") {
                        arg.hide(true)
                    } else {
                        arg
                    }
                })
            });
        }
        command
    }

    /// A conflict error carrying `research plan`'s own usage line.
    fn plan_error(message: String) -> clap::Error {
        let mut command = Self::command();
        command.build();
        if let Some(plan) = command
            .find_subcommand_mut("research")
            .and_then(|research| research.find_subcommand_mut("plan"))
        {
            return plan.error(ErrorKind::ArgumentConflict, message);
        }
        command.error(ErrorKind::ArgumentConflict, message)
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Initialize or validate a corpus, and explicitly prepare its operational state.
    Workspace {
        #[command(subcommand)]
        operation: WorkspaceOperation,
    },
    /// Canonical Markdown research operations, shared with the MCP server.
    ///
    /// Writes run in one of two modes, detected from the corpus checkout and
    /// reported as `mode` in every write result. Primary mode (the primary
    /// checkout) allocates IDs and commits each write under a lock. Worktree
    /// mode (a linked run worktree) writes only the run's reserved research
    /// record, never allocates IDs and never commits: the run's commit step does.
    /// Pass --mode on a write to refuse when detection disagrees.
    Research {
        #[command(subcommand)]
        operation: Box<ResearchOperation>,
    },
    /// Serve research tools over MCP stdio for one explicitly selected corpus.
    Mcp {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
    },
    /// Serve one Orbit plugin tool call over the sandboxed `exec` backend protocol
    /// (one stdin JSON request, one stdout JSON reply). Not for interactive use.
    OrbitTool,
    /// Print the packaged research skill, or one of its references.
    Resource {
        /// Packaged workflow resource version.
        #[arg(long, default_value = "1", value_parser = ["1"])]
        version: String,
        /// Print one of the skill's references instead of the skill, by the
        /// name the skill lists it under.
        #[arg(long, value_name = "NAME", value_parser = reference_names())]
        reference: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum WorkspaceOperation {
    /// Create a research corpus, or validate one that already exists.
    Init {
        /// Directory to initialize.
        path: PathBuf,
    },
    /// Prepare local operational state for an existing corpus (primary checkout only).
    PrepareOperations {
        /// Path to the existing corpus's primary checkout.
        path: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ResearchOperation {
    /// List research records and their canonical file paths. Tables and plain
    /// text hold every record; JSON and NDJSON hold one page, newest first.
    List {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Only records of this kind.
        #[arg(long, value_parser=["Q","H","T","R"])]
        kind: Option<String>,
        /// Only records with this status, such as `open` or `done`.
        #[arg(long)]
        status: Option<String>,
        /// Only records that carry this tag.
        #[arg(long)]
        tag: Option<String>,
        #[command(flatten)]
        page: PageArg,
    },
    /// Show one complete record, including its full title, path, and body.
    Show {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Canonical record ID, such as Q001 or R001.
        #[arg(long)]
        id: String,
    },
    /// Validate the corpus against its owner schema.
    Check {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
    },
    /// Reserve an ID and commit a new research record (primary mode only).
    Create {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Record kind: question (Q), hypothesis (H), theory (T), or research (R).
        #[arg(long, value_parser=["Q","H","T","R"])]
        kind: String,
        /// Title of the record or work item.
        #[arg(long)]
        title: String,
        /// Markdown body for the new record.
        #[arg(long, default_value = "")]
        body: String,
        /// Stable request key; reuse it when retrying the same operation.
        #[arg(long)]
        request_key: String,
        /// Tag to attach; repeat for multiple tags.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Predecessor record ID; repeat to preserve multiple lineage links.
        #[arg(long = "derived-from")]
        derived_from: Vec<String>,
        /// Initial status; `--kind R --status planned` is the reservation.
        #[arg(long, value_parser=["open","planned","active"])]
        status: Option<String>,
        #[command(flatten)]
        mode: ModeArg,
    },
    /// Capture a new question from text and tags alone (primary mode only).
    Capture {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Question text; its first line becomes the title.
        #[arg(long)]
        text: String,
        /// Tag to attach; repeat for multiple tags.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Stable request key; defaults to one derived from the text and tags.
        #[arg(long)]
        request_key: Option<String>,
        #[command(flatten)]
        mode: ModeArg,
    },
    /// Revise a record under its expected blob. Primary mode commits Q/H/T
    /// edits; worktree mode writes only the run's reserved R, uncommitted.
    Revise {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Record ID, such as H001 or R001.
        #[arg(long)]
        id: String,
        /// Git blob the record had when read (`show` reports it as git_blob).
        #[arg(long)]
        expected_blob: String,
        /// New title; the record path stays frozen. Omitted keeps the current title.
        #[arg(long)]
        title: Option<String>,
        /// New Markdown body. Omitted keeps the current body. A hypothesis title
        /// or body change bumps its revision; a hypothesis or theory body cannot be empty.
        #[arg(long, conflicts_with = "body_file")]
        body: Option<String>,
        /// Read the new Markdown body from a file.
        #[arg(long)]
        body_file: Option<PathBuf>,
        /// Replacement tag; repeat for multiple tags. Omitted keeps the current tags.
        #[arg(long = "tag", conflicts_with = "clear_tags")]
        tags: Vec<String>,
        /// Remove every tag.
        #[arg(long)]
        clear_tags: bool,
        /// New status, as the owner schema allows for the record's kind.
        #[arg(long)]
        status: Option<String>,
        /// Research only: tested hypothesis ID; repeat for several.
        #[arg(long = "test")]
        tests: Vec<String>,
        /// Research only: Orbit task that produced the result.
        #[arg(long)]
        orbit_task: Option<String>,
        /// Research only: Orbit run that produced the result.
        #[arg(long)]
        orbit_run: Option<String>,
        /// Research only: JSON file replacing data/manifest.json.
        #[arg(long)]
        manifest_file: Option<PathBuf>,
        #[command(flatten)]
        mode: ModeArg,
    },
    /// Append a verdict to a hypothesis's assessments (primary mode only).
    /// Needs an existing revision and an accepted research record, verified through
    /// Orbit (`orbit` from `$ORBIT_BIN` or `PATH`, run from the corpus checkout).
    ///
    /// Also sets the hypothesis status the owner schema maps the verdict to, when
    /// the verdict is about the hypothesis's current revision: the last assessment
    /// wins, an assessment of an earlier revision leaves the status alone, and a
    /// dropped hypothesis stays dropped.
    Assess {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Hypothesis ID, such as H001.
        #[arg(long)]
        id: String,
        /// Git blob the hypothesis had when read.
        #[arg(long)]
        expected_blob: String,
        /// Accepted research record the verdict rests on, such as R001.
        #[arg(long)]
        research: String,
        /// Hypothesis revision the verdict is about.
        #[arg(long)]
        revision: u64,
        /// Your verdict. Execution success is never support.
        #[arg(long, value_parser=["supports","refutes","inconclusive"])]
        verdict: String,
        /// Strength of the evidence.
        #[arg(long, value_parser=["anecdote","suggestive","strong"])]
        strength: String,
        /// Short justification, such as failed controls.
        #[arg(long)]
        note: Option<String>,
        #[command(flatten)]
        mode: ModeArg,
    },
    /// Revise a question under its expected blob (primary mode only). Give at
    /// least one of --title, --body, --tag or --clear-tags; omitted fields keep
    /// their current values.
    ReviseQuestion {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Question ID, such as Q001.
        #[arg(long)]
        id: String,
        /// Git blob the question had when read.
        #[arg(long)]
        expected_blob: String,
        /// New title; the record path stays frozen. Omitted keeps the current title.
        #[arg(long)]
        title: Option<String>,
        /// New Markdown body. Omitted keeps the current body.
        #[arg(long)]
        body: Option<String>,
        /// Replacement tag; repeat for multiple tags. Omitted keeps the current tags.
        #[arg(long = "tag", conflicts_with = "clear_tags")]
        tags: Vec<String>,
        /// Remove every tag.
        #[arg(long)]
        clear_tags: bool,
        #[command(flatten)]
        mode: ModeArg,
    },
    /// List local request correlations pointing to Orbit tasks (cached, not live
    /// status). JSON and NDJSON hold one page, newest first.
    WorkLinks {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Only links of this research record, such as R001.
        #[arg(long)]
        research_id: Option<String>,
        #[command(flatten)]
        page: PageArg,
    },
    /// Draft an Orbit task (title, description, acceptance criteria,
    /// context_files) for a reserved research item. Read-only: creates
    /// nothing, in the corpus or in Orbit.
    Plan {
        /// Path to the canonical research corpus.
        #[arg(long)]
        corpus: PathBuf,
        /// Drafting shape: one task owning a whole item (investigation), a
        /// disjoint code/artifacts unit (contribution), or a reconciling
        /// follow-up (synthesis).
        #[arg(long, value_enum)]
        shape: PlanShape,
        /// Reserved research record ID, such as R001.
        #[arg(long)]
        research_id: String,
        /// Required question or outcome for investigation and contribution only.
        #[arg(long, required_if_eq_any = [("shape", "investigation"), ("shape", "contribution")])]
        objective: Option<String>,
        /// Required contribution name for its code and artifact paths; contribution only.
        #[arg(long, required_if_eq("shape", "contribution"))]
        unit: Option<String>,
        /// Required completed contribution name; repeat for several. Synthesis only.
        #[arg(long = "contribution", required_if_eq("shape", "synthesis"))]
        contributions: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum PlanShape {
    Investigation,
    Contribution,
    Synthesis,
}

#[derive(Debug, Args)]
pub(crate) struct PageArg {
    /// Go on after an earlier page: the `next` it ended with.
    #[arg(long)]
    pub(crate) after: Option<String>,
    /// Most entries on the page, 1 to 200; 50 when omitted.
    #[arg(long)]
    pub(crate) limit: Option<usize>,
}

#[derive(Debug, Args)]
pub(crate) struct ModeArg {
    /// Writer mode. `auto` detects it: primary checkout commits, a linked run
    /// worktree writes only its reserved R uncommitted. Naming a mode refuses
    /// the write when detection disagrees.
    #[arg(long, value_enum, default_value = "auto")]
    pub(crate) mode: WriterMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum WriterMode {
    Auto,
    Primary,
    Worktree,
}

/// The packaged skill's reference names, as `resource --reference` accepts them.
fn reference_names() -> clap::builder::PossibleValuesParser {
    orbit_research_core::RESEARCH_LOOP_REFERENCES
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .into()
}

---
type: guide
summary: "How to test the Orbit plugin against real Orbit releases, and what each test proves."
reader: a maintainer who changes the plugin, or raises the Orbit release it supports
question: how do I test the plugin against a real Orbit, and what does each test prove?
created_date: 2026-09-30
updated_date: 2026-12-28
---

# Orbit plugin validation

Run `make test` for every change, and the three installed suites below for a change to the plugin or to the Orbit releases it supports.

**On this page**

- [Supported Orbit range](#supported-orbit-range)
- [Orbit releases the installed tests run against](#orbit-releases-the-installed-tests-run-against)
- [Run the installed tests locally](#run-the-installed-tests-locally)
- [What the local gate covers](#what-the-local-gate-covers)
- [Prepare an existing corpus](#prepare-an-existing-corpus)
- [What the installed plugin test proves](#what-the-installed-plugin-test-proves)
- [Acceptance and panels on a fixture](#acceptance-and-panels-on-a-fixture)
- [Reading task artifacts and assessing](#reading-task-artifacts-and-assessing)
- [The v1 loop, end to end](#the-v1-loop-end-to-end)
- [The live smoke run](#the-live-smoke-run)
- [On an Orbit that is too old](#on-an-orbit-that-is-too-old)

## Supported Orbit range

The supported Orbit range is `>=0.50.0 <1.0.0`. Artifact reads and writes
prefer `orbit.task.artifact` with an action and fall back to the corresponding
`orbit.task.artifact.get` or `.put` only on `tool_not_found`; the manifest grants
all three names. The installed own-session test exercises acceptance and assessment
on Orbit 0.50.0 and 0.63.0, including installation with those grants.

## Orbit releases the installed tests run against

The three `--ignored` installed suites (`plugin_v2`, `assess_installed_orbit` and
`e2e_v1_loop`) run against two checksum-verified Orbit releases: **0.50.0**, the
manifest's floor (`requires.orbit`), and **0.63.0**, the current release. CI's `plugin`
job is a matrix over both. It runs `plugin validate`, `plugin test` (the conformance
goldens) and the three suites for each, `fail-fast` is off and a failure on either
release fails the job.

The versions and their sha256 live in the matrix in
`.github/workflows/ci.yml`; change them together with this section when the floor or
the current release moves.

The floor was 0.25.0 until 2026-12. Since GitHub's `ubuntu-latest` image can start Orbit's
agent sandbox (2026-11-15), the `e2e_v1_loop` agent step exits 1 on that release. It does
not print the agent's error, so the cause inside the sandbox is not known. No known host
runs it, so the floor moved.

## Run the installed tests locally

Download the release for your platform, check it against the release's
`orbit-checksums.txt`, and point the suites at the binary. Each suite makes its own
HOME, Orbit root, corpus and plugin export, so nothing in your Orbit installation is
read or changed, and it behaves the same on a developer machine and a bare runner.

On macOS, the block first creates a short temporary directory and exports it as
`TMPDIR`: Orbit refuses a broker socket path over 103 bytes, and `e2e_v1_loop`
exceeds it in the default temporary folder. The directory must exist beforehand,
because each suite creates its fixture directories with `TempDir::new()` under
`TMPDIR` (`crates/orbit-research-cli/tests/common/mod.rs`), which fails when the
directory is missing:

```sh
v=0.63.0   # or 0.50.0
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  archive=orbit-x86_64-unknown-linux-gnu.tar.gz ;;
  Darwin-arm64)  archive=orbit-aarch64-apple-darwin.tar.gz ;;
  Darwin-x86_64) archive=orbit-x86_64-apple-darwin.tar.gz ;;
  *) echo "no Orbit archive for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
if [ "$(uname -s)" = Darwin ]; then
  mkdir -p /tmp/or
  export TMPDIR=/tmp/or
fi
base=https://github.com/constellation-works/orbit/releases/download/v$v
curl --fail --location --retry 3 --output "$archive" \
  "$base/$archive"
curl --fail --location --retry 3 --output orbit-checksums.txt \
  "$base/orbit-checksums.txt"
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
# Nothing is unpacked unless the archive is listed and its checksum matches.
grep "  $archive\$" orbit-checksums.txt > "$archive.sha256" &&
  sha256 --check "$archive.sha256" &&
  mkdir "orbit-$v" && tar -xzf "$archive" -C "orbit-$v" orbit
cargo build -p orbit-research-cli --locked
for suite in plugin_v2 assess_installed_orbit e2e_v1_loop; do
  ORBIT_RESEARCH_TEST_ORBIT_BIN=$PWD/orbit-$v/orbit \
    cargo test -p orbit-research-cli --test $suite --locked -- --ignored --nocapture
done
```

The suites adapt to the release where its surface differs: a non-operator MCP session
passes `--toolset plugins` when `orbit mcp serve` has that flag (0.50 serves plugin tools
only with the toolset enabled), and artifact reads and writes use `orbit.task.artifact`
with an `action`, falling back to `.get`/`.put` on `tool_not_found`.

The `research_investigate` activity's tool allowlist names no friction tool: 0.25, the floor
when it was written, has other names for them than 0.50, and Orbit refuses an allowlist
entry that matches no registered tool.

## What the local gate covers

The required local gate is `make test`. It covers the plugin request schemas,
exec input limits, launcher failures and a real Git-backed fixture corpus.
The plugin's sixteen conformance goldens (twelve tools) cover its corpus-independent
health response, deterministic refusals and the four panel tools' readable "no corpus"
output in Orbit's empty conformance workspace.

## Prepare an existing corpus

Before linking work in an existing corpus, prepare its operational journal
outside the plugin sandbox:

```sh
orbit-research workspace prepare-operations /absolute/path/to/corpus
```

New corpora created by `workspace init` prepare this directory automatically
on Linux and macOS. Preparation preserves existing idempotency entries and
the journal's lock while moving them to `_data/orbit-research-operations/`.
The plugin grants writes only to that ignored operational directory and its
`.orbit-research-tmp/` acceptance scratch directory. It does not need to write
Git metadata or canonical research records.

An existing unprepared corpus
refuses linking with the preparation command before creating an Orbit task. If
`_data/orbit-research-operations/` is later deleted while its Git-metadata marker
remains, linking and `work-links` name the missing path, and `prepare-operations`
recreates the directory empty.

It fills only a path that does not exist: an existing
directory (even empty), a symlink or a tracked path is refused, never adopted. The same
command adds `.orbit-research-tmp/` to the repository's local `info/exclude` unless the
corpus already ignores it.

## What the installed plugin test proves

To exercise an installed plugin with an existing Orbit binary:

```sh
ORBIT_RESEARCH_TEST_ORBIT_BIN=/absolute/path/to/orbit \
  cargo test -p orbit-research-cli --test plugin_v2 --locked -- --ignored
```

This test copies the canonical plugin into a temporary directory, bundles the
current executable and creates its own corpus, HOME and Orbit workspace. It
invokes all twelve advertised tools through both Orbit CLI and Orbit MCP:
`version`, `list`, `show`, `check`, `plan`, `link`, `validate`, `accept` and the four
panel sources `open-questions`, `awaiting-acceptance`, `hypotheses` and `corpus-health`.
The panel sources answer their readable empty state for the fixture's one reserved
result.

It checks real task creation and idempotent linking, including an omitted task
description, and malformed `version` fields. It first models an unprepared
legacy journal and requires both transports to refuse linking before any task
is created, with the explicit preparation command.

Preparation preserves
existing receipt bytes and the lock file itself (the same inode, moved to
`_data/orbit-research-operations/`); the lock's advisory holder record is
rewritten on each open, so its bytes are not part of that preservation.
Subsequent linking and retries leave the scientific commit unchanged and
Git status clean. `validate` must refuse without
job context; `accept` must refuse a task that has not delivered. CLI calls use
Orbit's explicit operator override and MCP uses its operator session.

## Acceptance and panels on a fixture

Positive delivery validation, positive acceptance, evidence mismatch,
idempotent acceptance (including a retry after later unrelated corpus commits,
which keeps the first stored commit) and failure cleanup run through the same exec handler
against a Git-backed fixture with an in-memory task host:

```sh
cargo test -p orbit-research-cli --bin orbit-research --locked tests::plugin
```

The same fixture feeds `assess`: the lookup that production composes reads what
`accept` stored, a README amended afterwards is refused as stale, and a fake
`orbit` executable (named by `ORBIT_BIN`) covers the process adapter and its
refusals, including through the real binary's CLI and MCP surfaces
(`tests/assess_acceptance.rs`).

The panels' rows are pinned the same way, over a fixture with open and answered
questions, a hypothesis whose two results disagree, delivered and reserved
results, an empty corpus, no corpus and an invalid corpus:

```sh
cargo test -p orbit-research-cli --bin orbit-research --locked tests::panels
```

## Reading task artifacts and assessing

A second installed test, `awaiting_acceptance_reads_task_artifacts_through_callbacks`,
delivers the fixture result and calls `awaiting-acceptance` through the operator CLI
and through an MCP session without operator capability (the capability a dashboard
panel read uses). It requires the task to read `awaiting acceptance`, which proves the
`orbit.task.show` and artifact-get callbacks answer a read-only panel
source rather than leaving it `acceptance unknown`.

These deterministic checks do not run an investigation provider. The installed
test changes no existing Orbit workspace or plugin installation. It is ignored
in the ordinary test suite because it needs Orbit's native sandbox; CI runs it
with a checksum-verified binary of each release above, alongside validation and
conformance testing of a clean Git export.

`tests/assess_installed_orbit.rs` runs `research assess` against a real Orbit
binary in a private HOME and Orbit root, without installing or enabling any plugin:
it puts the `accept`-shaped artifact on a real task with `orbit.task.artifact`
(`action: put`, or `orbit.task.artifact.put` on a release that predates the action) and checks acceptance, a missing artifact, an amended README and an unreachable
Orbit. It is ignored in the ordinary suite and runs in the same CI job:

```sh
ORBIT_RESEARCH_TEST_ORBIT_BIN=/absolute/path/to/orbit \
  cargo test -p orbit-research-cli --test assess_installed_orbit --locked -- --ignored
```

## The v1 loop, end to end

`tests/e2e_v1_loop.rs` is the repeatable proof that the whole v1 loop works on a
disposable corpus. It is ignored in the ordinary suite and runs in the same CI job as the
other installed tests, with `--nocapture` so each scenario's evidence is readable in the log:

```sh
ORBIT_RESEARCH_TEST_ORBIT_BIN=/absolute/path/to/orbit \
  cargo test -p orbit-research-cli --test e2e_v1_loop --locked -- --ignored --nocapture
```

It creates the corpus with `workspace init` (the bundled schema) in a private HOME and Orbit
root, installs and enables the canonical plugin there (the helpers are shared with
`plugin_v2.rs` through `tests/common/`), and drives the ten scenarios of the plugin spec's
"Acceptance scenarios for v1" through the real installed plugin and the real
`orbit run job research_investigation`. Every assertion and log line is prefixed with its
scenario name:

| Scenario | What the test does |
|---|---|
| capture-and-return | `capture` a question, `list` it from fresh processes and the plugin, no task exists, `open-questions` shows it |
| reserve-and-link | reserve two hypotheses and seven results, `plan` then `link` each: one task per result, an identical retry adopts it |
| investigation | `orbit run job` with a scripted agent: every step completes, the task reaches `review`, the delivery commit holds exactly the README, manifest, code and artifact |
| validation gate | four runs whose record has a missing section, a wrong run id, a tampered input digest or a hand-allocated id fail at the `plugin.tool_call` validate step; nothing commits, the corpus stays clean, the task stays out of `review` |
| acceptance | `accept` refuses the task of a run that failed validation and a never-dispatched task (neither is in `review` or `done`) and stores nothing; before acceptance `assess` refuses; `accept` stores `research-acceptance.json` (read back through `orbit.task.artifact.get`) and a re-run is idempotent |
| negative result | a run whose control fails delivers a valid result, is accepted, and `assess` records `inconclusive` |
| revised hypothesis | a body edit bumps the revision to 2 and reopens the status while the revision-1 assessment stays; `assess` against revision 3 refuses |
| concurrency | four simultaneous primary writers get four ids and four commits; a stale expected blob refuses |
| sandbox | the manifest has the default sandbox, no `unsandboxed` and no `requires.programs`; `orbit plugin doctor` has nothing to report for `research` |
| corpus independence | only owner-layout paths are tracked, no file names Nebula or a sibling path, no remote, every worktree lives in the disposable root, the schema is the bundled one |

The four panels are read before acceptance (both delivered results `awaiting acceptance`),
after `accept` (the accepted one is gone), after the assessments and the revision (the
hypothesis rows, current and superseded) and finally through an MCP session without operator
capability, which must equal the CLI answers.

The investigation agent is scripted, not a provider. Nothing calls a provider.

Orbit's executor definitions are YAML
files in the Orbit root (`resources/executors/<name>.yaml`); Orbit starts the definition's
`command` with the prompt on stdin, the run worktree as working directory and the run's
`ORBIT_*` environment, and reads the terminal `agent_message` of its stdout as the response
envelope.

Orbit's own fake-agent tests substitute a CLI exactly this way
(`crates/orbit-core/tests/pi_fake_agent.rs`, `orbit-agent/src/providers/codex/codex_output.rs`
for the Codex JSONL shape, and the executor-onboarding runbook).

The test points the shipped
`codex` executor at `tests/fixtures/e2e_agent.sh`, makes the `sol` crew the default (and the only
member of every complexity pool, which outranks the default and which Orbit 0.50 seeds from the provider CLIs on the
machine) and enables it, so `worktree_setup`, the shipped `research_investigate` `agent_loop` step, the plugin's own
validate step, `git_commit`, `git_merge` and `update_task` all run unmodified.

The script does
what the activity's instruction tells an agent to do (reads the stub, runs a small experiment
with a control, writes the README and manifest with the worktree-mode writer, names the new
files as task context and persists an execution summary) and never commits or moves the task.

The executor gets `allow_fallback: true`, because a GitHub Ubuntu
image may have no usable `/usr/bin/bwrap` and Orbit otherwise refuses to start the agent; the
fallback applies only where the trusted sandbox binary is missing.

Where the sandbox does start,
the script runs confined, with the run worktree's Git directory read-only, so the worktree-mode
writer must keep its state in the worktree's `.orbit/tmp/` (it does); a writer that wrote into the
Git directory would pass only on an image without the sandbox.

One difference from production: a directory install has no verified first-party origin (Orbit's
`first_party_source` accepts only a `git+` URL of a constellation-works repository), so its tools
register as `research.<verb>`. The test's export rewrites the `research_validate` activity from
`orbit.research.validate` to `research.validate`; no other plugin file differs from the
repository.

## The live smoke run

`scripts/e2e-live.sh` is the operator script for the one live run: the same loop with a real
crew, on a disposable corpus, after the plugin has been installed and enabled on the host. It
spends real money, so it does nothing but print its plan unless it is given `--live` and
`ORBIT_RESEARCH_LIVE_CONFIRM=yes`.

The guard exists because an earlier version of the script
was run for real while its argument handling was being tested; its refusal paths are now covered by
`tests/e2e_live_script.rs`, which runs the script with a stub `orbit`, a private HOME and a PATH
holding only the stub plus the system directories.

```sh
scripts/e2e-live.sh --plan                       # steps only, touches nothing
ORBIT_RESEARCH_LIVE_CONFIRM=yes scripts/e2e-live.sh \
  --live --corpus /path/outside/any/repo/live-smoke --crew <crew>
```

The corpus directory must be new (or empty) and outside every Git work tree. The script then does this:

1. It registers the directory as an Orbit workspace.
2. It captures a small deterministic question: a seeded fair coin against a 60%-heads control coin over 100,000 flips.
3. It creates the hypothesis and the reserved result, then drafts and links the task.
4. It runs `orbit run job research_investigation` and waits, at most `--max-minutes` (default 45).
5. It reports the delivered Result section, and the provider and model Orbit recorded.
6. It runs `accept` twice. The second must be idempotent.
7. It appends the assessment you name with `--verdict` and `--strength` (default `inconclusive` and `anecdote`). It never infers one.
8. It prints the four panels.

It never installs, enables, upgrades or grants anything. Evidence goes to `<corpus>.evidence/`:

- `commands.log`, `timings.tsv`, and every command's stdout and stderr.
- `run-show.json`, `summary.txt`, `panels/` and `artifacts/`.
- `state.env`, which holds ids so that `--resume` skips finished steps.
- `cleanup.txt`, whose commands (workspace deregistration, worktree removal, deleting the corpus) are printed at the end and never run.

## On an Orbit that is too old

The manifest requires Orbit 0.50.0 or newer, in one range for Linux and macOS. On an older
Orbit the plugin stays inactive: validation exits successfully with a host incompatibility
warning, installation stages a disabled plugin, and enablement records grants but reports
the plugin as inactive.

Tool calls then fail with `policy_denied` and the required host
version before the backend runs. Orbit 0.24.0 passed the empty-workspace conformance goldens
it then had but failed a real installed `link` call on macOS, so installed callback checks
remain a separate CI gate.

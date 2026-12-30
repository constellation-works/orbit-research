# orbit-research — agent guide

A local research workbench for canonical Observatory Markdown records, with a CLI, an MCP server and an Orbit plugin. `CLAUDE.md` imports this file.

## Rules

- Work only on authorized scope.
- In a managed activity, leave commits and delivery transitions to the pipeline.
- Treat neither implementation nor a PR request as authorization to merge.
- Request task IDs from `orbit.task.add`; never invent one.
- Update task state with `orbit.task.update`; never edit task files directly.
- Don't add cross-crate dependencies without updating [`ARCHITECTURE.md`](ARCHITECTURE.md).
- Obtain Daniel's explicit authorization before bumping versions, tagging releases, or publishing packages; general implementation or merge approval authorizes none of these.
- Update affected docs in the same PR as the code. Stale docs are a review blocker.
- Never commit secrets: not in code, docs, records, commit messages or filenames.

## Gates

- Validate every change with `make test`.
- Lint every crate and target with `make clippy` (warnings denied); only the CLI crate also denies `unwrap`. Find the lint policy in `[workspace.lints]` in [`Cargo.toml`](Cargo.toml) and in [`clippy.toml`](clippy.toml).
- Check names, layout and the vendored standards with `make check-source-style`; `make test` runs it too.
- Run `./scripts/check-agent-context.sh --self-test` alongside `sh docs/standards/check.sh` when changing instruction files, CI gates, or standards configuration.
- Run the Mac tests (`Test (macos-latest)`) for Mac-only code: put the label `mac-ci` on the pull request. Without the label they are skipped.
- Before tagging a release, run `gh workflow run mac.yml --ref <branch>` with the exact release commit at the head of that branch, and wait for green. A skipped Mac check never counts.
- Report commands and outcomes at handoff — passed, failed, not run — never "tested".

## Code

- Follow [`ARCHITECTURE.md`](ARCHITECTURE.md) for layering and scoping, and [`docs/design-patterns/`](docs/design-patterns/) for reusable patterns.
- Propagate `orbit_research_common::Error` at fallible boundaries.
- Keep CLI output in its renderer; return values and errors from libraries instead of printing payloads.
- Default to `pub(crate)` visibility.
- Declare workspace dependencies with `.workspace = true`.
- Model errors as typed `thiserror` variants.
- Never expose internal task/friction IDs in user-facing output, CLI help (Clap renders `///`), or MCP text.
- Prefer the fewest moving parts: delete dead code and stale docs together, and keep compatibility only for an external contract or persisted format.
- Split a file approaching ~800 lines.

## Tests

- Mirror source filenames with unit tests in a sibling `tests/` dir ([`test_layout.md`](docs/design-patterns/test_layout.md)); reserve crate-root `tests/` for integration only.

## Orbit Workflow

For any Orbit lifecycle work, including task hygiene at commit and handoff, invoke the `orbit` skill; its `SKILL.md` routes to the matching reference.

<!-- canon:begin -->
<!-- Managed by canon sync; edits inside this block are overwritten. -->
## Standards from the constellation canon

This repository adopts these standards from the `constellation` canon, vendored read-only in `docs/standards/` (each a directory: `STD-nn.md` holds the rules, `why.md` and `checks.md` the reasons and gates):

- `STD-03@3` — [STD-03.md](docs/standards/STD-03-concurrency-and-process-safety/STD-03.md): Concurrency and process safety — locks, channels, durable writes, state evolution, subprocess lifecycles, destructive…
- `STD-05@4` — [STD-05.md](docs/standards/STD-05-security-boundaries/STD-05.md): Security boundaries — authority, filesystem containment, child environments, redaction, local network surfaces, supply…
- `STD-06@8` — [STD-06.md](docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md): Design docs and feature tracking — one folder per feature, a delivery stage separate from doc approval, a generated…
- `STD-09@9` — [STD-09.md](docs/standards/STD-09-project-docs/STD-09.md): Project docs — a shared structure for the README and common repository documentation
- `STD-11@7` — [STD-11.md](docs/standards/STD-11-agent-context/STD-11.md): Agent context — skills, instruction files, and any context an agent rereads
- `STD-12@13` — [STD-12.md](docs/standards/STD-12-source-style/STD-12.md): Language and source style — names, layout and idiom, as a common core with one subgroup per language

Follow them; they are normative. To deviate from a rule, record a decision in this repository's design docs citing `STD-nn@<version> §Rn` and list it under `[[adopt.deviation]]` in `canon.toml`; never edit `docs/standards/` (`sh docs/standards/check.sh` enforces this).
Reviewers check every change against the adopted standards and report violations as `STD-nn §Rn` with file:line evidence.
If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone.
Profile: [cli, rust, service, stateful]
Principles v1: [principles/principles.md](docs/standards/principles/principles.md)
<!-- canon:end -->

---
title: Research Workbench — Decisions
owner: astra
created_date: 2026-12-05
updated_date: 2026-12-28
status: Draft
feature: research-workbench
doc_role: decisions
type: design
summary: "Standing decisions for the research workbench."
tags: [research-workbench]
---

# Research Workbench — Decisions

Entries follow [design conventions](../CONVENTIONS.md): only surprising code or
rules governing future tradeoffs belong here.

The entries titled with a standard decline that standard of the `constellation` canon. The owner approved each one on 2026-12-24. [`canon.toml`](../../../canon.toml) lists them for the `canon` tool, which asks again when a declined standard changes in a part that concerns this repository.

## STD-01, STD-02 and STD-04 are declined for now

STD-01 at version 8 (command line), STD-02 at version 21 (architecture and errors) and STD-04 at version 7 (testing) are not adopted. The tool has had only upkeep since 14 November 2026, and following them is much work: STD-02 alone means rebuilding the crates' layers. Adopting them now was the alternative. Look again when someone starts a new feature here.

**Code anchors:** `canon.toml` (`[[adopt.declined]]`)

**Principles:** CP-4 over CP-3: following these three costs far more than the few changes made here would gain from them.

**Cost:** no rule of these three standards binds a change here, so a reviewer has only [`AGENTS.md`](../../../AGENTS.md) and [`ARCHITECTURE.md`](../../../ARCHITECTURE.md) to hold it to.

## STD-07 is declined: Orbit draws the panels

STD-07 at version 22 governs screens. The plugin returns rows, and Orbit's dashboard draws them. Look again if this repository renders a screen of its own; adopting the standard before then was the alternative.

**Code anchors:** `canon.toml` (`[[adopt.declined]]`)

**Principles:** CP-4 over CP-3: a standard that binds nothing here costs a reader its rules for nothing.

**Cost:** the titles and columns of the panels are checked against no written rule.

## STD-16 is declined: nothing has been released

STD-16 at version 3 governs releases. The tool is built from source and has never published one. Adopting it early was the alternative. Look again before a first release.

**Code anchors:** `canon.toml` (`[[adopt.declined]]`)

**Principles:** CP-4 over CP-3: a standard that binds nothing here costs a reader its rules for nothing.

**Cost:** a first release has to adopt the standard before it is prepared.

## No design covers the project as a whole

**Recorded:** 2026-12-26 · Answers `STD-06@8 §R18`, which asks for `docs/design/0-orbit-research/`, numbered DS-00, only where a repository keeps such a design.

This repository keeps none. [`ARCHITECTURE.md`](../../../ARCHITECTURE.md) maps the code that exists: the crates, what each one owns and which may depend on which. It proposes nothing and has no vision. The research workbench comes closest, since it began as the design of the whole application. What is still in force there is the corpus, its writes and the operation contracts; the terminal has a design of its own, and the plugin and its panels are described in `ARCHITECTURE.md`. So the workbench stays a feature, DS-01.

The alternative was to move the workbench to `0-orbit-research` as DS-00. That folder must keep a vision, and nobody has set a direction for a tool that gets only upkeep. Open the folder when someone does; DS-00 stays free for it.

All three designs began in one commit on 2026-09-20. The workbench comes first because the other two build on it, and those follow by name.

**Code anchors:** `scripts/generate-feature-board.py::check_project_folder`

**Principles:** CP-4 over CP-3: a project folder written only to look like other repositories would hold a vision that nobody has.

**Cost:** a reader who wants the direction of the whole tool finds no page for it.

## Branch cleanup removes worktrees and branches without an ownership check

**Recorded:** 2026-12-28 · Deviation from `STD-03@3 §R29`, to be repaired by 2027-01-31.

STD-03@3 §R29 lets code delete only what a record proves it owns, never what a location or a name suggests. Nothing records who made a worktree or a branch, so `make cleanup-branches CONFIRM=1` selects every one except the primary and invoking checkouts, `main`, `agent-main` and the branches those checkouts have out. Until such a record exists, the operator who read the list and passes `CONFIRM=1` stands in for it.

Without `CONFIRM=1` the script only lists. With it, the script first saves uncommitted changes as patches and ignored files as an archive, and pins unmerged tips under `refs/cleanup-backups/`. It keeps and reports what it cannot read or save.

The script is Canon's, copied byte for byte, and Canon holds its tests. The alternative, a version changed here, would drift from the copies in the other repositories. The repair, an owner record written when a worktree is made, is also made in Canon and copied here.

**Code anchors:** `scripts/cleanup-branches.sh`; `Makefile` (`cleanup-branches`); `canon.toml` (`[[adopt.deviation]]`)

**Principles:** CP-4 over CP-3: one shared script with a dated exception costs less than an ownership record that only this repository would write.

**Cost:** on a host where an Orbit drain is in progress, `CONFIRM=1` would remove live worktrees. Patches, archives (which can hold a local secret) and pinned refs stay until somebody deletes them.

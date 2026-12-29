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

## Path checks trust the writers they share a checkout with

**Recorded:** 2026-12-28 · Deviates from `STD-05@4 §R7`, under which a check and the operation it guards share one resolution of the path.

For the records and the state it keeps in a checkout, the tool checks the directories on a path for links, then opens the path by name. It refuses a link in the last component, by opening without following links or by checking first. It does not hold the checked directories open, so the check assumes that no other process replaces one of them in the meantime. That is the limit the [design](2_design.md#5-concerns--honest-limitations) already states: other writers must cooperate, and path checks are not a hostile-filesystem sandbox. A process with the tool's own rights gains nothing by replacing a directory: it can already read and write everything the tool can.

The alternative was to open every directory in turn and work relative to its handle, in each read, write, rename and sync. That needs a new dependency or unsafe code on every path. Look again before the tool works in a checkout while another user or a less trusted process can write to it.

A new workspace's target directory and a file named on the command line are used as the user gave them; this decision does not cover them.

**Code anchors:** `crates/orbit-research-store/src/writer/journal.rs::journal_dir`, `crates/orbit-research-store/src/worktree.rs::read_binding`

**Principles:** CP-4 over CP-3: handles in every file operation cost far more than they would protect here.

**Cost:** a reviewer cannot hold a change here to all of `STD-05 §R7`; only its rule on links in the last component binds in full.

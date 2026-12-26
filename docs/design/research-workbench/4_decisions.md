---
title: Research Workbench — Decisions
owner: astra
created_date: 2026-12-05
updated_date: 2026-12-26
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

The entries below decline standards of the `constellation` canon. The owner approved each one on 2026-12-24. [`canon.toml`](../../../canon.toml) lists them for the `canon` tool, which asks again when a declined standard changes in a part that concerns this repository.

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

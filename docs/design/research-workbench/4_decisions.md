---
title: Research Workbench — Decisions
owner: astra
created_date: 2026-12-05
updated_date: 2026-12-05
status: Draft
feature: research-workbench
doc_role: decisions
type: design
summary: "Deviations from the adopted design-doc standard that this feature carries until its folder is conformed."
tags: [research-workbench]
---

# Research Workbench — Decisions

Entries follow [design conventions](../CONVENTIONS.md): only surprising code or
rules governing future tradeoffs belong here.

## Deviation: STD-06@5 §R2, no scaffolded decisions doc

**Recorded:** 2026-12-05 · [ORB-29285] adopts the design-doc standard and finds this folder predates it.

**Paths:** `docs/design/research-workbench/`.

**Context:** The folder was written before STD-06 was adopted and carries no
`4_decisions.md`, which STD-06@5 §R2 requires from the start. No decision entry
currently qualifies under §R10, so the file would hold none.

**Decision:** Leave the folder unscaffolded until [ORB-32350] conforms it, and
do not scaffold the file in the adoption change, which is limited to
frontmatter and deviation entries. Delete this entry when the scaffold lands.

**Consequences:** The real alternative is scaffolding an empty
`4_decisions.md` in the adoption change. Cost: until [ORB-32350] lands, the
folder fails §R2 and a reader finds no decisions doc to read.

## Task References

- [ORB-29285] — adopts STD-06 and records this deviation.
- [ORB-32350] — conforms the folder and removes this deviation.

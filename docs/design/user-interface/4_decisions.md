---
title: Research dashboard — Decisions
owner: astra
created_date: 2026-12-05
updated_date: 2026-12-05
status: Draft
feature: user-interface
doc_role: decisions
type: design
summary: "Deviations from the adopted design-doc standard that this superseded feature carries until it is archived."
tags: [research-workbench]
---

# Research dashboard — Decisions

Entries follow [design conventions](../CONVENTIONS.md): only surprising code or
rules governing future tradeoffs belong here.

## Deviation: STD-06@5 §R2 and §R14, superseded feature kept in place

**Recorded:** 2026-12-05 · [ORB-29285] adopts the design-doc standard and finds this folder predates it.

**Paths:** `docs/design/user-interface/`.

**Context:** The standalone dashboard this feature designs is removed and the
overview is `stage: parked`. STD-06@5 §R14 requires a feature that is gone for
good to be deleted or archived under `docs/design/_archived/`, and §R2 requires
a scaffolded `4_decisions.md`. Moving the folder and rewriting its banners
exceeds the adoption change, which is limited to frontmatter and deviation
entries.

**Decision:** Keep the folder in place as `parked`, with no further scaffold,
until [ORB-32350] archives or deletes it. Delete this entry when that lands.

**Consequences:** The real alternative is archiving the folder in the adoption
change. Cost: until [ORB-32350] lands, a dead design appears on the feature
board as parked and the folder fails §R2 and §R14.

## Task References

- [ORB-29285] — adopts STD-06 and records this deviation.
- [ORB-32350] — archives or deletes the folder and removes this deviation.

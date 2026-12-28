---
title: Research Application — Design
owner: codex
created_date: 2026-09-20
updated_date: 2026-12-28
status: Draft
feature: research-workbench
doc_role: design
type: design
summary: Research application architecture implementation contract.
tags: [research-workbench]
paths: ["crates/orbit-research-core/src/**", "crates/orbit-research-store/src/**"]
related_features: [terminal-interface, user-interface]
related_artifacts: [DANI-10590]
---

# Research Application — Design

> **Historical note (2026-09-27):** `orbit-research-web` and the Orbit CLI
> adapter (`Core -> external Orbit CLI`) described below were removed; Core no
> longer owns backend admission, execution correlation or receipt acceptance.
> See [ARCHITECTURE.md](../../../ARCHITECTURE.md) for the current four-crate
> graph and the constellation `operations/research/orbit-research-plugin.md`
> spec for the superseding design. Sections 2–5 (concurrency, Store boundaries
> and write transaction) are unaffected and still current.

This document describes application and persistence ownership. [DANI-10590]
separates Store mechanics and makes snapshot and recovery semantics explicit.

## 1. Crate Boundaries (historical — see the note above)

```text
CLI (composition) -> Core -> Store
                 -> CLI MCP transport -> Core
Core -> Common <- Store (workspace leaf)
Store -> owner Markdown/Git + local request log
```

| Crate | Owns | Must not own |
|---|---|---|
| orbit-research-common | passive shared record/reservation types and typed errors | I/O, configuration loading, application decisions, workspace dependencies |
| orbit-research-store | schema validation, Git identity, canonical files, writer lock, reservation intents and request correlations | agent execution, task policy, HTTP/JSON-RPC |
| orbit-research-core | application use cases, work scope, local request correlation | browser rendering, CLI formatting, duplicate scientific storage, Orbit subprocesses |
| orbit-research-cli | args, configuration composition, central output renderer, stdio MCP transport, process lifetime | direct scientific file mutations |

Core is the common operation boundary. Typed request/response contracts belong here;
transport adapters deserialize, call and render. Store contains durable atomicity and
schema checks; Core contains workflow policy. Keep exports narrow, errors typed,
dependencies workspace-managed and tests at the owning boundary. Do not introduce a
crate for each module or import any Orbit implementation crate. Dependency checks are
executable in scripts/check-dependency-direction.sh; ARCHITECTURE.md is the root map.

CLI owns the bounded stdio MCP transport; its startup corpus scope cannot be changed
by tool arguments. Common remains the Store/Core leaf for scientific types and errors.

Core modules: corpus use cases, work planning, and request correlation. Store modules:
corpus reader, record codec/scaffolds, validation, Git access, guarded writer,
request log and workspace scaffold. Module roots contain declarations and exports.

There are no separate contract/owner/import/index crates or retained legacy JSON
command paths. Common holds passive research records and errors; Store
persists Markdown and operational request logs; Core owns application policy.

## 2. Concurrency

Reserve and commit Q/H/T/R identifiers on the integration checkout before dispatch.
Workers receive exact IDs and source revisions, never independently allocate max+1.
For a shared R item, contribution tasks own code/<unit> and artifacts/<unit>. They do
not update the shared README or input manifest. A dependency-gated synthesis task
updates those shared records after contributions land. Independent conclusions use
independent R items with derived_from links. Orbit owns worktree and task coordination.

## 3. Store Read Boundaries

`corpus.rs` coordinates reads. `record.rs` owns frontmatter/body encoding and
canonical names; `validation.rs` owns the compiled owner contract and whole-corpus
checks. Reference targets are validated across all records before lineage traversal,
which shares its completed-node set rather than revisiting every ancestry chain.
`git/read.rs` resolves refs, commits, trees and blobs in-process (via `gix`, no
subprocess), so it distinguishes a negative ancestry test from an unresolvable
revision without any Git command output to parse. `git/mod.rs` keeps the
process boundary and its command-status interpretation, separating binary
reads from trimmed command output, but only the primary-mode writer's
commit/lock plumbing reaches it.

`snapshot()` is a validated working-tree view for browsing and editing. Its
`revision` is the base HEAD. `committed_snapshot()` resolves HEAD once, reads both
schema and records from that immutable commit and supplies every work plan and plan
validation. Uncommitted findings do not silently enter a dispatch plan. Record
SHA-256 and Git blob identity are computed from the same bytes; no second path read
can assign a different file version's hash to a record.

The opened working contract is compiled once and reused for reads and writes.
Committed reads reuse it when the committed schema is identical; otherwise they
compile the schema from the selected commit. A changed working schema requires
reopening the writer handle.

## 4. Store Write Transaction

`writer.rs` retains one shared integration-checkout lock and a private `Writer`
for both reservation and question revision. Public operations prepare a canonical
record; the writer persists the intent, applies owned files, validates, stages,
commits and persists the receipt. New requests require a clean primary checkout.
`writer/journal.rs` verifies the primary journal directory before the lock or any
intent is used; see the [write contract](specs/contracts.md#writes-and-recovery).

`writer/lock.rs` bounds lock acquisition for this writer and the worktree writer
by polling a non-blocking OS lock to a 10-second deadline. The holder writes a
diagnostic record into the lock file after acquiring it; see the
[write contract](specs/contracts.md#writes-and-recovery).

Creation retains the caller's request key. Revision derives its retry identity
from record ID, expected blob and the requested title/body/tags. The persisted
revision intent includes original and intended bytes. A retry may encounter the
original file or the exact intended replacement; any different bytes refuse.
Snapshot record paths and persisted intent paths use Git's forward-slash form on
every platform. Loading an older intent also normalizes native separators before
comparing its owned paths with Git's staged paths.

Intents are written through synced temporary files and atomically published, then
the parent directory is synced. Canonical files use the same atomic publication
mechanism. Existing revision file permissions are retained. When Git definitely
refuses staging or committing, the writer rolls back its files and index entries
and discards the intent after rollback. Uncertain outcomes and conflicts retain
the intent for recovery.

Recovery searches from the intent's parent through HEAD for the request's trailer
commit. It verifies the commit's first parent and every owned file's exact bytes,
including an R item's manifest, and rejects unrelated changed paths. A retry returns
the commit that completed the request. With an unfinished intent, an advanced HEAD,
and no matching commit, a clean checkout lets the writer discard the intent and
evaluate the request against the current corpus. Older creation intents without
`files` are read using their existing path and text plus the canonical R manifest.

## 5. Concerns & Honest Limitations

- The lock coordinates this writer only. Owner scaffolders and external Git or
  filesystem writers must cooperate; validation is not a substitute for that
  authority contract. Path checks are not a hostile-filesystem sandbox.
- Working-tree reads can span concurrent filesystem edits. They are not atomic
  snapshots; only committed reads promise one immutable revision.
- Each record still requires Git subprocess work. No persistent index or new
  storage service is introduced. Optimize process count only with measured need.
- Directory synchronization is exercised on the supported Mac/Unix execution
  environment; this change does not certify Windows filesystem behavior.

## Task References

- [DANI-10590] — fixes lineage failure handling, separates Store modules, pins work
  plans to committed snapshots and unifies creation/revision recovery.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.

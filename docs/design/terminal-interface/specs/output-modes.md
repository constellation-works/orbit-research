---
type: design
summary: "Mode precedence, machine compatibility, streams, errors and migration."
---

# Spec: Output Modes

Every ordinary command returns a structured payload. One sink resolves its
presentation; explicit help/version and MCP protocol traffic are separate.

## Why This Exists

Readable help and predictable pipes cannot depend on each command making its own
TTY or formatting decision. See [payload decision](../4_decisions.md#presentation-must-not-alter-the-scientific-payload).

## 1. Resolution

Precedence: `--json` (shorthand for `--format json`), then explicit
`--format auto|table|json|ndjson`, then `ORBIT_RESEARCH_FORMAT`, then `auto`. Auto resolves to table on stdout TTY and
plain otherwise. Width and color are resolved only in `output/sink.rs`.

| Mode | Record list | Other result |
|------|-------------|--------------|
| auto, terminal | Compact table | Full labeled detail or resource text |
| auto, pipe | Headerless full TSV | Full labeled detail or resource text |
| table | Table with stable columns before width fitting | Full labeled detail |
| json | One page: `revision`, `total`, `records`, `next` | Complete JSON value |
| ndjson | One record of the page per line | One JSON value per line |

Explicit table output in a pipe is header-bearing, untruncated and uncolored.
JSON is pretty on a terminal and compact otherwise. NDJSON flushes every record.
Neither machine mode truncates or injects display-only fields.

## 2. Payload Compatibility

Preserve canonical field types, names, body text and identifiers. A list entry
holds `id`, `kind`, `path`, `git_blob` and, under `metadata`, `title`, `status`,
`tags`, `created` and `updated`; `research show` returns the complete record. Do not add display nulls
or formatted timestamps to change the application's schema. Canonical absent
fields remain as provided by Core. Machine consumers must select a machine mode.

`research check` returns its own compact object with `valid`, `base_revision`,
`record_count` and `tag_count`; it does not return record bodies. Human modes
render that result as one validation summary line.

`research list` and `research work-links` return a page in both machine modes:
newest first, 50 entries unless `--limit` (1 to 200) says otherwise, fewer when
they would pass 64 KB, and always at least one. `next` is the cursor for `--after`
and is null on the last page; `total` counts everything the filters select.
`research list` filters by `--kind`, `--status` and `--tag`, `work-links` by
`--research-id`. Human modes print the whole listing in its stored order, or one
page when `--limit` or `--after` is given. The
[decision](../4_decisions.md#a-json-listing-is-a-bounded-page) has the reasons.

## 3. Streams and Exit Codes

- stdout: successful payload or requested help/version only.
- stderr: errors, empty-list notices, column-drop warnings and, for a page in any
  mode but JSON, a line that says how to go on.
- 0: success, requested help/version, bare root help, or closed stdout pipe.
- 1: command failure. 2: invalid command-line usage.
- JSON/NDJSON errors: one JSON object on stderr with nested `error.code`,
  `error.message`, and optional `error.problems`; stdout remains empty.
- Human errors: readable text on stderr, never escaped JSON containing usage.
- Progress, if later introduced, is terminal-only on stderr and forbidden in
  machine modes. None is implemented today.

## 4. Protocol Exceptions

`mcp` stdout is exclusively JSON-RPC; `--format` cannot change it. Help and root
version always remain readable text, even under a machine format preference.
`resource --version` selects a resource revision rather than process version.

MCP replies preserve request IDs, including requests using a notification method
name. Actual notifications omit `id` and receive no reply. Malformed request
envelopes return `-32600`; unsupported methods return `-32601`; invalid tool
names and arguments return `-32602`. Application execution failures remain tool
results with `isError: true`. These follow the
[JSON-RPC request contract](https://www.jsonrpc.org/specification#request_object)
and [MCP tool error distinction](https://modelcontextprotocol.io/specification/2024-11-05/server/tools#error-handling).

## 5. Migration

The previous default was JSON. Scripts must add `--format json` or set
`ORBIT_RESEARCH_FORMAT=json`; explicit JSON retains its payload schema. Bare
invocation is now successful help. Do not copy Orbit's legacy `--json` flags or
its task-specific error envelope into Research.

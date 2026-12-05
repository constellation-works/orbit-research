# orbit-research-cli

The CLI is the composition boundary for the research application: argument parsing, output, and the MCP and plugin transports. Core owns application policy; see [`ARCHITECTURE.md`](../../ARCHITECTURE.md).

## Rules

- Keep parsing in `src/parse.rs`, output policy in `src/output/`, and research/workspace command surfaces under `src/command/`.
- Keep corpus validation and application policy in Core; add no alternate stores or tool arguments to the CLI.
- Keep tool definitions and application dispatch in Core; limit transports to wire-protocol translation.
- Bound the size of each request the MCP stdio transport reads.
- Write protocol data to stdout and diagnostics to stderr.
- Keep packaged tool templates out of this crate; treat `.orbit-plugin/plugin.yaml`, `.orbit-plugin/schemas/` and `.orbit-plugin/definitions/` as the Orbit plugin manifest and definitions, not CLI assets.
- Do not copy Orbit's audit middleware's dependency on its runtime and persistent audit store into this app; execution audit remains owned by Orbit.
- Retain Git and Core/Store correlation evidence for research mutations.
- Add a CLI audit adapter only against a defined Core contract, never as a duplicate engine.
- Follow Orbit's generic panel renderer for shapes sourced from `src/panels.rs`; see [`ARCHITECTURE.md`](../../ARCHITECTURE.md).

## Tests

- Place parser, MCP, plugin-transport and panel tests under `src/tests/`, renderer tests under `src/output/tests/`, and golden output fixtures under `src/snapshots/`.
- Keep composed subprocess tests and the plugin schema/registry parity check under crate-root `tests/`.

## Terminal interface

- Follow [design conventions](../../docs/design/CONVENTIONS.md) and the local [terminal-interface design](../../docs/design/terminal-interface/2_design.md). Its [output modes](../../docs/design/terminal-interface/specs/output-modes.md), [table rendering](../../docs/design/terminal-interface/specs/table-rendering.md) and [styling](../../docs/design/terminal-interface/specs/color-and-styling.md) specs govern this crate.
- Keep the full design folder current with output changes.
- Return structured values from commands; resolve terminal capabilities once in the sink (`src/output/sink.rs`) and own presentation in the renderer (`src/output/render.rs`).
- Default to readable help and human output; retain explicit JSON/NDJSON.
- Never render human output into MCP stdout.
- Document a [detail command](../../docs/design/terminal-interface/references/detail-commands.md) for every shortened list field.

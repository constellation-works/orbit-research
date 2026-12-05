# orbit-research-core

Core owns research application policy and composition. Follow the repository [architecture](../../ARCHITECTURE.md) and owning feature contracts.

## Rules

- Use local research types; import no Orbit utilities, types, or implementation crates.
- Keep persistence in Store, passive shared values in Common, and transport protocols in CLI; see [Core module ownership](../../ARCHITECTURE.md#core-module-ownership).
- Leave execution, dispatch, and cancellation to Orbit; never shell out to it from this crate.
- Keep scientific support separate from execution success.
- Bundle no data in this crate; keep the plugin's skill, job, and activities under `.orbit-plugin/`, not here.

# Contributor architecture

This is a source-tree map for contributors to the compatibility layer. For installation and user-facing options, see [the documentation hub](../README.md#documentation-hub). Start with [CONTRIBUTING.md](../CONTRIBUTING.md) and [AGENTS.md](../AGENTS.md) before changing code or opening a PR.

## Workspace map

The root [Cargo.toml](../Cargo.toml) defines a Rust workspace containing `apps/*` and `crates/*`. The following entry points are useful when tracing a bug to its owning subsystem.

| Component | Responsibility |
| --- | --- |
| [`apps/larp`](../apps/larp/src/main.rs) | Command-line front end: dispatch, inspection, translation, runtime startup and diagnostic reports. |
| [`larp-core`](../crates/larp-core/src/lib.rs) | Shared configuration, filesystem policy, logging, localization and switches. |
| [`larp-pe`](../crates/larp-pe/src/lib.rs) | Read-only PE32+ analysis in [`image.rs`](../crates/larp-pe/src/image.rs) and COFF import-library analysis in [`implib.rs`](../crates/larp-pe/src/implib.rs); not the place for executable patching. |
| [`larp-loader`](../crates/larp-loader/src/lib.rs) | Image preparation, native module loading, import resolution and TLS/thread lifecycle. |
| [`larp-hle`](../crates/larp-hle/src/lib.rs) | Console system API implementations, import registry and host pass-through policy. |
| [`larp-gpu`](../crates/larp-gpu/src/lib.rs) | Console graphics API implementation on host D3D12: resources, descriptors, queues, pipeline states and frame pacing. |
| [`larp-shader`](../crates/larp-shader/src/lib.rs) | Shader container parsing, GFX10 translation and host shader emission. |
| [`larp-formats`](../crates/larp-formats/src/lib.rs) | Pure platform data-format transformations: texture layouts in [`texture.rs`](../crates/larp-formats/src/texture.rs), BCPack in [`bcpack.rs`](../crates/larp-formats/src/bcpack.rs), and XMA in [`xma.rs`](../crates/larp-formats/src/xma.rs). |
| [`larp-pipeline`](../crates/larp-pipeline/src/lib.rs) | Deterministic offline converters and content-addressed caching of their outputs. |
| [`larp-game`](../crates/larp-game/src/lib.rs) | Title-specific build identification, container formats, settings and hook definitions. |
| [`larp-deflate`](../crates/larp-deflate/src/lib.rs) | Native DEFLATE backend; the vendored libdeflate source remains in `third-party/`. |
| [`larp-tracy`](../crates/larp-tracy/src/lib.rs) | Optional profiling instrumentation shared across subsystems. |

## Launcher modules

| Path | Responsibility |
| --- | --- |
| [`src/main.rs`](../apps/larp/src/main.rs) and [`src/cli.rs`](../apps/larp/src/cli.rs) | Process setup and dispatch; command definitions and argument validation. |
| [`src/runtime/`](../apps/larp/src/runtime/mod.rs) | Title startup, live hooks and compatibility adapters. |
| [`src/platform/`](../apps/larp/src/platform/mod.rs) | Host runtime selection, driver settings and Windows integration. |
| [`src/diagnostics/`](../apps/larp/src/diagnostics/mod.rs) | Startup information, recommendations, heap events and log reports. |
| [`src/offline/`](../apps/larp/src/offline/mod.rs) | PE/shader inspection, translation and `pascal-audit`, without launching the title. |

## Build, tools and assets

- Keep the Cargo manifest, lockfile, Rust toolchain and formatting config at the repository root. The Nix/direnv entry points and `.larp-root` stay there as well: they configure or identify the workspace rather than the launcher crate.
- Cargo build scripts stay with their packages. The launcher build script compiles [replacement shaders](../shaders/replace/README.md) and reads [shaders/](../shaders/); it does not consume the developer tools below.
- [`docs/pascal/`](pascal/build-status.md) contains branch status and the [frame-budget plan](pascal/frame-budget-plan.md). [`tools/pascal/materials.py`](../tools/pascal/materials.py) is the companion archive-inspection helper. [`tools/benchmarks/`](../tools/benchmarks/) holds standalone microbenchmarks; [`tools/measure/`](../tools/measure/ANALYZE.md) holds measurement and analysis tooling. [`tools/Build-Pgo.ps1`](../tools/Build-Pgo.ps1) remains the Windows PGO build entry point.
- Platform scripts stay under [`linux/`](linux.md) and documented Windows launchers under [`docs/launchers/`](launchers/README.md). Game archives, SDK binaries, captures and build outputs are not source inputs to commit; keep them outside the tracked tree.

## How the pieces fit together

- The CLI coordinates commands and runtime startup. Shared configuration and logging live in `larp-core`, rather than in individual commands.
- `larp-pe` reads image metadata. `larp-loader` handles native loading and import binding; `larp-hle` supplies console API implementations and decides which host imports are allowed. Keep parsing separate from runtime side effects.
- Graphics calls cross into `larp-gpu`. Shader translation is a separate concern in `larp-shader`; pure format transformations belong in `larp-formats`. Do not assume the offline conversion cache in `larp-pipeline` is the same as the GPU's runtime pipeline or shader caches.
- The `larp-hle` DirectStorage submit-capacity benchmark and the limits of its measurements are described in [the benchmark guide](dstorage-submit-benchmark.md).
- For offline `larp translate`, `LARP_HOST_MAX_WAVE=32` selects the 32-lane host path and `LARP_HOST_NVIDIA=1` enables NVIDIA-specific shader emission. These are translation overrides; they do not replace runtime GPU detection in `larp-gpu` ([`translate.rs`](../apps/larp/src/offline/translate.rs)).
- Title-specific behavior belongs in `larp-game` where appropriate. Profiling instrumentation is exposed through `larp-tracy` and the corresponding build feature.

## Pascal Corner conversion

The [D3D12 adapter](../crates/larp-gpu/src/meshemu.rs) owns resource
lifetimes, mapped upload writes and dispatch recording. The [CPU job planner](../crates/larp-gpu/src/meshemu/jobs.rs)
validates complete ranges before emitting any record and defines the upload
table layout. The [lookup](../crates/larp-gpu/src/meshemu/lookup.rs) only
maps job keys to their first output slot; multi-record draws still need
contiguous slots. Changes to range validation and reuse can be tested without
D3D12. The conversion shaders live next to the planner as [batched](../crates/larp-gpu/src/meshemu/convert_batch.hlsl)
and [direct](../crates/larp-gpu/src/meshemu/convert_direct.hlsl) HLSL sources.

## Choosing a first change

1. Locate the report in the grouped issue backlog and look for overlapping pull requests using the catalogs linked in [AGENTS.md](../AGENTS.md).
2. Follow the relevant entry point above to the owning module. Reproduce the problem on current `main` and add a focused regression test for code fixes. Prefer synthetic test inputs when practical.
3. Keep platform-specific work gated or on the correct track. Preserve adapter/driver/PIX scoping of Windows pipeline blobs and follow the shader-cache rules in `AGENTS.md`.
4. Keep user-supplied files and generated data outside the repository. Never commit game data, binaries, proprietary assets, dumps or keys.

## Verification

The contribution guide specifies these workspace checks:

```text
cargo test --workspace
cargo check --workspace --features diagnostics
cargo build --release -p larp
```

Report which checks actually ran and distinguish unit tests from in-game and hardware verification. Performance changes need measured before/after evidence; shader changes need the cache-impact classification described in [CONTRIBUTING.md](../CONTRIBUTING.md) and [AGENTS.md](../AGENTS.md). Keep the PR limited to one change.

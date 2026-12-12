# PIVOPASCAL

PIVOPASCAL is an experimental fork of [LarpCity](https://github.com/larpcity/larp), an Xbox Series compatibility layer for Windows. This fork targets NVIDIA Pascal GPUs without native mesh-shader support, with the GeForce GTX 1070 Ti as the reference card.

The repository contains source code only. It does not include game files or assets. Use your own copy of the title. The executable remains `larp.exe`.

## Pascal work

- For compatible mesh shaders, a compute pass writes indices and a generated vertex shader evaluates vertex attributes during the draw.
- Compatible indirect mesh work can share preparation of arguments and indices while preserving command order and resource barriers.
- The `pascal-audit` command compares selected shader pipelines offline. Experimental async compute remains off by default.

## Measured results

Reference system: GTX 1070 Ti, Ryzen 7 3700X and 32 GB RAM. Full-frame replay output was 1280×720; some internal targets were 853×480.

| Measurement | Observed GPU time |
|---|---:|
| Saved-frame D3D12 replay, two runs across 16 graphics submissions | 82.52 ms and 86.38 ms |
| Offline A/B replay for one mesh family, reference vs. index-only path | 89.2 ms vs. 81.8 ms |

The full-frame replay excludes game CPU work, presentation and some queue or synchronization overhead. The A/B result applies to one mesh family, and small image differences were observed. Neither measurement establishes gameplay FPS. The 20–30 FPS target has not been reached.

See [Pascal build status](docs/pascal/build-status.md) for hardware limits and [the frame-budget plan](docs/pascal/frame-budget-plan.md) for measurement details and remaining work.

## Repository structure

| Path | Responsibility |
|---|---|
| [`apps/larp/src/`](apps/larp/src/) | CLI entry point and arguments; launcher code split into `runtime/`, `platform/`, `diagnostics/` and `offline/`. The Pascal audit lives in [`offline/pascal.rs`](apps/larp/src/offline/pascal.rs). |
| [`crates/larp-gpu/`](crates/larp-gpu/) and [`crates/larp-shader/`](crates/larp-shader/) | Host D3D12 graphics, pipeline execution and shader translation. |
| [`crates/`](crates/) | Shared configuration, game formats, PE loading and console API implementations. |
| [`shaders/replace/`](shaders/replace/) and [`third-party/`](third-party/) | Replacement shader sources and vendored dependencies. |
| [`tools/pascal/`](tools/pascal/) and [`tools/measure/`](tools/measure/) | Pascal archive inspection and performance analysis. |
| [`docs/`](docs/) | Setup, troubleshooting and contributor documentation; Pascal notes are in [`docs/pascal/`](docs/pascal/). |

The root [Cargo workspace](Cargo.toml) keeps shared build configuration in one place. See the [architecture guide](docs/architecture.md) for crate and module boundaries.

## Building from source

On Windows x64, use Rustup with the repository's [pinned toolchain](rust-toolchain.toml), Visual Studio C++ Build Tools and the Windows SDK. Set `DXC` to the full path of `dxc.exe` if the build cannot find it.

```powershell
cargo build --locked --release -p larp
```

### Running a source build in place

The build produces `target\release\larp.exe` and compiles replacement shaders into `target\shader-replace\`. The source build does not bundle the Agility SDK or optional upscaler DLLs. See the [setup guide](docs/setup-and-quickstart.md) for the runtime directory layout, and [troubleshooting](docs/troubleshooting-and-crashes.md) for source-build issues. For a project-specific build, compile this fork; upstream release packages do not identify the code in this branch.

## Documentation Hub

| Guide | Coverage |
|---|---|
| [Pascal build status](docs/pascal/build-status.md) and [frame-budget plan](docs/pascal/frame-budget-plan.md) | Fork-specific changes, measurements, limitations and remaining work. |
| [Architecture](docs/architecture.md) and [contributing](CONTRIBUTING.md) | Workspace layout, subsystem responsibilities and checks. |
| [Setup and quick start](docs/setup-and-quickstart.md) and [Windows launchers](docs/launchers/README.md) | Runtime layout, profiles and setup. |
| [Settings](docs/recommended-settings.md), [controls](docs/controls-and-input.md) and [environment variables](docs/environment-variables.md) | Configuration and input reference. |
| [Troubleshooting](docs/troubleshooting-and-crashes.md), [FAQ](docs/faq.md) and [security](SECURITY.md) | Common failures, log collection and private security reporting. |
| [LarpCity release guide](docs/releases.md) and [upstream releases](https://github.com/larpcity/larp/releases) | Package formats and release channels for upstream LarpCity. |

## Upstream LarpCity

The upstream project maintains the main [LarpCity repository](https://github.com/larpcity/larp), [support discussions](https://github.com/larpcity/larp/discussions) and [original CNF source snapshot](https://github.com/larpcity/larp/tree/stock-original). This fork inherits the compatibility layer and its documentation; the measurements above describe the Pascal work here.

## Credits, Contributors & License

### Upstream Foundations
- **[LarpCity](https://github.com/larpcity/larp)** and its contributors maintain the compatibility layer on which this fork is based.
- **CNF (`larp` commit `1c2a608`, `GPL-3.0-or-later`)** — original `larp` base preserved untouched on the [`stock-original`](https://github.com/larpcity/larp/tree/stock-original) branch.
- **VIctory** by Marvisak and contributors (`GPL-3.0-or-later`); the upstream repository currently answers with a DMCA takedown notice (HTTP 451).
- **[Darner](https://github.com/tyr0nsur/Darner)** and contributors (`GPL-3.0-or-later`) for DualSense HID, button prompts, `nv-profile`, HDR10, exposure, AMD `amdxc64` fixes, phone audio, direct mouse camera, and Z-ROX controller hold.
- **XCL** by ivall and contributors (`GPL-2.0-only`) as behavioral reference; the upstream repository currently answers with a DMCA takedown notice (HTTP 451).

### Community Contributors & Maintainers
Upstream contributors to LarpCity:
- **Core Reviewers, GPU, Shaders, Memory & Stability:** `@vanya890`, `@ZerefDragnee1l`, `@Kal0s-design`, `@weidana678-star`, `@snakeed`, `@erdtreefaithful`, `@yyc160`, `@kadiratesdev`, `@ambrosia-works`, `@Lakanya`, `@smacket-dev`, `@prikhi`, `@SteamEngineAmur`, `@ExzoTikStyle`, `@unluckiestly`, `@mikakod`, `@az1111mb`, `@HolyRoses`, `@DriifterSelf`, `@Logan1h`, `@iws322112`, `@rtho782`, `@kirksw`, `@talfour`, `@Sans0001010`, `@owsware`, `@Bud-Open`, **Mitto** (`drawn-pipelines.txt` hot-PSO residency design).
- **AMD RDNA Debugging, Live-Quads Breakthrough & Community Forks:** `@Dyll-Dot`, `@Skilletz-ttv`, `@Spo7ty`, `@iceboerg00` (`larp-amd`), `@Bov3rs` (`larp-amd`), `@Zelbrad` (`VIda-LARP`), `@StormicK` (`larp-amd-linux`), `@MrStuffnStuff` (`larp-amd-linux`, repository unavailable (HTTP 404)).
- **Linux / SteamOS / Proton:** `@cadae`, `@r32601366`.
- **Controls, Input, Ultrawide, UI & Localisation:** `@greedtv92`, `@IndianStalker`, `@Kassadd`, `@860776819`, `@Logard0`, `@Lynat1k`, `@Wraithstalker90`, `@H-Bole`, `@Magn-coder`, `@SheppardX`, `@Omnicrash`, `@compl3xity1337`.
- **Fluxer Community Moderators:** **Xinsys** (`Xinsys#6772`) and **NotPecunia** (`9soqko#7988`).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

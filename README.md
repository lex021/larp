# PIVOPASCAL

PIVOPASCAL is an experimental fork of [LarpCity](https://github.com/larpcity/larp), an Xbox Series compatibility layer for Windows. This fork targets NVIDIA Pascal GPUs without native mesh-shader support, with the GeForce GTX 1070 Ti as the reference card.

The repository contains source code only. It does not include game files or assets. Use your own copy of the title. The executable remains `larp.exe`.

[Results](#results-geforce-gtx-1070-ti-8-gb) · [GPU matrix](#gpu-test-matrix) · [Test plan](#expected-tests) · [Code map](#repository-structure) · [Full audit](docs/pascal/performance-audit.md)

## Pascal work

- For compatible mesh shaders, a compute pass writes indices and a generated vertex shader evaluates vertex attributes during the draw.
- Compatible indirect mesh work can share preparation of arguments and indices while preserving command order and resource barriers.
- The `pascal-audit` command compares selected shader pipelines offline. Experimental async compute remains off by default.

## Results: GeForce GTX 1070 Ti 8 GB

Reference system: Pascal GTX 1070 Ti, Ryzen 7 3700X and 32 GB RAM. Replay output was 1280×720; some internal targets were 853×480. These are historical project results, not tests of the current commit.

![Saved-frame A/B on GTX 1070 Ti: 89.23 ms reference, 81.79 ms experimental path.](docs/pascal/figures/replay-ab.svg)

| Test | Result | What it establishes |
|---|---:|---|
| Saved-frame D3D12 replay, 16 graphics submissions | 82.52 and 86.38 ms GPU work | Repeatability range for the saved frame, not gameplay FPS. |
| Saved-frame A/B, four samples per variant | 89.23 → 81.79 ms mean GPU work | Experimental result; unaffected submissions also varied. The full delta is not attributable to the shader. |
| Simplified D3D12 geometry test, 524,288 triangles | 0.224 → 0.181 ms | Index-only compute plus source-reading VS reduced time in the synthetic scene. Images matched bit for bit there. |
| Historical live Series S profiling window | 113.50–116.83 ms GPU work per frame across eight windows | Different scenes and profiler settings are not comparable to the offline runs. |
| Current-branch GTX 1070 Ti gameplay A/B | Not run | The target remains **P95 ≤ 50 ms** between newly rendered frames on a fixed heavy route, not 20 FPS inferred from replay. |

See the [full performance audit](docs/pascal/performance-audit.md), [build status](docs/pascal/build-status.md), and [historical frame-budget plan](docs/pascal/frame-budget-plan.md) for methods, negative results and limitations.

## GPU test matrix

This is a test queue, not a compatibility list. VRAM values identify common or documented boards, not project minimums. Record the exact board and memory type. Results from one card do not transfer to another.

**C** = D3D12 capabilities and device creation. **S** = launch, enter the world, and check image and stability. **A/B** = same-route performance comparison after C and S pass.

### Desktop GeForce 10 Series (Pascal)

| GPU | VRAM / variants | Evidence in this project | Next test |
|---|---|---|---|
| GTX 1080 Ti | 11 GB | Not tested | C, S, A/B |
| GTX 1080 | 8 GB | Not tested | C, S, A/B |
| **GTX 1070 Ti** | **8 GB GDDR5** | Historical replay and live profiles | Current-branch C, S, A/B |
| GTX 1070 | 8 GB | Not tested | C, S, A/B |
| GTX 1060 | 3 / regional 5 / 6 GB; 6 GB GDDR5 or GDDR5X | Not tested | C and S for each variant; separate A/B |
| GTX 1050 Ti | 4 GB | Not tested | C, S; watch VRAM budget and paging |
| GTX 1050 | 2 / 3 GB | Not tested | C, S separately for each variant |
| GT 1030 | 2 GB reference; DDR4 and GDDR5 | Not tested | C first; separate memory variants |
| GT 1010 | Record actual board | Not tested | C first; stop if requirements are missing |

Sources: [NVIDIA desktop SKU list](https://www.nvidia.com/download/driverResults.aspx/263290/en-us/1000/), [GTX 1070 Ti specifications](https://www.nvidia.com/content/nvidiaGDC/zz/en_ZZ/geforce/products/10series/geforce-gtx-1070-ti.html), [GTX 1060 specifications](https://www.nvidia.com/content/nvidiaGDC/zz/en_ZZ/geforce/products/10series/geforce-gtx-1060.html), [regional 1060 5 GB](https://download.nvidia.com/XFree86/Linux-x86_64/390.116/README/supportedchips.html), [GTX 1050 3 GB board](https://www.gigabyte.com/Graphics-Card/GV-N1050OC-3GD/sp), and [GT 1030 variants](https://www.nvidia.com/en-us/geforce/graphics-cards/gt-1030/specifications/).

### Desktop GeForce GTX 900 Series (Maxwell)

| GPU | VRAM / variants | Evidence in this project | Next test |
|---|---|---|---|
| GTX 980 Ti | 6 GB | Not tested | C first; preferred Maxwell entry point |
| GTX 980 | 4 GB reference | Not tested | C, then S if requirements pass |
| GTX 970 | 4 GB | Not tested | C, then S; log residency and frame spikes |
| GTX 960 | 2 / 4 GB boards | Not tested | C separately for both capacities |
| GTX 950 | 2 GB reference | Not tested | C first; no FPS estimate |

Sources: [NVIDIA GTX 900 lineup](https://www.nvidia.com/en-gb/geforce/900-series/) and [GTX 960 4 GB board](https://www.msi.com/Graphics-Card/GTX-960-GAMING-4G-LE/Specification).

### Notebook and TITAN coverage

| Family | Models to track separately | Status |
|---|---|---|
| Pascal notebooks | GTX 1080, 1070, 1060, 1050 Ti and 1050; Max-Q and non-Max-Q configurations separate | Not tested |
| Pascal mobile MX | GeForce MX150, MX230, MX250, MX330 and MX350 | Not tested; capabilities first |
| Pascal TITAN | TITAN X (Pascal) and TITAN Xp, 12 GB | Not tested |
| Maxwell GTX notebooks | GTX 980 notebook, 980M, 970M, 965M, 960M, 950M | Not tested |
| Other 900M notebooks | Maxwell: 945M, 940MX, 940M, 930MX, 930M and 920MX. Older 920M and 910M: track separately by PCI ID. | Not tested; capabilities first |
| Maxwell TITAN | GeForce GTX TITAN X, 12 GB | Not tested |

The broader 900M name does not guarantee Maxwell: for example, NVIDIA lists the 920M as CUDA capability 3.5 (Kepler). Check PCI device ID for low-end notebook and OEM variants. Notebook power limits, driver and active adapter must be recorded. Quadro, Tesla and embedded Pascal products are outside this gaming test matrix. Sources: [NVIDIA architecture tables](https://us.download.nvidia.com/Windows/580.88/580.88-win11-win10-release-notes.pdf#page=33), [900M SKU list](https://www.nvidia.com/en-us/drivers/details/133863/), [NVIDIA Pascal notebooks](https://www.nvidia.com/content/nvidiaGDC/zz/en_ZZ/geforce/products/10series/laptops.html), [legacy GPU capabilities](https://developer.nvidia.com/cuda/gpus/legacy), [TITAN Xp](https://www.nvidia.com/content/nvidiaGDC/zz/en_ZZ/geforce/products/10series/titan-xp.html), [Maxwell GTX TITAN X](https://www.nvidia.com/en-us/geforce/graphics-cards/geforce-gtx-titan-x/specifications/).

## Expected tests

| Stage | Run | Record and acceptance |
|---|---|---|
| C: capabilities | [Caps probe](tools/caps-probe/README.md) with inbox and matching Agility runtimes. | Device ID and LUID, Windows build, driver, runtime, Shader Model, enhanced barriers, binding and mesh tiers, DXR, barycentrics, wave lanes. Target path needs SM 6.6 and enhanced barriers; distinguish failed queries from unsupported features. Stop before gameplay if required capabilities are absent. |
| S: launch and visual check | Starting from a clean configuration, load a fixed save; repeat with a warm cache. Check dense geometry, water, shadows, transparency and UI. | Cache state, time to reach the world, missing geometry, artifacts, DRED/device errors, VRAM and shared-memory peaks. Record proxy version or explicitly note proxy disabled. |
| A/B: frame time | Same card, driver, runtime, save, camera route, resolution, settings and cache. Use 1280×720 Series S on the reference card, upscaling and frame generation off where the scene works. Alternate A/B and B/A, at least three runs per variant. | Warm, uninstrumented runs: median/P95/P99 of new-frame intervals, crashes and VRAM. Separate diagnostic runs: GPU categories and command counters. No claim from one run. |
| Replay and correctness | Replay the same capture or compare exact shader pairs. Save color and depth around the affected draw and compare with repeated baseline runs. | Report the method, sample counts, median and spread. Verify geometry, depth, shadows and transparency before enabling a new path by default. |

Use [frame-report](tools/frame-report/README.md) and [queue-report](tools/queue-report/README.md). Window P95 values are not a full-route P95; use raw frame intervals for the 50 ms target. See [Microsoft's D3D12 enhanced-barrier capability check](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_feature_data_d3d12_options12).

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

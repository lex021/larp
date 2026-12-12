//! Command definitions and argument validation for the `larp` binary.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[cfg(windows)]
use crate::platform::nvprofile;

#[derive(Parser)]
#[command(
    name = "larp",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
pub(crate) struct Cli {
    /// Display language (e.g. en, de, fr, es, pl, pt-BR, ru, tr, zh-CN, zh-TW, auto).
    #[arg(long, global = true, value_name = "TAG")]
    pub(crate) lang: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<std::num::NonZeroUsize>,
    },
    /// Compare stock and linked Pascal shader pairs from past game runs.
    PascalAudit {
        /// Directory with created-pipelines.bin, created-shaders.bin and drawn-pipelines.txt.
        catalog: PathBuf,
        /// Select recorded mesh shader hashes (prefixes accepted).
        #[arg(long = "mesh")]
        meshes: Vec<String>,
        /// Maximum number of distinct pairs to translate.
        #[arg(long, default_value_t = 6)]
        limit: usize,
        /// Create diagnostic compute and graphics pipelines on the host adapter.
        #[arg(long)]
        pipelines: bool,
        /// Save the validated DXIL sets for offline comparison.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Find the selected shader hashes in a local shaders.rpf archive.
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Check the index-only compute and vertex-recomputation path.
        #[arg(long)]
        split: bool,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory). Without
        /// it, the one chosen in the settings menu, else Series X.
        #[arg(long, value_enum)]
        console: Option<Console>,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB", value_parser = parse_budget_mb)]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB", value_parser = parse_budget_mb)]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Show the settings that work best on this PC (card, memory, processor,
    /// display) beside what is set now, each with its reason. Changes nothing
    /// unless `--apply` is given.
    Recommend {
        /// The title's executable or folder (default: `LARP_GAME_DIR`).
        exe: Option<PathBuf>,
        /// Write the recommended lines to `settings.ini` and the menu's file.
        #[arg(long)]
        apply: bool,
    },
    /// Bundle the latest logs and settings into a ZIP. Review it for personal information before sharing.
    ZipLogs,
    /// Report startup timings from the latest play.log without starting the game.
    StartupReport {
        /// Use a specific log instead of looking in the usual logs folders.
        #[arg(long, value_name = "FILE")]
        log: Option<PathBuf>,
    },
    /// Show or set Windows' GPU timeout (`TdrDelay`, `TdrDdiDelay`) so slow
    /// frames are not reset as a hung GPU. Setting needs Administrator and a
    /// restart of Windows.
    #[cfg(windows)]
    Tdr {
        /// Seconds the GPU may take before Windows resets it (5 to 60). Only
        /// raises: a value already at or above it is kept.
        #[arg(long, value_name = "SECONDS")]
        delay: Option<u32>,
        /// Delete both values, back to Windows' defaults.
        #[arg(long, conflicts_with = "delay")]
        reset: bool,
    },
    /// Inspect or configure NVIDIA's driver profile for larp: shader heap
    /// (`0x001ABC0F`), isolated DXCache directory (`0x00199FFF`), and shader
    /// disk-cache size cap (`0x00AC8497`).
    #[cfg(windows)]
    NvProfile {
        /// Set the shader heap to 1024 or 2048 MiB (requires Administrator).
        #[arg(long, value_name = "MB")]
        mb: Option<u32>,
        /// Isolate NVIDIA's DXCache (`0x00199FFF`) into `<cache_dir>/nv-dxcache` (requires Administrator).
        #[arg(long, conflicts_with = "dxcache_dir")]
        isolate_dxcache: bool,
        /// Isolate NVIDIA's DXCache (`0x00199FFF`) into a specific local directory (requires Administrator).
        #[arg(long, value_name = "DIR", conflicts_with = "isolate_dxcache")]
        dxcache_dir: Option<PathBuf>,
        /// Set per-profile NVIDIA shader disk-cache cap (`0x00AC8497`): 4096..=1048576 MiB or `unlimited` (requires Administrator).
        #[arg(long, value_name = "MB|unlimited", value_parser = nvprofile::parse_dxcache_mb)]
        dxcache_mb: Option<u32>,
        /// Also apply settings to an existing non-LARP NVIDIA profile if an executable already belongs to one.
        #[arg(long)]
        allow_existing_profile: bool,
        /// Remove the "Larp (shader heap)" profile (requires Administrator).
        #[arg(long, conflicts_with_all = ["mb", "isolate_dxcache", "dxcache_dir", "dxcache_mb", "allow_existing_profile", "exes"])]
        remove: bool,
        /// Extra executables to check by name or full path; write options install by basename.
        #[arg(long = "exe", value_name = "EXE")]
        exes: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Console {
    SeriesX,
    SeriesS,
}

const MAX_BUDGET_MB: u64 = 1_048_576;

pub(crate) fn parse_budget_mb(value: &str) -> Result<u64, String> {
    let mb = value
        .parse::<u64>()
        .map_err(|_| format!("budget must be a positive integer in MB (1..={MAX_BUDGET_MB})"))?;
    if (1..=MAX_BUDGET_MB).contains(&mb) {
        Ok(mb)
    } else {
        Err(format!(
            "budget must be a positive integer in MB (1..={MAX_BUDGET_MB})"
        ))
    }
}

//! Keep NVIDIA's mapped disk shader-cache pages from occupying the game's
//! working set after the driver has read them. These pages remain in the
//! system standby cache and can be faulted back in when used again.
//!
//! `LARP_DRIVER_CACHE_TRIM=0` disables this; `report` measures without
//! trimming; `1` enables the default 60-second checks; a number >= 2 selects
//! the interval in seconds. Five checks are made, then the worker exits.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

const LOOKS: u32 = 5;
const PIECE: usize = 64 << 20;
const PAGE: usize = 4096;
static STARTED: OnceLock<()> = OnceLock::new();
static FIGURES: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn switch() -> Option<(u64, bool)> {
    match std::env::var("LARP_DRIVER_CACHE_TRIM").ok().map(|v| v.trim().to_ascii_lowercase()) {
        Some(value) if matches!(value.as_str(), "0" | "off" | "false" | "no") => None,
        Some(value) if value == "report" => Some((60, false)),
        Some(value) if matches!(value.as_str(), "1" | "on" | "true" | "yes" | "") => Some((60, true)),
        Some(value) => value.parse::<u64>().ok().filter(|&n| n >= 2).map(|n| (n, true)),
        None => Some((60, true)),
    }
}

/// Starts once, on the frame-report thread rather than on a render worker.
pub(crate) fn start() {
    let _ = STARTED.get_or_init(|| {
        let Some((every, trim)) = switch() else { return };
        tracing::info!(
            interval_s = every,
            trim,
            "driver shader cache: checking mapped NVIDIA DXCache pages; LARP_DRIVER_CACHE_TRIM=0 disables it"
        );
        if let Err(error) = std::thread::Builder::new()
            .name("larp driver cache".into())
            .spawn(move || run(every, trim))
        {
            tracing::warn!(%error, "driver shader cache: worker could not start");
        }
    });
}

fn run(every: u64, trim: bool) {
    let mut done: Vec<(usize, usize)> = Vec::new();
    for look in 1..=LOOKS {
        std::thread::sleep(Duration::from_secs(every));
        let began = Instant::now();
        let views = find();
        let mapped: u64 = views.iter().map(|view| view.1 as u64).sum();
        let back: u64 = done.iter().filter(|view| views.contains(view)).map(|&(base, len)| resident(base, len)).sum();
        let fresh: Vec<(usize, usize)> = views.iter().filter(|view| !done.iter().any(|old| old.0 == view.0)).copied().collect();
        let before: u64 = fresh.iter().map(|&(base, len)| resident(base, len)).sum();
        let ws_before = working_set();
        let mut after = before;
        let mut skipped = 0;
        if trim && !fresh.is_empty() {
            for &(base, len) in &fresh {
                skipped += take_out(base, len);
            }
            after = fresh.iter().map(|&(base, len)| resident(base, len)).sum();
            done.extend(fresh.iter().copied());
            FIGURES[3].fetch_add(before.saturating_sub(after), Relaxed);
            FIGURES[4].fetch_add(skipped, Relaxed);
        }
        let ws_after = working_set();
        FIGURES[0].store(views.len() as u64, Relaxed);
        FIGURES[1].store(mapped, Relaxed);
        FIGURES[2].store(back + after, Relaxed);
        let mib = |bytes: u64| bytes >> 20;
        tracing::info!(
            look,
            looks = LOOKS,
            views = views.len(),
            mapped_mib = mib(mapped),
            newly_seen = fresh.len(),
            resident_before_mib = mib(before),
            resident_after_mib = mib(after),
            returned_mib = mib(back),
            working_set_before_mib = mib(ws_before),
            working_set_after_mib = mib(ws_after),
            pieces_skipped = skipped,
            elapsed_ms = began.elapsed().as_millis() as u64,
            "driver shader cache: working-set check"
        );
    }
    tracing::info!(
        looks = LOOKS,
        views = FIGURES[0].load(Relaxed),
        mapped_mib = FIGURES[1].load(Relaxed) >> 20,
        resident_mib = FIGURES[2].load(Relaxed) >> 20,
        released_mib = FIGURES[3].load(Relaxed) >> 20,
        pieces_skipped = FIGURES[4].load(Relaxed),
        "driver shader cache: trimming pass finished"
    );
}

fn query(at: usize) -> Option<windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: VirtualQuery fills this plain structure for the requested address.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    (unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) } != 0).then_some(info)
}

fn is_driver_cache(path: &str) -> bool {
    path.to_ascii_lowercase().contains("\\nvidia\\dxcache\\")
}

fn find() -> Vec<(usize, usize)> {
    use windows_sys::Win32::System::Memory::MEM_MAPPED;
    use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut views = Vec::new();
    let mut at = 0usize;
    let mut name = [0u16; 1024];
    while let Some(info) = query(at) {
        let base = info.BaseAddress as usize;
        if info.Type == MEM_MAPPED && info.AllocationBase as usize == base {
            // SAFETY: the process handle and output buffer refer to this process.
            let len = unsafe {
                K32GetMappedFileNameW(GetCurrentProcess(), base as *const _, name.as_mut_ptr(), name.len() as u32)
            };
            if len > 0 && is_driver_cache(&String::from_utf16_lossy(&name[..len as usize])) {
                views.push((base, view_len(base)));
            }
        }
        match base.checked_add(info.RegionSize) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    views
}

fn view_len(base: usize) -> usize {
    let mut at = base;
    while let Some(info) = query(at) {
        if info.AllocationBase as usize != base {
            break;
        }
        at = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if at <= base {
            break;
        }
    }
    at.saturating_sub(base)
}

fn still_view(base: usize, at: usize) -> bool {
    query(at).is_some_and(|info| {
        info.Type == windows_sys::Win32::System::Memory::MEM_MAPPED && info.AllocationBase as usize == base
    })
}

fn resident(base: usize, len: usize) -> u64 {
    use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut addresses: Vec<[usize; 2]> = Vec::with_capacity(PIECE / PAGE);
    let mut pages = 0u64;
    let mut at = base;
    while at < base.saturating_add(len) {
        let bytes = PIECE.min(base.saturating_add(len).saturating_sub(at));
        addresses.clear();
        addresses.extend((0..bytes / PAGE).map(|index| [at + index * PAGE, 0]));
        // SAFETY: the buffer consists of address/attributes pairs as required by QueryWorkingSetEx.
        if unsafe {
            K32QueryWorkingSetEx(
                GetCurrentProcess(),
                addresses.as_mut_ptr().cast(),
                (addresses.len() * size_of::<[usize; 2]>()) as u32,
            )
        } != 0
        {
            pages += addresses.iter().filter(|entry| entry[1] & 1 != 0).count() as u64;
        }
        at = at.saturating_add(bytes);
        std::thread::sleep(Duration::from_millis(1));
    }
    pages * PAGE as u64
}

fn take_out(base: usize, len: usize) -> u64 {
    use windows_sys::Win32::System::Memory::VirtualUnlock;
    let mut at = base;
    let end = base.saturating_add(len);
    let mut skipped = 0;
    while at < end {
        let bytes = PIECE.min(end - at);
        if !still_view(base, at) {
            skipped += (end - at).div_ceil(PIECE) as u64;
            break;
        }
        // SAFETY: this is a still-mapped view owned by this process.
        unsafe { VirtualUnlock(at as *const _, bytes) };
        at = at.saturating_add(bytes);
        std::thread::sleep(Duration::from_millis(2));
    }
    skipped
}

fn working_set() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: this process handle and a correctly sized counters structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    counters.WorkingSetSize as u64
}

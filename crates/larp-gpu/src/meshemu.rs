//! Meshemu indirect corner batching, adapted from cicicitroen/pascal-gtx10 v1.2 (GPL-3.0).
//! The external v1.2 proxy handles direct mesh draws and supplies the corner vertex pipeline.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, s};

use crate::host::{HostList, host};

mod jobs;
mod lookup;

pub(crate) use jobs::{JOBS, SLOT};
use jobs::{DISPATCH_OFFSET, HEADER, HeaderUpdate, JobQueue, Request, TABLE};

/// The patch's module: the `d3d12.dll` beside the exe, by its full path
/// (the patch loads Windows' own `d3d12.dll` too, under the same name).
/// Asked once the device is made, long after the patch is loaded.
fn export(name: &std::ffi::CStr) -> Option<usize> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let beside = std::env::current_exe().ok()?.with_file_name("d3d12.dll");
    let wide: Vec<u16> = beside.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a module of this process by its full path (no reference
    // taken); a plain export lookup.
    unsafe {
        let module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, name.as_ptr().cast()).map(|f| f as usize)
    }
}

/// Whether the loaded `d3d12.dll` is the mesh shader patch (it exports
/// `MeshemuSkips`). Asked once the device is made.
pub(crate) fn patch() -> bool {
    static PATCH: OnceLock<bool> = OnceLock::new();
    *PATCH.get_or_init(|| {
        let found = export(c"MeshemuSkips").is_some();
        tracing::info!(
            patch = found,
            "mesh shaders: the mesh shader patch's d3d12.dll (cards without mesh shaders) is {}",
            if found { "loaded: mesh draws are emulated" } else { "not loaded" }
        );
        found
    })
}

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        if !std::env::var_os("LARP_MESH_CORNER").is_some_and(|v| v == "1") {
            return false;
        }
        let ready = patch() && export(c"MeshemuCorner").is_some();
        if !ready {
            tracing::warn!("Pascal corner requested, but the compatible Meshemu proxy is not loaded");
        }
        ready
    })
}

type Ask = unsafe extern "C" fn(*mut std::ffi::c_void) -> u32;

/// The patch's `MeshemuCorner`, once its module is loaded; none without the
/// patch, with an older one, or with `LARP_MESH_CORNER=0`.
fn ask() -> Option<Ask> {
    static FOUND: OnceLock<usize> = OnceLock::new();
    let found = *FOUND.get_or_init(|| {
        if !enabled() {
            return 0;
        }
        let f = export(c"MeshemuCorner").unwrap_or(0);
        tracing::info!(
            found = f != 0,
            "indirect mesh draws in one step where the mesh shader patch has a corner conversion (its \
             meshemu\\corner.txt)"
        );
        f
    });
    // SAFETY: the address of the export, of that type.
    (found != 0).then(|| unsafe { std::mem::transmute::<usize, Ask>(found) })
}

/// The vertices a group of `pso`'s corner draw, 0 if the patch draws it the
/// three-step way (no patch, no conversion yet, or switched off).
pub(crate) fn corner(pso: &ID3D12PipelineState) -> u32 {
    match ask() {
        // SAFETY: the patch's function, with a pipeline it made.
        Some(f) => unsafe { f(pso.as_raw()) },
        None => 0,
    }
}

/// Indirect mesh executions recorded as corner draws, and passes that
/// converted their records, since the start.
pub(crate) static DRAWN: AtomicU64 = AtomicU64::new(0);
pub(crate) static PASSES: AtomicU64 = AtomicU64::new(0);
pub(crate) static FALLBACKS: AtomicU64 = AtomicU64::new(0);

/// Command recording counts (including recording workers), not GPU completions.
struct ScaleSample {
    frame: u64,
    draws: u64,
    fallbacks: u64,
    upscaler: &'static str,
    scale: f32,
}

static SCALE_SAMPLE: std::sync::Mutex<Option<ScaleSample>> = std::sync::Mutex::new(None);
static SCALE_SAMPLE_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn scale_changed(upscaler: &'static str, scale: f32) {
    if !enabled() {
        return;
    }
    let mut sample = SCALE_SAMPLE.lock().unwrap_or_else(|e| e.into_inner());
    *sample = Some(ScaleSample {
        frame: crate::frame::current(),
        draws: DRAWN.load(Ordering::Relaxed),
        fallbacks: FALLBACKS.load(Ordering::Relaxed),
        upscaler,
        scale,
    });
    SCALE_SAMPLE_PENDING.store(true, Ordering::Release);
}

pub(crate) fn report_scale_sample() {
    if !SCALE_SAMPLE_PENDING.load(Ordering::Acquire) {
        return;
    }
    let mut slot = SCALE_SAMPLE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sample) = slot.as_ref() else { return };
    let frames = crate::frame::current().saturating_sub(sample.frame);
    if frames < 60 {
        return;
    }
    let sample = slot.take().expect("sample checked while locked");
    SCALE_SAMPLE_PENDING.store(false, Ordering::Release);
    drop(slot);
    tracing::info!(
        upscaler = sample.upscaler,
        scale = sample.scale,
        frames,
        corner = DRAWN.load(Ordering::Relaxed).saturating_sub(sample.draws),
        fallback = FALLBACKS.load(Ordering::Relaxed).saturating_sub(sample.fallbacks),
        "Pascal mesh: recorded indirect draws after the upscaler reset"
    );
}

/// The host copies one pass can read.
const SOURCES: usize = 4;

/// The conversion pass. Per job: the source (0-3), the record's word in
/// it, the word of its place in the pass's output, the vertices a group.
/// A record over the most a dispatch runs is a slot the title has not
/// filled (it leaves all ones there): it draws nothing, as the argument
/// clamp makes it (`crate::indirect`). Mesh dispatches of the console's are
/// one-dimensional. Written for both compilers `D3DCompile` may be (no
/// byte-address methods, no embedded root signature).
const SOURCE: &str = include_str!("meshemu/convert_batch.hlsl");

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match make() {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!(error = %e, "corner draws: the conversion pass is not made; indirect mesh draws go the three-step way");
            None
        }
    })
    .as_ref()
}

fn make() -> windows::core::Result<Pass> {
    let device = &host().ok_or_else(windows::core::Error::empty)?.device;
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("corner"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the blob's own bytes.
            let text = unsafe {
                std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize())
            };
            tracing::warn!("corner draws: the pass did not compile: {}", String::from_utf8_lossy(text));
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    let srv = |register| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, register);
    let root = crate::host::root_signature_from_params(
        device,
        &[srv(0), srv(1), srv(2), srv(3), srv(4), crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)],
    )?;
    // SAFETY: the blob's own bytes.
    unsafe {
        let bytes = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
            ..Default::default()
        })?;
        Ok(Pass { root, pso })
    }
}

/// The host copies indirect records were read from last: what a pass opens
/// with besides the one of the execution that opens it, as the executions
/// after it may read theirs from another one.
fn compile_source(source: &str) -> windows::core::Result<ID3DBlob> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("corner"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the blob's own bytes.
            let text = unsafe {
                std::slice::from_raw_parts(
                    errors.GetBufferPointer().cast::<u8>(),
                    errors.GetBufferSize(),
                )
            };
            tracing::warn!(
                "corner draws: the pass did not compile: {}",
                String::from_utf8_lossy(text)
            );
        }
        return Err(e);
    }
    code.ok_or_else(windows::core::Error::empty)
}

/// Cap the scratch reservation for a single conversion at 64 KiB.
pub(crate) const DIRECT_MAX: u32 = 4096;
const CORNER_ARGUMENTS: &str = "layer: Pascal Corner argument conversion";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Conversion {
    Counted,
    Direct,
    PixelStores,
    NoProxyPipeline,
    ShaderWrites,
    Range,
    Unavailable,
}

pub(crate) fn note(conversion: Conversion, max: u32) {
    static TOTALS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
    let calls = TOTALS[conversion as usize].fetch_add(1, Ordering::Relaxed) + 1;
    if calls.is_power_of_two() {
        tracing::info!(?conversion, calls, max, "corner draws: indirect path");
    }
}

const DIRECT_SOURCE: &str = include_str!("meshemu/convert_direct.hlsl");

fn make_direct() -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let device = &host().ok_or_else(windows::core::Error::empty)?.device;
    let code = compile_source(DIRECT_SOURCE)?;
    let root = crate::host::root_signature_from_params(
        device,
        &[
            crate::host::root_param_constants(0, 6),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ],
    )?;
    // SAFETY: both the blob and root signature outlive pipeline creation.
    let pso = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.GetBufferPointer().cast(),
                BytecodeLength: code.GetBufferSize(),
            },
            ..Default::default()
        })?
    };
    Ok((root, pso))
}

fn direct_words(offset: u64, count_offset: Option<u64>, stride: u32, max: u32, vertices: u32) -> Option<[u32; 6]> {
    if max == 0 || max > DIRECT_MAX || stride < 12 || !stride.is_multiple_of(4)
        || !offset.is_multiple_of(4) || count_offset.is_some_and(|off| !off.is_multiple_of(4))
    {
        return None;
    }
    let first = u32::try_from(offset / 4).ok()?;
    let stride = stride / 4;
    first.checked_add((max - 1).checked_mul(stride)?)?.checked_add(2)?.checked_mul(4)?;
    Some([first, stride, u32::try_from(count_offset.unwrap_or(0) / 4).ok()?, max, vertices, u32::from(count_offset.is_some())])
}

/// Record conversion at the draw's own position in the list. The original
/// GPU count also bounds ExecuteIndirect, so the inactive tail stays untouched.
pub(crate) fn direct_arguments(
    list: &HostList,
    (args, offset): (&ID3D12Resource, u64),
    counter: Option<(&ID3D12Resource, u64)>,
    stride: u32,
    max: u32,
    vertices: u32,
) -> Option<(ID3D12Resource, u64)> {
    let constants = direct_words(offset, counter.map(|(_, at)| at), stride, max, vertices)?;
    static PASS: OnceLock<Option<(ID3D12RootSignature, ID3D12PipelineState)>> = OnceLock::new();
    let (root, pso) = PASS.get_or_init(|| {
        make_direct().inspect_err(|error| {
            tracing::warn!(%error, "corner draws: direct conversion unavailable");
        }).ok()
    }).as_ref()?;
    let (scratch, at) = list.indirect_slot(u64::from(max) * u64::from(SLOT))?;
    crate::cardzones::own(list, CORNER_ARGUMENTS);
    // SAFETY: the surrounding draw holds both refreshed input buffers and
    // the list owns the scratch allocation. Indirect barriers include SRV reads.
    unsafe {
        let l = &list.list;
        l.SetComputeRootSignature(root);
        l.SetPipelineState(pso);
        l.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, args.GetGPUVirtualAddress());
        l.SetComputeRootShaderResourceView(2, counter.map_or(args, |(buffer, _)| buffer).GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, scratch.GetGPUVirtualAddress() + at);
        l.Dispatch(max.div_ceil(64), 1, 1);
    }
    crate::barriers::wait(list, crate::barriers::Wait::ClampAfter);
    Some((scratch, at))
}

/// The host copies indirect records were read from last: what a pass opens
/// with besides the one of the execution that opens it, as the executions
/// after it may read theirs from another one.
static RECENT: std::sync::Mutex<Vec<std::sync::Weak<crate::shadow::Shadow>>> = std::sync::Mutex::new(Vec::new());

/// [`RECENT`] that live, `first` put in front of them; the others.
fn recent(first: &std::sync::Arc<crate::shadow::Shadow>) -> [Option<std::sync::Arc<crate::shadow::Shadow>>; SOURCES - 1] {
    let mut copies = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let mut live: [Option<std::sync::Arc<crate::shadow::Shadow>>; SOURCES - 1] =
        std::array::from_fn(|_| None);
    let mut len = 0;
    for copy in copies.iter().filter_map(std::sync::Weak::upgrade) {
        if copy.id() == first.id() {
            continue;
        }
        if len == live.len() {
            break;
        }
        live[len] = Some(copy);
        len += 1;
    }
    // Keep the vector's allocation and capacity; this path runs once for
    // every conversion batch, often over a million times per long session.
    copies.clear();
    copies.push(std::sync::Arc::downgrade(first));
    copies.extend(live.iter().flatten().map(std::sync::Arc::downgrade));
    live
}

/// The records converted by one pass: its table in upload memory, which the
/// CPU goes on filling while the list is recorded (the indirect dispatch
/// launches only enough 64-thread groups for its final job count), and where
/// the converted records are.
pub(crate) struct Batch {
    /// The table (CPU address, [`TABLE`] bytes, alive until the list's
    /// reset).
    table: usize,
    /// The buffer and the offset of the first converted record.
    pub(crate) scratch: ID3D12Resource,
    base: u64,
    refresh: (u64, u64),
    epoch: u64,
    /// The host copies the pass reads, by number (0: none).
    sources: [u64; SOURCES],
    /// Validated jobs and their output slots; independent of upload memory.
    jobs: JobQueue,
}

// SAFETY: the table is the list's own upload memory; D3D12 objects are
// free-threaded. A batch lives in the draw state of one list.
unsafe impl Send for Batch {}

impl Batch {
    pub(crate) fn valid(&self, list: &HostList) -> bool {
        self.refresh == list.refresh_key() && self.epoch == list.indirect_epoch()
    }

    /// Opens a batch in `list`: records the pass, which converts the
    /// records of the executions recorded after it, of `first`'s host copy
    /// and of the recent ones. Replaces the list's compute root signature
    /// and pipeline (the caller binds its own after). `None` without the
    /// pass, or without room.
    pub(crate) fn open(list: &HostList, first: &std::sync::Arc<crate::shadow::Shadow>) -> Option<Batch> {
        let p = pass()?;
        let (jobs_buffer, jobs_offset, jobs_gpu, jobs) = list.scratch_view(TABLE)?;
        let (scratch, base) = list.indirect_slot(u64::from(JOBS) * u64::from(SLOT))?;
        let gpu = |b: &ID3D12Resource| {
            // SAFETY: a live buffer.
            Some(unsafe { b.GetGPUVirtualAddress() }).filter(|at| at.is_multiple_of(4))
        };
        // A source there is none of is the first again, which no job names.
        let mut ids = [0u64; SOURCES];
        let mut sources = [gpu(&first.buffer)?; SOURCES];
        ids[0] = first.id();
        for (i, copy) in recent(first).into_iter().enumerate() {
            if let Some(copy) = copy {
                let id = copy.id();
                let buffer = &copy.buffer;
                if let Some(at) = gpu(buffer) {
                    // Read only if a job names it; kept alive for the list.
                    list.keep(buffer);
                    (ids[i + 1], sources[i + 1]) = (id, at);
                }
            }
        }
        // The table header is also a D3D12_DISPATCH_ARGUMENTS record. The
        // command list is submitted only after the CPU has filled the batch;
        // `publish` updates the dispatch dimensions with that final
        // count before the GPU reads this upload allocation.
        // SAFETY: the list's own upload memory, written before it runs.
        unsafe {
            let header = jobs.cast::<u32>();
            for (i, word) in HEADER.into_iter().enumerate() {
                header.add(i).write_volatile(word);
            }
        }
        let out = gpu(&scratch)? + base;
        let dispatch = crate::draw::host_signature(2, 12)?;
        // SAFETY: an open list; our root signature and pipeline; live
        // buffers. The sources are read in the common state, ordered after
        // their writers by the title's barrier to execute-indirect (widened
        // to compute reads, `crate::barriers`); the place is the list's
        // indirect scratch, which no earlier execution of the list fetches
        // (`HostList::indirect_slot`).
        unsafe {
            let l = &list.list;
            l.SetComputeRootSignature(&p.root);
            l.SetPipelineState(&p.pso);
            for (i, source) in sources.into_iter().enumerate() {
                l.SetComputeRootShaderResourceView(i as u32, source);
            }
            l.SetComputeRootShaderResourceView(4, jobs_gpu);
            l.SetComputeRootUnorderedAccessView(5, out);
            // The one indirect dispatch reads its group count from the
            // batch header. Most passes contain far fewer than 256 jobs.
            l.ExecuteIndirect(&dispatch, 1, &*jobs_buffer, jobs_offset + DISPATCH_OFFSET, None, 0);
        }
        crate::barriers::wait(list, crate::barriers::Wait::ClampAfter);
        let passes = PASSES.fetch_add(1, Ordering::Relaxed) + 1;
        if passes.is_power_of_two() || passes.is_multiple_of(50_000) {
            let drawn = DRAWN.load(Ordering::Relaxed);
            tracing::info!(
                passes,
                drawn,
                per_pass = %format!("{:.1}", drawn as f64 / passes as f64),
                "corner draws: indirect mesh records converted on the card, one wait a pass"
            );
        }
        Some(Batch {
            table: jobs as usize, scratch, base, refresh: list.refresh_key(),
            epoch: list.indirect_epoch(), sources: ids, jobs: JobQueue::new(),
        })
    }

    /// Return the scratch offset of the converted draw range. The CPU
    /// planner validates the request and preserves title command order.
    pub(crate) fn place_range(&mut self, id: u64, offset: u64, stride: u32, count: u32, vertices: u32) -> Option<u64> {
        let source = self.sources.iter().position(|&s| s == id)? as u32;
        let table = self.table;
        let placement = self.jobs.place(
            Request { source, byte_offset: offset, byte_stride: stride, count, vertices },
            |slot, words| Self::write_job(table, slot, words),
        )?;
        if let Some(header) = placement.header {
            self.publish(header);
        }
        Some(self.base + placement.first_slot as u64 * u64::from(SLOT))
    }

    fn write_job(table: usize, slot: usize, words: [u32; 4]) {
        debug_assert!(slot < JOBS as usize);
        // SAFETY: the planner only emits existing slots within the upload
        // table owned by the command list. Publish the count after the words.
        unsafe {
            let job = (table as *mut u32).add(HEADER.len() + words.len() * slot);
            for (i, word) in words.into_iter().enumerate() {
                job.add(i).write_volatile(word);
            }
        }
    }

    fn publish(&self, HeaderUpdate { count, groups }: HeaderUpdate) {
        // SAFETY: this command list owns the upload table until reset; the
        // list is only submitted after recording has filled it.
        unsafe {
            let header = self.table as *mut u32;
            header.write_volatile(count);
            if let Some(groups) = groups {
                header.add(1).write_volatile(groups);
            }
        }
    }
}

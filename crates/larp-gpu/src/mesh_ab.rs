//! Compares two implementations of one read-only mesh draw on its live inputs.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::barriers::{self, ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, WHOLE};
use crate::host::{HostList, host};
use crate::hostmem::Pool;
use crate::object::This;
use crate::resource::HostTexture;

const SAMPLES: usize = 12;
const MAX_ATTEMPTS: u64 = 120;
const MAX_BYTES_PER_IMAGE: u64 = 16 << 20;

pub(crate) fn wants(hash: &str) -> bool {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("LARP_MESH_AB").unwrap_or_default().split(',')
            .filter_map(|s| {
                let s = s.trim();
                (s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .then(|| s.to_ascii_lowercase())
            }).collect()
    }).iter().any(|wanted| wanted == hash)
}

pub(crate) fn marked(list: &HostList, hash: &str, draw: impl FnOnce() -> bool) -> bool {
    if !crate::pix::forward_enabled() || !wants(hash) {
        return draw();
    }
    list.pix_begin_event(&format!("Pascal mesh {hash}"));
    let result = draw();
    list.pix_end_event();
    result
}

struct Surface {
    texture: Arc<HostTexture>,
    snapshot: ID3D12Resource,
    layout: u32,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    rows: u32,
    row_bytes: u64,
    depth: bool,
}

pub(crate) struct Trial {
    hash: String,
    frame: u64,
    surfaces: Vec<Surface>,
    stride: u64,
    readback: ID3D12Resource,
    queries: ID3D12QueryHeap,
    frequency: u64,
    reported: AtomicBool,
}

#[derive(Default)]
struct Results {
    frames: Vec<(f64, f64)>,
    differing: usize,
}

static RESULTS: Mutex<Option<Results>> = Mutex::new(None);
static ATTEMPTS: AtomicU64 = AtomicU64::new(0);
static LAST_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);

impl Trial {
    pub(crate) fn start(
        list: &HostList, hash: &str, targets: &[usize], depth: usize, depth_state: u32,
    ) -> Option<Self> {
        if !wants(hash) || targets.is_empty() || list.queries().open()
            || ATTEMPTS.load(Relaxed) >= MAX_ATTEMPTS
        {
            return None;
        }
        let frame = crate::queue::presented();
        if LAST_FRAME.load(Relaxed) == frame {
            return None;
        }
        let mut results = RESULTS.lock().unwrap_or_else(|e| e.into_inner());
        let results = results.get_or_insert_with(Default::default);
        if LAST_FRAME.load(Relaxed) == frame || results.frames.len() >= SAMPLES {
            return None;
        }
        // Select at most one draw per frame even when its attachments cannot be copied.
        LAST_FRAME.store(frame, Relaxed);
        let made = Self::allocate(list, hash, frame, targets, depth, depth_state);
        if made.is_some() {
            ATTEMPTS.fetch_add(1, Relaxed);
        } else {
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| tracing::warn!(hash, frame, "mesh A/B: matched draw, attachments not supported"));
        }
        made
    }

    fn allocate(
        list: &HostList, hash: &str, frame: u64, targets: &[usize], depth: usize, depth_state: u32,
    ) -> Option<Self> {
        let host = host()?;
        let (_, frequency) = host.queue_clock(crate::queues::GRAPHICS)?;
        let mut surfaces = Vec::<Surface>::new();
        let mut end = 0u64;
        for (resource, state, depth) in targets.iter().copied().map(|t| (t, 4, false))
            .chain((depth != 0).then_some((depth, depth_state, true)))
        {
            let texture = crate::resource::host_copy_made(resource as This)?;
            let layout = list.layout_now(&texture)?;
            if layout != barriers::state_layout(state)
                || texture.rest().is_some()
                || surfaces.iter().any(|s| s.texture.texture == texture.texture)
            {
                return None;
            }
            // SAFETY: the live resource supplies its own description and footprints.
            let desc = unsafe { texture.texture.GetDesc() };
            if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.SampleDesc.Count != 1 {
                return None;
            }
            let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let (mut size, mut row_bytes, mut rows) = (0, 0, 0);
            unsafe {
                host.device.GetCopyableFootprints(&desc, 0, 1, 0,
                    Some(&mut footprint), Some(&mut rows), Some(&mut row_bytes), Some(&mut size));
            }
            footprint.Offset = end.next_multiple_of(512);
            end = footprint.Offset.checked_add(size)?;
            if size == 0 || end > MAX_BYTES_PER_IMAGE {
                return None;
            }
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT, CreationNodeMask: 1, VisibleNodeMask: 1,
                ..Default::default()
            };
            let mut snapshot = None;
            // SAFETY: a committed copy of the validated single-subresource texture.
            unsafe {
                host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST, None, &mut snapshot).ok()?;
            }
            surfaces.push(Surface { texture, snapshot: snapshot?, layout, footprint, rows, row_bytes, depth });
        }
        let stride = end.next_multiple_of(512);
        let readback = host.read_back_buffer(Pool::Diagnostics, stride * 3 + 32)?;
        let mut queries = None;
        // SAFETY: four timestamp slots used on the graphics queue.
        unsafe {
            host.device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 },
                &mut queries,
            ).ok()?;
        }
        Some(Self { hash: hash.to_owned(), frame, surfaces, stride, readback, queries: queries?, frequency,
            reported: AtomicBool::new(false) })
    }

    pub(crate) fn save(&self, list: &HostList, image: u64) {
        for surface in &self.surfaces {
            let texture = &surface.texture.texture;
            let [to, back] = barriers::around(texture, WHOLE, surface.layout, ACCESS_COPY_SOURCE);
            barriers::record_textures(&list.list, &[to]);
            let mut footprint = surface.footprint;
            footprint.Offset += image * self.stride;
            // SAFETY: transitions put the texture in COPY_SOURCE and the readback
            // has the device-provided footprint for its subresource.
            unsafe {
                if image == 0 {
                    list.list.CopyResource(&surface.snapshot, texture);
                }
                let src = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                let dst = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.readback),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                };
                list.list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            }
            barriers::record_textures(&list.list, &[back]);
        }
    }

    pub(crate) fn restore(&self, list: &HostList) {
        for surface in &self.surfaces {
            let texture = &surface.texture.texture;
            let [to, back] = barriers::around(texture, WHOLE, surface.layout, ACCESS_COPY_DEST);
            barriers::record_textures(&list.list, &[to]);
            // SAFETY: the title texture and scratch are identical and enter copy layouts.
            unsafe {
                list.list.ResourceBarrier(&[crate::host::transition(&surface.snapshot,
                    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.list.CopyResource(texture, &surface.snapshot);
                list.list.ResourceBarrier(&[crate::host::transition(&surface.snapshot,
                    D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
            }
            barriers::record_textures(&list.list, &[back]);
        }
    }

    pub(crate) fn stamp(&self, list: &HostList, index: u32) {
        // SAFETY: a timestamp slot on the live list's query heap.
        unsafe { list.list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, index) }
    }

    pub(crate) fn finish(self, list: &HostList, compare: bool) {
        if compare {
            // SAFETY: all four timestamp slots were recorded and the readback has space.
            unsafe {
                list.list.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4,
                    &self.readback, self.stride * 3);
            }
        } else {
            self.reported.store(true, Relaxed);
        }
        list.keep_mesh_ab(self);
    }

    pub(crate) fn landed(&self) {
        if self.reported.swap(true, Relaxed) {
            return;
        }
        let mut data = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 0, End: (self.stride * 3 + 32) as usize };
        // SAFETY: the submission fence has completed and the readback is still held by its list.
        let counts = unsafe {
            if self.readback.Map(0, Some(&range), Some(&mut data)).is_err() || data.is_null() {
                return;
            }
            let data = std::slice::from_raw_parts(data.cast::<u8>(), range.End);
            let mut writes = [0usize; 2];
            let mut differences = [0usize; 2];
            for surface in &self.surfaces {
                for row in 0..surface.rows as u64 {
                    let at = surface.footprint.Offset + row * u64::from(surface.footprint.Footprint.RowPitch);
                    let row = |image| {
                        let start = (at + self.stride * image) as usize;
                        &data[start..start + surface.row_bytes as usize]
                    };
                    let (before, split, reference) = (row(0u64), row(1u64), row(2u64));
                    let plane = usize::from(surface.depth);
                    writes[plane] += before.iter().zip(reference).filter(|(a, b)| a != b).count();
                    differences[plane] += split.iter().zip(reference).filter(|(a, b)| a != b).count();
                }
            }
            let times: [u64; 4] = std::array::from_fn(|i| {
                let at = (self.stride * 3) as usize + i * 8;
                u64::from_le_bytes(data[at..at + 8].try_into().unwrap())
            });
            let no_write = D3D12_RANGE { Begin: 0, End: 0 };
            self.readback.Unmap(0, Some(&no_write));
            (writes, differences, times)
        };
        let ([color_writes, depth_writes], [color_diff, depth_diff], times) = counts;
        if color_writes == 0 && depth_writes == 0 && color_diff == 0 && depth_diff == 0 {
            tracing::debug!(hash = self.hash, frame = self.frame, "mesh A/B: neither draw changed the attachments");
            return;
        }
        let ms = |start, end| (end - start) as f64 * 1000.0 / self.frequency as f64;
        if self.frequency == 0 || times[0] >= times[1] || times[2] >= times[3] {
            tracing::warn!(hash = self.hash, frame = self.frame, ?times, "mesh A/B: invalid timestamps");
            return;
        }
        let split_ms = ms(times[0], times[1]);
        let reference_ms = ms(times[2], times[3]);
        let mut all = RESULTS.lock().unwrap_or_else(|e| e.into_inner());
        let result = all.get_or_insert_with(Default::default);
        if result.frames.len() >= SAMPLES {
            return;
        }
        result.frames.push((split_ms, reference_ms));
        result.differing += usize::from(color_diff != 0 || depth_diff != 0);
        tracing::info!(hash = self.hash, frame = self.frame, sample = result.frames.len(),
            split_ms, reference_ms, color_writes, depth_writes, color_diff, depth_diff, "mesh A/B: measured draw");
        if result.frames.len() == SAMPLES {
            let med = |mut values: Vec<f64>| {
                values.sort_by(f64::total_cmp);
                (values[SAMPLES / 2 - 1] + values[SAMPLES / 2]) / 2.0
            };
            tracing::info!(samples = SAMPLES, different = result.differing,
                split_median_ms = med(result.frames.iter().map(|x| x.0).collect()),
                reference_median_ms = med(result.frames.iter().map(|x| x.1).collect()),
                "mesh A/B: complete");
        }
    }
}

//! CPU-side scheduling and wire layout for a batched Corner conversion.
//!
//! The upload table begins with the job count and a three-word dispatch
//! argument, followed by one four-word job per output slot. This module
//! plans the writes; it never touches mapped memory or a command list.

use super::lookup::JobLookup;

pub(crate) const JOBS: u32 = 256;
/// Size of a converted draw command, in bytes.
pub(crate) const SLOT: u32 = 16;
pub(super) const HEADER: [u32; 4] = [0, 1, 1, 1];
pub(super) const DISPATCH_OFFSET: u64 = size_of::<u32>() as u64;
const THREADS: u32 = 64;
pub(super) const TABLE: u64 = (size_of_val(&HEADER) + JOBS as usize * size_of::<[u32; 4]>()) as u64;

pub(super) struct Request {
    pub source: u32,
    pub byte_offset: u64,
    pub byte_stride: u32,
    pub count: u32,
    pub vertices: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct HeaderUpdate {
    pub count: u32,
    /// Absent when the existing dispatch dimensions are still valid.
    pub groups: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub first_slot: usize,
    /// An existing single job needs neither a record write nor publication.
    pub header: Option<HeaderUpdate>,
}

pub(super) struct JobQueue {
    lookup: JobLookup,
}

impl JobQueue {
    pub(super) fn new() -> Self {
        Self {
            lookup: JobLookup::new(),
        }
    }

    /// Append records in draw order, or reuse the first match for a single
    /// command. All range validation precedes the first call to `emit`.
    pub(super) fn place(
        &mut self,
        request: Request,
        mut emit: impl FnMut(usize, [u32; 4]),
    ) -> Option<Placement> {
        let Request {
            source,
            byte_offset,
            byte_stride,
            count,
            vertices,
        } = request;
        let first = u32::try_from(byte_offset / 4)
            .ok()
            .filter(|_| byte_offset.is_multiple_of(4))?;
        let mut emit_job = |slot: usize, word| {
            emit(slot, [source, word, slot as u32 * (SLOT / 4), vertices]);
        };
        if count == 1 {
            first.checked_add(3)?;
            let (slot, appended) = self.lookup.reuse_or_append((source, first, vertices))?;
            let header = if appended {
                emit_job(slot, first);
                let count = self.lookup.len() as u32;
                Some(HeaderUpdate {
                    count,
                    groups: (count > 1 && (count - 1).is_multiple_of(THREADS))
                        .then(|| count.div_ceil(THREADS)),
                })
            } else {
                None
            };
            return Some(Placement {
                first_slot: slot,
                header,
            });
        }

        let first_slot = self.lookup.len();
        if count == 0
            || count as usize > JOBS as usize - first_slot
            || byte_stride < 12
            || !byte_stride.is_multiple_of(4)
        {
            return None;
        }
        let step = byte_stride / 4;
        first
            .checked_add((count - 1).checked_mul(step)?)?
            .checked_add(3)?;
        for record in 0..count {
            let word = first + record * step;
            let slot = self.lookup.append_ordered((source, word, vertices));
            emit_job(slot, word);
        }
        let count = self.lookup.len() as u32;
        Some(Placement {
            first_slot,
            header: Some(HeaderUpdate {
                count,
                groups: Some(count.div_ceil(THREADS)),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(byte_offset: u64, byte_stride: u32, count: u32) -> Request {
        Request {
            source: 2,
            byte_offset,
            byte_stride,
            count,
            vertices: 192,
        }
    }

    #[test]
    fn upload_table_matches_the_dispatch_and_job_layout() {
        assert_eq!(HEADER, [0, 1, 1, 1]);
        assert_eq!(DISPATCH_OFFSET, 4);
        assert_eq!(SLOT, 16);
        assert_eq!(TABLE, 16 + 16 * u64::from(JOBS));
    }

    #[test]
    fn ranges_append_contiguously_and_singles_reuse_without_writes() {
        let mut jobs = JobQueue::new();
        let placement = jobs
            .place(request(64, 0, 1), |i, words| {
                assert_eq!((i, words), (0, [2, 16, 0, 192]));
            })
            .unwrap();
        assert_eq!(
            placement.header,
            Some(HeaderUpdate {
                count: 1,
                groups: None
            })
        );

        let mut writes = Vec::new();
        let placement = jobs
            .place(request(64, 12, 2), |i, words| writes.push((i, words)))
            .unwrap();
        assert_eq!(placement.first_slot, 1);
        assert_eq!(
            placement.header,
            Some(HeaderUpdate {
                count: 3,
                groups: Some(1)
            })
        );
        assert_eq!(writes, [(1, [2, 16, 4, 192]), (2, [2, 19, 8, 192])]);

        assert_eq!(
            jobs.place(request(64, 3, 1), |_, _| panic!(
                "reused job must not be written"
            )),
            Some(Placement {
                first_slot: 0,
                header: None
            })
        );
    }

    #[test]
    fn invalid_ranges_do_not_leave_partial_jobs() {
        let mut jobs = JobQueue::new();
        for bad in [
            request(0, 12, 0),
            request(1, 12, 2),
            request(0, 11, 2),
            request(0, 14, 2),
            request(0, 12, JOBS + 1),
            request(u64::from(u32::MAX - 5) * 4, 12, 2),
        ] {
            assert_eq!(
                jobs.place(bad, |_, _| panic!("invalid range wrote a record")),
                None
            );
        }
        let placement = jobs.place(request(0, 12, 1), |_, _| {}).unwrap();
        assert_eq!(placement.first_slot, 0);
    }

    #[test]
    fn dispatch_groups_update_at_the_boundary_and_for_ranges() {
        let mut jobs = JobQueue::new();
        let range = jobs.place(request(0, 12, 64), |_, _| {}).unwrap();
        assert_eq!(
            range.header,
            Some(HeaderUpdate {
                count: 64,
                groups: Some(1)
            })
        );
        let single = jobs.place(request(64 * 12, 12, 1), |_, _| {}).unwrap();
        assert_eq!(
            single.header,
            Some(HeaderUpdate {
                count: 65,
                groups: Some(2)
            })
        );
        let single = jobs.place(request(65 * 12, 12, 1), |_, _| {}).unwrap();
        assert_eq!(
            single.header,
            Some(HeaderUpdate {
                count: 66,
                groups: None
            })
        );
        let range = jobs.place(request(66 * 12, 12, 64), |_, _| {}).unwrap();
        assert_eq!(
            range.header,
            Some(HeaderUpdate {
                count: 130,
                groups: Some(3)
            })
        );
    }
}

//! CPU-side job lookup for a single Corner conversion batch.

use super::JOBS;

pub(super) type JobKey = (u32, u32, u32);

/// A batch can hold at most `JOBS` keys, keeping the table at most half full.
const LOOKUP_SLOTS: usize = JOBS as usize * 2;

pub(super) struct JobLookup {
    jobs: Vec<JobKey>,
    // Index + 1 for the first slot with the key; zero is an empty bucket.
    slots: [u16; LOOKUP_SLOTS],
}

enum Probe {
    Found(usize),
    Vacant(usize),
}

impl JobLookup {
    pub(super) fn new() -> Self {
        Self {
            jobs: Vec::with_capacity(64),
            slots: [0; LOOKUP_SLOTS],
        }
    }

    pub(super) fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Reuse a converted command, or append it using the vacancy found by
    /// the same probe. A full batch can still reuse an existing command.
    pub(super) fn reuse_or_append(&mut self, key: JobKey) -> Option<(usize, bool)> {
        match self.probe(key) {
            Probe::Found(index) => Some((index, false)),
            Probe::Vacant(bucket) if self.len() < JOBS as usize => {
                Some((self.append(key, Some(bucket)), true))
            }
            Probe::Vacant(_) => None,
        }
    }

    /// A multi-record indirect execution needs contiguous output slots.
    /// Append even on a hit, without replacing the first slot for the key.
    /// The caller has already checked capacity for the entire range.
    pub(super) fn append_ordered(&mut self, key: JobKey) -> usize {
        let vacant = match self.probe(key) {
            Probe::Found(_) => None,
            Probe::Vacant(bucket) => Some(bucket),
        };
        self.append(key, vacant)
    }

    fn append(&mut self, key: JobKey, vacant: Option<usize>) -> usize {
        let index = self.len();
        debug_assert!(index < JOBS as usize);
        self.jobs.push(key);
        if let Some(bucket) = vacant {
            self.slots[bucket] = (index + 1) as u16;
        }
        index
    }

    fn hash((source, word, vertices): JobKey) -> usize {
        let mut h = u64::from(source).wrapping_mul(0x9e37_79b1_85eb_ca87)
            ^ u64::from(word).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ u64::from(vertices).wrapping_mul(0x1656_67b1_9e37_79f9);
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        (h as usize) & (LOOKUP_SLOTS - 1)
    }

    fn probe(&self, key: JobKey) -> Probe {
        let mut bucket = Self::hash(key);
        for _ in 0..LOOKUP_SLOTS {
            let entry = self.slots[bucket];
            if entry == 0 {
                return Probe::Vacant(bucket);
            }
            let index = usize::from(entry - 1);
            if self.jobs[index] == key {
                return Probe::Found(index);
            }
            bucket = (bucket + 1) & (LOOKUP_SLOTS - 1);
        }
        unreachable!("Corner lookup table is sized at twice the job capacity");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_colliding_jobs_and_keeps_the_first_slot_for_ordered_duplicates() {
        let first = (0, 12, 192);
        let collision = (13..10_000)
            .map(|word| (0, word, 192))
            .find(|&key| JobLookup::hash(key) == JobLookup::hash(first))
            .unwrap();
        let mut lookup = JobLookup::new();
        assert_eq!(lookup.reuse_or_append(first), Some((0, true)));
        assert_eq!(lookup.reuse_or_append(collision), Some((1, true)));
        assert_eq!(lookup.append_ordered(first), 2);
        assert_eq!(lookup.append_ordered(collision), 3);
        assert_eq!(lookup.reuse_or_append(first), Some((0, false)));
        assert_eq!(lookup.reuse_or_append(collision), Some((1, false)));
        assert_eq!(lookup.len(), 4);
    }

    #[test]
    fn a_full_batch_can_reuse_but_not_add_a_command() {
        let mut lookup = JobLookup::new();
        for word in 0..JOBS {
            assert_eq!(
                lookup.reuse_or_append((0, word, 192)),
                Some((word as usize, true))
            );
        }
        assert_eq!(lookup.reuse_or_append((0, JOBS, 192)), None);
        assert_eq!(
            lookup.reuse_or_append((0, JOBS - 1, 192)),
            Some((JOBS as usize - 1, false))
        );
        assert_eq!(lookup.len(), JOBS as usize);
    }

    #[test]
    fn source_word_and_vertex_count_each_identify_a_command() {
        let mut lookup = JobLookup::new();
        for (slot, key) in [(0, 0, 192), (1, 0, 192), (0, 1, 192), (0, 0, 384)]
            .into_iter()
            .enumerate()
        {
            assert_eq!(lookup.reuse_or_append(key), Some((slot, true)));
            assert_eq!(lookup.reuse_or_append(key), Some((slot, false)));
        }
    }
}

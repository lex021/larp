//! CPU policy for speculative preparation of single-record mesh arguments.
//!
//! The caller owns GPU buffers and invalidates predictions when the list,
//! source, limits or epoch change. Only observed, consecutive strides grow
//! the window. An aligned jump can reuse a prepared record but is not
//! evidence that the skipped records were needed.

const SHORT: u8 = 4;
const MEDIUM: u8 = 8;
const LONG: u8 = 16;
const FIRST_WINDOW: u8 = 2;
const GROW_TO_MEDIUM: u8 = FIRST_WINDOW + SHORT;
const GROW_TO_LONG: u8 = GROW_TO_MEDIUM + MEDIUM;

#[derive(Clone, Copy, Default)]
pub(super) struct Cadence {
    step: u32,
    consecutive_steps: u8,
}

impl Cadence {
    /// Record one observed address transition. A new valid step begins a
    /// new sequence; invalid, repeated or backward addresses reset it.
    pub(super) fn observe(self, distance: Option<u64>) -> Self {
        let Some(step) = distance
            .and_then(|d| u32::try_from(d).ok())
            .filter(|&d| (12..=256).contains(&d) && d.is_multiple_of(4))
        else {
            return Self::default();
        };
        let consecutive_steps = if step == self.step {
            (self.consecutive_steps + 1).min(GROW_TO_LONG)
        } else {
            1
        };
        Self {
            step,
            consecutive_steps,
        }
    }

    /// The number of prepared records passed over before the requested
    /// record, and the cadence after observing that request.
    pub(super) fn reuse(self, distance: Option<u64>, available: u32) -> Option<(u32, Self)> {
        let distance = distance?;
        let step = u64::from(self.step);
        if step == 0 || distance == 0 || !distance.is_multiple_of(step) {
            return None;
        }
        let passed = distance / step - 1;
        if passed >= u64::from(available) {
            return None;
        }
        let next = if passed == 0 {
            self.observe(Some(distance))
        } else {
            Self {
                consecutive_steps: 0,
                ..self
            }
        };
        Some((passed as u32, next))
    }

    /// The stride and number of records to prepare, including this request.
    /// The first eligible window starts at 4 after three same-stride
    /// addresses. A fully traversed short or medium window earns the next
    /// tier; reaching a tier early by skipping records is not allowed.
    pub(super) fn prepare(self, available_bytes: u64) -> Option<(u32, u32)> {
        let depth = match self.consecutive_steps {
            0..FIRST_WINDOW => return None,
            FIRST_WINDOW..GROW_TO_MEDIUM => SHORT,
            GROW_TO_MEDIUM..GROW_TO_LONG => MEDIUM,
            _ => LONG,
        };
        let records = (available_bytes / u64::from(self.step)).min(u64::from(depth)) as u32;
        (records > 1).then_some((self.step, records))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after_steps(steps: usize) -> Cadence {
        (0..steps).fold(Cadence::default(), |cadence, _| cadence.observe(Some(16)))
    }

    #[test]
    fn growth_requires_consecutive_observations_and_stops_at_sixteen() {
        for (steps, expected) in [
            (0, None),
            (1, None),
            (2, Some(4)),
            (5, Some(4)),
            (6, Some(8)),
            (13, Some(8)),
            (14, Some(16)),
            (500, Some(16)),
        ] {
            assert_eq!(after_steps(steps).prepare(4096).map(|(_, n)| n), expected);
        }
    }

    #[test]
    fn ordinary_reuse_grows_but_skipping_resets_growth() {
        let cadence = after_steps(5);
        let (passed, next) = cadence.reuse(Some(16), 4).unwrap();
        assert_eq!(passed, 0);
        assert_eq!(next.prepare(4096), Some((16, 8)));
        let (passed, next) = after_steps(14).reuse(Some(48), 4).unwrap();
        assert_eq!(passed, 2);
        assert_eq!(next.prepare(4096), None);
        assert_eq!(
            next.observe(Some(16)).observe(Some(16)).prepare(4096),
            Some((16, 4))
        );
    }

    #[test]
    fn reused_addresses_must_be_inside_the_window_and_aligned() {
        let cadence = after_steps(2);
        assert_eq!(
            cadence.reuse(Some(64), 4).map(|(passed, _)| passed),
            Some(3)
        );
        for (distance, available) in [
            (Some(80), 4),
            (Some(20), 4),
            (Some(16), 0),
            (Some(0), 4),
            (None, 4),
        ] {
            assert!(cadence.reuse(distance, available).is_none());
        }
        assert!(Cadence::default().reuse(Some(16), 4).is_none());
    }

    #[test]
    fn stride_changes_and_invalid_addresses_discard_the_old_confidence() {
        let long = after_steps(14);
        assert_eq!(long.observe(Some(32)).prepare(4096), None);
        assert_eq!(
            long.observe(Some(32)).observe(Some(32)).prepare(4096),
            Some((32, 4))
        );
        for distance in [Some(0), Some(8), Some(17), Some(260), Some(u64::MAX), None] {
            let reset = long.observe(distance);
            assert_eq!(reset.prepare(4096), None);
            assert_eq!(reset.observe(Some(16)).prepare(4096), None);
        }
    }

    #[test]
    fn available_bytes_limit_each_window() {
        let long = after_steps(14);
        assert_eq!(long.prepare(31), None);
        assert_eq!(long.prepare(32), Some((16, 2)));
        assert_eq!(long.prepare(127), Some((16, 7)));
        assert_eq!(long.prepare(u64::MAX), Some((16, 16)));
    }
}

//! Native frame evidence. A change in either the requested or the observed
//! frame starts a new series, so three animation samples cannot become a limit.
use moon_core::geometry::{Rect, Size};

#[derive(Default)]
pub(super) struct Refusals {
    last: Option<(Rect, Rect)>,
    consecutive: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Decision {
    Retry,
    Ignore,
    Reject,
    Fit(Size),
}

impl Refusals {
    pub fn observe(&mut self, expected: Rect, actual: Rect) -> Decision {
        if expected.is_empty() || actual.is_empty() || actual.approx_eq(expected, 1) {
            *self = Self::default();
            return Decision::Ignore;
        }
        if self
            .last
            .is_none_or(|(target, sample)| target != expected || !sample.approx_eq(actual, 1))
        {
            self.last = Some((expected, actual));
            self.consecutive = 0;
        }
        self.consecutive = self.consecutive.saturating_add(1);
        if self.consecutive < 3 {
            return Decision::Retry;
        }
        if expected.width.abs_diff(actual.width) <= 2
            && expected.height.abs_diff(actual.height) <= 2
        {
            return Decision::Ignore;
        }
        refused_minimum(expected, actual).map_or(Decision::Reject, Decision::Fit)
    }
}

fn refused_minimum(expected: Rect, actual: Rect) -> Option<Size> {
    if expected.is_empty() || actual.is_empty() {
        return None;
    }
    if expected.width.saturating_sub(actual.width) > 2
        || expected.height.saturating_sub(actual.height) > 2
    {
        return None;
    }
    let mut minimum = Size::default();
    if actual.width.saturating_sub(expected.width) > 2 {
        minimum.width = actual.width;
    }
    if actual.height.saturating_sub(expected.height) > 2 {
        minimum.height = actual.height;
    }
    if minimum.width == 0 && minimum.height == 0 {
        return None;
    }
    Some(minimum)
}

/// An application can enforce a limit without advertising it. Never use a
/// permanently lower default tracking size as repeated evidence of a release.
pub(super) fn supports(minimum: Size, reported: Size) -> bool {
    minimum.width.saturating_sub(reported.width) <= 2
        && minimum.height.saturating_sub(reported.height) <= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refused_minimum_width_only() {
        let expected = Rect { x: 0, y: 0, width: 600, height: 400 };
        let actual = Rect { x: 0, y: 0, width: 720, height: 400 };
        assert_eq!(refused_minimum(expected, actual), Some(Size { width: 720, height: 0 }));
    }

    #[test]
    fn refused_minimum_both_axes() {
        let expected = Rect { x: 0, y: 0, width: 600, height: 400 };
        let actual = Rect { x: 0, y: 0, width: 720, height: 500 };
        assert_eq!(refused_minimum(expected, actual), Some(Size { width: 720, height: 500 }));
    }

    #[test]
    fn refused_minimum_no_proof() {
        let expected = Rect { x: 0, y: 0, width: 600, height: 400 };
        let actual = Rect { x: 0, y: 0, width: 601, height: 400 };
        assert_eq!(refused_minimum(expected, actual), None);
    }

    #[test]
    fn only_stable_consecutive_mismatches_trigger_one_trial() {
        let target = Rect::new(0, 0, 600, 400);
        let actual = Rect::new(0, 0, 720, 400);
        let mut series = Refusals::default();
        for width in [680, 700, 720, 720] {
            assert_eq!(series.observe(target, Rect { width, ..actual }), Decision::Retry);
        }
        assert_eq!(series.observe(Rect { x: 1, ..target }, actual), Decision::Retry);
        assert_eq!(series.observe(target, actual), Decision::Retry);
        assert_eq!(series.observe(target, target), Decision::Ignore);
        assert_eq!(series.observe(target, actual), Decision::Retry);
        assert_eq!(series.observe(target, actual), Decision::Retry);
        assert_eq!(series.observe(target, actual), Decision::Fit(Size { width: 720, height: 0 }));
        let smaller = Rect { width: 530, ..actual };
        for _ in 0..2 {
            assert_eq!(series.observe(target, smaller), Decision::Retry);
        }
        assert_eq!(series.observe(target, smaller), Decision::Reject);
    }

    #[test]
    fn position_mismatch_never_becomes_a_minimum_or_an_endless_retry() {
        let target = Rect::new(0, 0, 600, 400);
        let mut series = Refusals::default();
        let actual = Rect::new(9, -1, 600, 400);
        for attempt in 0..300 {
            assert_eq!(
                series.observe(target, actual),
                if attempt < 2 { Decision::Retry } else { Decision::Ignore }
            );
        }
        assert_eq!(refused_minimum(target, Rect { width: 0, ..actual }), None);
        assert_eq!(refused_minimum(target, Rect { width: 720, height: 350, ..actual }), None);
        assert_eq!(
            refused_minimum(target, Rect { width: 720, height: 399, ..actual }),
            Some(Size { width: 720, height: 0 })
        );
        let size = Size { width: 720, height: 0 };
        assert!(supports(size, Size { width: 719, height: 30 }));
        assert!(!supports(size, Size { width: 100, height: 500 }));
    }
}

//! A size is evidence only after the same target and settled size recur.
use moon_core::{
    geometry::{Rect, Size},
    world::Placement,
};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Refusal {
    target: Rect,
    observed: Size,
    consecutive: u8,
    moves: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Response {
    Reposition,
    Wait,
    Adjust(Size),
    Float,
}

impl Refusal {
    pub fn observe(&mut self, target: Rect, actual: Rect) -> Response {
        if self.target != target {
            *self = Self { target, ..Default::default() };
        }
        if self.observed.width.abs_diff(actual.width) > 1
            || self.observed.height.abs_diff(actual.height) > 1
        {
            self.observed = Size { width: actual.width, height: actual.height };
            self.consecutive = 0;
        }
        self.consecutive = self.consecutive.saturating_add(1);
        if self.consecutive < 3 {
            // Two moves per target, even if the client alternates sizes.
            // Keep observing an unsettled frame without sending more moves.
            if self.moves >= 2 {
                return Response::Wait;
            }
            self.moves += 1;
            Response::Reposition
        } else if actual.width > target.width.saturating_add(1)
            || actual.height > target.height.saturating_add(1)
        {
            Response::Adjust(Size { width: actual.width, height: actual.height })
        } else {
            Response::Float
        }
    }
}

/// A tracking size can include invisible borders. Only trust a later change
/// if the original query independently confirmed the observed frame limit.
pub(super) fn confirms(limit: Size, reply: Size) -> bool {
    (limit.width == 0 || reply.width.abs_diff(limit.width) <= 1)
        && (limit.height == 0 || reply.height.abs_diff(limit.height) <= 1)
}

/// A parked tab still supplies the minimum for its visible tile. An
/// ordinary hidden workspace has no live split to adjust.
pub(super) fn probe_due(placement: &Placement, elapsed: Duration) -> bool {
    (placement.visible || placement.parked_tab)
        && !placement.fullscreen
        && !placement.floating
        && elapsed >= Duration::from_secs(2)
}

pub(super) fn relaxed(limit: Size, observed: Size) -> bool {
    observed.width.saturating_add(1) < limit.width
        || observed.height.saturating_add(1) < limit.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_changes_and_settling_sizes_restart_the_count() {
        let mut attempts = Refusal::default();
        let frame = Rect::new(0, 0, 600, 600);
        let actual = Rect::new(0, 0, 720, 600);
        for (target, observed) in [
            (frame, actual),
            (frame, actual),
            (frame.translated(1, 0), actual),
            (frame, Rect::new(0, 0, 800, 600)),
            (frame, actual),
            (frame, actual),
        ] {
            assert!(matches!(
                attempts.observe(target, observed),
                Response::Reposition | Response::Wait
            ));
        }
        assert_eq!(
            attempts.observe(frame, actual),
            Response::Adjust(Size { width: 720, height: 600 })
        );
        let mut attempts = Refusal::default();
        let smaller = Rect::new(0, 0, 400, 600);
        for _ in 0..2 {
            assert_eq!(attempts.observe(frame, smaller), Response::Reposition);
        }
        assert_eq!(attempts.observe(frame, smaller), Response::Float);
    }

    #[test]
    fn alternating_sizes_have_a_fixed_move_budget() {
        let mut attempts = Refusal::default();
        let target = Rect::new(0, 0, 600, 600);
        for i in 0..300 {
            let actual = Rect::new(0, 0, 720 + 10 * (i % 2), 600);
            assert_eq!(
                attempts.observe(target, actual),
                if i < 2 { Response::Reposition } else { Response::Wait }
            );
        }
    }

    #[test]
    fn position_errors_keep_the_original_fallback_without_learning_a_minimum() {
        let mut attempts = Refusal::default();
        for i in 0..3 {
            let target = Rect::new(0, 0, 600, 600);
            assert_eq!(
                attempts.observe(target, target.translated(10, 0)),
                if i < 2 { Response::Reposition } else { Response::Float }
            );
        }
    }

    #[test]
    fn the_two_second_probe_includes_parked_members_of_visible_groups() {
        let mut p = Placement {
            id: moon_core::ids::WindowId(1),
            rect: Rect::new(0, 0, 720, 600),
            visible: true,
            parked_tab: false,
            floating: false,
            fullscreen: false,
        };
        let interval = Duration::from_secs(2);
        assert!(probe_due(&p, interval));
        p.visible = false;
        assert!(!probe_due(&p, interval));
        p.parked_tab = true;
        assert!(!probe_due(&p, Duration::from_millis(1999)));
        assert!(probe_due(&p, interval));
        p.fullscreen = true;
        assert!(!probe_due(&p, interval));
        p.fullscreen = false;
        p.floating = true;
        assert!(!probe_due(&p, interval));
    }

    #[test]
    fn recheck_only_measured_dimensions_with_a_pixel_of_tolerance() {
        let limit = Size { width: 720, height: 0 };
        let near = Size { width: 719, height: 64 };
        let small = Size { width: 600, height: 1080 };
        assert!(confirms(limit, near));
        assert!(!relaxed(limit, near));
        assert!(!confirms(limit, small));
        assert!(relaxed(limit, small));
    }
}

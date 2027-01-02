//! Temporary native sizing constraints. The tree stored for Undo, launches
//! and future displays keeps exactly the user's shares.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileMinimum {
    /// Zero means this axis was accepted.
    pub size: Size,
    /// Only treat a later tracking limit as a release if the application
    /// originally reported the observed constraint on the same axes.
    pub reported: bool,
}

impl TileMinimum {
    pub fn satisfied_by(&self, frame: Rect) -> bool {
        frame.width >= self.size.width && frame.height >= self.size.height
    }
}

impl World {
    pub(super) fn fit_tiles(
        &self,
        workspace: WorkspaceId,
        tree: &mut Cow<'_, Tree>,
        area: Rect,
        gap: i32,
    ) {
        for (&id, window) in &self.windows {
            let Some(minimum) = window.minimum else { continue };
            if window.workspace != workspace || !tree.contains(id) || window.fullscreen {
                continue;
            }
            for (axis, pixels) in
                [(Axis::Horizontal, minimum.size.width), (Axis::Vertical, minimum.size.height)]
            {
                if pixels > 0 {
                    tree.to_mut().fit_minimum(id, axis, pixels, area, gap);
                }
            }
        }
    }

    pub(super) fn try_minimum(&mut self, id: WindowId, minimum: TileMinimum) {
        if !self.can_drop(id) || !self.window_visible(&self.windows[&id]) {
            return;
        }
        let ws = self.windows[&id].workspace;
        let workspace = &self.workspaces[ws.index()];
        let Some(monitor) = self.monitor(workspace.monitor) else { return };
        if self.windows[&id].minimum.is_none() && !self.reservations.contains_key(&ws) {
            let before = self.planned_tiles(workspace, monitor).0;
            if before.get(&id).is_none_or(|rect| minimum.satisfied_by(*rect)) {
                return;
            }
            self.windows.get_mut(&id).unwrap().minimum = Some(minimum);
            let after = self.planned_tiles(workspace, self.monitor(workspace.monitor).unwrap()).0;
            // Never alternate between two contradictory requests. Only the
            // newly refused window falls back, and we post no partial layout.
            if after.get(&id).is_some_and(|rect| minimum.satisfied_by(*rect))
                && after.iter().all(|(other, rect)| {
                    self.windows[other].minimum.is_none_or(|m| m.satisfied_by(*rect))
                })
            {
                return;
            }
        }
        let window = self.windows.get_mut(&id).unwrap();
        window.minimum = None;
        window.placement.mode_change = Some(ModeChange::SizeConflict);
        self.set_floating(id, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::{apply, monitor, window};

    fn pair() -> World {
        let mut config = Config::default();
        config.gaps.inner = 10;
        config.gaps.outer = 10;
        let mut screen = monitor(1, 0);
        screen.bounds.width = 1230;
        screen.work_area = screen.bounds;
        let mut world = World::new(config, vec![screen]).unwrap();
        for n in 1..=2 {
            apply(&mut world, Event::WindowAdded(window(n)));
        }
        world
    }
    fn refuse(n: u64, width: i32) -> Event {
        Event::TileSizeRefused {
            id: WindowId(n),
            minimum: TileMinimum { size: Size { width, height: 0 }, reported: true },
        }
    }
    fn widths(w: &World) -> Vec<i32> {
        w.plan().placements.iter().map(|p| p.rect.width).collect()
    }
    #[test]
    fn adjusted_layout_is_visible_but_does_not_change_manual_or_saved_shares() {
        let mut w = pair();
        let before = w.clone();
        assert_eq!(widths(&w), [600, 600]);
        apply(&mut w, refuse(1, 720));
        assert_eq!(widths(&w), [720, 480]);
        assert_eq!(before.workspaces, w.workspaces);
        let view = crate::desktop::catalog(
            &w,
            &[(WindowId(1), 1), (WindowId(2), 2)].into(),
            "test".into(),
            false,
            crate::desktop::LayoutUndo::default().status(&w, false),
        );
        assert_eq!(view.windows[0].state.minimum.unwrap().width, 720);
        assert_eq!(view.windows[1].rect.width, 480);
        let restored: World = serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
        assert_eq!(widths(&restored), [600, 600]);
        let mut manual = w.clone();
        apply(&mut manual, Event::Command(Command::Balance));
        assert_eq!(widths(&manual), [600, 600]);
        apply(&mut w, Event::MinimumReleased(WindowId(1)));
        assert_eq!(w.plan(), before.plan());
    }
    #[test]
    fn conflicting_minimum_floats_only_the_refusing_tile_without_oscillation() {
        for (first, second) in [(1, 2), (2, 1)] {
            let mut w = pair();
            apply(&mut w, refuse(first, 720));
            apply(&mut w, refuse(second, 720));
            assert!(!w.windows[&WindowId(first)].floating);
            let rejected = &w.windows[&WindowId(second)];
            assert!(rejected.floating && rejected.minimum.is_none());
            assert_eq!(rejected.placement.mode_change, Some(ModeChange::SizeConflict));
            let stable = w.plan();
            for _ in 0..4 {
                apply(&mut w, refuse(second, 720));
                assert_eq!(w.plan(), stable);
            }
        }
    }

    #[test]
    fn impossible_or_failed_adjustment_stops_after_one_trial() {
        for first in [720, 1200] {
            let mut w = pair();
            apply(&mut w, refuse(1, first));
            if first == 720 {
                assert!(!w.windows[&WindowId(1)].floating);
                apply(&mut w, refuse(1, 760));
            }
            let rejected = &w.windows[&WindowId(1)];
            assert!(rejected.floating && rejected.minimum.is_none());
            assert_eq!(rejected.placement.mode_change, Some(ModeChange::SizeConflict));
        }
    }
}

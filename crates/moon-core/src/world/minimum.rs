use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeConflict {
    pub requested: Size,
    pub observed: Size,
}

impl World {
    // The active tab owns the leaf. Preserve measured limits on their
    // actual windows so a tab switch does not reflow the other tiles.
    pub(super) fn layout_minimums(&self, ws: &Workspace) -> Cow<'_, BTreeMap<WindowId, Size>> {
        let mut limits = Cow::Borrowed(&self.minimums);
        if !self.minimums.is_empty() {
            for group in &ws.tabs {
                for id in &group.members {
                    if *id != group.active
                        && let Some(minimum) = self.minimums.get(id)
                    {
                        let shared = limits.to_mut().entry(group.active).or_default();
                        shared.width = shared.width.max(minimum.width);
                        shared.height = shared.height.max(minimum.height);
                    }
                }
            }
        }
        limits
    }

    pub(super) fn fits_minimums(&self, ws: WorkspaceId, tree: &Tree) -> bool {
        let monitor = self.monitor(self.workspaces[ws.index()].monitor).expect("live monitor");
        let gaps = self.config.gaps_for(ws.index(), &monitor.name);
        let gap = (f64::from(gaps.inner) * monitor.scale).round() as i32;
        let mut visible = Cow::Borrowed(tree);
        self.exclude_unavailable(ws, &mut visible);
        let limits = self.layout_minimums(&self.workspaces[ws.index()]);
        visible.layout(self.tiling_area(ws), gap).into_iter().all(|(id, rect)| {
            limits.get(&id).is_none_or(|min| min.width <= rect.width && min.height <= rect.height)
        })
    }

    pub fn tile_minimum(&self, id: WindowId) -> Option<Size> {
        self.minimums.get(&id).copied()
    }

    pub(super) fn fit_minimum(&mut self, id: WindowId, target: Rect, actual: Size) {
        if !self.can_drop(id)
            || self.presenting_on(self.workspaces[self.windows[&id].workspace.index()].monitor)
            || actual.width <= 0
            || actual.height <= 0
            || target.is_empty()
            || !self
                .plan()
                .placements
                .iter()
                .any(|p| p.id == id && p.visible && !p.fullscreen && p.rect == target)
        {
            return;
        }
        if actual.width.abs_diff(target.width) <= 1 && actual.height.abs_diff(target.height) <= 1 {
            return;
        }
        let refused = |observed: i32, assigned: i32| {
            if observed > assigned.saturating_add(1) { observed } else { 0 }
        };
        let limit = Size {
            width: refused(actual.width, target.width),
            height: refused(actual.height, target.height),
        };
        if limit == Size::default() && !self.minimums.contains_key(&id) {
            return;
        }
        // Never chase a moving minimum. A second settled refusal or an
        // impossible combination of sibling floors takes the normal fallback.
        if let std::collections::btree_map::Entry::Vacant(entry) = self.minimums.entry(id) {
            entry.insert(limit);
            // An infeasible split falls back to its original shares. That can
            // satisfy the newest request by taking space from an earlier one.
            let workspace = self.windows[&id].workspace;
            if self.plan().placements.iter().all(|p| {
                self.windows[&p.id].workspace != workspace
                    || self.minimums.get(&p.id).is_none_or(|minimum| {
                        p.rect.width >= minimum.width && p.rect.height >= minimum.height
                    })
            }) {
                return;
            }
        }
        self.float_refused(
            id,
            Some(SizeConflict {
                requested: Size { width: target.width, height: target.height },
                observed: actual,
            }),
        );
    }

    pub(super) fn float_refused(&mut self, id: WindowId, conflict: Option<SizeConflict>) {
        if !self.can_drop(id) {
            return;
        }
        self.minimums.remove(&id);
        let window = self.windows.get_mut(&id).unwrap();
        window.placement.mode_change = Some(ModeChange::PlacementRefused);
        window.placement.size_conflict = conflict;
        self.set_floating(id, true);
    }

    pub(crate) fn reconcile_minimums(&mut self, previous: &Self) {
        if self.minimums.is_empty() {
            return;
        }
        let mut live = std::mem::take(&mut self.minimums);
        live.retain(|&id, _| {
            self.eligible_tile(id)
                && previous.windows.get(&id).is_some_and(|old| {
                    let workspace = self.windows[&id].workspace;
                    old.workspace == workspace
                        && previous.workspaces[workspace.index()].monitor
                            == self.workspaces[workspace.index()].monitor
                        && previous
                            .monitor(previous.workspaces[workspace.index()].monitor)
                            .map(|m| m.scale)
                            == self
                                .monitor(self.workspaces[workspace.index()].monitor)
                                .map(|m| m.scale)
                })
        });
        self.minimums = live;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction,
        world::tests::{apply, monitor, window},
    };

    fn fixture() -> World {
        let mut config = Config::default();
        config.gaps.inner = 10;
        config.gaps.outer = 0;
        let mut screen = monitor(1, 0);
        screen.bounds.width = 1210;
        screen.work_area = screen.bounds;
        let mut w = World::new(config, vec![screen]).unwrap();
        for id in 1..=2 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        assert_eq!(rect(&w, 1).width, 600);
        w
    }

    fn rect(w: &World, id: u64) -> Rect {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap().rect
    }

    fn refuse(w: &mut World, id: u64, width: i32) {
        let target = rect(w, id);
        apply(
            w,
            Event::SizeRefused {
                id: WindowId(id),
                target,
                actual: Size { width, height: target.height },
            },
        );
    }

    #[test]
    fn a_minimum_can_borrow_pixels_from_either_side_without_editing_the_tree() {
        for id in [1, 2] {
            let mut w = fixture();
            let tree = w.workspaces[0].tree.clone();
            let original = w.plan();
            refuse(&mut w, id, 720);
            assert_eq!(rect(&w, id).width, 720);
            assert_eq!(rect(&w, 3 - id).width, 480);
            assert_eq!(rect(&w, 2).x - rect(&w, 1).right(), 10);
            assert_eq!(w.workspaces[0].tree, tree);
            assert!(w.windows.values().all(|win| !win.floating));
            let recovered: World =
                serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
            assert_eq!(recovered.plan(), original);
            apply(&mut w, Event::MinimumReleased(WindowId(id)));
            assert_eq!(w.plan(), original);
        }
    }

    #[test]
    fn selecting_a_different_tab_keeps_the_learned_minimum_until_release() {
        let mut w = fixture();
        apply(&mut w, Event::WindowAdded(window(3)));
        apply(&mut w, Event::GroupTabs { source: WindowId(3), target: WindowId(1) });
        refuse(&mut w, 3, 720);
        let neighbor = rect(&w, 2);
        assert_eq!(neighbor.width, 480);
        for active in [1, 3, 1] {
            apply(&mut w, Event::WindowFocused(WindowId(active)));
            assert_eq!(rect(&w, active).width, 720);
            assert_eq!(rect(&w, 2), neighbor);
            assert_eq!(w.tile_minimum(WindowId(3)).unwrap().width, 720);
        }
        apply(&mut w, Event::MinimumReleased(WindowId(3)));
        assert_eq!(rect(&w, 1).width, 600);
        assert_eq!(rect(&w, 2).width, 600);
    }

    #[test]
    fn share_presets_skip_refused_sizes_and_preserve_history_when_no_other_size_fits() {
        let mut w = fixture();
        refuse(&mut w, 1, 720);
        w.set_focus(Some(WindowId(1)));
        let cycle = || Event::Command(Command::CycleShare(Axis::Horizontal));
        apply(&mut w, cycle());
        assert_eq!(rect(&w, 1).width, 800);
        let before = w.clone();
        apply(&mut w, cycle());
        assert_eq!(before.workspaces[0].tree, w.workspaces[0].tree);
        let mut history = crate::desktop::LayoutUndo::default();
        assert!(!history.record(&before, &w, "Cycle"));
        apply(&mut w, Event::MinimumReleased(WindowId(1)));
        apply(&mut w, cycle());
        assert_eq!(rect(&w, 1).width, 400);
    }

    #[test]
    fn competing_minimums_or_a_second_refusal_float_only_the_rejecting_app() {
        // 550 would fit in the original 600, but only 480 remain after the first refusal.
        for (id, width) in [(2, 550), (2, 720), (1, 780), (1, 680)] {
            let mut w = fixture();
            refuse(&mut w, 1, 720);
            let target = rect(&w, id);
            refuse(&mut w, id, width);
            assert!(w.windows[&WindowId(id)].floating);
            assert!(!w.windows[&WindowId(3 - id)].floating);
            let conflict = w.windows[&WindowId(id)].placement.size_conflict.unwrap();
            assert_eq!(conflict.requested.width, target.width);
            assert_eq!(conflict.observed.width, width);
            assert_eq!(w.tile_minimum(WindowId(id)), None);
            let settled = w.plan();
            refuse(&mut w, id, width + 50);
            assert_eq!(w.plan(), settled);
            apply(&mut w, Event::WindowAction { id: WindowId(id), action: WindowAction::Tile });
            assert!(w.windows[&WindowId(id)].placement.size_conflict.is_none());
        }
    }

    #[test]
    fn an_obsolete_or_position_only_report_cannot_change_the_layout() {
        let mut w = fixture();
        let original = w.plan();
        let target = rect(&w, 1);
        for (frame, width) in [(target, 600), (target, 601), (target.translated(12, 0), 720)] {
            apply(
                &mut w,
                Event::SizeRefused {
                    id: WindowId(1),
                    target: frame,
                    actual: Size { width, height: target.height },
                },
            );
            assert_eq!(w.plan(), original);
        }
        refuse(&mut w, 1, 720);
        apply(&mut w, Event::WindowRemoved(WindowId(1)));
        apply(&mut w, Event::WindowAdded(window(1)));
        assert_eq!(w.tile_minimum(WindowId(1)), None);
    }

    #[test]
    fn a_size_fallback_invalidates_undo_and_a_dpi_change_discards_pixel_measurements() {
        let before = fixture();
        let mut w = before.clone();
        apply(&mut w, Event::Command("resize width +5%".parse().unwrap()));
        let mut undo = crate::desktop::LayoutUndo::default();
        assert!(undo.record(&before, &w, "Resize"));
        refuse(&mut w, 1, 720);
        undo.reconcile(&w);
        assert!(undo.status(&w, false).available);
        let mut screens = w.monitors.clone();
        screens[0].scale = 1.5;
        let after = reduce(&w, Event::MonitorsChanged(screens)).unwrap().world;
        assert_eq!(after.tile_minimum(WindowId(1)), None);
        refuse(&mut w, 2, 720);
        undo.reconcile(&w);
        assert!(!undo.status(&w, false).available);
        assert!(undo.transition(&w).is_err());
    }

    #[test]
    fn nested_floor_moves_only_the_edges_needed_and_preserves_a_separate_split() {
        let mut tree = Tree::new(Axis::Horizontal);
        for id in 1..=3 {
            tree.insert(WindowId(id), None);
        }
        tree.split_at(WindowId(1), WindowId(4), Direction::Down);
        let area = Rect::new(-1820, 0, 1820, 1010);
        let original = tree.layout(area, 10);
        let limits = BTreeMap::from([(WindowId(1), Size { width: 720, height: 620 })]);
        let layout: BTreeMap<_, _> =
            tree.constrained_layout(area, 10, &limits).unwrap().into_iter().collect();
        assert_eq!(layout[&WindowId(1)], Rect::new(-1820, 0, 720, 620));
        assert_eq!(layout[&WindowId(4)], Rect::new(-1820, 630, 720, 380));
        assert_eq!(layout[&WindowId(2)].width, 480);
        assert_eq!(
            layout[&WindowId(3)],
            original.iter().find(|(id, _)| *id == WindowId(3)).unwrap().1
        );
        assert_eq!(tree.layout(area, 10), original);
        let huge = BTreeMap::from([(WindowId(1), Size { width: i32::MAX, height: 620 })]);
        assert!(tree.constrained_layout(area, 10, &huge).is_none());
    }
}

//! One tree leaf per group. The other members keep their native identities.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabGroup {
    pub members: Vec<WindowId>,
    pub active: WindowId,
}

impl TabGroup {
    pub(crate) fn heap_bytes(&self) -> usize {
        self.members.capacity() * size_of::<WindowId>()
    }

    pub(super) fn mapped(&self, ids: &BTreeMap<WindowId, WindowId>) -> Option<Self> {
        Some(Self {
            active: *ids.get(&self.active)?,
            members: self.members.iter().map(|id| ids.get(id).copied()).collect::<Option<_>>()?,
        })
    }

    pub(super) fn valid(&self) -> bool {
        self.members.len() >= 2
            && self.members.contains(&self.active)
            && self.members.iter().collect::<BTreeSet<_>>().len() == self.members.len()
    }
}

impl Workspace {
    fn tab_group(&self, id: WindowId) -> Option<&TabGroup> {
        self.tabs.iter().find(|group| group.members.contains(&id))
    }

    pub(super) fn tile_for(&self, id: WindowId) -> WindowId {
        self.tab_group(id).map_or(id, |group| group.active)
    }
}

impl World {
    pub fn tab_group(&self, id: WindowId) -> Option<&TabGroup> {
        let workspace = self.windows.get(&id)?.workspace;
        self.workspaces[workspace.index()].tab_group(id)
    }

    pub fn inactive_tab(&self, id: WindowId) -> bool {
        self.tab_group(id).is_some_and(|group| group.active != id)
    }

    pub fn can_group(&self, id: WindowId) -> bool {
        self.can_drop(id)
            && !self.reservations.contains_key(&self.windows[&id].workspace)
            && !self.presenting_on(self.workspaces[self.windows[&id].workspace.index()].monitor)
            && self.games.foreground.is_none()
    }

    pub(super) fn group_tabs(&mut self, source: WindowId, target: WindowId) -> Result<(), String> {
        if source == target
            || !self.can_group(source)
            || !self.can_group(target)
            || self.tab_group(source).is_some()
            || self.windows[&source].workspace != self.windows[&target].workspace
        {
            return Err("Choose a separate tile on the same workspace. Refresh Overview if the layout changed.".into());
        }
        let workspace = self.windows[&target].workspace;
        let ws = &mut self.workspaces[workspace.index()];
        if !ws.tree.remove(source) {
            return Err("The source tile is no longer available".into());
        }
        if let Some(group) = ws.tabs.iter_mut().find(|g| g.active == target) {
            group.members.push(source);
        } else {
            ws.tabs.push(TabGroup { members: vec![target, source], active: target });
        }
        self.select_tab(source);
        if self.workspace_visible(workspace) {
            self.set_focus(Some(source));
        }
        Ok(())
    }

    /// Changing tabs replaces the leaf in place, keeping its exact share and hint.
    pub(super) fn select_tab(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id).filter(|w| !w.suspended) else { return };
        let ws = &mut self.workspaces[window.workspace.index()];
        let Some(group) = ws.tabs.iter_mut().find(|g| g.active != id && g.members.contains(&id))
        else {
            return;
        };
        if ws.tree.replace_tab(group.active, id) {
            if let Some(loan) = &mut self.loan {
                loan.replace_anchor(group.active, id);
            }
            if ws.focused == Some(group.active) {
                ws.focused = Some(id);
            }
            group.active = id;
        }
    }

    pub(super) fn cycle_tab(&mut self, previous: bool) {
        if self.paused || self.games.foreground.is_some() {
            return;
        }
        let Some(id) = self.focused else { return };
        let Some(group) = self.tab_group(id) else { return };
        let Some(index) = group.members.iter().position(|&member| member == id) else { return };
        let count = group.members.len();
        let next = (1..count)
            .map(|offset| {
                let delta = if previous { count - offset } else { offset };
                group.members[(index + delta) % count]
            })
            .find(|&member| self.can_manage(member));
        if let Some(next) = next {
            self.set_focus(Some(next));
        }
    }

    pub(super) fn refresh_tabs(&mut self, id: WindowId) {
        let Some(group) = self.tab_group(id) else { return };
        if self.windows[&group.active].suspended
            && let Some(&next) = group.members.iter().find(|member| !self.windows[member].suspended)
        {
            self.select_tab(next);
        }
    }

    // Closing a tab never inserts a new leaf. A deliberate detach restores
    // a separate tile next to the remaining group.
    pub(super) fn detach_tab(&mut self, id: WindowId, restore: bool) -> bool {
        let Some(window) = self.windows.get(&id) else { return false };
        let ws = &mut self.workspaces[window.workspace.index()];
        let Some(index) = ws.tabs.iter().position(|group| group.members.contains(&id)) else {
            return false;
        };
        let group = &mut ws.tabs[index];
        group.members.retain(|&member| member != id);
        if id == group.active {
            let next = group
                .members
                .iter()
                .copied()
                .find(|member| !self.windows[member].suspended)
                .unwrap_or(group.members[0]);
            ws.tree.replace_tab(id, next);
            if let Some(loan) = &mut self.loan {
                loan.replace_anchor(id, next);
            }
            group.active = next;
            if ws.focused == Some(id) && !restore {
                ws.focused = Some(next);
            }
        }
        if restore {
            ws.tree.insert(id, Some(group.active));
        }
        if group.members.len() == 1 {
            ws.tabs.remove(index);
        }
        true
    }

    pub(super) fn take_tab_group(&mut self, id: WindowId, from: WorkspaceId) -> Option<TabGroup> {
        let groups = &mut self.workspaces[from.index()].tabs;
        let index = groups.iter().position(|group| group.active == id)?;
        Some(groups.remove(index))
    }

    pub(super) fn release_protected_tabs(&mut self) {
        let ids: Vec<_> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(|group| group.members.iter().copied())
            .filter(|&id| self.games.sessions.contains_key(&id) || self.is_native_presenter(id))
            .collect();
        for id in ids {
            self.detach_tab(id, true);
        }
    }

    pub(super) fn check_tabs(
        &self,
        ws: &Workspace,
        tiles: &mut BTreeSet<WindowId>,
    ) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for group in &ws.tabs {
            if !group.valid() || !ws.tree.contains(group.active) {
                return Err("tab group needs one active tile and distinct windows".into());
            }
            for &id in &group.members {
                let w = self.windows.get(&id).ok_or("tab references absent window")?;
                if !seen.insert(id)
                    || w.workspace != ws.id
                    || w.floating
                    || !self.layout_eligible(w)
                    || (id != group.active && !tiles.insert(id))
                {
                    return Err("tab membership is invalid".into());
                }
                if self.windows[&group.active].suspended && !w.suspended {
                    return Err("a suspended tab hides an available window".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction,
        desktop::{LayoutUndo, catalog},
        world::tests::{apply, monitor, window},
    };

    fn fixture() -> World {
        let mut w = World::new(Config::default(), vec![monitor(1, 0)]).unwrap();
        for id in 1..=4 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        w
    }

    fn group(source: u64, target: u64) -> Event {
        Event::GroupTabs { source: WindowId(source), target: WindowId(target) }
    }
    fn detach(id: u64) -> Event {
        Event::WindowAction { id: WindowId(id), action: WindowAction::Ungroup }
    }
    fn frame(w: &World, id: u64) -> Placement {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap()
    }

    #[test]
    fn redo_recreates_a_group_and_neither_tab_can_be_borrowed_alone() {
        use crate::desktop::HistoryStep;
        let before = fixture();
        let grouped = reduce(&before, group(3, 2)).unwrap().world;
        let mut history = LayoutUndo::default();
        assert!(history.record(&before, &grouped, "Group windows"));
        let restored = history.transition(&grouped).unwrap().world;
        history.committed(HistoryStep::Undo);
        let mut redo = history.step(&restored, HistoryStep::Redo).unwrap().world;
        assert_eq!(redo.plan(), grouped.plan());
        apply(&mut redo, Event::Command(Command::Workspace("2".into())));
        for id in [2, 3] {
            assert!(!redo.can_borrow(WindowId(id)));
        }
        assert!(redo.can_borrow(WindowId(1)));
    }

    #[test]
    fn a_loan_stays_next_to_the_same_tile_when_the_active_tab_changes_or_closes() {
        let mut w = fixture();
        let action = |id, action| Event::WindowAction { id: WindowId(id), action };
        apply(
            &mut w,
            action(4, WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false }),
        );
        apply(&mut w, group(2, 1));
        apply(&mut w, action(4, WindowAction::BorrowHere));
        let guest = frame(&w, 4).rect;
        let peer = frame(&w, 3).rect;
        let first = frame(&w, 2).rect;
        assert!(first.x < guest.x && guest.x < peer.x);
        apply(&mut w, action(1, WindowAction::Focus));
        assert_eq!(frame(&w, 1).rect, first);
        assert_eq!(frame(&w, 4).rect, guest);
        assert_eq!(frame(&w, 3).rect, peer);
        apply(&mut w, Event::WindowRemoved(WindowId(1)));
        assert_eq!(frame(&w, 2).rect, first);
        assert_eq!(frame(&w, 4).rect, guest);
        assert_eq!(frame(&w, 3).rect, peer);
        assert_eq!(w.borrowed_window(), Some(WindowId(4)));
    }

    #[test]
    fn cycle_and_native_activation_leave_the_other_tiles_in_place() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        apply(&mut w, group(4, 3));
        let editor = frame(&w, 1);
        let slot = frame(&w, 4).rect;
        assert_eq!(w.workspaces[0].tree.len(), 2);
        for (event, selected) in [
            (Event::Command(Command::TabNext), 2),
            (Event::Command(Command::TabPrevious), 4),
            (Event::WindowFocused(WindowId(3)), 3),
            (Event::WindowAction { id: WindowId(4), action: WindowAction::Focus }, 4),
        ] {
            apply(&mut w, event);
            assert_eq!(frame(&w, 1), editor);
            assert_eq!(w.focused, Some(WindowId(selected)));
            for id in [2, 3, 4] {
                let tab = frame(&w, id);
                assert_eq!(tab.rect, slot);
                assert_eq!(tab.visible, id == selected);
                assert_eq!(tab.parked_tab, id != selected);
                assert_eq!(w.can_drop(WindowId(id)), id == selected);
            }
        }
        apply(&mut w, Event::Command(Command::FocusNext));
        assert_eq!(w.focused, Some(WindowId(1)));
        apply(&mut w, Event::Command(Command::Focus(Direction::Right)));
        assert_eq!(w.focused, Some(WindowId(4)));
        let undo = LayoutUndo::default();
        let births = w.windows.keys().map(|&id| (id, 1)).collect();
        let model = catalog(&w, &births, "1:2".into(), false, undo.status(&w, false));
        let tabs: Vec<_> =
            model.windows.iter().filter_map(|window| window.state.tab.as_ref()).collect();
        assert_eq!(tabs.len(), 3);
        assert!(tabs.iter().all(|tab| tab.group == "2"));
        assert_eq!(tabs.iter().filter(|tab| tab.selected).count(), 1);
    }

    #[test]
    fn minimize_close_and_detach_choose_a_live_neighbor() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        apply(&mut w, group(4, 3));
        let slot = frame(&w, 4).rect;
        apply(&mut w, Event::WindowSuspended { id: WindowId(4), suspended: true });
        assert_eq!(w.focused, Some(WindowId(2)));
        assert_eq!(frame(&w, 2).rect, slot);
        apply(&mut w, Event::Command(Command::TabPrevious));
        assert_eq!(w.focused, Some(WindowId(3)));
        apply(&mut w, Event::WindowRemoved(WindowId(3)));
        assert_eq!(w.focused, Some(WindowId(2)));
        assert_eq!(frame(&w, 2).rect, slot);
        apply(&mut w, Event::WindowSuspended { id: WindowId(4), suspended: false });
        apply(&mut w, detach(2));
        assert!(w.workspaces[0].tabs.is_empty());
        assert!(w.plan().placements.iter().all(|p| p.visible));
        assert_eq!(w.focused, Some(WindowId(2)));
        assert!(!frame(&w, 2).rect.intersects(&frame(&w, 4).rect));
        apply(&mut w, group(4, 2));
        apply(&mut w, Event::WindowRemoved(WindowId(4)));
        assert_eq!(w.focused, Some(WindowId(2)));
        assert!(w.workspaces[0].tabs.is_empty());
    }

    #[test]
    fn all_tabs_can_sleep_and_a_nonselected_member_can_wake_first() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        for n in [2, 3] {
            apply(&mut w, Event::WindowSuspended { id: WindowId(n), suspended: true });
        }
        assert_eq!(w.plan().placements.len(), 2);
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: false });
        assert!(frame(&w, 2).visible);
        apply(&mut w, Event::WindowSuspended { id: WindowId(3), suspended: false });
        assert!(frame(&w, 3).parked_tab);
        apply(&mut w, detach(3));
        assert_eq!(w.focused, Some(WindowId(3)));
        assert!(w.workspaces[0].tabs.is_empty());
    }

    #[test]
    fn group_undo_reload_and_legacy_recovery_keep_one_leaf_per_group() {
        let before = fixture();
        let legacy = serde_json::to_value(&before).unwrap();
        assert!(legacy["workspaces"][0].get("tabs").is_none());
        let old: World = serde_json::from_value(legacy).unwrap();
        old.check().unwrap();
        let mut w = reduce(&before, group(3, 2)).unwrap().world;
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&before, &w, "Group windows"));
        apply(&mut w, Event::Command(Command::TabNext));
        let restored = undo.transition(&w).unwrap().world;
        assert_eq!(restored.workspaces, before.workspaces);
        assert_eq!(restored.plan(), before.plan());
        let saved = serde_json::to_value(&w).unwrap();
        let mut resumed: World = serde_json::from_value(saved.clone()).unwrap();
        resumed.check().unwrap();
        apply(&mut resumed, Event::ConfigChanged(Box::new(w.config.clone())));
        assert_eq!(resumed.plan(), w.plan());
        let mut invalid = saved;
        invalid["workspaces"][0]["tabs"][0]["members"] = serde_json::json!([2, 2]);
        assert!(serde_json::from_value::<World>(invalid).unwrap().check().is_err());
        let detached = reduce(&w, detach(2)).unwrap().world;
        assert!(undo.record(&w, &detached, "Remove from group"));
        assert_eq!(undo.transition(&detached).unwrap().world.plan(), w.plan());
    }

    #[test]
    fn a_group_swaps_and_splits_as_a_tile_across_workspaces() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        apply(
            &mut w,
            Event::WindowAction {
                id: WindowId(4),
                action: WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
            },
        );
        for zone in [DropZone::Center, DropZone::Right] {
            let mut state = w.clone();
            apply(&mut state, Event::TileDrop { id: WindowId(3), target: WindowId(4), zone });
            for id in [2, 3] {
                assert_eq!(state.windows[&WindowId(id)].workspace, WorkspaceId(1));
                assert!(!frame(&state, id).visible && !frame(&state, id).parked_tab);
            }
            apply(&mut state, Event::Command(Command::Workspace("2".into())));
            assert!(frame(&state, 2).parked_tab);
            assert!(frame(&state, 3).visible);
            apply(&mut state, Event::WindowFocused(WindowId(2)));
            assert!(frame(&state, 2).visible);
        }
        assert!(reduce(&w, group(1, 4)).is_err());
        assert!(reduce(&w, group(2, 3)).is_err());
        assert!(reduce(&w, group(1, 1)).is_err());
    }

    #[test]
    fn undo_cannot_regroup_a_newly_protected_game() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        let before = w.clone();
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 }));
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&before, &w, "Resize"));
        let mut games = crate::gaming::Games::default();
        games.sessions.insert(
            WindowId(3),
            crate::gaming::Game {
                process: "game".into(),
                process_id: 3,
                process_birth: 1,
                monitor: MonitorId(1),
                presenting: false,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        let mut invalid = w.clone();
        invalid.games = games.clone();
        assert!(invalid.check().is_err());
        let event = Event::GamesChanged(games);
        assert!(LayoutUndo::invalidates(&event));
        apply(&mut w, event);
        assert!(w.workspaces[0].tabs.is_empty());
        assert!(frame(&w, 2).visible);
        assert!(undo.transition(&w).is_err());
        undo.reconcile(&w);
        assert!(!undo.status(&w, false).available);
    }

    #[test]
    fn changing_modes_never_strands_an_inactive_window() {
        let mut w = fixture();
        apply(&mut w, group(3, 2));
        for event in [
            Event::Command(Command::ToggleFloating),
            Event::Command(Command::Pin),
            Event::Command(Command::ScratchpadStash),
            Event::Command(Command::ToggleFullscreen),
            Event::DialogRecognized(WindowId(2), None),
            Event::PlacementRejected(WindowId(3)),
            Event::NativeFullscreen {
                foreground: Some((WindowId(3), MonitorId(1))),
                presenters: Default::default(),
                games: Default::default(),
            },
        ] {
            let next = reduce(&w, event).unwrap().world;
            assert!(next.workspaces[0].tabs.is_empty());
            assert!(next.plan().placements.iter().all(|p| !p.parked_tab));
        }
    }
}

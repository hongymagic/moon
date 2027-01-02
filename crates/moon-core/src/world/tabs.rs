//! One tree leaf per group. Selection replaces its occupant in place, keeping
//! split weights and neighboring tiles fixed. Every member retains its own HWND.
use super::{BTreeMap, BTreeSet, Direction, WindowId, WorkspaceId, World};
use crate::protocol::WindowTarget;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabGroup {
    pub members: Vec<WindowId>,
    pub active: WindowId,
}

impl TabGroup {
    fn remove(&mut self, id: WindowId) -> Option<WindowId> {
        let pos = self.members.iter().position(|&w| w == id)?;
        self.members.remove(pos);
        if self.members.is_empty() {
            return None;
        }
        if self.active == id {
            let next = self.members.get(pos).copied().or_else(|| self.members.first().copied())?;
            self.active = next;
            Some(next)
        } else {
            None
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.members.len() >= 2
            && self.members.contains(&self.active)
            && self.members.iter().collect::<BTreeSet<_>>().len() == self.members.len()
    }

    pub(crate) fn remapped(&self, ids: &BTreeMap<WindowId, WindowId>) -> Option<TabGroup> {
        let members =
            self.members.iter().filter_map(|slot| ids.get(slot).copied()).collect::<Vec<_>>();
        if members.len() < 2 {
            return None;
        }
        let active = ids.get(&self.active).copied().unwrap_or(members[0]);
        Some(TabGroup { members, active })
    }
}

impl World {
    pub(crate) fn tab_for(&self, id: WindowId) -> Option<&TabGroup> {
        self.tab_groups.iter().find(|group| group.members.contains(&id))
    }

    pub(super) fn active_tab(&self, id: WindowId) -> WindowId {
        self.tab_for(id).map_or(id, |group| group.active)
    }

    pub(crate) fn can_group(&self, id: WindowId) -> bool {
        self.can_drop(id) && !self.reservations.contains_key(&self.windows[&id].workspace)
    }

    pub(super) fn check_tabs(&self, tiled: &BTreeSet<WindowId>) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for group in &self.tab_groups {
            if !group.valid() || !tiled.contains(&group.active) {
                return Err("Invalid tab selection".into());
            }
            let ws = self.windows[&group.active].workspace;
            for &id in &group.members {
                let window = self.windows.get(&id).ok_or("Missing group member")?;
                if !seen.insert(id)
                    || window.workspace != ws
                    || window.suspended
                    || window.floating
                    || !self.layout_eligible(window)
                    || tiled.contains(&id) != (id == group.active)
                {
                    return Err("Invalid tab membership".into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn group_with(&mut self, id: WindowId, target: &WindowTarget) -> Result<(), String> {
        let (other, pid, _) = target.numbers()?;
        if id == other
            || !self.can_group(id)
            || !self.can_group(other)
            || self.tab_for(id).is_some()
            || self.windows[&other].info.process_id != pid
            || self.windows[&id].workspace != self.windows[&other].workspace
        {
            return Err("Choose another available tile on this workspace".into());
        }
        let ws = self.windows[&id].workspace;
        self.workspaces[ws.index()].tree.remove(id);
        if let Some(group) = self.tab_groups.iter_mut().find(|group| group.active == other) {
            group.members.push(id);
        } else {
            self.tab_groups.push(TabGroup { members: vec![other, id], active: other });
        }
        self.select_tab(id)
    }

    fn replace_tab(&mut self, old: WindowId, new: WindowId) {
        let ws = self.windows[&old].workspace;
        let workspace = &mut self.workspaces[ws.index()];
        workspace.tree.replace_tab(old, new);
        if workspace.focused == Some(old) {
            workspace.focused = Some(new);
        }
        if self.focused == Some(old) {
            self.set_focus(Some(new));
        }
    }

    pub(super) fn select_tab(&mut self, id: WindowId) -> Result<(), String> {
        let group = self
            .tab_groups
            .iter_mut()
            .find(|g| g.members.contains(&id))
            .ok_or("Window is not grouped")?;
        let old = std::mem::replace(&mut group.active, id);
        if old != id {
            self.replace_tab(old, id);
        }
        Ok(())
    }

    /// Close and move already handle the departing member. A detached or
    /// minimized window needs an independent slot next to its former group.
    pub(super) fn unlink_tab(&mut self, id: WindowId, keep_slot: bool) -> bool {
        let Some(index) = self.tab_groups.iter().position(|g| g.members.contains(&id)) else {
            return false;
        };
        let group = &mut self.tab_groups[index];
        let successor = group.remove(id);
        let active = group.active;
        if group.members.len() < 2 {
            self.tab_groups.remove(index);
        }
        if let Some(new) = successor {
            self.replace_tab(id, new);
        }
        if keep_slot {
            let ws = self.windows[&id].workspace;
            self.workspaces[ws.index()].tree.split_at(active, id, Direction::Right);
        }
        true
    }

    pub fn detach_unavailable_tabs(&mut self) {
        let unavailable = self
            .tab_groups
            .iter()
            .flat_map(|g| g.members.iter().copied())
            .filter(|id| !self.layout_eligible(&self.windows[id]))
            .collect::<Vec<_>>();
        for id in unavailable {
            self.unlink_tab(id, true);
        }
    }

    pub(super) fn relocate_tile(&mut self, id: WindowId, to: WorkspaceId) -> Result<(), String> {
        let members = self.tab_for(id).map(|g| g.members.clone()).unwrap_or_else(|| vec![id]);
        for member in members {
            self.relocate_window(member, to);
            self.remember_window_workspace(member)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction,
        desktop::{HistoryStep, LayoutUndo},
        world::{
            DropZone, Event, reduce,
            tests::{apply, monitor, window},
        },
    };

    fn group(id: u64, target: u64) -> Event {
        Event::WindowAction {
            id: WindowId(id),
            action: WindowAction::GroupWith {
                target: WindowTarget {
                    id: target.to_string(),
                    process_id: target.to_string(),
                    process_birth: "1".into(),
                },
            },
        }
    }

    fn tiles() -> World {
        let mut world = World::new(Default::default(), vec![monitor(1, 0)]).unwrap();
        for id in 1..=3 {
            apply(&mut world, Event::WindowAdded(window(id)));
        }
        world
    }

    fn frame(w: &World, id: u64) -> crate::geometry::Rect {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap().rect
    }

    #[test]
    fn switching_by_overview_or_native_focus_preserves_neighbors_and_undo() {
        let before = tiles();
        let mut w = reduce(&before, group(3, 2)).unwrap().world;
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&before, &w, "Group windows"));
        assert_eq!(w.workspaces[0].tree.len(), 2);
        let editor = frame(&w, 1);
        let slot = frame(&w, 3);
        assert_ne!(slot, editor);
        assert_eq!(frame(&w, 2), slot);
        let parked = w.plan().placements.into_iter().filter(|p| p.parked_tab).collect::<Vec<_>>();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].id, WindowId(2));
        assert!(!parked[0].visible);
        assert!(!w.can_drop(WindowId(2)));
        let selected =
            reduce(&w, Event::WindowAction { id: WindowId(2), action: WindowAction::SelectTab })
                .unwrap();
        assert_eq!(selected.plan.focus, None);
        w = selected.world;
        assert_eq!(w.focused, Some(WindowId(2)));
        assert_eq!(frame(&w, 1), editor);
        assert_eq!(frame(&w, 2), slot);
        apply(&mut w, Event::WindowFocused(WindowId(3)));
        assert_eq!(w.focused, Some(WindowId(3)));
        assert_eq!(frame(&w, 3), slot);
        assert_eq!(frame(&w, 1), editor);
        let restored = undo.transition(&w).unwrap().world;
        assert!(restored.tab_groups.is_empty());
        assert_eq!(restored.workspaces, before.workspaces);
        assert!(restored.plan().placements.iter().all(|p| p.visible && !p.parked_tab));
        undo.committed(HistoryStep::Undo);
        let redone = undo.step(&restored, HistoryStep::Redo).unwrap().world;
        assert_eq!(redone.tab_groups.len(), 1);
        assert_eq!(redone.tab_groups[0].members, vec![WindowId(2), WindowId(3)]);
        assert_eq!(redone.tab_groups[0].active, WindowId(3));
        assert_eq!(frame(&redone, 1), editor);
        assert_eq!(frame(&redone, 3), slot);
    }

    #[test]
    fn removing_or_minimizing_the_selected_tab_lands_on_its_successor() {
        let w = reduce(&tiles(), group(3, 2)).unwrap().world;
        for event in [
            Event::WindowRemoved(WindowId(3)),
            Event::WindowSuspended { id: WindowId(3), suspended: true },
            Event::WindowAction { id: WindowId(3), action: WindowAction::RemoveFromGroup },
        ] {
            let mut next = reduce(&w, event).unwrap().world;
            assert_eq!(next.focused, Some(WindowId(2)));
            assert!(next.tab_groups.is_empty());
            if next.windows.get(&WindowId(3)).is_some_and(|w| w.suspended) {
                apply(&mut next, Event::WindowSuspended { id: WindowId(3), suspended: false });
            }
            assert_eq!(next.workspaces[0].tree.len(), next.windows.len());
            assert!(next.plan().placements.iter().all(|p| p.visible));
        }
        let mut triple = reduce(&w, group(1, 3)).unwrap().world;
        apply(&mut triple, Event::WindowRemoved(WindowId(3)));
        assert_eq!(triple.focused, Some(WindowId(1)));
        assert_eq!(triple.tab_groups[0].members, [WindowId(2), WindowId(1)]);
        apply(&mut triple, Event::WindowRemoved(WindowId(1)));
        assert!(triple.tab_groups.is_empty());
        assert_eq!(triple.focused, Some(WindowId(2)));
    }

    #[test]
    fn groups_survive_restart_config_reload_and_swap_or_split_as_one_tile() {
        let mut w = reduce(&tiles(), group(3, 2)).unwrap().world;
        let json = serde_json::to_string(&w).unwrap();
        w = serde_json::from_str(&json).unwrap();
        let config = w.config.clone();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.workspaces[0].tree.len(), 2);
        let editor = frame(&w, 1);
        apply(
            &mut w,
            Event::TileDrop { id: WindowId(3), target: WindowId(1), zone: DropZone::Center },
        );
        assert_eq!(frame(&w, 3), editor);
        assert_eq!(frame(&w, 2), editor);
        apply(&mut w, Event::Command(crate::command::Command::Workspace("2".into())));
        assert!(w.plan().placements.iter().all(|p| !p.visible && !p.parked_tab));
        apply(&mut w, Event::WindowAdded(window(4)));
        apply(
            &mut w,
            Event::TileDrop { id: WindowId(3), target: WindowId(4), zone: DropZone::Top },
        );
        assert_eq!(w.windows[&WindowId(2)].workspace, WorkspaceId(1));
        assert_eq!(frame(&w, 3), frame(&w, 2));
        assert!(frame(&w, 3).y < frame(&w, 4).y);
        assert!(reduce(&w, group(1, 3)).is_err());
        apply(&mut w, Event::WindowAction { id: WindowId(3), action: WindowAction::Float });
        assert!(w.tab_groups.is_empty());
        assert!(w.windows[&WindowId(3)].floating);
        assert!(w.workspaces[1].tree.contains(WindowId(2)));
    }

    #[test]
    fn invalid_membership_is_rejected_before_placement() {
        let mut w = tiles();
        assert!(reduce(&w, group(1, 1)).is_err());
        assert!(reduce(&w, group(1, 9)).is_err());
        w.windows.get_mut(&WindowId(2)).unwrap().info.process_id = 9;
        assert!(reduce(&w, group(1, 2)).is_err());
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        assert!(reduce(&w, group(2, 3)).is_err());
        apply(&mut w, group(3, 1));
        assert!(reduce(&w, group(3, 1)).is_err());
        w.tab_groups[0].members.push(WindowId(1));
        assert!(w.check().is_err());
    }

    #[test]
    fn restart_with_new_handles() {
        let group = TabGroup { members: vec![WindowId(1), WindowId(2)], active: WindowId(1) };
        let ids = BTreeMap::from([(WindowId(1), WindowId(10)), (WindowId(2), WindowId(20))]);
        let remapped = group.remapped(&ids).unwrap();
        assert_eq!(remapped.members, vec![WindowId(10), WindowId(20)]);
        assert_eq!(remapped.active, WindowId(10));
    }

    #[test]
    fn missing_active_uses_first_survivor() {
        let group =
            TabGroup { members: vec![WindowId(1), WindowId(2), WindowId(3)], active: WindowId(3) };
        let ids = BTreeMap::from([(WindowId(1), WindowId(10)), (WindowId(2), WindowId(20))]);
        let remapped = group.remapped(&ids).unwrap();
        assert_eq!(remapped.members, vec![WindowId(10), WindowId(20)]);
        assert_eq!(remapped.active, WindowId(10));
    }

    #[test]
    fn one_survivor_is_rejected() {
        let group = TabGroup { members: vec![WindowId(1), WindowId(2)], active: WindowId(1) };
        let ids = BTreeMap::from([(WindowId(1), WindowId(10))]);
        assert!(group.remapped(&ids).is_none());
    }
}

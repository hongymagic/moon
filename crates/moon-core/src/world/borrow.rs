//! A borrowed tile stays in its real tree. Only the host's projected tree
//! gains a split, so returning never has to replay a stale tree snapshot.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Borrowed {
    pub id: WindowId,
    pub home: WorkspaceId,
    pub host: WorkspaceId,
    pub anchor: Option<WindowId>,
}

impl World {
    pub(crate) fn home_tile(&self, id: WindowId) -> Option<Rect> {
        let home = &self.workspaces[self.windows.get(&id)?.workspace.index()];
        self.planned_tiles(home, self.monitor(home.monitor)?).0.get(&id).copied()
    }

    pub fn is_borrowed(&self, id: WindowId) -> bool {
        self.borrowed.is_some_and(|guest| guest.id == id)
    }
    pub(super) fn display_workspace(&self, window: &WindowState) -> WorkspaceId {
        self.borrowed
            .filter(|guest| guest.id == window.info.id)
            .map_or(window.workspace, |guest| guest.host)
    }
    fn eligible_guest(&self, id: WindowId) -> bool {
        if !self.can_manage(id) {
            return false;
        }
        let window = &self.windows[&id];
        let home = window.workspace;
        let host = self.current_workspace();
        !self.workspace_visible(home)
            && !window.floating
            && !window.pinned
            && window.scratchpad.is_none()
            && self.workspaces[home.index()].tree.contains(id)
            && [home, host].into_iter().all(|workspace| {
                let ws = &self.workspaces[workspace.index()];
                !self.presenting_on(ws.monitor)
                    && !self.reservations.contains_key(&workspace)
                    && !self
                        .windows
                        .values()
                        .any(|w| w.workspace == workspace && w.fullscreen && !w.suspended)
            })
    }
    pub fn can_borrow(&self, id: WindowId) -> bool {
        self.borrowed.is_none() && self.eligible_guest(id)
    }
    pub(super) fn begin_borrow(&mut self, id: WindowId) -> Result<(), String> {
        if !self.can_borrow(id) {
            return Err(
                "Choose an ordinary tile on a hidden workspace. Return any borrowed tile first."
                    .into(),
            );
        }
        let home = self.windows[&id].workspace;
        let host = self.current_workspace();
        let anchor = self.workspaces[host.index()].focused.filter(|&w| self.can_drop(w));
        self.borrowed = Some(Borrowed { id, home, host, anchor });
        self.set_focus(Some(id));
        Ok(())
    }
    pub fn return_borrow(&mut self) {
        if let Some(guest) = self.borrowed.take() {
            if let Some(window) = self.windows.get_mut(&guest.id) {
                window.info.monitor = self.workspaces[window.workspace.index()].monitor;
            }
            if self.focused == Some(guest.id) {
                self.set_focus(self.fallback_focus(self.current_workspace()));
            }
        }
    }
    pub(super) fn borrow_is_current(&self) -> bool {
        self.borrowed.is_none_or(|guest| {
            self.windows.get(&guest.id).is_some_and(|w| {
                w.workspace == guest.home
                    && guest.host == self.current_workspace()
                    && self.eligible_guest(guest.id)
            })
        })
    }
    pub(super) fn add_guest(&self, workspace: WorkspaceId, tree: &mut Cow<'_, Tree>) {
        if let Some(guest) = self.borrowed.filter(|b| b.host == workspace) {
            let anchor = guest
                .anchor
                .filter(|&id| tree.contains(id))
                .or_else(|| tree.windows().first().copied());
            if let Some(anchor) = anchor {
                tree.to_mut().split_at(anchor, guest.id, Direction::Right);
            } else {
                tree.to_mut().insert(guest.id, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::WindowAction;
    use crate::world::tests::{apply, monitor, window};

    fn action(id: u64, action: WindowAction) -> Event {
        Event::WindowAction { id: WindowId(id), action }
    }
    fn go(name: &str) -> Event {
        Event::Command(Command::Workspace(name.into()))
    }
    fn fixture() -> World {
        let mut w = World::new(Config::default(), vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, go("4"));
        for i in 2..=4 {
            apply(&mut w, Event::WindowAdded(window(i)));
        }
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.15 }));
        apply(&mut w, go("1"));
        w
    }
    fn placement(w: &World, id: u64) -> Placement {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap()
    }
    #[test]
    fn borrow_focus_and_return_preserve_both_trees_and_the_apps_home() {
        let before = fixture();
        let id = WindowId(4);
        let mut w = reduce(&before, action(4, WindowAction::Borrow)).unwrap().world;
        assert_eq!(w.windows[&id].workspace, WorkspaceId(3));
        assert_eq!(w.home_tile(id), Some(placement(&before, 4).rect));
        assert_eq!(w.workspaces, before.workspaces);
        assert_eq!(w.app_workspaces, before.app_workspaces);
        assert!(placement(&w, 4).visible);
        assert!(placement(&w, 1).rect.width < placement(&before, 1).rect.width);
        assert!(placement(&w, 1).rect.right() < placement(&w, 4).rect.x);
        assert_eq!(w.plan().placements.iter().filter(|p| p.id == id).count(), 1);
        assert!(!w.can_borrow(WindowId(2)));
        assert!(reduce(&w, action(2, WindowAction::Borrow)).is_err());
        assert!(reduce(&w, action(4, WindowAction::Float)).is_err());
        apply(&mut w, Event::Command(Command::Focus(Direction::Left)));
        assert_eq!(w.focused, Some(WindowId(1)));
        apply(&mut w, Event::Command(Command::FocusNext));
        assert_eq!(w.focused, Some(id));
        apply(&mut w, Event::WindowFocused(id));
        assert_eq!(w.current_workspace(), WorkspaceId(0));
        assert_eq!(w.focused, Some(id));
        let view = crate::desktop::catalog(
            &w,
            &(1..=4).map(|n| (WindowId(n), n)).collect(),
            "1:1".into(),
            false,
            crate::desktop::LayoutUndo::default().status(&w, false),
        );
        let assigned = &view.windows[3];
        assert_eq!(assigned.workspace, "4");
        assert_eq!(assigned.state.borrowed_to.as_deref(), Some("1"));
        assert_eq!(assigned.state.home_rect, Some(placement(&before, 4).rect));
        assert_eq!(assigned.rect, placement(&w, 4).rect);
        assert!(assigned.state.visible && !assigned.state.can_drop && !assigned.state.can_pin);
        let mut away = w.clone();
        apply(&mut away, go("4"));
        assert!(away.borrowed.is_none());
        assert_eq!(placement(&away, 4).rect, placement(&before, 4).rect);
        apply(&mut w, action(4, WindowAction::ReturnBorrowed));
        assert_eq!(w.plan(), before.plan());
        assert_eq!(w.workspaces, before.workspaces);
        assert_eq!(w.app_workspaces, before.app_workspaces);
        assert!(reduce(&w, action(4, WindowAction::ReturnBorrowed)).is_err());
    }

    #[test]
    fn borrowed_layout_reflows_living_neighbors_and_drops_unsafe_guests() {
        let mut w = fixture();
        apply(&mut w, action(4, WindowAction::Borrow));
        let refused = reduce(&w, Event::PlacementRejected(WindowId(4))).unwrap().world;
        assert!(refused.borrowed.is_none());
        assert!(!refused.windows[&WindowId(4)].floating);
        assert_eq!(refused.workspaces, w.workspaces);
        let mut live = w.clone();
        apply(&mut live, Event::WindowRemoved(WindowId(2)));
        assert!(live.is_borrowed(WindowId(4)));
        apply(&mut live, action(4, WindowAction::ReturnBorrowed));
        assert!(!live.windows.contains_key(&WindowId(2)));
        assert_eq!(live.workspaces[3].tree.windows(), [WindowId(3), WindowId(4)]);
        let mut empty = w.clone();
        apply(&mut empty, Event::WindowRemoved(WindowId(1)));
        assert!(placement(&empty, 4).visible);
        apply(&mut empty, action(4, WindowAction::ReturnBorrowed));
        assert!(empty.focused.is_none());
        let config = Config::load("workspaces=[{name='1'},{name='2'},{name='3'}]").unwrap();
        for event in [
            Event::WindowRemoved(WindowId(4)),
            Event::WindowSuspended { id: WindowId(4), suspended: true },
            Event::MonitorsChanged(vec![monitor(2, 0)]),
            Event::ConfigChanged(Box::new(config)),
            go("2"),
            Event::Command(Command::Exit),
            Event::Command(Command::Restart),
        ] {
            let next = reduce(&w, event).unwrap();
            assert!(next.world.borrowed.is_none());
            next.world.check().unwrap();
            assert!(next.plan.launch.is_empty() && next.plan.close.is_empty());
        }
    }

    #[test]
    fn borrow_excludes_visible_tiles_and_special_windows() {
        let mut w = fixture();
        let id = WindowId(4);
        assert!(!w.can_borrow(WindowId(1)));
        apply(&mut w, Event::MonitorsChanged(vec![monitor(1, 0), monitor(2, 1920)]));
        let mut config = w.config.clone();
        config.workspaces[3].monitor = Some("monitor-2".into());
        config.workspaces[0].monitor = Some("monitor-1".into());
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        apply(&mut w, go("4"));
        apply(&mut w, go("1"));
        assert!(w.workspace_visible(WorkspaceId(3)));
        assert!(!w.can_borrow(id));
        let w = fixture();
        for edit in [WindowAction::Float, WindowAction::Pin, WindowAction::ScratchpadStash] {
            let next = reduce(&w, action(4, edit)).unwrap().world;
            assert!(!next.can_borrow(id));
        }
        for n in 0..4 {
            let mut next = w.clone();
            let window = next.windows.get_mut(&id).unwrap();
            match n {
                0 => window.app_dialog = true,
                1 => window.fullscreen = true,
                2 => window.suspended = true,
                _ => next.paused = true,
            }
            assert!(reduce(&next, action(4, WindowAction::Borrow)).is_err());
        }
        let mut game = w.clone();
        game.fullscreen_presenters.insert(MonitorId(1), WindowId(1));
        assert!(!game.can_borrow(id));
    }
}

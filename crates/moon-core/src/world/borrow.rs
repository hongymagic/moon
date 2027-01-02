//! A loan changes the displayed split, never membership or the saved layout.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Loan {
    pub id: WindowId,
    pub host: WorkspaceId,
    anchor: Option<WindowId>,
}

impl World {
    pub fn borrowed_window(&self) -> Option<WindowId> {
        self.loan.map(|loan| loan.id)
    }

    pub fn displayed_workspace(&self, window: &WindowState) -> WorkspaceId {
        self.loan
            .filter(|loan| loan.id == window.info.id)
            .map_or(window.workspace, |loan| loan.host)
    }

    pub fn displayed_monitor(&self, window: &WindowState) -> MonitorId {
        self.workspaces[self.displayed_workspace(window).index()].monitor
    }

    pub fn can_borrow(&self, id: WindowId) -> bool {
        self.loan.is_none() && self.loan_allowed(id, self.current_workspace())
    }

    fn loan_allowed(&self, id: WindowId, host: WorkspaceId) -> bool {
        let Some(window) = self.windows.get(&id) else { return false };
        let home = window.workspace;
        self.current_workspace() == host
            && !self.workspace_visible(home)
            && self.can_manage(id)
            && self.tab_for(id).is_none()
            && !window.floating
            && !self.presenting_on(self.workspaces[home.index()].monitor)
            && !self.presenting_on(self.active_monitor)
            && self.games.foreground.is_none()
            && !self.reservations.contains_key(&host)
            && !self.reservations.contains_key(&home)
            && !self.windows.values().any(|w| w.workspace == host && w.fullscreen && !w.suspended)
    }

    pub(super) fn borrow_here(&mut self, id: WindowId) -> Result<(), String> {
        if !self.can_borrow(id) {
            return Err(
                "Choose a tile on a hidden workspace. Return any borrowed window first.".into()
            );
        }
        let host = self.current_workspace();
        let anchor =
            self.focused.filter(|&id| self.can_drop(id) && self.windows[&id].workspace == host);
        self.loan = Some(Loan { id, host, anchor });
        self.set_focus(Some(id));
        Ok(())
    }

    pub(super) fn end_loan(&mut self) {
        if let Some(loan) = self.loan.take()
            && self.focused == Some(loan.id)
        {
            self.set_focus(self.fallback_focus(self.current_workspace()));
        }
    }

    pub(super) fn reconcile_loan(&mut self) {
        if let Some(loan) = self.loan
            && !self.loan_allowed(loan.id, loan.host)
        {
            self.end_loan();
        }
    }

    pub(super) fn project_loan(&self, workspace: WorkspaceId, tree: &mut Cow<'_, Tree>) {
        if let Some(loan) = self.loan
            && loan.host == workspace
        {
            tree.to_mut().insert(loan.id, loan.anchor);
        }
    }

    // The borrowed HWND is hidden at home after a restart. A checkpoint
    // must never ask Windows to put that hidden window in the foreground.
    pub(crate) fn durable_focus(&self) -> Option<WindowId> {
        if self.loan.is_some_and(|loan| self.focused == Some(loan.id)) {
            self.fallback_focus(self.current_workspace())
        } else {
            self.focused
        }
    }

    pub fn recovery_state(&self) -> Cow<'_, Self> {
        let mut state = Cow::Borrowed(self);
        if self.focused != self.durable_focus() {
            state.to_mut().focused = self.durable_focus();
        }
        state
    }

    pub(crate) fn home_rect(&self, id: WindowId) -> Option<Rect> {
        let window = self.windows.get(&id)?;
        let workspace = &self.workspaces[window.workspace.index()];
        self.planned_tiles(workspace, self.monitor(workspace.monitor)?).0.get(&id).copied()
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

    const ID: WindowId = WindowId(3);

    fn action(action: WindowAction) -> Event {
        Event::WindowAction { id: ID, action }
    }

    fn fixture() -> World {
        let mut w = World::new(Config::default(), vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::Workspace("4".into())));
        for n in 2..=4 {
            apply(&mut w, Event::WindowAdded(window(n)));
        }
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 }));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        w
    }

    #[test]
    fn grouped_windows_cannot_be_borrowed_or_grouped_during_a_loan() {
        let target = |id: u64| crate::protocol::WindowTarget {
            id: id.to_string(),
            process_id: id.to_string(),
            process_birth: "1".into(),
        };
        let mut grouped = fixture();
        apply(&mut grouped, action(WindowAction::GroupWith { target: target(4) }));
        for id in [WindowId(3), WindowId(4)] {
            assert!(!grouped.can_borrow(id));
            assert!(
                reduce(&grouped, Event::WindowAction { id, action: WindowAction::BorrowHere })
                    .is_err()
            );
        }
        let mut borrowed = fixture();
        apply(&mut borrowed, action(WindowAction::BorrowHere));
        assert!(
            reduce(
                &borrowed,
                Event::WindowAction {
                    id: WindowId(4),
                    action: WindowAction::GroupWith { target: target(3) },
                },
            )
            .is_err()
        );
        assert!(reduce(&borrowed, action(WindowAction::GroupWith { target: target(4) })).is_err());
        apply(&mut borrowed, action(WindowAction::ReturnBorrowed));
        assert_eq!(borrowed.borrowed_window(), None);
    }

    #[test]
    fn borrow_focus_and_return_preserve_both_trees_and_history() {
        let mut w = fixture();
        let original = w.clone();
        let home = w.home_rect(ID).unwrap();
        assert!(w.can_borrow(ID));
        apply(&mut w, action(WindowAction::BorrowHere));
        let host = w.current_workspace();
        let plan = w.plan();
        assert_eq!(plan.focus, Some(ID));
        assert_eq!(plan.placements.len(), 4);
        let visible: Vec<_> = plan.placements.iter().filter(|p| p.visible).collect();
        assert_eq!(visible.len(), 2);
        assert!(!visible[0].rect.intersects(&visible[1].rect));
        assert!(!w.can_drop(ID) && !w.can_pin(ID) && !w.can_stash(ID));
        assert!(!w.can_borrow(WindowId(4)));
        for refused in [ID, WindowId(1)] {
            let restored = reduce(&w, Event::PlacementRejected(refused)).unwrap().world;
            assert_eq!(restored.borrowed_window(), None);
            assert_eq!(restored.plan(), original.plan());
            let target = visible.iter().find(|p| p.id == refused).unwrap().rect;
            let actual = Size { width: target.width + 40, height: target.height };
            let restored =
                reduce(&w, Event::SizeRefused { id: refused, target, actual }).unwrap().world;
            assert!(restored.borrowed_window().is_none());
            assert_eq!(restored.plan(), original.plan());
            assert_eq!(restored.tile_minimum(refused), None);
        }
        assert!(reduce(&w, action(WindowAction::Float)).is_err());
        assert!(reduce(&w, Event::Command(Command::Move(Direction::Left))).is_err());
        apply(&mut w, Event::Command(Command::Focus(Direction::Left)));
        assert_eq!(w.focused, Some(WindowId(1)));
        apply(&mut w, Event::Command(Command::FocusNext));
        assert_eq!(w.focused, Some(ID));
        apply(&mut w, action(WindowAction::Focus));
        apply(&mut w, Event::WindowFocused(ID));
        assert_eq!(w.current_workspace(), host);
        assert_eq!(w.workspaces, original.workspaces);
        let undo = LayoutUndo::default();
        let desktop =
            catalog(&w, &BTreeMap::from([(ID, 3)]), "7:2".into(), false, undo.status(&w, false));
        let entry = &desktop.windows[0];
        assert_eq!(entry.workspace, "4");
        assert_eq!(entry.state.borrowed_on.as_deref(), Some("1"));
        assert_eq!(entry.state.home_rect, Some(home));
        assert_ne!(entry.rect, home);
        assert!(entry.state.focused && entry.state.visible);
        let recovered: World =
            serde_json::from_value(serde_json::to_value(w.recovery_state()).unwrap()).unwrap();
        recovered.check().unwrap();
        assert_eq!(recovered.plan(), original.plan());
        apply(&mut w, action(WindowAction::ReturnBorrowed));
        assert_eq!(w.plan(), original.plan());
        assert_eq!(w.app_workspaces, original.app_workspaces);
        assert_eq!(w.workspaces, original.workspaces);
        assert!(reduce(&w, action(WindowAction::ReturnBorrowed)).is_err());
    }

    #[test]
    fn a_loan_supplies_the_only_tile_on_an_empty_workspace() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::Command(Command::Workspace("4".into())));
        apply(&mut w, Event::WindowAdded(window(3)));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        let host = w.current_workspace();
        let original = w.plan();
        apply(&mut w, action(WindowAction::BorrowHere));
        let plan = w.plan();
        assert_eq!(plan.focus, Some(ID));
        assert_eq!(plan.placements.len(), 1);
        assert_eq!(plan.placements[0].id, ID);
        assert!(plan.placements[0].visible);
        assert_eq!(plan.placements[0].rect, w.tiling_area(host));
        assert!(w.workspaces[host.index()].tree.is_empty());
        apply(&mut w, action(WindowAction::ReturnBorrowed));
        assert_eq!(w.plan(), original);
    }

    #[test]
    fn borrowing_survives_closing_neighbors_and_ends_with_the_window() {
        let mut w = fixture();
        let mut control = w.clone();
        apply(&mut w, action(WindowAction::BorrowHere));
        for id in [WindowId(2), WindowId(1)] {
            for state in [&mut w, &mut control] {
                apply(state, Event::WindowRemoved(id));
            }
        }
        assert_eq!(w.borrowed_window(), Some(ID));
        assert_eq!(w.plan().placements.iter().filter(|p| p.visible).count(), 1);
        let loan = w.clone();
        apply(&mut w, action(WindowAction::ReturnBorrowed));
        assert_eq!(w.plan(), control.plan());
        assert_eq!(w.workspaces, control.workspaces);
        for reason in [
            Event::WindowRemoved(ID),
            Event::WindowSuspended { id: ID, suspended: true },
            Event::PlacementRejected(ID),
            Event::Command(Command::Workspace("4".into())),
            Event::Command(Command::Workspace("2".into())),
            Event::Command(Command::Pause),
        ] {
            let after = reduce(&loan, reason).unwrap().world;
            assert_eq!(after.borrowed_window(), None);
            assert!(after.windows.get(&ID).is_none_or(|w| !w.floating));
        }
    }

    #[test]
    fn borrowing_across_displays_ends_on_removal_of_either_display_or_workspace() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, -1920)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        let visible = WindowInfo { monitor: MonitorId(2), ..window(2) };
        apply(&mut w, Event::WindowAdded(visible));
        let home = w
            .workspaces
            .iter()
            .find(|ws| ws.monitor == MonitorId(2) && !w.workspace_visible(ws.id))
            .unwrap()
            .name
            .clone();
        apply(&mut w, Event::WindowAdded(window(3)));
        apply(
            &mut w,
            action(WindowAction::MoveToWorkspace { workspace: home.clone(), follow: false }),
        );
        apply(&mut w, Event::WindowFocused(WindowId(1)));
        assert!(!w.can_borrow(WindowId(2)));
        apply(&mut w, action(WindowAction::BorrowHere));
        assert_eq!(w.displayed_monitor(&w.windows[&ID]), MonitorId(1));
        assert!(w.plan().placements.iter().any(|p| p.id == ID && p.visible && p.rect.x >= 0));
        assert!(w.home_rect(ID).unwrap().x < 0);
        w.config.borders.enabled = true;
        let scene = crate::scene::derive(&w, &BTreeMap::new(), None);
        assert!(
            scene.borders.iter().any(|b| b.window == ID && b.focused && b.monitor == MonitorId(1))
        );
        for remaining in &w.monitors {
            let after = reduce(&w, Event::MonitorsChanged(vec![remaining.clone()])).unwrap().world;
            assert_eq!(after.borrowed_window(), None);
        }
        for removed in [home, "1".into()] {
            let mut config = w.config.clone();
            config.rules.clear();
            config.workspaces.retain(|ws| ws.name != removed);
            let after = reduce(&w, Event::ConfigChanged(Box::new(config))).unwrap().world;
            assert_eq!(after.borrowed_window(), None);
        }
    }

    #[test]
    fn borrowing_rechecks_policy_for_both_ends() {
        let w = fixture();
        for event in [
            action(WindowAction::Pin),
            action(WindowAction::Float),
            action(WindowAction::ScratchpadStash),
            Event::DialogRecognized(ID, None),
            Event::WindowSuspended { id: ID, suspended: true },
            Event::Command(Command::ToggleFullscreen),
            Event::NativeFullscreen {
                foreground: Some((ID, MonitorId(1))),
                presenters: Default::default(),
                games: Default::default(),
            },
            Event::Command(Command::Pause),
        ] {
            let changed = reduce(&w, event).unwrap().world;
            assert!(!changed.can_borrow(ID));
            assert!(reduce(&changed, action(WindowAction::BorrowHere)).is_err());
        }
        let mut games = crate::gaming::Games::default();
        games.sessions.insert(
            ID,
            crate::gaming::Game {
                process: "game".into(),
                process_id: 3,
                process_birth: 5,
                monitor: MonitorId(1),
                presenting: false,
                source: crate::gaming::GameSource::Rule,
                windows_attribution: None,
            },
        );
        let changed = reduce(&w, Event::GamesChanged(games)).unwrap().world;
        assert!(!changed.can_borrow(ID));
        assert!(
            reduce(&w, Event::WindowAction { id: WindowId(1), action: WindowAction::BorrowHere })
                .is_err()
        );
    }
}

//! Explicit app preferences. No native window identity, titles, launch
//! arguments or workspace assignment belong in this store.
use super::*;
use crate::{
    config::{executable_stem, launch_process, validate_launch_path},
    tree::MIN_SHARE,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RememberedPlacement {
    Tile { neighbor: String, side: Direction, share: f64 },
    Float { size: Size },
}

fn valid_stem(app: &str) -> bool {
    let path = format!(r"C:\{app}.exe");
    !app.contains(['\\', '/'])
        && !app.contains(".exe ")
        && app.trim() == app
        && validate_launch_path(&path).is_ok()
        && launch_process(&path) == app
}

impl RememberedPlacement {
    pub fn valid(&self, app: &str) -> bool {
        valid_stem(app)
            && match self {
                Self::Tile { neighbor, share, .. } => {
                    neighbor != app
                        && valid_stem(neighbor)
                        && share.is_finite()
                        && (MIN_SHARE..=1.0 - MIN_SHARE).contains(share)
                }
                Self::Float { size } => {
                    (1..=65535).contains(&size.width) && (1..=65535).contains(&size.height)
                }
            }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Recall {
    Tile(WindowId, Direction, f64),
    Float(Size),
}

fn key(process: &str) -> String {
    executable_stem(process).to_lowercase()
}

impl World {
    pub fn placement_key(&self, id: WindowId) -> Option<String> {
        let app = key(&self.windows.get(&id)?.info.process);
        valid_stem(&app).then_some(app)
    }
    fn unique_app(&self, app: &str) -> Option<WindowId> {
        let mut matches = self.windows.values().filter(|w| key(&w.info.process) == app);
        let id = matches.next()?.info.id;
        matches.next().is_none().then_some(id)
    }

    pub(crate) fn placement_candidate(&self, id: WindowId) -> Option<RememberedPlacement> {
        let w = self.windows.get(&id)?;
        if self.loan.is_some_and(|loan| {
            w.workspace == loan.host
                || self.windows.get(&loan.id).is_some_and(|guest| w.workspace == guest.workspace)
        }) || self.tab_group(id).is_some()
            || !self.can_manage(id)
            || w.pinned
            || w.scratchpad.is_some()
            || self.reservations.contains_key(&w.workspace)
            || !self.window_commands(&w.info).ok()?.is_empty()
        {
            return None;
        }
        let app = self.placement_key(id)?;
        if self.unique_app(&app) != Some(id) {
            return None;
        }
        let choice = if w.floating {
            let monitor = self.workspaces[w.workspace.index()].monitor;
            let rect = w.floating_rect.clamped_within(&self.monitor(monitor)?.work_area);
            RememberedPlacement::Float { size: Size { width: rect.width, height: rect.height } }
        } else {
            let (other, side, mut share) =
                self.workspaces[w.workspace.index()].tree.placement_pair(id)?;
            let neighbor = self.placement_key(other)?;
            if self.tab_group(other).is_some()
                || !self.can_drop(other)
                || self.unique_app(&neighbor) != Some(other)
            {
                return None;
            }
            if !self.minimums.is_empty() {
                let workspace = &self.workspaces[w.workspace.index()];
                let monitor = self.monitor(workspace.monitor)?;
                let (actual, _) = self.planned_tiles(workspace, monitor);
                let mut unconstrained = self.clone();
                unconstrained.minimums.clear();
                let (original, _) = unconstrained.planned_tiles(workspace, monitor);
                let (rect, sibling) = (*actual.get(&id)?, *actual.get(&other)?);
                if original.get(&id) != Some(&rect) || original.get(&other) != Some(&sibling) {
                    let (length, other_length) = match side {
                        Direction::Left | Direction::Right => (rect.width, sibling.width),
                        Direction::Up | Direction::Down => (rect.height, sibling.height),
                    };
                    let total = i64::from(length) + i64::from(other_length);
                    if length <= 0 || other_length <= 0 || total <= 0 {
                        return None;
                    }
                    share = f64::from(length) / total as f64;
                }
            }
            RememberedPlacement::Tile { neighbor, side, share }
        };
        choice.valid(&app).then_some(choice)
    }

    pub(super) fn edit_placement(&mut self, id: WindowId, remember: bool) -> Result<(), String> {
        let app = self.placement_key(id).ok_or("This app has no usable process name")?;
        if remember {
            let placement = self.placement_candidate(id).ok_or("Choose a single floating app or a tile beside a unique neighbour, without an overriding rule")?;
            Arc::make_mut(&mut self.app_placements).insert(app, placement);
        } else if Arc::make_mut(&mut self.app_placements).remove(&app).is_none() {
            return Err("This app has no remembered placement".into());
        }
        Ok(())
    }

    pub(super) fn recall_placement(
        &self,
        info: &WindowInfo,
        workspace: WorkspaceId,
    ) -> Option<Recall> {
        let app = key(&info.process);
        let placement = self.app_placements.get(&app)?;
        if !placement.valid(&app)
            || self.paused
            || self.game_protected(info.id)
            || self.presenting_on(self.workspaces[workspace.index()].monitor)
            || self.reservations.contains_key(&workspace)
            || self.windows.values().any(|w| key(&w.info.process) == app)
        {
            return None;
        }
        match placement {
            RememberedPlacement::Float { size } => Some(Recall::Float(*size)),
            RememberedPlacement::Tile { neighbor, side, share } => {
                let sibling = self.unique_app(neighbor)?;
                (self.windows[&sibling].workspace == workspace
                    && self.tab_group(sibling).is_none()
                    && self.can_drop(sibling))
                .then_some(Recall::Tile(sibling, *side, *share))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction,
        world::tests::{apply, monitor, window},
    };

    fn fresh() -> World {
        World::new(Config::default(), vec![monitor(1, 0)]).unwrap()
    }
    fn add(w: &mut World, id: u64, process: &str) {
        let mut info = window(id);
        info.process = process.to_string();
        info.title = format!(r"Private C:\Documents\draft-{}.md --confidential", id);
        apply(w, Event::WindowAdded(info));
    }
    fn edit(n: u64, action: WindowAction) -> Event {
        Event::WindowAction { id: WindowId(n), action }
    }
    fn saved_pair() -> World {
        let mut w = fresh();
        apply(&mut w, Event::Command(Command::Workspace("3".into())));
        add(&mut w, 1, "Editor");
        add(&mut w, 2, "Terminal.EXE");
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: -0.125 }));
        let plan = w.plan();
        apply(&mut w, edit(2, WindowAction::RememberPlacement));
        assert_eq!(w.plan(), plan);
        assert_eq!(
            w.app_placements["terminal"],
            RememberedPlacement::Tile {
                neighbor: "editor".into(),
                side: Direction::Right,
                share: 0.375
            }
        );
        let encoded = serde_json::to_string(w.app_placements.as_ref()).unwrap();
        assert!(
            !encoded.contains("Private")
                && !encoded.contains("draft")
                && !encoded.contains("confidential")
        );
        w
    }
    fn rect(w: &World, n: u64) -> Rect {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(n)).unwrap().rect
    }
    fn restart(w: &World) -> World {
        let mut next = fresh();
        next.app_workspaces = w.app_workspaces.clone();
        next.app_placements = Arc::new(
            serde_json::from_slice(&serde_json::to_vec(w.app_placements.as_ref()).unwrap())
                .unwrap(),
        );
        next
    }
    #[test]
    fn independent_relaunch_after_restart_restores_side_and_size_then_forgets_only_the_split() {
        let mut w = saved_pair();
        let expected = rect(&w, 2);
        apply(&mut w, Event::WindowRemoved(WindowId(2)));
        let mut w = restart(&w);
        add(&mut w, 10, "editor.exe");
        add(&mut w, 20, "terminal");
        assert_eq!(w.windows[&WindowId(20)].placement.mode_source, ModeSource::SavedPlacement);
        assert_eq!(rect(&w, 20), expected);
        assert_eq!(w.current_workspace(), WorkspaceId(0));
        assert!(rect(&w, 20).x > rect(&w, 10).x);
        let catalog = crate::desktop::catalog(
            &w,
            &[(WindowId(10), 1), (WindowId(20), 2)].into(),
            "test".into(),
            false,
            crate::desktop::LayoutUndo::default().status(&w, false),
        );
        assert!(catalog.windows[1].state.can_remember_placement);
        assert_eq!(
            catalog.windows[1].state.remembered_placement,
            Some(w.app_placements["terminal"].clone())
        );
        apply(&mut w, edit(20, WindowAction::ForgetPlacement));
        assert!(w.app_placements.is_empty());
        assert_eq!(w.app_workspaces["terminal"], "3");
        apply(&mut w, Event::WindowRemoved(WindowId(20)));
        add(&mut w, 21, "Terminal");
        assert_eq!(w.windows[&WindowId(21)].workspace, WorkspaceId(2));
        assert_eq!(w.windows[&WindowId(21)].placement.mode_source, ModeSource::Tiled);
        assert!(rect(&w, 21).width.abs_diff(rect(&w, 10).width) <= 1);
    }
    #[test]
    fn floating_placement_remembers_only_size_and_clamps_to_new_work_area() {
        let mut w = fresh();
        add(&mut w, 1, "terminal");
        apply(&mut w, edit(1, WindowAction::Float));
        let mut info = w.windows[&WindowId(1)].info.clone();
        info.rect = Rect::new(124, 110, 830, 530);
        apply(&mut w, Event::WindowChanged(info));
        apply(&mut w, edit(1, WindowAction::RememberPlacement));
        let mut w = restart(&w);
        add(&mut w, 3, "terminal.exe");
        assert_eq!(rect(&w, 3), w.monitors[0].work_area.centered(Size { width: 830, height: 530 }));
        assert!(w.windows[&WindowId(3)].floating);
        apply(&mut w, Event::WindowRemoved(WindowId(3)));
        let mut display = monitor(1, 0);
        display.work_area = Rect::new(0, 0, 640, 480);
        apply(&mut w, Event::MonitorsChanged(vec![display]));
        add(&mut w, 4, "Terminal");
        assert_eq!(rect(&w, 4), Rect::new(0, 0, 640, 480));
    }
    #[test]
    fn a_temporary_loan_cannot_be_remembered_as_a_permanent_placement() {
        let mut w = saved_pair();
        apply(&mut w, Event::Command(Command::Workspace("5".into())));
        add(&mut w, 5, "Music");
        add(&mut w, 6, "Player");
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        add(&mut w, 3, "Browser");
        add(&mut w, 4, "Mail");
        apply(&mut w, edit(2, WindowAction::BorrowHere));
        for id in [1, 2, 3, 4] {
            assert!(w.placement_candidate(WindowId(id)).is_none());
            assert!(reduce(&w, edit(id, WindowAction::RememberPlacement)).is_err());
        }
        assert!(w.placement_candidate(WindowId(5)).is_some());
        apply(&mut w, edit(2, WindowAction::ForgetPlacement));
        apply(&mut w, edit(2, WindowAction::ReturnBorrowed));
        assert!(w.placement_candidate(WindowId(2)).is_some());
        assert!(!w.app_placements.contains_key("terminal"));
    }
    #[test]
    fn remembers_the_displayed_share_when_a_minimum_adjusts_the_split() {
        let mut w = fresh();
        add(&mut w, 1, "Editor");
        add(&mut w, 2, "Terminal");
        let target = rect(&w, 1);
        apply(
            &mut w,
            Event::SizeRefused {
                id: WindowId(1),
                target,
                actual: Size { width: target.width + 100, height: target.height },
            },
        );
        let editor = rect(&w, 1);
        let terminal = rect(&w, 2);
        assert!(editor.width > target.width);
        apply(&mut w, edit(2, WindowAction::RememberPlacement));
        let RememberedPlacement::Tile { share, .. } = w.app_placements["terminal"] else {
            panic!("expected a tiled placement")
        };
        assert!(
            (share - f64::from(terminal.width) / f64::from(editor.width + terminal.width)).abs()
                < 1e-10
        );
    }
    #[test]
    fn grouped_tiles_are_not_remembered_or_selected_as_recall_neighbors() {
        let mut w = saved_pair();
        add(&mut w, 3, "Browser");
        apply(&mut w, Event::GroupTabs { source: WindowId(1), target: WindowId(3) });
        for id in [1, 2, 3] {
            assert!(w.placement_candidate(WindowId(id)).is_none());
            assert!(reduce(&w, edit(id, WindowAction::RememberPlacement)).is_err());
        }
        apply(&mut w, Event::WindowRemoved(WindowId(2)));
        let mut normal = w.clone();
        normal.app_placements = Arc::default();
        for next in [&mut w, &mut normal] {
            add(next, 20, "Terminal");
        }
        assert_eq!(w.plan(), normal.plan());
        assert_eq!(w.windows[&WindowId(20)].placement.mode_source, ModeSource::Tiled);
        assert!(reduce(&w, edit(1, WindowAction::ForgetPlacement)).is_err());
        apply(&mut w, edit(1, WindowAction::Focus));
        apply(&mut w, edit(1, WindowAction::Ungroup));
        assert!(w.placement_candidate(WindowId(1)).is_some());
    }
    #[test]
    fn missing_ambiguous_and_unavailable_apps_never_select_an_arbitrary_window() {
        let original = saved_pair();
        for condition in
            ["missing", "two neighbors", "two terminals", "minimized", "floating", "elsewhere"]
        {
            let mut w = restart(&original);
            if condition != "missing" {
                add(&mut w, 10, "Editor");
            }
            match condition {
                "two neighbors" => add(&mut w, 11, "editor.EXE"),
                "two terminals" => add(&mut w, 11, "TERMINAL"),
                "minimized" => {
                    apply(&mut w, Event::WindowSuspended { id: WindowId(10), suspended: true })
                }
                "floating" => apply(&mut w, edit(10, WindowAction::Float)),
                "elsewhere" => apply(
                    &mut w,
                    edit(
                        10,
                        WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
                    ),
                ),
                _ => {}
            }
            let mut normal = w.clone();
            normal.app_placements = Arc::default();
            for next in [&mut w, &mut normal] {
                add(next, 20, "terminal");
            }
            assert_eq!(w.plan(), normal.plan(), "{condition}");
            assert_eq!(w.windows[&WindowId(20)].placement.mode_source, ModeSource::Tiled);
            assert!(reduce(&w, edit(20, WindowAction::RememberPlacement)).is_err(), "{condition}");
        }
    }
    #[test]
    fn explicit_rules_and_launch_slots_win_over_stored_preferences() {
        let mut w = restart(&saved_pair());
        let config=Config::load("[[rules]]\ncommands=['set-floating','move-to-workspace 4']\nmatches=[{process={equals='Terminal'}}]").unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        add(&mut w, 1, "Editor");
        add(&mut w, 2, "Terminal");
        let tile = &w.windows[&WindowId(2)];
        assert_eq!(tile.workspace, WorkspaceId(3));
        assert!(tile.floating);
        assert_eq!(tile.placement.mode_source, ModeSource::Rule);
        assert!(w.placement_candidate(WindowId(2)).is_none());
        let mut w = fresh();
        let config = Config {
            workspace_launch: vec![crate::config::WorkspaceLaunch {
                workspace: "2".into(),
                apps: vec![r"C:\apps\terminal.exe".into()],
            }],
            ..Default::default()
        };
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        Arc::make_mut(&mut w.app_placements).insert(
            "terminal".into(),
            RememberedPlacement::Float { size: Size { width: 600, height: 400 } },
        );
        apply(&mut w, Event::LaunchWorkspace("2".into()));
        add(&mut w, 3, "terminal");
        let tile = &w.windows[&WindowId(3)];
        assert!(!tile.floating);
        assert_eq!(tile.placement.workspace_source, WorkspaceSource::WorkspaceLaunch);
    }

    #[test]
    fn remembered_placement_rejects_paths_duplicate_apps_and_invalid_geometry() {
        let tile = |share| RememberedPlacement::Tile {
            neighbor: "editor".into(),
            side: Direction::Right,
            share,
        };
        assert!(tile(0.5).valid("terminal"));
        for app in ["editor", "terminal/child", r"C:\app", "app.exe --secret", "SECRET", ""] {
            assert!(!tile(0.5).valid(app));
        }
        for ratio in [f64::NAN, 1., -1., 0.01] {
            assert!(!tile(ratio).valid("terminal"));
        }
        assert!(
            RememberedPlacement::Float { size: Size { width: 800, height: 600 } }.valid("terminal")
        );
        assert!(
            !RememberedPlacement::Float { size: Size { width: 0, height: 600 } }.valid("terminal")
        );
    }
}

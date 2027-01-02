//! Explicit app preferences live separately from workspace history. They do
//! not route windows or retain document titles, command lines or native IDs.
use super::*;
use crate::config::{executable_stem, validate_launch_path};
use crate::tree::MIN_SHARE;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SavedPlacement {
    Tile { neighbor: String, side: Direction, share: f64 },
    Float { width: i32, height: i32 },
}

#[derive(Clone, Copy)]
pub(super) enum Reopen {
    Tile(WindowId, Direction, f64),
    Float(Size),
}

fn valid_app(app: &str) -> bool {
    !app.contains('\\')
        && app == app.to_lowercase()
        && validate_launch_path(&format!(r"C:\{app}.exe")).is_ok()
}

fn key(info: &WindowInfo) -> String {
    executable_stem(&info.process).to_lowercase()
}

impl SavedPlacement {
    pub fn valid_for(&self, app: &str) -> bool {
        valid_app(app)
            && match self {
                Self::Tile { neighbor, share, .. } => {
                    neighbor != app
                        && valid_app(neighbor)
                        && (MIN_SHARE..=1.0 - MIN_SHARE).contains(share)
                }
                Self::Float { width, height } => *width > 0 && *height > 0,
            }
    }
}

impl World {
    fn matching_app<'a>(&'a self, app: &'a str) -> impl Iterator<Item = WindowId> + 'a {
        self.windows
            .iter()
            .filter_map(move |(&id, w)| (!w.app_dialog && key(&w.info) == app).then_some(id))
    }

    /// A route alone still permits a remembered size or relative split on
    /// that workspace. Any other rule command owns the admission geometry.
    pub(super) fn preference_workspace(
        &self,
        fallback: WorkspaceId,
        rules: &[RuleCommand],
    ) -> Option<WorkspaceId> {
        match rules {
            [] => Some(fallback),
            [RuleCommand { command: Command::MoveToWorkspace { workspace, .. }, .. }] => {
                self.workspace_named(workspace).ok()
            }
            _ => None,
        }
    }

    /// Startup enumeration is a batch. Don't let enumeration order make a
    /// duplicate app look unique just because the second HWND is still pending.
    pub fn batch_placements(
        &self,
        incoming: impl IntoIterator<Item = String>,
    ) -> Arc<BTreeMap<String, SavedPlacement>> {
        let mut result = self.saved_placements.clone();
        if result.is_empty() {
            return result;
        }
        let mut seen = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for app in self
            .windows
            .values()
            .filter(|w| !w.app_dialog)
            .map(|w| key(&w.info))
            .chain(incoming.into_iter().map(|name| executable_stem(&name).to_lowercase()))
        {
            if !seen.insert(app.clone()) {
                duplicates.insert(app);
            }
        }
        if !duplicates.is_empty() {
            Arc::make_mut(&mut result).retain(|app, placement| {
                !duplicates.contains(app)
                    && match placement {
                        SavedPlacement::Tile { neighbor, .. } => !duplicates.contains(neighbor),
                        SavedPlacement::Float { .. } => true,
                    }
            });
        }
        result
    }

    fn available_for_recall(&self, workspace: WorkspaceId) -> bool {
        !self.paused
            && self.games.foreground.is_none()
            && !self.presenting_on(self.workspaces[workspace.index()].monitor)
            && !self.reservations.contains_key(&workspace)
    }

    pub(super) fn reopen_placement(
        &self,
        info: &WindowInfo,
        workspace: WorkspaceId,
    ) -> Option<Reopen> {
        if self.saved_placements.is_empty()
            || !self.available_for_recall(workspace)
            || self.games.sessions.contains_key(&info.id)
            || self.is_native_presenter(info.id)
        {
            return None;
        }
        let app = key(info);
        let pref = self.saved_placements.get(&app)?;
        if !pref.valid_for(&app) || self.matching_app(&app).next().is_some() {
            return None;
        }
        match pref {
            SavedPlacement::Float { width, height } => {
                Some(Reopen::Float(Size { width: *width, height: *height }))
            }
            SavedPlacement::Tile { neighbor, side, share } => {
                let mut candidates = self.matching_app(neighbor);
                let target = candidates.next()?;
                (candidates.next().is_none()
                    && self.windows[&target].workspace == workspace
                    && self.can_drop(target)
                    && self.tab_group(target).is_none())
                .then_some(Reopen::Tile(target, *side, *share))
            }
        }
    }

    pub fn saved_placement(&self, id: WindowId) -> Option<&SavedPlacement> {
        let window = self.windows.get(&id)?;
        if window.app_dialog || self.saved_placements.is_empty() {
            return None;
        }
        self.saved_placements.get(&key(&window.info))
    }

    pub fn placement_candidate(&self, id: WindowId) -> Option<SavedPlacement> {
        let w = self.windows.get(&id)?;
        if !self.can_manage(id)
            || self.borrowed_window() == Some(id)
            || self.tab_group(id).is_some()
            || w.pinned
            || w.scratchpad.is_some()
            || !self.available_for_recall(w.workspace)
            || self.preference_workspace(w.workspace, &self.window_commands(&w.info).ok()?)
                != Some(w.workspace)
        {
            return None;
        }
        let app = key(&w.info);
        if self.matching_app(&app).nth(1).is_some() {
            return None;
        }
        let pref = if w.floating {
            let work_area = self.monitor(self.workspaces[w.workspace.index()].monitor)?.work_area;
            let rect = w.floating_rect.clamped_within(&work_area);
            SavedPlacement::Float { width: rect.width, height: rect.height }
        } else {
            let (other, side, share) =
                self.workspaces[w.workspace.index()].tree.relative_slot(id)?;
            let neighbor = key(&self.windows[&other].info);
            if !self.can_drop(other)
                || self.tab_group(other).is_some()
                || self.matching_app(&neighbor).nth(1).is_some()
            {
                return None;
            }
            SavedPlacement::Tile { neighbor, side, share }
        };
        pref.valid_for(&app).then_some(pref)
    }

    pub(super) fn remember_placement(&mut self, id: WindowId) -> Result<(), String> {
        let pref = self.placement_candidate(id).ok_or(
            "Choose one window without a layout rule. A tile needs one unambiguous neighboring app."
        )?;
        let app = key(&self.windows[&id].info);
        Arc::make_mut(&mut self.saved_placements).insert(app, pref);
        Ok(())
    }

    pub(super) fn forget_placement(&mut self, id: WindowId) -> Result<(), String> {
        if self.saved_placement(id).is_none() {
            return Err("This app has no remembered placement. Refresh Overview.".into());
        }
        let app = key(&self.windows[&id].info);
        Arc::make_mut(&mut self.saved_placements).remove(&app);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction::{self, ForgetPlacement, RememberPlacement},
        world::tests::{apply, monitor, window},
    };

    fn fixture() -> World {
        World::new(Config::default(), vec![monitor(1, 0)]).unwrap()
    }
    fn app(id: u64, name: &str) -> Event {
        Event::WindowAdded(WindowInfo {
            process: name.into(),
            title: r"C:\Private\diary.md — confidential".into(),
            ..window(id)
        })
    }
    fn action(id: u64, action: WindowAction) -> Event {
        Event::WindowAction { id: WindowId(id), action }
    }
    fn frame(w: &World, id: u64) -> Rect {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap().rect
    }
    fn pair() -> World {
        let mut w = fixture();
        apply(&mut w, app(1, "Editor.exe"));
        apply(&mut w, app(2, "Terminal"));
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: -0.15 }));
        apply(&mut w, action(2, RememberPlacement));
        w
    }
    #[test]
    fn a_new_session_restores_only_the_app_side_and_share() {
        let mut w = pair();
        let frames = [frame(&w, 1), frame(&w, 2)];
        assert!(frames[1].x > frames[0].x && frames[1].width < frames[0].width);
        apply(&mut w, Event::WindowRemoved(WindowId(2)));
        let stored = serde_json::to_value(&*w.saved_placements).unwrap();
        assert_eq!(
            stored,
            serde_json::json!({"terminal":{"type":"tile","neighbor":"editor","side":"right","share":0.35}})
        );
        assert!(serde_json::to_value(&w).unwrap().get("saved_placements").is_none());
        let mut reopened = fixture();
        reopened.saved_placements = Arc::new(serde_json::from_value(stored).unwrap());
        reopened.app_workspaces = w.app_workspaces;
        apply(&mut reopened, app(91, "EDITOR"));
        apply(&mut reopened, app(92, "terminal.EXE"));
        assert_eq!([frame(&reopened, 91), frame(&reopened, 92)], frames);
        assert_eq!(reopened.windows[&WindowId(92)].placement.mode_source, ModeSource::Remembered);
    }
    #[test]
    fn restore_preserves_sibling_ratios_and_nested_axes() {
        for zone in [DropZone::Top, DropZone::Bottom, DropZone::Left, DropZone::Right] {
            let mut w = fixture();
            for (id, name) in [(1, "mail"), (2, "editor"), (3, "terminal")] {
                apply(&mut w, app(id, name));
            }
            apply(&mut w, Event::TileDrop { id: WindowId(3), target: WindowId(2), zone });
            apply(
                &mut w,
                Event::Command(Command::Resize { axis: zone.edge().unwrap().axis(), delta: 0.07 }),
            );
            apply(&mut w, action(3, RememberPlacement));
            let expected = [frame(&w, 1), frame(&w, 2), frame(&w, 3)];
            apply(&mut w, Event::WindowRemoved(WindowId(3)));
            apply(&mut w, Event::WindowFocused(WindowId(1)));
            apply(&mut w, app(4, "terminal"));
            assert_eq!([frame(&w, 1), frame(&w, 2), frame(&w, 4)], expected, "{zone:?}");
        }
    }
    #[test]
    fn missing_duplicate_or_suspended_neighbors_fall_back_to_ordinary_placement() {
        for event in [
            app(3, "editor"),
            app(3, "terminal"),
            Event::WindowRemoved(WindowId(1)),
            Event::WindowSuspended { id: WindowId(1), suspended: true },
        ] {
            let mut w = pair();
            apply(&mut w, Event::WindowRemoved(WindowId(2)));
            // Simulate an existing instance admitted without preferences.
            let saved = std::mem::take(&mut w.saved_placements);
            apply(&mut w, event);
            let mut ordinary = w.clone();
            w.saved_placements = saved;
            apply(&mut w, app(5, "terminal"));
            apply(&mut ordinary, app(5, "terminal"));
            assert_eq!(w.plan(), ordinary.plan());
            assert_eq!(w.windows[&WindowId(5)].placement.mode_source, ModeSource::Tiled);
            assert!(reduce(&w, action(5, RememberPlacement)).is_err());
            apply(&mut w, action(5, ForgetPlacement));
            assert!(w.saved_placements.is_empty());
        }
    }
    #[test]
    fn floating_preference_survives_reload_and_forget_keeps_workspace_history() {
        let mut w = fixture();
        apply(&mut w, Event::Command(Command::Workspace("3".into())));
        apply(&mut w, app(10, "Terminal"));
        apply(&mut w, action(10, WindowAction::Float));
        let size = Rect::new(200, 150, 715, 432);
        w.windows.get_mut(&WindowId(10)).unwrap().floating_rect = size;
        apply(&mut w, action(10, RememberPlacement));
        apply(&mut w, Event::WindowRemoved(WindowId(10)));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        apply(&mut w, Event::ConfigChanged(Box::default()));
        apply(&mut w, app(15, "terminal"));
        assert_eq!(w.windows[&WindowId(15)].workspace, WorkspaceId(2));
        let actual = frame(&w, 15);
        assert_eq!((actual.width, actual.height), (size.width, size.height));
        let before = w.plan();
        apply(&mut w, action(15, ForgetPlacement));
        assert_eq!(w.plan(), before);
        apply(&mut w, Event::WindowRemoved(WindowId(15)));
        apply(&mut w, app(16, "terminal"));
        assert_eq!(w.windows[&WindowId(16)].workspace, WorkspaceId(2));
        assert!(!w.windows[&WindowId(16)].floating);
    }
    #[test]
    fn a_rule_or_launch_reservation_takes_priority_over_a_floating_preference() {
        let rule = Config::load(
            "[[rules]]\ncommands=['move-to-workspace 3','set-tiling']\nmatches=[{process={equals='terminal'}}]",
        )
        .unwrap();
        let launch = Config {
            workspace_launch: vec![crate::config::WorkspaceLaunch {
                workspace: "3".into(),
                apps: vec![r"C:\Apps\terminal.exe".into()],
            }],
            ..Config::default()
        };
        for config in [rule, launch] {
            let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
            Arc::make_mut(&mut w.saved_placements)
                .insert("terminal".into(), SavedPlacement::Float { width: 640, height: 300 });
            if !w.config.workspace_launch.is_empty() {
                apply(&mut w, Event::LaunchWorkspace("3".into()));
            }
            apply(&mut w, app(1, "terminal"));
            let window = &w.windows[&WindowId(1)];
            assert_eq!(window.workspace, WorkspaceId(2));
            assert!(!window.floating);
            let expected = if w.config.workspace_launch.is_empty() {
                ModeSource::Rule
            } else {
                ModeSource::Tiled
            };
            assert_eq!(window.placement.mode_source, expected);
        }
    }

    #[test]
    fn discovery_excludes_a_duplicate_source_or_neighbor_regardless_of_order() {
        let mut w = pair();
        apply(&mut w, Event::WindowRemoved(WindowId(2)));
        Arc::make_mut(&mut w.saved_placements)
            .insert("chat".into(), SavedPlacement::Float { width: 600, height: 300 });
        for discovery in
            [["terminal", "EDITOR.exe"], ["terminal", "Terminal"], ["editor", "terminal"]]
        {
            let available = w.batch_placements(discovery.map(str::to_owned));
            assert!(!available.contains_key("terminal") && available.contains_key("chat"));
        }
        let allowed = w.batch_placements(["chat".into(), "CHAT".into()]);
        assert!(!allowed.contains_key("chat") && allowed.contains_key("terminal"));
        assert_eq!(w.saved_placements.len(), 2);
    }

    #[test]
    fn a_workspace_only_rule_chooses_where_to_apply_the_split() {
        let config = Config::load(
            r#"
            [[rules]]
            commands = ['move-to-workspace 3']
            matches = [{ process = { equals = 'terminal' } }, { process = { equals = 'editor' } }]
            "#,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        apply(&mut w, app(1, "editor"));
        apply(&mut w, app(2, "terminal"));
        apply(&mut w, action(2, RememberPlacement));
        apply(&mut w, Event::WindowRemoved(WindowId(2)));
        apply(&mut w, app(3, "terminal"));
        let item = &w.windows[&WindowId(3)];
        assert_eq!(item.workspace, WorkspaceId(2));
        assert_eq!(item.placement.workspace_source, WorkspaceSource::Rule);
        assert_eq!(item.placement.mode_source, ModeSource::Remembered);
        assert!(frame(&w, 3).x > frame(&w, 1).x);
        assert_eq!(w.current_workspace(), WorkspaceId(0));
    }

    #[test]
    fn reject_invalid_sizes_paths_and_unmanaged_candidates() {
        let float = SavedPlacement::Float { width: 640, height: 400 };
        for app in ["", r"C:\Private\terminal", "folder/term", "bad\nname", "TERM"] {
            assert!(!float.valid_for(app));
        }
        for share in [0., 1., f64::NAN, f64::INFINITY] {
            assert!(
                !SavedPlacement::Tile { neighbor: "editor".into(), side: Direction::Right, share }
                    .valid_for("terminal")
            );
        }
        let w = pair();
        for command in [Command::Pin, Command::ToggleFullscreen, Command::ScratchpadStash] {
            let changed = reduce(&w, Event::Command(command)).unwrap().world;
            assert!(changed.placement_candidate(WindowId(2)).is_none());
            assert!(reduce(&changed, action(2, RememberPlacement)).is_err());
        }
    }
}

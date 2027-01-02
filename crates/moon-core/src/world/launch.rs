//! A saved tree names configured applications by their one-based position.
//! Pending slots exist only while computing geometry and never enter the
//! window index, navigation tree, native plan or recovery journal.

use super::{Command, Rect, TabGroup, WindowId, WindowInfo, WorkspaceChange, WorkspaceId, World};
use crate::{
    config::{launch_process, validate_launch_path},
    tree::{Tree, TreeSnapshot},
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLayout {
    pub apps: Vec<String>,
    pub tree: TreeSnapshot,
    // Just like tree leaves, these IDs are one-based app slots, never HWNDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TabGroup>,
}

impl SavedLayout {
    pub(crate) fn heap_bytes(&self) -> usize {
        fn children(node: &TreeSnapshot) -> usize {
            match node {
                TreeSnapshot::Split { children: items, .. } => {
                    items.capacity() * size_of::<TreeSnapshot>()
                        + items.iter().map(children).sum::<usize>()
                }
                TreeSnapshot::Window { .. } => 0,
            }
        }
        self.apps.capacity() * size_of::<String>()
            + self.apps.iter().map(String::capacity).sum::<usize>()
            + children(&self.tree)
            + self.tabs.capacity() * size_of::<TabGroup>()
            + self.tabs.iter().map(TabGroup::heap_bytes).sum::<usize>()
    }
    pub fn valid(&self) -> bool {
        if !(1..=12).contains(&self.apps.len())
            || self.apps.iter().collect::<BTreeSet<_>>().len() != self.apps.len()
            || self.apps.iter().any(|app| {
                let path = format!(r"C:\{app}.exe");
                validate_launch_path(&path).is_err() || launch_process(&path) != *app
            })
        {
            return false;
        }
        // A malformed journal tree can fall back to a flat tree. Recall needs
        // an exact shape and one distinct leaf per configured application.
        let tree = Tree::from_snapshot(&self.tree, &|_| true);
        let mut grouped = BTreeSet::new();
        self.tabs.iter().all(|group| {
            group.valid() && group.members.iter().all(|&id| tree.contains(id) && grouped.insert(id))
        }) && tree.len() == self.apps.len()
            && (1..=self.apps.len()).all(|n| tree.contains(WindowId(n as u64)))
            && tree.snapshot() == self.tree
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reservations {
    pending: BTreeSet<String>,
    template: SavedLayout,
    order: LaunchOrder,
}

/// Undo only needs the launch generation and the slots outstanding when
/// the user edited the live tree. It never keeps pending jobs alive.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LaunchOrder {
    started: u64,
    appended: Vec<WindowId>,
}

impl LaunchOrder {
    pub(crate) fn heap_bytes(&self) -> usize {
        self.appended.capacity() * size_of::<WindowId>()
    }
}

fn remap(tree: &mut TreeSnapshot, ids: &BTreeMap<WindowId, WindowId>) {
    match tree {
        TreeSnapshot::Window { id, .. } => *id = ids[id],
        TreeSnapshot::Split { children, .. } => {
            for child in children {
                remap(child, ids);
            }
        }
    }
}

impl World {
    pub fn pending_launches(&self) -> BTreeSet<String> {
        self.reservations.values().flat_map(|r| r.pending.iter().cloned()).collect()
    }

    pub fn launch_previews(&self) -> Vec<Rect> {
        if self.paused {
            return Vec::new();
        }
        let mut previews = Vec::new();
        for &id in self.reservations.keys() {
            let workspace = &self.workspaces[id.index()];
            if self.workspace_visible(id)
                && !self.presenting_on(workspace.monitor)
                && !self.windows.values().any(|w| w.workspace == id && w.fullscreen && !w.suspended)
                && let Some(monitor) = self.monitor(workspace.monitor)
            {
                previews.extend(self.planned_tiles(workspace, monitor).1);
            }
        }
        previews
    }

    fn pending_workspace(&self, process: &str) -> Option<WorkspaceId> {
        self.reservations.iter().find_map(|(&id, r)| r.pending.contains(process).then_some(id))
    }

    pub(super) fn pending_window(&self, info: &WindowInfo) -> Option<(String, WorkspaceId)> {
        if self.reservations.is_empty() {
            return None;
        }
        // The native process name has already had one .exe extension stripped.
        let process = info.process.to_lowercase();
        self.pending_workspace(&process).map(|id| (process, id))
    }

    fn launch_apps(&self, workspace: WorkspaceId) -> Option<Vec<String>> {
        let name = &self.workspaces[workspace.index()].name;
        self.config
            .workspace_launch
            .iter()
            .find(|row| &row.workspace == name)
            .map(|row| row.apps.iter().map(|path| launch_process(path)).collect())
    }

    pub(super) fn resume_launches(&mut self, previous: &World) {
        for (&old_id, reservation) in &previous.reservations {
            let name = &previous.workspaces[old_id.index()].name;
            if let Ok(id) = self.workspace_named(name)
                && let Some(row) =
                    previous.config.workspace_launch.iter().find(|row| &row.workspace == name)
                && self.config.workspace_launch.contains(row)
            {
                self.reservations.insert(id, reservation.clone());
            }
        }
    }

    /// Never resurrect completed or timed-out jobs. An Undo only retracts
    /// later reservations and restores any earlier projection still in flight.
    pub(crate) fn undo_launches(&mut self, saved: &BTreeMap<WorkspaceId, LaunchOrder>) {
        self.reservations.retain(|id, reservation| {
            if let Some(order) = saved.get(id)
                && order.started == reservation.order.started
            {
                reservation.order.clone_from(order);
                true
            } else {
                false
            }
        });
    }

    pub(crate) fn launch_orders(&self) -> BTreeMap<WorkspaceId, LaunchOrder> {
        self.reservations.iter().map(|(&id, r)| (id, r.order.clone())).collect()
    }

    /// Return only unambiguous, ordinary tiles. An extra window of an app
    /// remains an ordinary tile and is never arbitrarily chosen for recall.
    fn participants(&self, tree: &Tree, apps: &[String]) -> BTreeMap<WindowId, WindowId> {
        let mut slots = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for id in tree.windows() {
            if !self.can_manage(id) || self.windows[&id].floating {
                continue;
            }
            let process = self.windows[&id].info.process.to_lowercase();
            if let Some(index) = apps.iter().position(|app| *app == process) {
                let slot = WindowId(index as u64 + 1);
                if slots.insert(slot, id).is_some() {
                    ambiguous.insert(slot);
                }
            }
        }
        slots.retain(|slot, _| !ambiguous.contains(slot));
        slots
    }

    fn snapshot_apps(&self, id: WorkspaceId, apps: &[String]) -> (Tree, Vec<TabGroup>) {
        let workspace = &self.workspaces[id.index()];
        let mut live = Cow::Borrowed(&workspace.tree);
        // Store a regular fallback leaf for every tab. If a later launch is
        // incomplete, each app can still appear without a phantom group.
        for group in &workspace.tabs {
            for &member in &group.members {
                if member != group.active {
                    live.to_mut().insert(member, None);
                }
            }
        }
        let indexes: BTreeMap<_, _> =
            self.participants(&live, apps).into_iter().map(|(slot, id)| (id, slot)).collect();
        let mut tree =
            Tree::from_snapshot(&live.snapshot(), &|id| indexes.contains_key(&id)).snapshot();
        remap(&mut tree, &indexes);
        let tabs = workspace.tabs.iter().filter_map(|group| group.mapped(&indexes)).collect();
        (Tree::from_snapshot(&tree, &|_| true), tabs)
    }

    fn remember_layout(&mut self, id: WorkspaceId) {
        let Some(apps) = self.launch_apps(id) else { return };
        let (tree, tabs) = self.snapshot_apps(id, &apps);
        if tree.len() == apps.len() {
            let name = &self.workspaces[id.index()].name;
            let saved = SavedLayout { apps, tree: tree.snapshot(), tabs };
            if self.saved_layouts.get(name) != Some(&saved) {
                Arc::make_mut(&mut self.saved_layouts).insert(name.clone(), saved);
            }
        }
    }

    pub(super) fn remember_edits(&mut self, previous: &World) {
        for index in 0..self.workspaces.len() {
            let ws = &self.workspaces[index];
            if ws.tree != previous.workspaces[index].tree {
                if let Some(reservation) = self.reservations.get_mut(&ws.id) {
                    // Keep existing tiles exactly where the user put them. Outstanding
                    // slots follow in configured order, independent of arrival order.
                    reservation.order.appended = reservation.pending_slots().collect();
                } else {
                    self.remember_layout(ws.id);
                }
            }
        }
    }

    pub(super) fn launch_workspace(&mut self, name: &str) -> Result<(), String> {
        let id = self.workspace_named(name)?;
        self.switch_workspace(id);
        if self.paused || self.games.foreground.is_some() || self.presenting_on(self.active_monitor)
        {
            return Ok(());
        }
        let Some(apps) = self.launch_apps(id) else { return Ok(()) };
        if self.reservations.contains_key(&id) {
            self.focus_participant(id, &apps);
            return Ok(());
        }
        let mut pending = BTreeSet::new();
        for app in &apps {
            let mut candidates = self
                .windows
                .iter()
                .filter(|(_, w)| !w.app_dialog && w.info.process.to_lowercase() == *app);
            let Some((&window_id, window)) = candidates.next() else {
                pending.insert(app.clone());
                continue;
            };
            if candidates.next().is_some()
                || window.workspace == id
                || self.tab_group(window_id).is_some()
                || !self.can_drop(window_id)
            {
                continue;
            }
            let rules = self.window_commands(&window.info)?;
            if rules.iter().any(|rule| match &rule.command {
                Command::MoveToWorkspace { workspace, .. } => workspace != name,
                Command::MoveToMonitor(_) | Command::Ignore | Command::Pin => true,
                _ => false,
            }) {
                continue;
            }
            self.move_window_to(window_id, id, false);
            self.windows.get_mut(&window_id).unwrap().placement.workspace_change =
                Some(WorkspaceChange::WorkspaceLaunch);
        }
        let template = self
            .saved_layouts
            .get(name)
            .filter(|saved| saved.apps == apps && saved.valid())
            .cloned()
            .unwrap_or_else(|| {
                let mut tree = Tree::new(self.workspaces[id.index()].tree.root_axis());
                for slot in 1..=apps.len() {
                    tree.insert(WindowId(slot as u64), None);
                }
                SavedLayout { apps, tree: tree.snapshot(), tabs: Vec::new() }
            });
        let reservation = Reservations {
            pending,
            template,
            order: LaunchOrder { started: self.revision, appended: Vec::new() },
        };
        if !reservation.pending.is_empty()
            || !reservation.template.tabs.is_empty()
            || self.snapshot_apps(id, &reservation.template.apps).0.snapshot()
                != reservation.template.tree
        {
            self.apply_template(id, &reservation);
        }
        self.focus_participant(id, &reservation.template.apps);
        if reservation.pending.is_empty() {
            self.remember_layout(id);
        } else {
            self.reservations.insert(id, reservation);
        }
        Ok(())
    }

    fn focus_participant(&mut self, id: WorkspaceId, apps: &[String]) {
        let slots = self.participants(&self.workspaces[id.index()].tree, apps);
        if let Some(&window) = slots.values().next() {
            self.set_focus(Some(window));
        }
    }

    pub(super) fn finish_launch(&mut self, process: &str) {
        let Some(id) = self.pending_workspace(process) else { return };
        let mut reservation = self.reservations.remove(&id).unwrap();
        reservation.pending.remove(process);
        self.apply_template(id, &reservation);
        if reservation.pending.is_empty() {
            self.remember_layout(id);
        } else {
            self.reservations.insert(id, reservation);
        }
    }

    // A live group contributes one leaf. Its current tab belongs in the saved
    // group's physical slot, even if a different member was active at save time.
    fn template_slots(&self, tree: &Tree, template: &SavedLayout) -> BTreeMap<WindowId, WindowId> {
        let mut ids = self.participants(tree, &template.apps);
        for group in &template.tabs {
            if ids.contains_key(&group.active) {
                continue;
            }
            for slot in &group.members {
                let Some(&id) = ids.get(slot) else { continue };
                let Some(live) = self.tab_group(id) else { continue };
                if live.members.len() == group.members.len()
                    && group.members.iter().all(|slot| {
                        let app = &template.apps[slot.0 as usize - 1];
                        live.members
                            .iter()
                            .any(|member| self.windows[member].info.process.to_lowercase() == *app)
                    })
                {
                    ids.remove(slot);
                    ids.insert(group.active, id);
                    break;
                }
            }
        }
        ids
    }

    fn apply_template(&mut self, id: WorkspaceId, reservation: &Reservations) {
        let tree = &self.workspaces[id.index()].tree;
        let ids = self.template_slots(tree, &reservation.template);
        if ids.is_empty() {
            return;
        }
        let mut next = reservation.compose(tree, ids.clone());
        let workspace = &mut self.workspaces[id.index()];
        if reservation.pending.is_empty() && reservation.order.appended.is_empty() {
            for group in &reservation.template.tabs {
                let Some(group) = group.mapped(&ids) else { continue };
                if group.members.iter().any(|&id| {
                    !next.contains(id) || workspace.tabs.iter().any(|g| g.members.contains(&id))
                }) {
                    continue;
                }
                for &member in &group.members {
                    if member == group.active {
                        continue;
                    }
                    next.remove(member);
                    if workspace.focused == Some(member) {
                        workspace.focused = Some(group.active);
                    }
                    if self.focused == Some(member) {
                        self.focused = Some(group.active);
                    }
                }
                workspace.tabs.push(group);
            }
        }
        workspace.tree = next;
    }

    pub(super) fn project_reservations(
        &self,
        id: WorkspaceId,
        tree: &mut Cow<'_, Tree>,
    ) -> Vec<WindowId> {
        let Some(reservation) = self.reservations.get(&id) else { return Vec::new() };
        let mut ids = self.template_slots(tree, &reservation.template);
        // Pick locally unused labels for a single layout calculation. Even a
        // real window at u64::MAX cannot collide with an outline.
        let mut available =
            (0..=u64::MAX).rev().map(WindowId).filter(|id| !self.windows.contains_key(id));
        let mut pending = Vec::new();
        for slot in reservation.pending_slots() {
            let placeholder = available.next().unwrap();
            pending.push(placeholder);
            ids.insert(slot, placeholder);
        }
        *tree = Cow::Owned(reservation.compose(tree, ids));
        pending
    }
}

impl Reservations {
    fn pending_slots(&self) -> impl Iterator<Item = WindowId> {
        self.template.apps.iter().enumerate().filter_map(|(index, app)| {
            self.pending.contains(app).then_some(WindowId(index as u64 + 1))
        })
    }

    fn compose(&self, live: &Tree, ids: BTreeMap<WindowId, WindowId>) -> Tree {
        if !self.order.appended.is_empty() {
            let mut edited = live.clone();
            let appended = self.order.appended.iter().filter_map(|slot| ids.get(slot));
            for &id in appended.clone() {
                edited.remove(id);
            }
            for &id in appended {
                edited.insert(id, None);
            }
            return edited;
        }
        let mut snapshot =
            Tree::from_snapshot(&self.template.tree, &|id| ids.contains_key(&id)).snapshot();
        remap(&mut snapshot, &ids);
        let mut participants = Tree::from_snapshot(&snapshot, &|_| true);
        let mut extras = live.clone();
        for id in ids.values() {
            extras.remove(*id);
        }
        participants.append_group(&extras);
        participants
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{Config, WorkspaceLaunch},
        desktop::LayoutUndo,
        geometry::Axis,
        ids::MonitorId,
        world::{
            DropZone, Event, WorkspaceSource, reduce,
            tests::{apply, monitor, window},
        },
    };

    fn fixture(apps: &[&str]) -> World {
        let config = Config {
            workspace_launch: vec![WorkspaceLaunch {
                workspace: "2".into(),
                apps: apps.iter().map(|app| format!(r"C:\Apps\{app}.exe")).collect(),
            }],
            ..Default::default()
        };
        World::new(config, vec![monitor(1, 0)]).unwrap()
    }

    fn app(id: u64, process: &str) -> WindowInfo {
        WindowInfo { process: process.into(), ..window(id) }
    }

    fn launch() -> Event {
        Event::LaunchWorkspace("2".into())
    }

    fn rect(w: &World, id: u64) -> Rect {
        w.plan().placements.into_iter().find(|p| p.id == WindowId(id)).unwrap().rect
    }

    #[test]
    fn switching_home_matches_the_returning_app_before_restoring_saved_splits() {
        let mut w = fixture(&["Alpha", "Beta"]);
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, launch());
        apply(&mut w, Event::WindowAdded(app(2, "Alpha")));
        apply(&mut w, Event::WindowAdded(app(3, "Beta")));
        apply(&mut w, Event::Command("resize width +10%".parse().unwrap()));
        assert_ne!(rect(&w, 2).width, rect(&w, 3).width);
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        let control = reduce(&w, launch()).unwrap();
        apply(
            &mut w,
            Event::WindowAction {
                id: WindowId(2),
                action: crate::command::WindowAction::BorrowHere,
            },
        );
        apply(&mut w, launch());
        assert_eq!(w.borrowed_window(), None);
        assert_eq!(w.focused, Some(WindowId(2)));
        assert_eq!(w.saved_layouts, control.world.saved_layouts);
        assert_eq!(w.plan(), control.world.plan());
    }

    #[test]
    fn loans_cannot_use_a_workspace_with_pending_launch_slots() {
        let mut w = fixture(&["Alpha", "Beta"]);
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, launch());
        assert!(!w.can_borrow(WindowId(1)));
        apply(&mut w, Event::WindowAdded(app(2, "Alpha")));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        assert!(!w.can_borrow(WindowId(2)));
    }

    #[test]
    fn launch_is_explicit_reuses_a_unique_tile_and_never_commits_placeholders() {
        let mut w = fixture(&["Alpha", "Beta"]);
        let beta = WindowId(u64::MAX);
        apply(&mut w, Event::WindowAdded(app(beta.0, "BETA")));
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, Event::WindowAdded(app(4, "extra")));
        let history = w.app_workspaces.clone();
        assert!(w.pending_launches().is_empty());
        apply(&mut w, launch());
        assert_eq!(w.focused, Some(beta));
        assert_eq!(w.pending_launches(), BTreeSet::from(["alpha".to_owned()]));
        assert_eq!(
            w.windows[&beta].placement.workspace_change,
            Some(WorkspaceChange::WorkspaceLaunch)
        );
        assert_eq!(w.app_workspaces, history);
        assert_eq!(w.windows.len(), 2);
        assert!(w.workspaces[0].tree.is_empty());
        assert_eq!(w.workspaces[1].tree.windows(), [beta, WindowId(4)]);
        assert_eq!(w.plan().placements.len(), 2);
        let outlines = w.launch_previews();
        assert_eq!(outlines.len(), 1);
        let beta_rect = rect(&w, beta.0);
        assert!(outlines[0].x < beta_rect.x && beta_rect.x < rect(&w, 4).x);
        let journal = serde_json::to_value(&w).unwrap();
        assert!(journal.get("reservations").is_none() && journal.get("saved_layouts").is_none());
        let restored: World = serde_json::from_value(journal).unwrap();
        restored.check().unwrap();
        assert_eq!(restored.workspaces[1].tree.windows(), w.workspaces[1].tree.windows());
        assert!(restored.pending_launches().is_empty() && restored.launch_previews().is_empty());
        let before = w.plan();
        apply(&mut w, launch());
        assert_eq!(w.plan(), before);
        assert_eq!(w.launch_previews(), outlines);
        apply(&mut w, Event::WindowAdded(app(2, "alpha")));
        assert_eq!(rect(&w, 2), outlines[0]);
        assert_eq!(rect(&w, beta.0), beta_rect);
        assert_eq!(w.focused, Some(beta));
        assert_eq!(w.app_workspaces, history);
        assert_eq!(
            w.windows[&WindowId(2)].placement.workspace_source,
            WorkspaceSource::WorkspaceLaunch
        );
        assert!(w.pending_launches().is_empty() && w.launch_previews().is_empty());
        assert!(w.saved_layouts["2"].valid());
        assert_eq!(w.saved_layouts["2"].apps, ["alpha", "beta"]);
    }

    #[test]
    fn launch_honors_rules_and_never_moves_ambiguous_suspended_or_special_windows() {
        let mut w = fixture(&["Arc", "Code", "pinme", "scratch", "mini", "duplicate", "missing"]);
        for (id, process) in [
            (1, "Arc"),
            (2, "pinme"),
            (3, "scratch"),
            (4, "mini"),
            (5, "duplicate"),
            (6, "duplicate"),
        ] {
            apply(&mut w, Event::WindowAdded(app(id, process)));
            match id {
                2 => apply(&mut w, Event::Command(Command::Pin)),
                3 => apply(&mut w, Event::Command(Command::ScratchpadStash)),
                4 => apply(&mut w, Event::WindowSuspended { id: WindowId(id), suspended: true }),
                _ => {}
            }
        }
        let tree = w.workspaces[0].tree.clone();
        apply(&mut w, launch());
        assert_eq!(w.workspaces[0].tree, tree);
        assert!(w.windows.values().all(|window| window.workspace == WorkspaceId(0)));
        assert_eq!(w.pending_launches(), BTreeSet::from(["code".into(), "missing".into()]));
        // Code has an explicit workspace assignment in the default rules.
        let mut result = reduce(&w, Event::WindowAdded(app(7, "Code"))).unwrap();
        result.observe_opening_foreground(&w, WindowId(7));
        w = result.world;
        assert_eq!(w.current_workspace(), WorkspaceId(1));
        let code = &w.windows[&WindowId(7)];
        assert_eq!(code.workspace, WorkspaceId(2));
        assert_eq!(code.placement.workspace_source, WorkspaceSource::Rule);
        assert_eq!(w.pending_launches(), BTreeSet::from(["missing".into()]));
        apply(&mut w, Event::LaunchFailed("missing".into()));
        assert!(w.launch_previews().is_empty());
        assert!(w.saved_layouts.is_empty());
    }

    #[test]
    fn launch_ignores_dialogs_and_late_activation_while_away_then_releases_timeouts() {
        let mut w = fixture(&["foo.exe", "foo"]);
        apply(&mut w, Event::WindowAdded(app(1, "extra")));
        apply(&mut w, launch());
        assert_eq!(w.launch_previews().len(), 2);
        apply(
            &mut w,
            Event::DialogAdded { info: app(2, "Foo.exe"), monitor: MonitorId(1), activate: false },
        );
        assert_eq!(w.launch_previews().len(), 2);
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        assert!(w.launch_previews().is_empty());
        let mut result = reduce(&w, Event::WindowAdded(app(3, "Foo.EXE"))).unwrap();
        result.observe_opening_foreground(&w, WindowId(3));
        assert_eq!(result.world.focused, Some(WindowId(1)));
        assert_eq!(result.plan.focus, None);
        assert_eq!(result.world.active, w.active);
        w = result.world;
        assert_eq!(w.pending_launches(), BTreeSet::from(["foo".into()]));
        assert_eq!(w.windows[&WindowId(3)].workspace, WorkspaceId(1));
        apply(&mut w, launch());
        assert_eq!(w.focused, Some(WindowId(3)));
        assert_eq!(w.launch_previews().len(), 1);
        let before = rect(&w, 3);
        apply(&mut w, Event::LaunchFailed("foo".into()));
        assert!(rect(&w, 3).width > before.width);
        assert!(w.pending_launches().is_empty() && w.saved_layouts.is_empty());
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        apply(&mut w, Event::WindowAdded(app(4, "Foo")));
        assert_eq!(w.windows[&WindowId(4)].workspace, WorkspaceId(0));
    }

    #[test]
    fn recalling_a_live_group_after_switching_tabs_preserves_asymmetric_shares() {
        let apps = ["editor", "browser", "terminal"];
        let mut w = fixture(&apps);
        apply(&mut w, launch());
        for (i, name) in apps.iter().enumerate() {
            apply(&mut w, Event::WindowAdded(app(i as u64 + 10, name)));
        }
        apply(&mut w, Event::GroupTabs { source: WindowId(12), target: WindowId(11) });
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: -0.2 }));
        let editor = rect(&w, 10);
        let shared = rect(&w, 12);
        assert!(editor.width > shared.width);
        apply(&mut w, Event::Command(Command::TabNext));
        assert!(w.inactive_tab(WindowId(12)));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        apply(&mut w, launch());
        assert_eq!(rect(&w, 10), editor);
        assert_eq!(rect(&w, 11), shared);
        assert!(w.inactive_tab(WindowId(12)));
    }

    #[test]
    fn saved_tab_slots_recall_with_new_handles_and_legacy_layouts_still_load() {
        let apps = ["editor", "browser", "terminal"];
        let mut w = fixture(&apps);
        apply(&mut w, launch());
        for (index, name) in apps.iter().enumerate() {
            apply(&mut w, Event::WindowAdded(app(index as u64 + 10, name)));
        }
        apply(&mut w, Event::GroupTabs { source: WindowId(12), target: WindowId(11) });
        let expected = rect(&w, 10);
        let saved = w.saved_layouts["2"].clone();
        assert!(saved.valid());
        assert_eq!(saved.tabs.len(), 1);
        assert_eq!(saved.tabs[0].members, [WindowId(2), WindowId(3)]);
        let mut resumed = fixture(&apps);
        resumed.saved_layouts = w.saved_layouts.clone();
        apply(&mut resumed, launch());
        for index in [2, 0, 1] {
            apply(&mut resumed, Event::WindowAdded(app(index as u64 + 20, apps[index])));
        }
        assert_eq!(rect(&resumed, 20), expected);
        assert!(resumed.inactive_tab(WindowId(21)));
        assert_eq!(resumed.tab_group(WindowId(21)).unwrap().active, WindowId(22));
        let mut invalid = saved.clone();
        invalid.tabs[0].members.push(WindowId(12));
        assert!(!invalid.valid());
        let mut legacy = serde_json::to_value(&saved).unwrap();
        legacy.as_object_mut().unwrap().remove("tabs");
        let old: SavedLayout = serde_json::from_value(legacy).unwrap();
        assert!(old.valid() && old.tabs.is_empty());
    }

    #[test]
    fn launch_recall_restores_nested_ratios_on_reverse_arrival_and_survives_undo_and_close() {
        let apps = ["alpha", "beta", "gamma"];
        let mut w = fixture(&apps);
        apply(&mut w, launch());
        for i in [2, 0, 1] {
            apply(&mut w, Event::WindowAdded(app(i as u64 + 10, apps[i])));
        }
        apply(
            &mut w,
            Event::TileDrop { id: WindowId(12), target: WindowId(11), zone: DropZone::Top },
        );
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Vertical, delta: 0.15 }));
        let original = w.saved_layouts.clone();
        assert!(original["2"].valid());
        let expected = [rect(&w, 10), rect(&w, 11), rect(&w, 12)];
        assert!(expected[2].height > expected[1].height);
        let edit = reduce(&w, Event::Command(Command::Balance)).unwrap();
        assert_ne!(edit.world.saved_layouts, original);
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&w, &edit.world, "Balance"));
        w = undo.transition(&edit.world).unwrap().world;
        assert_eq!(w.saved_layouts, original);
        for id in 10..=12 {
            apply(&mut w, Event::WindowRemoved(WindowId(id)));
            assert_eq!(w.saved_layouts, original);
        }
        // An unrelated automatic discovery cannot overwrite a previous recall.
        for (i, process) in apps.iter().enumerate() {
            apply(&mut w, Event::WindowAdded(app(15 + i as u64, process)));
        }
        assert_eq!(w.saved_layouts, original);
        let mut recovered = fixture(&apps);
        recovered.saved_layouts = original;
        apply(&mut recovered, launch());
        assert_eq!(recovered.launch_previews(), expected);
        for i in [2, 1, 0] {
            let id = 20 + i as u64;
            apply(&mut recovered, Event::WindowAdded(app(id, apps[i])));
            assert_eq!(rect(&recovered, id), expected[i]);
        }
        for (i, expected) in expected.into_iter().enumerate() {
            assert_eq!(rect(&recovered, 20 + i as u64), expected);
        }
        assert!(recovered.launch_previews().is_empty());
    }

    #[test]
    fn launch_revalidates_saved_layouts_and_drops_obsolete_reservations_on_reload() {
        let mut w = fixture(&["alpha", "beta"]);
        let mut template = Tree::new(Axis::Vertical);
        template.insert(WindowId(2), None);
        template.insert(WindowId(1), None);
        let valid = SavedLayout {
            apps: vec!["alpha".into(), "beta".into()],
            tree: template.snapshot(),
            tabs: Vec::new(),
        };
        assert!(valid.valid());
        for invalid in [
            vec!["alpha".into(), "alpha".into()],
            vec!["Alpha".into(), "beta".into()],
            vec!["alpha".into()],
            vec![r"private\alpha".into(), "beta".into()],
        ] {
            assert!(
                !SavedLayout { apps: invalid, tree: valid.tree.clone(), tabs: Vec::new() }.valid()
            );
        }
        template.replace_window(WindowId(2), WindowId(99));
        let invalid = SavedLayout { apps: valid.apps, tree: template.snapshot(), tabs: Vec::new() };
        assert!(!invalid.valid());
        Arc::make_mut(&mut w.saved_layouts).insert("2".into(), invalid);
        apply(&mut w, launch());
        let outlines = w.launch_previews();
        assert_eq!(outlines.len(), 2);
        assert!(outlines[0].x < outlines[1].x);
        apply(&mut w, Event::Command(Command::Pause));
        assert!(w.pending_launches().is_empty() && w.launch_previews().is_empty());
        apply(&mut w, Event::Command(Command::Pause));
        assert!(w.pending_launches().is_empty());
        apply(&mut w, launch());
        let games = crate::gaming::Games { foreground: Some(WindowId(90)), ..Default::default() };
        apply(&mut w, Event::GamesChanged(games));
        assert!(w.pending_launches().is_empty() && w.launch_previews().is_empty());
        apply(&mut w, Event::GamesChanged(Default::default()));
        assert!(w.pending_launches().is_empty());
        apply(&mut w, launch());
        let mut config = w.config.clone();
        config.workspaces.swap(1, 2);
        apply(&mut w, Event::ConfigChanged(Box::new(config.clone())));
        assert_eq!(w.launch_previews(), outlines);
        config.workspace_launch[0].apps[0] = r"C:\New\Alpha.exe".into();
        apply(&mut w, Event::ConfigChanged(Box::new(config.clone())));
        assert!(w.pending_launches().is_empty() && w.launch_previews().is_empty());
        apply(&mut w, launch());
        assert_eq!(w.launch_previews(), outlines);
        config.workspace_launch.clear();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert!(w.pending_launches().is_empty() && w.launch_previews().is_empty());
    }

    #[test]
    fn launch_outlines_account_for_suspended_windows_in_an_unrelated_split() {
        let mut w = fixture(&["alpha", "beta"]);
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, Event::Command(Command::Direction(Axis::Vertical)));
        apply(&mut w, Event::WindowAdded(app(7, "extra1")));
        apply(&mut w, Event::WindowAdded(app(8, "extra2")));
        apply(&mut w, Event::WindowSuspended { id: WindowId(8), suspended: true });
        let mut template = Tree::new(Axis::Horizontal);
        template.insert(WindowId(1), None);
        template.insert(WindowId(2), None);
        Arc::make_mut(&mut w.saved_layouts).insert(
            "2".into(),
            SavedLayout {
                apps: vec!["alpha".into(), "beta".into()],
                tree: template.snapshot(),
                tabs: Vec::new(),
            },
        );
        apply(&mut w, launch());
        let outlines = w.launch_previews();
        let extra = rect(&w, 7);
        apply(&mut w, Event::WindowAdded(app(2, "beta")));
        assert_eq!(rect(&w, 2), outlines[1]);
        apply(&mut w, Event::WindowAdded(app(1, "alpha")));
        assert_eq!(rect(&w, 1), outlines[0]);
        assert_eq!(rect(&w, 2), outlines[1]);
        assert_eq!(rect(&w, 7), extra);
        apply(&mut w, Event::WindowSuspended { id: WindowId(8), suspended: false });
        assert_eq!(rect(&w, 7).x, rect(&w, 8).x);
        assert!(rect(&w, 7).y < rect(&w, 8).y);
    }

    #[test]
    fn launch_arrivals_match_their_outlines_after_an_edit_and_a_second_edit_is_undoable() {
        let mut w = fixture(&["alpha", "beta", "gamma", "delta"]);
        apply(&mut w, Event::WindowAdded(app(1, "alpha")));
        apply(&mut w, Event::WindowAdded(app(2, "beta")));
        apply(&mut w, launch());
        let resize = || Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 });
        apply(&mut w, resize());
        let outlines = w.launch_previews();
        let first = [rect(&w, 1), rect(&w, 2)];
        assert_eq!(outlines.len(), 2);
        apply(&mut w, Event::WindowAdded(app(4, "delta")));
        assert_eq!(rect(&w, 4), outlines[1]);
        assert_eq!(w.launch_previews(), [outlines[0]]);
        let mut undo = LayoutUndo::default();
        let edited = reduce(&w, resize()).unwrap().world;
        assert!(undo.record(&w, &edited, "Resize"));
        w = undo.transition(&edited).unwrap().world;
        assert_eq!(w.launch_previews(), [outlines[0]]);
        apply(&mut w, Event::WindowAdded(app(3, "gamma")));
        assert_eq!([rect(&w, 1), rect(&w, 2)], first);
        assert_eq!([rect(&w, 3), rect(&w, 4)], [outlines[0], outlines[1]]);
        assert!(w.saved_layouts["2"].valid());
    }

    #[test]
    fn cycle_share_leaves_a_reserved_split_and_undo_alone_until_arrival() {
        let mut w = fixture(&["alpha", "beta", "gamma"]);
        apply(&mut w, Event::WindowAdded(app(1, "alpha")));
        apply(&mut w, Event::WindowAdded(app(2, "beta")));
        apply(&mut w, launch());
        let cycle = || Event::Command(Command::CycleShare(Axis::Horizontal));
        let step = reduce(&w, cycle()).unwrap();
        let mut undo = LayoutUndo::default();
        assert!(!undo.record(&w, &step.world, "Cycle tile width"));
        assert_eq!(step.world.launch_previews(), w.launch_previews());
        assert_eq!(step.world.plan(), w.plan());
        apply(&mut w, Event::WindowAdded(app(3, "gamma")));
        let resized = reduce(&w, cycle()).unwrap();
        assert!(undo.record(&w, &resized.world, "Cycle tile width"));
        assert_eq!(undo.transition(&resized.world).unwrap().plan, w.plan());
    }

    #[test]
    fn launch_reserved_arrivals_leave_user_split_hints_for_ordinary_windows() {
        let mut w = fixture(&["alpha", "beta", "gamma"]);
        apply(&mut w, Event::WindowAdded(app(1, "alpha")));
        apply(&mut w, Event::WindowAdded(app(2, "beta")));
        apply(&mut w, launch());
        apply(&mut w, Event::Command(Command::ToggleDirection));
        let hint = w.workspaces[1].tree.direction(Some(WindowId(1)));
        assert_eq!(hint, Axis::Vertical);
        apply(&mut w, Event::WindowAdded(app(3, "gamma")));
        assert_eq!(w.workspaces[1].tree.direction(Some(WindowId(1))), hint);
        apply(&mut w, Event::WindowAdded(app(4, "extra")));
        assert_eq!(rect(&w, 1).x, rect(&w, 4).x);
        assert!(rect(&w, 1).y < rect(&w, 4).y);
    }

    #[test]
    fn launch_undo_captures_new_slots_but_reselection_only_navigates() {
        let mut w = fixture(&["alpha", "beta"]);
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        let active = reduce(&w, launch()).unwrap().world;
        assert_eq!(active.workspaces, w.workspaces);
        assert_eq!(active.active, w.active);
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&w, &active, "Recall"));
        assert!(undo.transition(&active).unwrap().world.pending_launches().is_empty());
        let mut away = active.clone();
        apply(&mut away, Event::Command(Command::Workspace("1".into())));
        let again = reduce(&away, launch()).unwrap().world;
        assert_eq!(again.pending_launches(), active.pending_launches());
        assert!(!undo.record(&away, &again, "Recall again"));
        let restored = undo.transition(&again).unwrap().world;
        assert_eq!(restored.active, w.active);
        assert!(restored.pending_launches().is_empty());
    }

    #[test]
    fn launch_undo_cancels_jobs_without_resurrecting_expired_slots_or_losing_live_edits() {
        let mut w = fixture(&["alpha", "beta", "gamma", "delta"]);
        apply(&mut w, Event::WindowAdded(app(1, "alpha")));
        apply(&mut w, Event::WindowAdded(app(2, "beta")));
        let active = reduce(&w, launch()).unwrap().world;
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&w, &active, "Recall"));
        let restored = undo.transition(&active).unwrap().world;
        assert_eq!(restored.plan(), w.plan());
        assert!(restored.pending_launches().is_empty());
        let mut edit =
            reduce(&active, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 }))
                .unwrap()
                .world;
        assert!(undo.record(&active, &edit, "Resize"));
        assert!(rect(&edit, 1).width > rect(&edit, 2).width);
        let restored = undo.transition(&edit).unwrap().world;
        assert_eq!(restored.plan(), active.plan());
        assert_eq!(restored.launch_previews(), active.launch_previews());
        apply(&mut edit, Event::LaunchFailed("gamma".into()));
        let restored = undo.transition(&edit).unwrap().world;
        assert_eq!(restored.pending_launches(), BTreeSet::from(["delta".into()]));
        apply(&mut edit, Event::WindowAdded(app(3, "delta")));
        assert!(rect(&edit, 1).width > rect(&edit, 2).width);
        assert!(edit.saved_layouts.is_empty());
    }
}

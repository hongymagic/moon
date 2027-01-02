//! Committed desktop projection and bounded, in-memory layout history.
//! Neither API enumerates native windows or restores application contents.
use crate::{
    command::Command,
    config::Matcher,
    geometry::Rect,
    ids::{MonitorId, WindowId, WorkspaceId},
    world::{Event, PlacementReason, Scratchpad, Transition, WindowState, Workspace, World},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

pub const MAX_CATALOG_BYTES: usize = 1_048_576;

/// Only geometry and visibility may leave the native diagnostics probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WindowObservation {
    pub rect: Rect,
    pub visible: bool,
    pub minimized: bool,
    pub cloaked: bool,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UndoStatus {
    pub available: bool,
    pub label: Option<String>,
    pub redo_label: Option<String>,
    pub reason: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct Catalog {
    pub generation: String,
    pub revision: String,
    pub paused: bool,
    pub session_suspended: bool,
    pub undo: UndoStatus,
    pub active_workspace: Option<String>,
    pub total_windows: usize,
    pub truncated: bool,
    pub rule_evaluation: &'static str,
    pub workspaces: Vec<CatalogWorkspace>,
    pub windows: Vec<CatalogWindow>,
}
#[derive(Debug, Serialize)]
pub struct CatalogWorkspace {
    pub name: String,
    pub monitor_id: String,
    pub bounds: Rect,
    pub active: bool,
    pub windows: usize,
}
#[derive(Debug, Serialize)]
pub struct CatalogWindow {
    pub id: String,
    pub process_id: String,
    pub process_birth: String,
    pub title: String,
    pub process: String,
    pub class: String,
    pub workspace: String,
    /// Zero-based position in this workspace's split tree, independent of HWND order.
    pub tile_index: Option<usize>,
    pub monitor_id: String,
    pub rect: Rect,
    pub state: WindowStatus,
    pub placement: PlacementReason,
    pub rules: Vec<RuleExplanation>,
}
#[derive(Debug, Serialize)]
pub struct TabStatus {
    pub group: String,
    pub index: usize,
    pub selected: bool,
}

#[derive(Debug, Serialize)]
pub struct WindowStatus {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_minimum: Option<crate::geometry::Size>,
    pub can_group: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<TabStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement_candidate: Option<crate::world::SavedPlacement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remembered_placement: Option<crate::world::SavedPlacement>,
    pub can_capture_app: bool,
    pub can_drop: bool,
    pub can_pin: bool,
    pub can_stash: bool,
    pub can_borrow: bool,
    pub borrowed_on: Option<String>,
    pub home_rect: Option<Rect>,
    pub pinned: bool,
    pub scratchpad: bool,
    pub scratchpad_shown: bool,
    pub focused: bool,
    pub visible: bool,
    pub floating: bool,
    pub fullscreen: bool,
    pub suspended: bool,
}
#[derive(Debug, Serialize)]
pub struct RuleExplanation {
    pub index: usize,
    pub commands: Vec<String>,
    pub matches: Vec<MatchExplanation>,
}
#[derive(Debug, Serialize)]
pub struct MatchExplanation {
    pub index: usize,
    pub matched: bool,
    pub conditions: Vec<ConditionExplanation>,
}
#[derive(Debug, Serialize)]
pub struct ConditionExplanation {
    pub field: &'static str,
    pub operator: &'static str,
    pub value: String,
    pub matched: bool,
}
fn bounded(value: &str, truncated: &mut bool) -> String {
    if value.chars().count() <= 1024 {
        return value.into();
    }
    *truncated = true;
    value.chars().take(1023).chain(std::iter::once('…')).collect()
}
fn condition(
    field: &'static str,
    matcher: &Matcher,
    actual: &str,
    truncated: &mut bool,
) -> ConditionExplanation {
    let (operator, value) = if let Some(value) = &matcher.equals {
        ("equals", value)
    } else if let Some(value) = &matcher.regex {
        ("regex", value)
    } else {
        ("not-regex", matcher.not_regex.as_ref().expect("validated matcher"))
    };
    ConditionExplanation {
        field,
        operator,
        value: bounded(value, truncated),
        matched: if field == "process" {
            matcher.matches_process(actual)
        } else {
            matcher.matches(actual)
        },
    }
}
/// Derive only from committed state and journal identities. All integer tokens
/// used by actions are decimal strings so JavaScript never rounds them.
pub fn catalog(
    world: &World,
    births: &BTreeMap<WindowId, u64>,
    generation: String,
    session_suspended: bool,
    undo: UndoStatus,
) -> Catalog {
    // Pausing suppresses effects, not the logical layout shown in the overview.
    let mut preview = world.clone();
    preview.paused = false;
    preview.games = Default::default();
    let placements: BTreeMap<_, _> =
        preview.plan().placements.into_iter().map(|p| (p.id, p)).collect();
    let mut catalog = Catalog {
        generation,
        revision: world.revision.to_string(),
        paused: world.paused,
        session_suspended,
        undo,
        active_workspace: world
            .active
            .get(&world.active_monitor)
            .map(|id| world.workspaces[id.index()].name.clone()),
        total_windows: world.windows.len(),
        truncated: false,
        rule_evaluation: "current-metadata",
        workspaces: Vec::new(),
        windows: Vec::new(),
    };
    let mut tile_indices = BTreeMap::new();
    for workspace in world.workspaces.iter().take(256) {
        let mut index = 0;
        for id in workspace.tree.windows() {
            let members =
                world.tab_group(id).map_or(std::slice::from_ref(&id), |g| g.members.as_slice());
            for &member in members {
                tile_indices.insert(member, index);
                index += 1;
            }
        }
        let Some(monitor) = world.monitor(workspace.monitor) else { continue };
        catalog.workspaces.push(CatalogWorkspace {
            name: workspace.name.clone(),
            monitor_id: workspace.monitor.0.to_string(),
            bounds: monitor.work_area,
            active: world.active.get(&workspace.monitor) == Some(&workspace.id),
            windows: world.windows.values().filter(|w| w.workspace == workspace.id).count(),
        });
    }
    catalog.truncated |= world.workspaces.len() > catalog.workspaces.len();
    let mut bytes = serde_json::to_vec(&catalog).expect("finite committed state").len();
    for (&id, window) in &world.windows {
        let Some(&birth) = births.get(&id) else {
            catalog.truncated = true;
            continue;
        };
        let workspace = &world.workspaces[window.workspace.index()];
        let monitor = world.monitor(workspace.monitor).expect("validated workspace monitor");
        let placement = placements.get(&id);
        let rect = placement.map(|p| p.rect).unwrap_or_else(|| {
            if window.fullscreen {
                monitor.bounds
            } else if window.floating {
                window.floating_rect.clamped_within(&monitor.work_area)
            } else {
                let gap = (f64::from(
                    world.config.gaps_for(window.workspace.index(), &monitor.name).inner,
                ) * monitor.scale)
                    .round() as i32;
                workspace
                    .tree
                    .layout(world.tiling_area(window.workspace), gap)
                    .into_iter()
                    .find_map(|(window, rect)| (window == id).then_some(rect))
                    .unwrap_or(window.original_rect)
            }
        });
        let mut rules = Vec::new();
        for (index, rule) in world.config.rules.iter().enumerate() {
            if !rule.matches_window(&window.info.process, &window.info.class, &window.info.title) {
                continue;
            }
            if rules.len() == 16 {
                catalog.truncated = true;
                break;
            }
            catalog.truncated |= rule.commands.len() > 16 || rule.matches.len() > 16;
            rules.push(RuleExplanation {
                index,
                commands: rule
                    .commands
                    .iter()
                    .take(16)
                    .map(|c| bounded(c, &mut catalog.truncated))
                    .collect(),
                matches: rule
                    .matches
                    .iter()
                    .take(16)
                    .enumerate()
                    .map(|(index, m)| {
                        let mut conditions = Vec::new();
                        for (field, matcher, actual) in [
                            ("process", &m.process, &window.info.process),
                            ("class", &m.class, &window.info.class),
                            ("title", &m.title, &window.info.title),
                        ] {
                            if let Some(matcher) = matcher {
                                conditions.push(condition(
                                    field,
                                    matcher,
                                    actual,
                                    &mut catalog.truncated,
                                ));
                            }
                        }
                        MatchExplanation {
                            index,
                            matched: m.matches(
                                &window.info.process,
                                &window.info.class,
                                &window.info.title,
                            ),
                            conditions,
                        }
                    })
                    .collect(),
            });
        }
        let item = CatalogWindow {
            id: id.0.to_string(),
            process_id: window.info.process_id.to_string(),
            process_birth: birth.to_string(),
            title: bounded(&window.info.title, &mut catalog.truncated),
            process: bounded(&window.info.process, &mut catalog.truncated),
            class: bounded(&window.info.class, &mut catalog.truncated),
            workspace: workspace.name.clone(),
            tile_index: tile_indices.get(&id).copied(),
            monitor_id: workspace.monitor.0.to_string(),
            rect,
            state: WindowStatus {
                tile_minimum: world.tile_minimum(id),
                can_group: !session_suspended && world.can_group(id),
                tab: world.tab_group(id).map(|group| TabStatus {
                    group: group.members[0].0.to_string(),
                    index: group
                        .members
                        .iter()
                        .position(|&member| member == id)
                        .expect("group member"),
                    selected: group.active == id,
                }),
                placement_candidate: world.placement_candidate(id),
                remembered_placement: world.saved_placement(id).cloned(),
                can_capture_app: !session_suspended && world.eligible_tile(id),
                can_drop: !session_suspended && world.can_drop(id),
                can_pin: !session_suspended && world.can_pin(id),
                can_stash: !session_suspended && world.can_stash(id),
                can_borrow: !session_suspended && world.can_borrow(id),
                borrowed_on: (world.borrowed_window() == Some(id)).then(|| {
                    world.workspaces[world.displayed_workspace(window).index()].name.clone()
                }),
                home_rect: (world.borrowed_window() == Some(id))
                    .then(|| world.home_rect(id))
                    .flatten(),
                pinned: window.pinned,
                scratchpad: window.scratchpad.is_some(),
                scratchpad_shown: window.scratchpad.is_some_and(|s| s.shown),
                focused: world.focused == Some(id),
                visible: placement.is_some_and(|p| p.visible) && !session_suspended,
                floating: window.floating,
                fullscreen: window.fullscreen || world.fullscreen_on(monitor.id) == Some(id),
                suspended: window.suspended,
            },
            placement: window.placement,
            rules,
        };
        let size = serde_json::to_vec(&item).expect("finite catalog item").len() + 1;
        if bytes + size + 64 > MAX_CATALOG_BYTES {
            catalog.truncated = true;
            break;
        }
        bytes += size;
        catalog.windows.push(item);
    }
    catalog.truncated |= catalog.windows.len() != catalog.total_windows;
    while serde_json::to_vec(&catalog).expect("finite catalog").len() > MAX_CATALOG_BYTES {
        catalog.truncated = true;
        if catalog.windows.pop().is_none() && catalog.workspaces.pop().is_none() {
            catalog.active_workspace = None;
            break;
        }
    }
    catalog
}

#[derive(Clone, Debug, PartialEq)]
struct WindowLayout {
    workspace: WorkspaceId,
    placement: PlacementReason,
    floating: bool,
    pinned: bool,
    scratchpad: Option<Scratchpad>,
    explicit_floating: Option<bool>,
    native_dialog_geometry: bool,
    fullscreen: bool,
    floating_rect: Rect,
}
impl From<&WindowState> for WindowLayout {
    fn from(window: &WindowState) -> Self {
        Self {
            workspace: window.workspace,
            placement: window.placement,
            floating: window.floating,
            pinned: window.pinned,
            scratchpad: window.scratchpad,
            explicit_floating: window.explicit_floating,
            native_dialog_geometry: window.native_dialog_geometry,
            fullscreen: window.fullscreen,
            floating_rect: window.floating_rect,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Layout {
    workspaces: Vec<Workspace>,
    windows: BTreeMap<WindowId, WindowLayout>,
    active: BTreeMap<MonitorId, WorkspaceId>,
    focused: Option<WindowId>,
    active_monitor: MonitorId,
}
impl Layout {
    /// Navigation is restored as part of a layout edit, but changing just
    /// focus or the active workspace must not replace an existing checkpoint.
    fn changed(before: &World, after: &World) -> bool {
        before
            .workspaces
            .iter()
            .map(|ws| (&ws.tree, &ws.tabs))
            .ne(after.workspaces.iter().map(|ws| (&ws.tree, &ws.tabs)))
            || before.windows.len() != after.windows.len()
            || before.windows.iter().any(|(id, window)| {
                after
                    .windows
                    .get(id)
                    .is_none_or(|next| WindowLayout::from(window) != WindowLayout::from(next))
            })
            || before.pending_launches() != after.pending_launches()
    }

    fn capture(world: &World) -> Self {
        Self {
            workspaces: world.workspaces.clone(),
            windows: world.windows.iter().map(|(&id, w)| (id, w.into())).collect(),
            active: world.active.clone(),
            focused: world.durable_focus(),
            active_monitor: world.active_monitor,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Availability {
    pid: u32,
    suspended: bool,
    dialog: bool,
    size_conflict: bool,
}
impl From<&WindowState> for Availability {
    fn from(w: &WindowState) -> Self {
        Self {
            pid: w.info.process_id,
            suspended: w.suspended,
            dialog: w.app_dialog,
            size_conflict: w.placement.size_conflict.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
struct Checkpoint {
    layout: Layout,
    launch_orders: BTreeMap<WorkspaceId, crate::world::LaunchOrder>,
    app_workspaces: Arc<BTreeMap<String, String>>,
    saved_layouts: Arc<BTreeMap<String, crate::world::SavedLayout>>,
}

impl Checkpoint {
    fn capture(world: &World) -> Self {
        Self {
            layout: Layout::capture(world),
            launch_orders: world.launch_orders(),
            app_workspaces: world.app_workspaces.clone(),
            saved_layouts: world.saved_layouts.clone(),
        }
    }

    // Charge shared maps in full for each retained snapshot. B-tree nodes
    // have spare slots, so account for spare capacity and child links too.
    fn bytes(&self) -> usize {
        fn map<K, V>(entries: &BTreeMap<K, V>) -> usize {
            if entries.is_empty() {
                return 0;
            }
            (entries.len() * 3 + 11) * (size_of::<(K, V)>() + size_of::<usize>())
        }
        size_of::<Self>()
            + self
                .layout
                .workspaces
                .iter()
                .map(|ws| {
                    size_of::<Workspace>()
                        + ws.name.capacity()
                        + ws.tree.heap_bytes()
                        + ws.tabs.capacity() * size_of::<crate::world::TabGroup>()
                        + ws.tabs.iter().map(|g| g.heap_bytes()).sum::<usize>()
                })
                .sum::<usize>()
            + map(&self.layout.windows)
            + map(&self.layout.active)
            + map(&self.launch_orders)
            + self.launch_orders.values().map(|order| order.heap_bytes()).sum::<usize>()
            + map(&self.app_workspaces)
            + self.app_workspaces.iter().map(|(k, v)| k.capacity() + v.capacity()).sum::<usize>()
            + map(&self.saved_layouts)
            + self.saved_layouts.iter().map(|(k, v)| k.capacity() + v.heap_bytes()).sum::<usize>()
    }
}

#[derive(Clone, Debug)]
struct HistoryContext {
    config: crate::config::Config,
    monitors: Vec<crate::world::Monitor>,
    identities: BTreeMap<WindowId, Availability>,
    native_fullscreen: Option<(WindowId, MonitorId)>,
    fullscreen_presenters: BTreeMap<MonitorId, WindowId>,
    game_sessions: BTreeMap<WindowId, crate::gaming::Game>,
}

const MAX_EDITS: usize = 20;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryStep {
    Undo,
    Redo,
}

#[derive(Clone, Debug)]
struct Edit {
    before: Checkpoint,
    after: Checkpoint,
    label: String,
    resize_key: Option<crate::config::KeyChord>,
    bytes: usize,
}

/// Entries before the cursor can be undone, entries after it can be redone.
/// Every edit shares one set of live window identities and display constraints.
#[derive(Clone, Debug, Default)]
pub struct LayoutUndo {
    edits: VecDeque<Edit>,
    cursor: usize,
    context: Option<HistoryContext>,
}

impl LayoutUndo {
    pub fn clear(&mut self) {
        self.edits.clear();
        self.cursor = 0;
        self.context = None;
    }
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
    pub fn observe(&mut self, event: &Event) {
        if Self::invalidates(event) {
            self.clear();
        }
    }
    pub fn invalidates(event: &Event) -> bool {
        matches!(
            event,
            Event::WindowSuspended { .. }
                | Event::DialogResumed { .. }
                | Event::ConfigChanged(_)
                | Event::MonitorsChanged(_)
                | Event::PlacementRejected(_)
                | Event::NativeFullscreen { .. }
                | Event::GamesChanged(_)
                | Event::Command(
                    Command::Close
                        | Command::Exec(_)
                        | Command::Ignore
                        | Command::Restart
                        | Command::Restore
                        | Command::Exit
                )
        )
    }
    pub fn record(&mut self, before: &World, after: &World, label: &str) -> bool {
        self.record_edit(before, after, label, None)
    }
    pub fn record_edit(
        &mut self,
        before: &World,
        after: &World,
        label: &str,
        resize: Option<(crate::config::KeyChord, bool)>,
    ) -> bool {
        self.reconcile(before);
        if !Layout::changed(before, after) {
            return false;
        }
        self.context.get_or_insert_with(|| HistoryContext {
            config: before.config.clone(),
            monitors: before.monitors.clone(),
            identities: before.windows.iter().map(|(&id, w)| (id, Availability::from(w))).collect(),
            native_fullscreen: before.native_fullscreen,
            fullscreen_presenters: before.fullscreen_presenters.clone(),
            game_sessions: before.games.sessions.clone(),
        });
        if !self.compatible(after) {
            self.clear();
            return false;
        }
        let extending = self.cursor == self.edits.len()
            && resize.is_some_and(|(key, repeated)| {
                repeated
                    && self.edits.back().is_some_and(|edit| {
                        edit.resize_key == Some(key) && edit.after.layout.focused == before.focused
                    })
            });
        self.edits.truncate(self.cursor);
        let first = if extending {
            self.edits.pop_back().expect("matching resize").before
        } else {
            Checkpoint::capture(before)
        };
        let last = Checkpoint::capture(after);
        let bytes = first.bytes() + last.bytes() + label.len();
        if bytes > HISTORY_BYTES {
            self.clear();
            return false;
        }
        self.edits.push_back(Edit {
            before: first,
            after: last,
            label: label.into(),
            resize_key: resize.map(|(k, _)| k),
            bytes,
        });
        let mut total: usize = self.edits.iter().map(|e| e.bytes).sum();
        while self.edits.len() > MAX_EDITS || total > HISTORY_BYTES {
            total -= self.edits.pop_front().expect("nonempty history").bytes;
        }
        self.cursor = self.edits.len();
        true
    }

    fn compatible(&self, world: &World) -> bool {
        self.context.as_ref().is_none_or(|saved| {
            saved.config == world.config
                && saved.monitors == world.monitors
                && saved.native_fullscreen == world.native_fullscreen
                && saved.fullscreen_presenters == world.fullscreen_presenters
                && saved.game_sessions == world.games.sessions
                && saved.identities.len() == world.windows.len()
                && world
                    .windows
                    .iter()
                    .all(|(id, w)| saved.identities.get(id) == Some(&Availability::from(w)))
        })
    }
    pub fn reconcile(&mut self, world: &World) {
        if !self.compatible(world) {
            self.clear();
        }
    }
    fn unavailable(&self, world: &World, session_suspended: bool) -> Option<&'static str> {
        if session_suspended {
            Some("Windows session is suspended")
        } else if world.borrowed_window().is_some() {
            Some("Return the borrowed window before changing layout history")
        } else if world.paused {
            Some("Resume Moon before changing the layout")
        } else if world.windows.values().any(|w| w.suspended) {
            Some("Restore suspended windows before changing the layout")
        } else if !self.compatible(world) {
            Some("Desktop changed. Layout history is unavailable.")
        } else {
            None
        }
    }
    fn previous(&self) -> Option<&Edit> {
        self.cursor.checked_sub(1).and_then(|i| self.edits.get(i))
    }
    pub fn status(&self, world: &World, session_suspended: bool) -> UndoStatus {
        let blocked = self.unavailable(world, session_suspended);
        let previous = self.previous();
        let reason = blocked.or_else(|| previous.is_none().then_some("No layout change to undo"));
        UndoStatus {
            available: reason.is_none(),
            label: previous.map(|edit| edit.label.clone()),
            redo_label: if blocked.is_none() {
                self.edits.get(self.cursor).map(|edit| edit.label.clone())
            } else {
                None
            },
            reason: reason.map(str::to_owned),
        }
    }
    pub fn transition(&self, world: &World) -> Result<Transition, String> {
        self.step(world, HistoryStep::Undo)
    }

    /// Advance only once the daemon has durably committed the returned revision.
    pub fn committed(&mut self, step: HistoryStep) {
        match step {
            HistoryStep::Undo => self.cursor = self.cursor.saturating_sub(1),
            HistoryStep::Redo => self.cursor = (self.cursor + 1).min(self.edits.len()),
        }
    }
    pub fn step(&self, world: &World, step: HistoryStep) -> Result<Transition, String> {
        if let Some(reason) = self.unavailable(world, false) {
            return Err(reason.into());
        }
        let checkpoint = match step {
            HistoryStep::Undo => &self.previous().ok_or("No layout change to undo")?.before,
            HistoryStep::Redo => {
                &self.edits.get(self.cursor).ok_or("No layout change to redo")?.after
            }
        };
        if !checkpoint.layout.windows.keys().eq(world.windows.keys())
            || world.windows.values().any(|w| w.suspended)
        {
            return Err("Window availability changed. Layout history is unavailable.".into());
        }
        let mut next = world.clone();
        next.revision = next.revision.saturating_add(1);
        next.workspaces = checkpoint.layout.workspaces.clone();
        next.active = checkpoint.layout.active.clone();
        next.focused = checkpoint.layout.focused;
        next.active_monitor = checkpoint.layout.active_monitor;
        // A swap may move two windows of the same application. Restore its exact
        // pre-edit choice instead of letting window ID order choose a workspace.
        next.app_workspaces = checkpoint.app_workspaces.clone();
        next.saved_layouts = checkpoint.saved_layouts.clone();
        next.undo_launches(&checkpoint.launch_orders);
        for (&id, saved) in &checkpoint.layout.windows {
            let window = next.windows.get_mut(&id).expect("matched window set");
            let workspace_changed = window.workspace != saved.workspace;
            let geometry_changed = workspace_changed
                || window.floating != saved.floating
                || window.fullscreen != saved.fullscreen
                || window.floating_rect != saved.floating_rect;
            window.workspace = saved.workspace;
            window.placement = saved.placement;
            window.floating = saved.floating;
            window.pinned = saved.pinned;
            window.scratchpad = saved.scratchpad;
            window.explicit_floating = saved.explicit_floating;
            // Undo requests a native move. A dialog's current HWND can still
            // be at the position being undone until that request is acknowledged.
            window.native_dialog_geometry = saved.native_dialog_geometry && !geometry_changed;
            window.fullscreen = saved.fullscreen;
            window.floating_rect = saved.floating_rect;
            window.info.monitor = next.workspaces[saved.workspace.index()].monitor;
            if Some(id) == next.focused {
                window.last_focus = next.revision;
            }
        }
        next.reconcile_minimums(world);
        next.check()?;
        let plan = next.plan();
        Ok(Transition { world: next, plan })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::WindowAction,
        config::Config,
        geometry::{Axis, Direction},
        protocol::{Request, RequestAction, WindowTarget, check_generation},
        world::{Monitor, WindowInfo, reduce},
    };
    fn fixture() -> World {
        let mut world = World::new(
            Config::default(),
            vec![Monitor {
                id: MonitorId(1),
                name: "fixture".into(),
                bounds: Rect::new(0, 0, 1920, 1080),
                work_area: Rect::new(0, 0, 1920, 1040),
                scale: 1.0,
            }],
        )
        .unwrap();
        for id in 1..=3 {
            world = reduce(
                &world,
                Event::WindowAdded(WindowInfo {
                    id: WindowId(id),
                    process_id: id as u32 + 10,
                    process: "fixture.exe".into(),
                    class: "Fixture".into(),
                    title: format!("Document {id}"),
                    rect: Rect::new(50, 60, 400, 300),
                    monitor: MonitorId(1),
                }),
            )
            .unwrap()
            .world;
        }
        world
    }
    fn action(world: &World, id: u64, action: WindowAction) -> Transition {
        reduce(world, Event::WindowAction { id: WindowId(id), action }).unwrap()
    }
    fn births(world: &World) -> BTreeMap<WindowId, u64> {
        world.windows.keys().map(|&id| (id, 134391580679147114 + id.0)).collect()
    }

    #[test]
    fn capturing_a_workspace_keeps_every_eligible_tab_in_stable_order() {
        let mut world =
            reduce(&fixture(), Event::GroupTabs { source: WindowId(3), target: WindowId(2) })
                .unwrap()
                .world;
        for selected in [3, 2] {
            world = action(&world, selected, WindowAction::Focus).world;
            let status = LayoutUndo::default().status(&world, false);
            let view = catalog(&world, &births(&world), "test".into(), false, status);
            for (index, item) in view.windows.iter().enumerate() {
                assert_eq!(item.tile_index, Some(index));
                assert!(item.state.can_capture_app);
                assert_eq!(item.state.can_drop, index == 0 || item.id == selected.to_string());
            }
        }
    }

    #[test]
    fn catalog_reports_tree_order_and_omits_floating_windows_from_it() {
        let world = action(&fixture(), 2, WindowAction::Float).world;
        let world = action(&world, 3, WindowAction::Focus).world;
        let world = reduce(&world, Event::Command(Command::Move(Direction::Left))).unwrap().world;
        let status = LayoutUndo::default().status(&world, false);
        let view = catalog(&world, &births(&world), "test".into(), false, status);
        let order: Vec<_> =
            view.windows.iter().map(|item| (item.id.as_str(), item.tile_index)).collect();
        assert_eq!(order, [("1", Some(1)), ("2", None), ("3", Some(0))]);
    }

    #[test]
    fn pin_and_scratchpad_actions_update_catalog_and_roundtrip_through_undo() {
        let mut world = fixture();
        let id = 1;
        let mut undo = LayoutUndo::default();
        let devices = births(&world);
        for (edit, pinned, stashed, shown) in [
            (WindowAction::Pin, true, false, false),
            (WindowAction::Unpin, false, false, false),
            (WindowAction::ScratchpadStash, false, true, false),
            (WindowAction::ScratchpadShow, false, true, true),
            (WindowAction::ScratchpadHide, false, true, false),
            (WindowAction::ScratchpadRelease, false, false, false),
        ] {
            let label = edit.layout_label().unwrap();
            let step = action(&world, id, edit);
            assert!(undo.record(&world, &step.world, label));
            let catalog_state = |suspended| {
                let status = undo.status(&step.world, suspended);
                catalog(&step.world, &devices, "test".into(), suspended, status)
                    .windows
                    .remove(0)
                    .state
            };
            let state = catalog_state(false);
            assert_eq!(
                (state.pinned, state.scratchpad, state.scratchpad_shown),
                (pinned, stashed, shown)
            );
            assert_eq!(state.visible, !stashed || shown);
            assert_eq!(state.can_pin, !stashed);
            assert_eq!(state.can_stash, !pinned);
            if shown {
                assert_eq!(step.plan.focus, Some(WindowId(id)));
            }
            let suspended = catalog_state(true);
            assert!(!suspended.can_stash && !suspended.can_pin && !suspended.visible);
            let restored = undo.transition(&step.world).unwrap();
            assert_eq!(restored.plan, world.plan());
            assert_eq!(restored.world.app_workspaces, world.app_workspaces);
            assert_eq!(Layout::capture(&restored.world), Layout::capture(&world));
            world = step.world;
        }
    }
    #[test]
    fn toggling_rules_affects_new_placements_and_live_matches_but_not_admission_history() {
        let source = "[[rules]]\ncommands=['set-floating','move-to-workspace 2']\ngame-mode='never'\nmatches=[{process={equals='AppOne'}}]\n";
        let enabled = Config::load(source).unwrap();
        let disabled = Config::load(&format!("{source}enabled=false\n")).unwrap();
        let mut w = World::new(enabled.clone(), fixture().monitors).unwrap();
        let mut info = fixture().windows[&WindowId(1)].info.clone();
        info.process = "AppOne".into();
        let add = |world: &World, id| {
            let mut next = info.clone();
            next.id = WindowId(id);
            reduce(world, Event::WindowAdded(next)).unwrap().world
        };
        let inspect = |w: &World| {
            catalog(w, &births(w), "1:1".into(), false, LayoutUndo::default().status(w, false))
        };
        w = add(&w, 1);
        let original = inspect(&w);
        assert_eq!(original.windows[0].rules.len(), 1);
        assert!(original.windows[0].state.floating);
        assert_eq!(original.windows[0].workspace, "2");
        assert!(w.config.game_rule("AppOne", "", "").is_some());
        w = reduce(&w, Event::ConfigChanged(Box::new(disabled))).unwrap().world;
        assert_eq!(w.config.game_rule("AppOne", "", ""), None);
        w = add(&w, 2);
        let now = inspect(&w);
        assert!(now.windows.iter().all(|item| item.rules.is_empty()));
        assert_eq!(now.windows[0].placement, original.windows[0].placement);
        assert!(!now.windows[1].state.floating);
        assert_eq!(now.windows[1].workspace, "1");
        w = reduce(&w, Event::ConfigChanged(Box::new(enabled))).unwrap().world;
        w = add(&w, 3);
        assert!(w.windows[&WindowId(3)].floating);
        assert_eq!(inspect(&w).windows[2].workspace, "2");
    }
    #[test]
    fn catalog_and_undo_distinguish_manual_overrides_from_admission() {
        use crate::world::{ModeChange, WorkspaceChange};
        let original = fixture();
        let id = WindowId(1);
        let moved = action(
            &original,
            1,
            WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
        )
        .world;
        let floated = action(&moved, 1, WindowAction::Float).world;
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&moved, &floated, "Float window"));
        let catalog = catalog(
            &floated,
            &births(&floated),
            "test".into(),
            false,
            undo.status(&floated, false),
        );
        assert_eq!(
            catalog.windows[0].placement,
            PlacementReason {
                workspace_change: Some(WorkspaceChange::Manual),
                mode_change: Some(ModeChange::Manual),
                ..original.windows[&id].placement
            }
        );
        let restored = undo.transition(&floated).unwrap().world;
        assert_eq!(restored.windows[&id].placement, moved.windows[&id].placement);
        assert_eq!(restored.windows[&id].placement.mode_change, None);
    }
    #[test]
    fn typed_actions_activate_containing_workspace_without_refocusing_unrelated_moves() {
        let before = fixture();
        let moved = action(
            &before,
            1,
            WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
        );
        assert_eq!(moved.world.focused, before.focused);
        assert_eq!(moved.world.active, before.active);
        assert_eq!(moved.world.windows[&WindowId(1)].workspace, WorkspaceId(1));
        assert!(!moved.plan.placements.iter().find(|p| p.id == WindowId(1)).unwrap().visible);
        let focused = action(&moved.world, 1, WindowAction::Focus);
        assert_eq!(focused.world.active[&MonitorId(1)], WorkspaceId(1));
        assert_eq!(focused.plan.focus, Some(WindowId(1)));
        assert_eq!(focused.world.workspaces[1].tree, moved.world.workspaces[1].tree);
        let again = action(&focused.world, 1, WindowAction::Focus);
        assert_eq!(again.world.active, focused.world.active);
        assert_eq!(again.plan.focus, Some(WindowId(1)));
        let floating = action(&focused.world, 2, WindowAction::Float);
        assert!(floating.world.windows[&WindowId(2)].floating);
        assert_eq!(floating.world.focused, Some(WindowId(1)));
        let tiled = action(&floating.world, 2, WindowAction::Tile);
        assert!(!tiled.world.windows[&WindowId(2)].floating);
        assert_eq!(tiled.world.focused, Some(WindowId(1)));
        let followed = action(
            &tiled.world,
            2,
            WindowAction::MoveToWorkspace { workspace: "3".into(), follow: true },
        );
        assert_eq!(followed.world.active[&MonitorId(1)], WorkspaceId(2));
        assert_eq!(followed.world.focused, Some(WindowId(2)));
    }
    #[test]
    fn guarded_identity_rejects_restarts_revisions_recycled_windows_and_unsafe_numbers() {
        let world = fixture();
        let target = WindowTarget {
            id: "1".into(),
            process_id: "11".into(),
            process_birth: "134391580679147115".into(),
        };
        assert!(
            check_generation(
                "20:134391580679147114",
                &world.revision.to_string(),
                "20:134391580679147114",
                world.revision
            )
            .is_ok()
        );
        assert!(
            check_generation(
                "20:134391580679147114",
                &world.revision.to_string(),
                "21:134391580679147115",
                world.revision
            )
            .is_err()
        );
        assert!(check_generation("20:1", "2", "20:1", world.revision).is_err());
        assert_eq!(
            target.check(&world, 134391580679147115, 11, 134391580679147115),
            Ok(WindowId(1))
        );
        for (recorded, owner, birth) in [
            (9, 11, 134391580679147115),
            (134391580679147115, 12, 134391580679147115),
            (134391580679147115, 11, 9),
        ] {
            assert!(target.check(&world, recorded, owner, birth).is_err());
        }
        let base = serde_json::json!({"version":1,"id":1,"method":"window","generation":"20:134391580679147114","revision":world.revision.to_string(),"target":target,"action":{"type":"focus"}});
        let parsed = Request::parse(&base.to_string()).unwrap();
        assert!(matches!(parsed.action, RequestAction::Window { .. }));
        for (field, value) in [
            ("id", serde_json::json!(1)),
            ("process_birth", serde_json::json!(134391580679147115_u64)),
            ("process_id", serde_json::json!("4294967296")),
        ] {
            let mut bad = base.clone();
            bad["target"][field] = value;
            assert!(Request::parse(&bad.to_string()).is_err());
        }
        for bad_action in [
            serde_json::json!({"type":"exec","command":"unsafe"}),
            serde_json::json!({"type":"focus","extra":true}),
            serde_json::json!({"type":"move-to-workspace","workspace":"2"}),
        ] {
            let mut bad = base.clone();
            bad["action"] = bad_action;
            assert!(Request::parse(&bad.to_string()).is_err());
        }
        for action in ["pause", "reload", "restore"] {
            assert!(Request::parse(&serde_json::json!({"version":1,"id":1,"method":"control","generation":"20:1","revision":"3","action":action}).to_string()).is_ok());
        }
        assert!(Request::parse(r#"{"version":1,"id":1,"method":"control","generation":"20:1","revision":"3","action":"exec"}"#).is_err());
    }
    #[test]
    fn catalog_uses_planned_hidden_geometry_exact_tokens_and_current_rule_conditions() {
        let mut world = fixture();
        world = action(
            &world,
            1,
            WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
        )
        .world;
        world.config.rules.push(crate::config::Rule {
            enabled: true,
            game_mode: None,
            commands: vec!["set-floating".into()],
            matches: vec![
                crate::config::WindowMatch {
                    process: Some(Matcher {
                        equals: Some("FIXTURE.EXE".into()),
                        regex: None,
                        not_regex: None,
                    }),
                    title: Some(Matcher {
                        equals: None,
                        regex: Some("Document 1$".into()),
                        not_regex: None,
                    }),
                    class: None,
                },
                crate::config::WindowMatch {
                    class: Some(Matcher {
                        equals: Some("Other".into()),
                        regex: None,
                        not_regex: None,
                    }),
                    ..Default::default()
                },
            ],
        });
        let plan = world.plan();
        let id = WindowId(1);
        world.windows.get_mut(&id).unwrap().info.rect = Rect::new(-32000, 0, 1, 1);
        let mut undo = LayoutUndo::default();
        let result = catalog(
            &world,
            &births(&world),
            "10:134391580679147114".into(),
            false,
            undo.status(&world, false),
        );
        let item = result.windows.iter().find(|w| w.id == "1").unwrap();
        assert_eq!(item.rect, plan.placements.iter().find(|p| p.id == id).unwrap().rect);
        assert!(!item.state.visible);
        assert!(item.state.can_drop);
        assert_eq!(item.process_birth, "134391580679147115");
        assert_eq!(item.rules.len(), 1);
        assert!(item.rules[0].matches[0].matched);
        assert!(!item.rules[0].matches[1].matched);
        assert!(item.rules[0].matches[0].conditions.iter().all(|c| c.matched));
        assert_eq!(result.workspaces[1].bounds, world.monitors[0].work_area);
        let suspended =
            catalog(&world, &births(&world), "10:1".into(), true, undo.status(&world, true));
        assert!(suspended.windows.iter().all(|w| !w.state.can_drop));
        world.paused = true;
        let paused =
            catalog(&world, &births(&world), "10:1".into(), false, undo.status(&world, false));
        assert_eq!(paused.windows[0].rect, item.rect);
        assert!(paused.windows.iter().all(|w| !w.state.can_drop));
        assert!(!paused.undo.available);
        undo.clear();
    }
    #[test]
    fn catalog_bounds_large_metadata_and_reports_truncation() {
        let mut world = fixture();
        for window in world.windows.values_mut() {
            window.info.title = "雪\u{0001}".repeat(5000);
        }
        let result = catalog(
            &world,
            &births(&world),
            "10:1".into(),
            false,
            LayoutUndo::default().status(&world, false),
        );
        assert!(result.truncated);
        assert_eq!(result.total_windows, 3);
        assert!(result.windows.iter().all(|w| w.title.chars().count() <= 1024));
        assert!(serde_json::to_vec(&result).unwrap().len() <= MAX_CATALOG_BYTES);
    }
    #[test]
    fn history_round_trips_split_held_resize_and_swap_without_replaying_effects() {
        use crate::world::DropZone;
        let mut history = LayoutUndo::default();
        let initial = fixture();
        let drop = |zone| Event::TileDrop { id: WindowId(3), target: WindowId(1), zone };
        let split = reduce(&initial, drop(DropZone::Bottom)).unwrap().world;
        assert!(history.record(&initial, &split, "Split"));
        let chord = crate::config::parse_chord("alt+shift+j").unwrap();
        let mut resized = split.clone();
        for repeated in [false, true, true] {
            let next = reduce(
                &resized,
                Event::Command(Command::Resize { axis: Axis::Vertical, delta: 0.04 }),
            )
            .unwrap()
            .world;
            assert!(history.record_edit(&resized, &next, "Resize", Some((chord, repeated))));
            resized = next;
        }
        let swapped = reduce(&resized, drop(DropZone::Center)).unwrap().world;
        assert!(history.record(&resized, &swapped, "Swap"));
        assert_eq!(history.edits.len(), 3);
        let mut current = swapped.clone();
        for (step, expected) in [
            (HistoryStep::Undo, &resized),
            (HistoryStep::Undo, &split),
            (HistoryStep::Undo, &initial),
            (HistoryStep::Redo, &split),
            (HistoryStep::Redo, &resized),
            (HistoryStep::Redo, &swapped),
        ] {
            let next = history.step(&current, step).unwrap();
            assert_eq!(next.world.revision, current.revision + 1);
            assert_eq!(Layout::capture(&next.world), Layout::capture(expected));
            assert_eq!(next.world.app_workspaces, expected.app_workspaces);
            assert_eq!(next.plan, expected.plan());
            assert!(next.plan.close.is_empty() && next.plan.launch.is_empty());
            assert_eq!(
                history.step(&current, step).unwrap().world,
                next.world,
                "preparing a transition must not advance history"
            );
            history.committed(step);
            current = next.world;
        }
        assert!(history.step(&current, HistoryStep::Redo).is_err());
    }
    #[test]
    fn resize_key_released_and_pressed_again_starts_a_new_edit() {
        let mut history = LayoutUndo::default();
        let mut world = fixture();
        let key = crate::config::parse_chord("alt+shift+h").unwrap();
        for repeated in [false, true, false, true] {
            let next = reduce(
                &world,
                Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.02 }),
            )
            .unwrap()
            .world;
            assert!(history.record_edit(&world, &next, "Resize", Some((key, repeated))));
            world = next;
        }
        assert_eq!(history.edits.len(), 2);
        let first = history.transition(&world).unwrap();
        assert_eq!(
            first.plan,
            reduce(
                &fixture(),
                Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.04 })
            )
            .unwrap()
            .world
            .plan()
        );
    }

    #[test]
    fn game_protection_invalidates_replay_even_without_native_fullscreen() {
        let mut history = LayoutUndo::default();
        let initial = fixture();
        let mut world = initial.clone();
        for _ in 0..2 {
            let next = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
            assert!(history.record(&world, &next, "Float"));
            world = next;
        }
        world = history.transition(&world).unwrap().world;
        history.committed(HistoryStep::Undo);
        let mut games = crate::gaming::Games::default();
        games.sessions.insert(
            WindowId(99),
            crate::gaming::Game {
                process: "game".into(),
                process_id: 77,
                process_birth: 2000,
                monitor: MonitorId(1),
                presenting: true,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        let protected = reduce(&world, Event::GamesChanged(games)).unwrap().world;
        assert_eq!(protected.native_fullscreen, world.native_fullscreen);
        assert!(history.step(&protected, HistoryStep::Undo).is_err());
        assert!(history.step(&protected, HistoryStep::Redo).is_err());
        history.reconcile(&protected);
        assert!(history.is_empty());
    }

    #[test]
    fn history_branching_navigation_limits_and_identity_guards() {
        let mut history = LayoutUndo::default();
        let mut world = fixture();
        for i in 0..MAX_EDITS + 2 {
            let next = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
            assert!(history.record(&world, &next, &i.to_string()));
            world = next;
        }
        assert_eq!(history.edits.len(), MAX_EDITS);
        assert_eq!(history.edits.front().unwrap().label, "2");
        world = history.transition(&world).unwrap().world;
        history.committed(HistoryStep::Undo);
        let navigated = reduce(&world, Event::Command(Command::FocusNext)).unwrap().world;
        assert!(!history.record(&world, &navigated, "Focus"));
        assert!(history.status(&navigated, false).redo_label.is_some());
        assert!(history.status(&navigated, true).redo_label.is_none());
        for stale in [
            reduce(&navigated, Event::WindowRemoved(WindowId(1))).unwrap().world,
            {
                let mut copy = navigated.clone();
                copy.windows.get_mut(&WindowId(1)).unwrap().info.process_id += 1;
                copy
            },
            {
                let mut copy = navigated.clone();
                copy.monitors[0].scale = 1.5;
                copy
            },
            {
                let mut copy = navigated.clone();
                copy.config.gaps.inner += 1;
                copy
            },
            {
                let mut copy = navigated.clone();
                copy.native_fullscreen = Some((WindowId(3), MonitorId(1)));
                copy
            },
        ] {
            for step in [HistoryStep::Undo, HistoryStep::Redo] {
                assert!(history.step(&stale, step).is_err());
            }
            let mut copy = history.clone();
            copy.reconcile(&stale);
            assert!(copy.is_empty());
        }
        let branch = reduce(&navigated, Event::Command(Command::ToggleFloating)).unwrap().world;
        assert!(history.record(&navigated, &branch, "Float"));
        assert!(history.step(&branch, HistoryStep::Redo).is_err());
        assert_eq!(history.status(&branch, false).label.as_deref(), Some("Float"));
    }
    #[test]
    fn closing_a_window_retires_both_directions_before_the_same_process_reuses_its_handle() {
        let mut history = LayoutUndo::default();
        let mut world = fixture();
        for _ in 0..2 {
            let next = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
            assert!(history.record(&world, &next, "Float"));
            world = next;
        }
        world = history.step(&world, HistoryStep::Undo).unwrap().world;
        history.committed(HistoryStep::Undo);
        let status = history.status(&world, false);
        assert!(status.available && status.redo_label.is_some());

        let old = world.windows[&WindowId(1)].info.clone();
        for event in [Event::WindowRemoved(old.id), Event::WindowAdded(old)] {
            world = reduce(&world, event).unwrap().world;
            history.reconcile(&world);
        }
        assert!(history.is_empty());
        for direction in [HistoryStep::Undo, HistoryStep::Redo] {
            assert!(history.step(&world, direction).is_err());
        }
    }

    #[test]
    fn history_evicts_old_edits_by_size_and_rejects_one_oversized_edit() {
        let mut history = LayoutUndo::default();
        let mut world = fixture();
        Arc::make_mut(&mut world.app_workspaces)
            .insert("app".into(), "x".repeat(HISTORY_BYTES / 5));
        for i in 0..3 {
            let next = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
            assert!(history.record(&world, &next, &i.to_string()));
            world = next;
        }
        assert_eq!(history.edits.len(), 2);
        assert_eq!(history.edits.front().unwrap().label, "1");
        Arc::make_mut(&mut world.app_workspaces).insert("app".into(), "x".repeat(HISTORY_BYTES));
        let next = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
        assert!(!history.record(&world, &next, "Large"));
        assert!(history.is_empty());
    }

    #[test]
    fn undo_restores_layout_without_rewinding_application_metadata() {
        let before = fixture();
        let command = Command::MoveToWorkspace { workspace: "2".into(), follow: true };
        let changed = reduce(&before, Event::Command(command.clone())).unwrap().world;
        assert_eq!(changed.app_workspaces["fixture"], "2");
        let mut history = LayoutUndo::default();
        history.record(&before, &changed, command.layout_label().unwrap());
        let mut current = changed.clone();
        current.windows.get_mut(&WindowId(3)).unwrap().info.title = "New document contents".into();
        current = reduce(&current, Event::Command(Command::Workspace("3".into()))).unwrap().world;
        let restored = history.transition(&current).unwrap();
        assert_eq!(Layout::capture(&restored.world), Layout::capture(&before));
        assert_eq!(restored.world.app_workspaces["fixture"], "1");
        assert_eq!(restored.world.windows[&WindowId(3)].info.title, "New document contents");
        assert_eq!(restored.world.revision, current.revision + 1);
        assert_eq!(restored.plan.focus, before.focused);
        history.clear();
        assert!(!history.status(&restored.world, false).available);
        assert!(history.transition(&restored.world).is_err());
        let second = reduce(&changed, Event::Command(Command::ToggleFloating)).unwrap().world;
        history.record(&before, &changed, "Move window");
        history.record(&changed, &second, "Float window");
        assert_eq!(
            Layout::capture(&history.transition(&second).unwrap().world),
            Layout::capture(&changed)
        );
    }
    #[test]
    fn undo_preserves_dialog_mode_choices_and_discards_a_checkpoint_with_stale_tiles() {
        let before = fixture();
        let id = WindowId(1);
        let tiled = action(&before, id.0, WindowAction::Tile).world;
        let mut undo = LayoutUndo::default();
        undo.record(&before, &tiled, "Tile window");
        let reverted = undo.transition(&tiled).unwrap().world;
        assert_eq!(reverted.windows[&id].explicit_floating, None);

        let classified = reduce(&tiled, Event::DialogRecognized(id, None)).unwrap().world;
        assert!(!classified.windows[&id].floating);
        assert!(undo.transition(&classified).is_err());
        undo.reconcile(&classified);
        assert!(!undo.status(&classified, false).available);

        let floated = action(&classified, id.0, WindowAction::Float).world;
        undo.record(&classified, &floated, "Float window");
        let reverted = undo.transition(&floated).unwrap().world;
        assert_eq!(reverted.windows[&id].explicit_floating, Some(false));
        assert!(reverted.windows[&id].app_dialog);
        assert!(reverted.workspaces[0].tree.contains(id));
        reverted.check().unwrap();
    }

    #[test]
    fn undo_covers_resize_split_float_fullscreen_and_rejects_context_changes() {
        let before = fixture();
        for command in [
            Command::Move(Direction::Left),
            Command::Resize { axis: Axis::Horizontal, delta: 0.02 },
            Command::ToggleDirection,
            Command::ToggleFloating,
            Command::ToggleFullscreen,
        ] {
            let next = reduce(&before, Event::Command(command.clone())).unwrap().world;
            let mut history = LayoutUndo::default();
            history.record(&before, &next, command.layout_label().unwrap());
            assert!(history.status(&next, false).available, "{command:?}");
            assert_eq!(
                Layout::capture(&history.transition(&next).unwrap().world),
                Layout::capture(&before)
            );
            for event in [
                Event::WindowRemoved(WindowId(1)),
                Event::WindowSuspended { id: WindowId(1), suspended: true },
                Event::ConfigChanged(Box::new(next.config.clone())),
                Event::MonitorsChanged(next.monitors.clone()),
                Event::Command(Command::Close),
                Event::Command(Command::Exec("example".into())),
            ] {
                let mut invalidated = history.clone();
                invalidated.observe(&event);
                let changed = reduce(&next, event).unwrap().world;
                invalidated.reconcile(&changed);
                assert!(!invalidated.status(&changed, false).available);
            }
            let mut removed = next.clone();
            removed.windows.get_mut(&WindowId(1)).unwrap().info.process_id = 999;
            assert!(history.transition(&removed).is_err());
            let mut config = next.clone();
            config.config.gaps.inner += 1;
            assert!(history.transition(&config).is_err());
            assert!(!history.status(&next, true).available);
        }
    }
    #[test]
    fn undo_preserves_ignored_app_events_and_roundtrips_monitor_transfers() {
        let mut before = fixture();
        let mut monitors = before.monitors.clone();
        monitors.push(Monitor {
            id: MonitorId(2),
            name: "secondary".into(),
            bounds: Rect::new(1920, 0, 1600, 900),
            work_area: Rect::new(1920, 0, 1600, 860),
            scale: 1.25,
        });
        before = reduce(&before, Event::MonitorsChanged(monitors)).unwrap().world;
        let command = Command::MoveToMonitor(Direction::Right);
        let changed = reduce(&before, Event::Command(command.clone())).unwrap().world;
        let mut history = LayoutUndo::default();
        history.record(&before, &changed, command.layout_label().unwrap());
        assert!(history.status(&changed, false).available);
        let ignored = Event::WindowAdded(WindowInfo {
            id: WindowId(99),
            process_id: 99,
            process: "moon-settings".into(),
            class: "Settings".into(),
            title: "Desktop overview".into(),
            rect: Rect::new(20, 20, 800, 600),
            monitor: MonitorId(1),
        });
        history.observe(&ignored);
        let after = reduce(&changed, ignored).unwrap().world;
        assert!(!after.windows.contains_key(&WindowId(99)));
        history.reconcile(&after);
        assert!(history.status(&after, false).available);
        assert_eq!(
            Layout::capture(&history.transition(&after).unwrap().world),
            Layout::capture(&before)
        );
        let same_workspace = action(
            &fixture(),
            1,
            WindowAction::MoveToWorkspace { workspace: "1".into(), follow: true },
        );
        assert_eq!(same_workspace.world.focused, Some(WindowId(1)));
    }

    #[test]
    fn unavailable_target_requests_leave_the_source_world_unchanged() {
        let mut world = fixture();
        let saved = world.clone();
        assert!(
            reduce(&world, Event::WindowAction { id: WindowId(999), action: WindowAction::Focus })
                .is_err()
        );
        assert_eq!(world, saved);
        world.paused = true;
        assert!(
            reduce(&world, Event::WindowAction { id: WindowId(1), action: WindowAction::Float })
                .is_err()
        );
        world.paused = false;
        world.windows.get_mut(&WindowId(1)).unwrap().suspended = true;
        assert!(
            reduce(&world, Event::WindowAction { id: WindowId(1), action: WindowAction::Focus })
                .is_err()
        );
    }
}

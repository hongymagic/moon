//! Single-writer state machine. Every OS effect is described by a Plan.
mod borrow;
mod launch;
mod minimum;
pub use minimum::SizeConflict;
mod overlays;
mod tabs;
pub use tabs::TabGroup;
mod preferences;
pub use preferences::SavedPlacement;

pub(crate) use launch::LaunchOrder;
use launch::Reservations;
pub use launch::SavedLayout;

use crate::{
    command::Command,
    config::Config,
    geometry::{Axis, Direction, Edges, Point, Rect, Size},
    ids::{MonitorId, WindowId, WorkspaceId},
    tree::Tree,
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    pub id: MonitorId,
    pub name: String,
    pub bounds: Rect,
    pub work_area: Rect,
    pub scale: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub process_id: u32,
    pub process: String,
    pub class: String,
    pub title: String,
    pub rect: Rect,
    pub monitor: MonitorId,
}

/// Admission facts survive title changes and config reloads. Ordinals are one-based
/// positions in the effective configuration *at admission*. No user text is stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlacementReason {
    pub initial_workspace: Option<usize>,
    pub workspace_source: WorkspaceSource,
    pub workspace_rule: Option<usize>,
    pub initial_floating: Option<bool>,
    pub mode_source: ModeSource,
    pub mode_rule: Option<usize>,
    pub workspace_change: Option<WorkspaceChange>,
    pub mode_change: Option<ModeChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_conflict: Option<SizeConflict>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceSource {
    #[default]
    Unknown,
    ActiveWorkspace,
    AppHistory,
    InvokingDialog,
    WorkspaceLaunch,
    Rule,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModeSource {
    #[default]
    Unknown,
    Tiled,
    Remembered,
    Dialog,
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceChange {
    Manual,
    WorkspaceRemoved,
    WorkspaceLaunch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModeChange {
    Manual,
    PlacementRefused,
    Dialog,
}

struct RuleCommand {
    number: usize,
    command: Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scratchpad {
    pub shown: bool,
    last_used: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub info: WindowInfo,
    #[serde(default)]
    pub placement: PlacementReason,
    pub workspace: WorkspaceId,
    pub floating: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratchpad: Option<Scratchpad>,
    /// Session-only. A restored window or an Undo after release needs a new name.
    #[serde(skip)]
    pub scratchpad_name: Option<String>,
    /// An ownerless application dialog still participates in Moon workspaces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_dialog: bool,
    /// Last explicit float/tile choice from an admission rule or user command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_floating: Option<bool>,
    /// A visible native frame is authoritative until Moon explicitly requests a
    /// move, a resize, or restoration of the former tile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_dialog_geometry: bool,
    pub fullscreen: bool,
    #[serde(default)]
    pub suspended: bool,
    pub original_rect: Rect,
    pub floating_rect: Rect,
    pub last_focus: u64,
}
impl WindowState {
    fn visible_in_layout(&self, workspace_visible: bool, tile: WindowId) -> bool {
        self.pinned
            || (workspace_visible
                && tile == self.info.id
                && self.scratchpad.is_none_or(|s| s.shown))
    }

    pub fn requested_dialog_frame(&self, live: Rect, area: Rect) -> Option<Rect> {
        if !self.native_dialog_geometry
            || !self.app_dialog
            || !self.floating
            || self.fullscreen
            || self.explicit_floating.is_some()
        {
            return None;
        }
        // An older pending placement can catch up after a verified application
        // resize. Its echo must not erase the more recent in-bounds observation.
        let requested = if live == self.floating_rect && self.info.rect != self.floating_rect {
            self.info.rect
        } else {
            live
        };
        (!requested.is_empty() && requested == requested.clamped_within(&area)).then_some(requested)
    }

    fn remap_floating_rect(&mut self, from: Rect, to: Rect) {
        if from != to {
            self.native_dialog_geometry = false;
        }
        self.floating_rect = if self.app_dialog {
            dialog_rect(self.floating_rect, to)
        } else {
            self.floating_rect.remapped(&from, &to)
        };
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub monitor: MonitorId,
    pub tree: Tree,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TabGroup>,
    pub focused: Option<WindowId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub config: Config,
    pub monitors: Vec<Monitor>,
    pub workspaces: Vec<Workspace>,
    pub windows: BTreeMap<WindowId, WindowState>,
    pub active: BTreeMap<MonitorId, WorkspaceId>,
    pub focused: Option<WindowId>,
    pub active_monitor: MonitorId,
    #[serde(skip)]
    loan: Option<borrow::Loan>,
    // A measured minimum belongs to a live window, never a saved split.
    #[serde(skip)]
    minimums: BTreeMap<WindowId, Size>,
    pub paused: bool,
    #[serde(default)]
    pub native_fullscreen: Option<(WindowId, MonitorId)>,
    /// Visible native fullscreen presenters, including monitors without keyboard focus.
    #[serde(default)]
    pub fullscreen_presenters: BTreeMap<MonitorId, WindowId>,
    // The daemon validates saved session identities before applying restart effects.
    #[serde(default)]
    pub games: crate::gaming::Games,
    pub mode: String,
    pub revision: u64,
    // App placement history outlives the recovery journal and is stored separately.
    #[serde(skip)]
    pub app_workspaces: Arc<BTreeMap<String, String>>,
    /// Portable layouts and live launches have separate lifetimes from recovery.
    #[serde(skip)]
    pub saved_layouts: Arc<BTreeMap<String, SavedLayout>>,
    #[serde(skip)]
    pub saved_placements: Arc<BTreeMap<String, SavedPlacement>>,
    #[serde(skip)]
    reservations: BTreeMap<WorkspaceId, Reservations>,
    // Preserve automatic assignments across a temporarily disconnected display.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    disconnected_workspaces: BTreeMap<String, MonitorId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DropZone {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}
impl DropZone {
    fn edge(self) -> Option<Direction> {
        match self {
            Self::Center => None,
            Self::Left => Some(Direction::Left),
            Self::Right => Some(Direction::Right),
            Self::Top => Some(Direction::Up),
            Self::Bottom => Some(Direction::Down),
        }
    }
    /// Use pixel centers and normalized edge distances so opposite quarter bands
    /// are symmetric on portrait and landscape monitors. Horizontal wins ties.
    pub fn at(rect: Rect, point: Point) -> Option<Self> {
        let x = i64::from(point.x) - i64::from(rect.x);
        let y = i64::from(point.y) - i64::from(rect.y);
        let w = i64::from(rect.width);
        let h = i64::from(rect.height);
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return None;
        }
        let dx = 2 * x.min(w - 1 - x) + 1;
        let dy = 2 * y.min(h - 1 - y) + 1;
        Some(if 2 * dx >= w && 2 * dy >= h {
            Self::Center
        } else if dx * h <= dy * w {
            if 2 * x < w { Self::Left } else { Self::Right }
        } else if 2 * y < h {
            Self::Top
        } else {
            Self::Bottom
        })
    }
}
#[derive(Clone, Debug)]
pub enum Event {
    WindowAdded(WindowInfo),
    /// The invoking monitor determines the default workspace, even when an app
    /// creates its dialog on a different display.
    DialogAdded {
        info: WindowInfo,
        monitor: MonitorId,
        /// Whether the native application has activated this dialog.
        activate: bool,
    },
    /// A settled tile may have been resized by its application before recognition.
    DialogRecognized(WindowId, Option<Rect>),
    WindowRemoved(WindowId),
    WindowFocused(WindowId),
    WindowChanged(WindowInfo),
    /// A visible, uncloaked dialog can finish measuring while virtual desktop
    /// membership is still settling.
    VisibleDialogChanged(WindowInfo),
    WindowSuspended {
        id: WindowId,
        suspended: bool,
    },
    DialogResumed {
        id: WindowId,
        frame: Rect,
    },
    NativeFullscreen {
        foreground: Option<(WindowId, MonitorId)>,
        presenters: BTreeMap<MonitorId, WindowId>,
        games: crate::gaming::Games,
    },
    GamesChanged(crate::gaming::Games),
    /// Only an explicit workspace selection can start a launch.
    LaunchWorkspace(String),
    /// Normalized process stem of a failed or expired reservation.
    LaunchFailed(String),
    PlacementRejected(WindowId),
    SizeRefused {
        id: WindowId,
        target: Rect,
        actual: Size,
    },
    MinimumReleased(WindowId),
    GroupTabs {
        source: WindowId,
        target: WindowId,
    },
    TileDrop {
        id: WindowId,
        target: WindowId,
        zone: DropZone,
    },
    MonitorsChanged(Vec<Monitor>),
    Command(Command),
    WindowAction {
        id: WindowId,
        action: crate::command::WindowAction,
    },
    ConfigChanged(Box<Config>),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub id: WindowId,
    pub rect: Rect,
    pub visible: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked_tab: bool,
    pub fullscreen: bool,
    pub floating: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Control {
    Reload,
    Restart,
    Exit,
    Restore,
    StartGame,
    EndGame,
    CheatSheet,
    Settings,
    Overview,
    Undo,
    Redo,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub placements: Vec<Placement>,
    pub focus: Option<WindowId>,
    pub close: Vec<WindowId>,
    pub launch: Vec<String>,
    pub control: Option<Control>,
}
/// Final frames from one speculative layout. Keep `rect` for older IPC clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DropFrames {
    pub rect: Rect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_rect: Option<Rect>,
}

impl Plan {
    pub fn drop_frames(
        &self,
        source: WindowId,
        target: WindowId,
        zone: DropZone,
    ) -> Option<DropFrames> {
        let frame = |id| self.placements.iter().find(|p| p.id == id).map(|p| p.rect);
        Some(DropFrames {
            rect: frame(source)?,
            return_rect: if zone == DropZone::Center { Some(frame(target)?) } else { None },
        })
    }
}

#[derive(Clone, Debug)]
pub struct Transition {
    pub world: World,
    pub plan: Plan,
}

impl Transition {
    /// Fold an activation observed during admission or restore into the same
    /// placement plan. Never hide the foreground window first or replay focus.
    pub fn observe_opening_foreground(&mut self, previous: &World, id: WindowId) {
        // The shell can report a visible foreground window off the current
        // desktop briefly after it opens. Retain the logical fallback without
        // activating it while the application still has native focus.
        if previous.focused == Some(id) && self.world.windows.get(&id).is_some_and(|w| w.suspended)
        {
            self.plan.focus = None;
            return;
        }
        // An unrelated discovery must not follow the old foreground window
        // back to a workspace the user just left.
        if previous.windows.get(&id).is_some_and(|w| !w.suspended)
            || self.world.paused
            || self.world.games.foreground.is_some()
            || self.world.game_protected(id)
            || self.world.windows.get(&id).is_some_and(|w| {
                w.workspace != self.world.current_workspace()
                    && previous.pending_window(&w.info).is_some()
            })
        {
            return;
        }
        if self.world.focused != Some(id) && self.world.focus_window(id) {
            self.plan.placements = self.world.plan().placements;
        }
        if self.world.focused == Some(id) {
            self.plan.focus = None;
        }
    }
}

impl World {
    pub fn new(config: Config, monitors: Vec<Monitor>) -> Result<Self, String> {
        Self::with_previous(config, monitors, None)
    }

    fn with_previous(
        config: Config,
        monitors: Vec<Monitor>,
        previous: Option<&World>,
    ) -> Result<Self, String> {
        config.validate()?;
        validate_monitors(&monitors)?;
        let active_monitor = monitors[0].id;
        let assignments = workspace_monitors(&config, &monitors, previous, false)?;
        let mut active = BTreeMap::new();
        let workspaces = config
            .workspaces
            .iter()
            .enumerate()
            .map(|(index, configured)| {
                let monitor = assignments[index];
                let id = WorkspaceId(index as u32);
                active.entry(monitor).or_insert(id);
                Workspace {
                    id,
                    name: configured.name.clone(),
                    monitor,
                    tree: Tree::new(Axis::Horizontal),
                    tabs: Vec::new(),
                    focused: None,
                }
            })
            .collect();
        Ok(Self {
            config,
            monitors,
            workspaces,
            windows: BTreeMap::new(),
            active,
            focused: None,
            active_monitor,
            loan: None,
            minimums: BTreeMap::new(),
            paused: false,
            native_fullscreen: None,
            fullscreen_presenters: BTreeMap::new(),
            games: Default::default(),
            mode: "default".into(),
            revision: 0,
            app_workspaces: previous.map(|world| world.app_workspaces.clone()).unwrap_or_default(),
            saved_layouts: previous.map(|world| world.saved_layouts.clone()).unwrap_or_default(),
            saved_placements: previous
                .map(|world| world.saved_placements.clone())
                .unwrap_or_default(),
            reservations: BTreeMap::new(),
            disconnected_workspaces: previous
                .map(|world| world.disconnected_workspaces.clone())
                .unwrap_or_default(),
        })
    }
    pub fn current_workspace(&self) -> WorkspaceId {
        self.active[&self.active_monitor]
    }
    pub fn monitor(&self, id: MonitorId) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.id == id)
    }
    pub fn workspace_named(&self, name: &str) -> Result<WorkspaceId, String> {
        self.workspaces
            .iter()
            .find(|w| w.name == name)
            .map(|w| w.id)
            .ok_or_else(|| format!("unknown workspace {name:?}"))
    }
    pub fn workspace_visible(&self, id: WorkspaceId) -> bool {
        self.active.values().any(|&active| active == id)
    }
    /// Logical visibility independent of native minimization and game suspension.
    pub fn window_visible(&self, window: &WindowState) -> bool {
        let ws = self.displayed_workspace(window);
        window.visible_in_layout(
            self.workspace_visible(ws),
            self.workspaces[ws.index()].tile_for(window.info.id),
        )
    }
    fn window_commands(&self, info: &WindowInfo) -> Result<Vec<RuleCommand>, String> {
        let mut commands = Vec::new();
        for (index, rule) in self.config.rules.iter().enumerate() {
            if rule.applies_to(&info.process, &info.class, &info.title) {
                for text in &rule.commands {
                    for command in self.config.commands(text)? {
                        commands.push(RuleCommand { number: index + 1, command });
                    }
                }
            }
        }
        Ok(commands)
    }
    /// First matching ignore rule, including aliases, evaluated on current metadata.
    pub fn ignoring_rule(&self, info: &WindowInfo) -> Option<usize> {
        self.window_commands(info)
            .ok()?
            .into_iter()
            .find_map(|rule| (rule.command == Command::Ignore).then_some(rule.number))
    }
    fn add_window(
        &mut self,
        mut info: WindowInfo,
        invoking_monitor: Option<MonitorId>,
        activate: bool,
        effects: &mut Plan,
    ) -> Result<(), String> {
        let commands = self.window_commands(&info)?;
        let app_dialog = invoking_monitor.is_some();
        let pending = if app_dialog { None } else { self.pending_window(&info) };
        if commands.iter().any(|rule| rule.command == Command::Ignore) {
            if let Some((process, _)) = pending {
                self.finish_launch(&process);
            }
            return Ok(());
        }
        let launch = pending.as_ref().map(|(_, id)| *id).filter(|_| {
            !commands.iter().any(|rule| {
                matches!(
                    rule.command,
                    Command::MoveToWorkspace { .. } | Command::MoveToMonitor(_) | Command::Pin
                )
            })
        });
        let monitor = invoking_monitor.unwrap_or(info.monitor);
        let monitor = self.monitor(monitor).map_or(self.active_monitor, |monitor| monitor.id);
        let app =
            if app_dialog || launch.is_some() { None } else { unassigned_app(&info, &commands) };
        let remembered = app
            .as_ref()
            .and_then(|app| self.app_workspaces.get(app))
            .and_then(|name| self.workspace_named(name).ok());
        let ordinary = launch.or(remembered).unwrap_or(self.active[&monitor]);
        let (workspace, preference) = if !app_dialog
            && pending.is_none()
            && !self.saved_placements.is_empty()
            && let Some(target) = self.preference_workspace(ordinary, &commands)
            && let Some(preference) = self.reopen_placement(&info, target)
        {
            (target, Some(preference))
        } else {
            (ordinary, None)
        };
        info.monitor = self.workspaces[workspace.index()].monitor;
        let area = self.monitor(info.monitor).unwrap().work_area;
        let id = info.id;
        let rect = info.rect;
        let saved_size = match preference {
            Some(preferences::Reopen::Float(size)) => Some(size),
            _ => None,
        };
        let floating = saved_size.is_some() || (app_dialog && rule_floating(&commands).is_none());
        let mut placement = PlacementReason {
            workspace_source: if app_dialog {
                WorkspaceSource::InvokingDialog
            } else if launch.is_some() {
                WorkspaceSource::WorkspaceLaunch
            } else if remembered.is_some() {
                WorkspaceSource::AppHistory
            } else {
                WorkspaceSource::ActiveWorkspace
            },
            mode_source: if saved_size.is_some() {
                ModeSource::Remembered
            } else if floating {
                ModeSource::Dialog
            } else {
                ModeSource::Tiled
            },
            ..Default::default()
        };
        let dialog_geometry_rule = app_dialog
            && commands
                .iter()
                .any(|rule| matches!(rule.command, Command::Move(_) | Command::Resize { .. }));
        self.windows.insert(
            id,
            WindowState {
                info,
                placement,
                workspace,
                floating,
                pinned: false,
                scratchpad: None,
                scratchpad_name: None,
                app_dialog,
                explicit_floating: None,
                native_dialog_geometry: false,
                fullscreen: false,
                suspended: false,
                original_rect: rect,
                floating_rect: if app_dialog { dialog_rect(rect, area) } else { rect },
                last_focus: self.revision,
            },
        );
        if !floating {
            // A reservation has its own slot. Keep any direction hint on the
            // focused window for the next ordinary admission.
            let anchor = self.workspaces[workspace.index()].focused.filter(|_| launch.is_none());
            let tree = &mut self.workspaces[workspace.index()].tree;
            if let Some(preferences::Reopen::Tile(target, side, share)) = preference
                && tree.reopen_at(id, target, side, share)
            {
                placement.mode_source = ModeSource::Remembered;
            } else {
                tree.insert(id, anchor);
            }
        }
        // Resolve the display before pinning. Both orders of 'pin' and a
        // workspace assignment must keep the window on the requested display.
        let mut pin = false;
        for RuleCommand { number, mut command } in commands {
            if command == Command::Pin {
                // An admission rule runs only once. Pause and a game covering
                // the display suppress effects without discarding its choice.
                if !self.layout_eligible(&self.windows[&id]) {
                    continue;
                }
                pin = true;
                command = Command::SetFloating;
            }
            let before = self.windows[&id].workspace;
            let route = matches!(command, Command::MoveToWorkspace { .. });
            if matches!(
                command,
                Command::SetTiling | Command::SetFloating | Command::ToggleFloating
            ) {
                placement.mode_source = ModeSource::Rule;
                placement.mode_rule = Some(number);
            }
            self.command(command, effects, Some(id))?;
            pin &= self.windows[&id].floating;
            // A named assignment applies even on the active workspace. A directional
            // monitor move, however, can fail to find a neighboring display.
            if route || self.windows[&id].workspace != before {
                placement.workspace_source = WorkspaceSource::Rule;
                placement.workspace_rule = Some(number);
            }
        }
        // Admission shares the normal move and toggle implementations. Discard
        // transient manual marks from those calls and record the actual result.
        let window = self.windows.get_mut(&id).expect("ignore rules return before admission");
        window.pinned = pin && !window.fullscreen;
        placement.initial_workspace = Some(window.workspace.index() + 1);
        placement.initial_floating = Some(window.floating);
        window.placement = placement;
        if let Some(app) = app {
            let workspace = window.workspace;
            self.remember_app_workspace(app, workspace);
        }
        if let Some(window) = self.windows.get(&id)
            && window.floating
            && !dialog_geometry_rule
        {
            let area =
                self.monitor(self.workspaces[window.workspace.index()].monitor).unwrap().work_area;
            // Rules may route the dialog back to the display where the application positioned it.
            let bounds = if app_dialog {
                dialog_rect(rect, area)
            } else {
                area.centered(saved_size.unwrap_or(Size { width: rect.width, height: rect.height }))
            };
            self.windows.get_mut(&id).unwrap().floating_rect = bounds;
        }
        if app_dialog
            && !dialog_geometry_rule
            && let Some(window) = self.windows.get_mut(&id)
        {
            window.native_dialog_geometry = window.floating
                && window.explicit_floating.is_none()
                && window.info.rect == window.floating_rect;
        }
        let activate = if let Some((process, target)) = pending {
            self.finish_launch(&process);
            activate
                && target == self.current_workspace()
                && self.focused.is_none()
                && self.windows[&id].workspace == target
        } else {
            activate
        };
        if activate
            && let Some(window) = self.windows.get(&id)
            && self.games.foreground.is_none()
            && !self.game_protected(id)
            && self.window_visible(window)
        {
            self.set_focus(Some(id));
        }
        Ok(())
    }
    fn recognize_dialog(
        &mut self,
        id: WindowId,
        native_frame: Option<Rect>,
    ) -> Result<bool, String> {
        let Some(window) = self.windows.get(&id) else { return Ok(false) };
        // Defer reclassification until the next intentional reveal. Native
        // metadata changes must never pull a stashed window onto the desktop.
        if window.app_dialog || window.scratchpad.is_some_and(|s| !s.shown) {
            return Ok(false);
        }
        // Older journals lack mode provenance. Consult only float/tile directives:
        // recognition must never re-run an exec, workspace move or focus command.
        let explicit = match window.explicit_floating {
            Some(choice) => Some(choice),
            None => rule_floating(&self.window_commands(&window.info)?),
        };
        self.detach_tab(id, true);
        self.leave_overlay(id);
        let window = self.windows.get_mut(&id).unwrap();
        window.app_dialog = true;
        window.explicit_floating = explicit;
        if !window.floating {
            // The last reported geometry of a managed tile belongs to Moon.
            // Reuse the application's original frame, including on a later manual float.
            window.floating_rect = if let Some(frame) = native_frame.filter(|r| !r.is_empty()) {
                frame
            } else if window.original_rect.is_empty() {
                window.info.rect
            } else {
                window.original_rect
            };
            if explicit != Some(false) {
                window.placement.mode_change = Some(ModeChange::Dialog);
                self.set_floating(id, true);
            }
        }
        Ok(true)
    }
    fn remember_app_workspace(&mut self, app: String, workspace: WorkspaceId) {
        let name = &self.workspaces[workspace.index()].name;
        if self.app_workspaces.get(&app) != Some(name) {
            Arc::make_mut(&mut self.app_workspaces).insert(app, name.clone());
        }
    }
    pub(crate) fn remember_window_workspace(&mut self, id: WindowId) -> Result<(), String> {
        if let Some(group) = self.tab_group(id) {
            for member in group.members.clone() {
                self.remember_single_workspace(member)?;
            }
            return Ok(());
        }
        self.remember_single_workspace(id)
    }
    fn remember_single_workspace(&mut self, id: WindowId) -> Result<(), String> {
        let window = &self.windows[&id];
        if !window.app_dialog
            && !window.pinned
            && window.scratchpad.is_none()
            && let Some(app) = unassigned_app(&window.info, &self.window_commands(&window.info)?)
        {
            self.remember_app_workspace(app, window.workspace);
        }
        Ok(())
    }
    fn preserve_visible_workspaces(&mut self, previous: &World) {
        for (monitor, active) in &mut self.active {
            if let Some(id) = previous
                .active
                .get(monitor)
                .and_then(|id| previous.workspaces.get(id.index()))
                .and_then(|old| {
                    self.workspaces.iter().find(|w| w.name == old.name && w.monitor == *monitor)
                })
                .map(|w| w.id)
            {
                *active = id;
            }
        }
    }
    fn update_monitors(&mut self, previous: &World, monitors: Vec<Monitor>) -> Result<(), String> {
        for workspace in &self.workspaces {
            if !monitors.iter().any(|monitor| monitor.id == workspace.monitor) {
                self.disconnected_workspaces
                    .entry(workspace.name.clone())
                    .or_insert(workspace.monitor);
            }
        }
        let assignments = workspace_monitors(&self.config, &monitors, Some(self), true)?;
        self.monitors = monitors;
        self.disconnected_workspaces.retain(|_, id| !self.monitors.iter().any(|m| m.id == *id));
        if self.native_fullscreen.is_some_and(|(_, monitor)| self.monitor(monitor).is_none()) {
            self.native_fullscreen = None;
        }
        self.fullscreen_presenters.retain(|id, _| self.monitors.iter().any(|m| m.id == *id));
        self.active.clear();
        for (workspace, monitor) in self.workspaces.iter_mut().zip(assignments) {
            workspace.monitor = monitor;
            self.active.entry(monitor).or_insert(workspace.id);
        }
        self.preserve_visible_workspaces(previous);
        // Preserve the workspace in use when the user's display goes away or returns.
        let workspace = previous.current_workspace();
        self.active_monitor = self.workspaces[workspace.index()].monitor;
        self.active.insert(self.active_monitor, workspace);
        for window in self.windows.values_mut() {
            let monitor = self.workspaces[window.workspace.index()].monitor;
            let old_monitor = previous.workspaces[window.workspace.index()].monitor;
            let from = previous
                .monitor(window.info.monitor)
                .or_else(|| previous.monitor(old_monitor))
                .unwrap()
                .work_area;
            let to = self.monitors.iter().find(|m| m.id == monitor).unwrap().work_area;
            if from != to {
                window.remap_floating_rect(from, to);
            }
            window.info.monitor = monitor;
        }
        self.dismiss_inactive_scratchpad();
        if self.focused.is_some_and(|id| !self.window_visible(&self.windows[&id])) {
            self.set_focus(self.fallback_focus(self.current_workspace()));
        } else if let Some(id) = self.focused
            && self.windows[&id].pinned
        {
            self.active_monitor = self.workspaces[self.windows[&id].workspace.index()].monitor;
        }
        Ok(())
    }
    pub fn tiling_area(&self, workspace: WorkspaceId) -> Rect {
        let ws = &self.workspaces[workspace.index()];
        let monitor = self.monitor(ws.monitor).expect("workspace monitor is live");
        let gaps = self.config.gaps_for(workspace.index(), &monitor.name);
        let outer = (f64::from(gaps.outer) * monitor.scale).round() as i32;
        // AppBar registration may already remove the bar from rcWork.
        let bar_bottom = monitor.bounds.y
            + (f64::from(self.config.bar_height_on(&monitor.name)) * monitor.scale).round() as i32;
        let bar = if self.config.bar_enabled_on(&monitor.name) && !self.games.covers(monitor.id) {
            (bar_bottom - monitor.work_area.y).max(0)
        } else {
            0
        };
        let area = monitor.work_area;
        let left = outer.min((area.width - 1).max(0) / 2);
        let vertical = outer.min((area.height - bar - 1).max(0) / 2);
        area.inset(Edges {
            left,
            right: left,
            top: vertical + bar.min((area.height - 1).max(0)),
            bottom: vertical,
        })
    }
    pub fn plan(&self) -> Plan {
        if self.paused {
            return Plan::default();
        }
        let mut placements = Vec::with_capacity(self.windows.len());
        for workspace in &self.workspaces {
            let Some(monitor) = self.monitor(workspace.monitor) else { continue };
            if self.games.covers(monitor.id) {
                continue;
            }
            let (layout, _) = self.planned_tiles(workspace, monitor);
            let visible = self.workspace_visible(workspace.id);
            let presenter = self.fullscreen_on(monitor.id);
            for (&id, window) in self
                .windows
                .iter()
                .filter(|(_, w)| self.displayed_workspace(w) == workspace.id && !w.suspended)
            {
                if self.games.sessions.contains_key(&id) {
                    continue;
                }
                let fullscreen = window.fullscreen || presenter == Some(id);
                let tile = workspace.tile_for(id);
                let rect = if fullscreen {
                    monitor.bounds
                } else if window.floating {
                    window.floating_rect.clamped_within(&monitor.work_area)
                } else {
                    layout[&tile]
                };
                placements.push(Placement {
                    id,
                    rect,
                    visible: window.visible_in_layout(visible, tile),
                    parked_tab: visible && tile != id,
                    fullscreen,
                    floating: window.floating,
                });
            }
        }
        let focus =
            self.focused.filter(|id| self.games.foreground.is_none() && !self.game_protected(*id));
        Plan { placements, focus, ..Plan::default() }
    }
    fn planned_tiles(
        &self,
        workspace: &Workspace,
        monitor: &Monitor,
    ) -> (BTreeMap<WindowId, Rect>, Vec<Rect>) {
        // Compose the same complete tree that will receive arriving windows.
        // Removing a minimized sibling first can collapse a nested split and
        // change how much room is reserved for the rest of that group.
        let mut tree = Cow::Borrowed(&workspace.tree);
        let pending = self.project_reservations(workspace.id, &mut tree);
        self.exclude_unavailable(workspace.id, &mut tree);
        self.project_loan(workspace.id, &mut tree);
        if tree.is_empty() {
            return Default::default();
        }
        let gaps = self.config.gaps_for(workspace.id.index(), &monitor.name);
        let gap = (f64::from(gaps.inner) * monitor.scale).round() as i32;
        let area = self.tiling_area(workspace.id);
        let cap = self.config.single_window_max_width;
        let area = if cap > 0 && tree.len() == 1 {
            area.centered(Size {
                width: (f64::from(cap) * monitor.scale).round() as i32,
                height: area.height,
            })
        } else {
            area
        };
        let mut layout: BTreeMap<_, _> = tree
            .constrained_layout(area, gap, &self.layout_minimums(workspace))
            .unwrap_or_else(|| tree.layout(area, gap))
            .into_iter()
            .collect();
        let outlines = pending.into_iter().filter_map(|id| layout.remove(&id)).collect();
        (layout, outlines)
    }
    pub fn fullscreen_on(&self, monitor: MonitorId) -> Option<WindowId> {
        self.fullscreen_presenters.get(&monitor).copied().or_else(|| {
            self.native_fullscreen.filter(|(_, id)| *id == monitor).map(|(window, _)| window)
        })
    }
    pub fn presenting_on(&self, monitor: MonitorId) -> bool {
        self.games.covers(monitor) || self.fullscreen_on(monitor).is_some()
    }
    pub fn is_native_presenter(&self, window: WindowId) -> bool {
        self.native_fullscreen.is_some_and(|(id, _)| id == window)
            || self.fullscreen_presenters.values().any(|id| *id == window)
    }
    pub fn game_protected(&self, id: WindowId) -> bool {
        self.games.sessions.contains_key(&id)
            || self
                .windows
                .get(&id)
                .is_some_and(|w| self.games.covers(self.workspaces[w.workspace.index()].monitor))
    }
    pub(crate) fn eligible_tile(&self, id: WindowId) -> bool {
        self.can_manage(id) && !self.windows[&id].floating
    }
    pub fn can_drop(&self, id: WindowId) -> bool {
        self.borrowed_window() != Some(id) && self.eligible_tile(id) && !self.inactive_tab(id)
    }
    pub fn can_pin(&self, id: WindowId) -> bool {
        self.borrowed_window() != Some(id)
            && self.can_manage(id)
            && !self.inactive_tab(id)
            && self.windows[&id].scratchpad.is_none()
    }
    pub fn can_stash(&self, id: WindowId) -> bool {
        self.borrowed_window() != Some(id)
            && self.can_manage(id)
            && !self.inactive_tab(id)
            && !self.windows[&id].pinned
    }
    fn layout_eligible(&self, window: &WindowState) -> bool {
        !window.app_dialog
            && !window.fullscreen
            && !self.is_native_presenter(window.info.id)
            && !self.games.sessions.contains_key(&window.info.id)
    }
    fn can_manage(&self, id: WindowId) -> bool {
        !self.paused
            && self.windows.get(&id).is_some_and(|window| {
                !window.suspended
                    && self.layout_eligible(window)
                    && !self.games.covers(self.workspaces[window.workspace.index()].monitor)
            })
    }
    fn exclude_unavailable(&self, workspace: WorkspaceId, tree: &mut Cow<'_, Tree>) {
        if tree.is_empty() {
            return;
        }
        // Keep the saved slot, but give desktop siblings its space and skip it
        // during directional navigation while the game owns its window.
        for (&id, window) in &self.windows {
            if window.workspace == workspace
                && !window.floating
                && (window.suspended || self.games.sessions.contains_key(&id))
            {
                tree.to_mut().remove(id);
            }
        }
    }
    pub fn check(&self) -> Result<(), String> {
        validate_monitors(&self.monitors)?;
        if self.native_fullscreen.is_some_and(|(_, monitor)| self.monitor(monitor).is_none())
            || self.fullscreen_presenters.keys().any(|&id| self.monitor(id).is_none())
        {
            return Err("native fullscreen monitor is absent".into());
        }
        if self.workspaces.is_empty() || self.workspaces.len() != self.config.workspaces.len() {
            return Err("workspace/config count differs or is empty".into());
        }
        let mut tiled = BTreeSet::new();
        for (index, workspace) in self.workspaces.iter().enumerate() {
            if workspace.id.index() != index || self.monitor(workspace.monitor).is_none() {
                return Err("workspace identity or monitor is invalid".into());
            }
            workspace.tree.check()?;
            for id in workspace.tree.windows() {
                let state = self.windows.get(&id).ok_or("tree references absent window")?;
                if !tiled.insert(id) || state.workspace != workspace.id || state.floating {
                    return Err("window is duplicated or in wrong tree".into());
                }
            }
            self.check_tabs(workspace, &mut tiled)?;
            if workspace
                .focused
                .is_some_and(|id| self.windows.get(&id).is_none_or(|w| w.workspace != workspace.id))
            {
                return Err("workspace focus is stale".into());
            }
        }
        let mut shown = false;
        let mut names = BTreeSet::new();
        for (&id, window) in &self.windows {
            if window.info.id != id
                || window.workspace.index() >= self.workspaces.len()
                || (!window.floating && !tiled.contains(&id))
            {
                return Err("window membership is invalid".into());
            }
            if (window.pinned || window.scratchpad.is_some())
                && (!window.floating
                    || window.app_dialog
                    || window.fullscreen
                    || (window.pinned && window.scratchpad.is_some()))
            {
                return Err("invalid pinned or scratchpad window".into());
            }
            if let Some(name) = &window.scratchpad_name {
                crate::command::validate_scratchpad_name(name)?;
                if window.scratchpad.is_none() || !names.insert(name.to_lowercase()) {
                    return Err("invalid scratchpad name assignment".into());
                }
            }
            if window.scratchpad.is_some_and(|s| s.shown) {
                if shown || window.suspended || !self.workspace_visible(window.workspace) {
                    return Err("invalid scratchpad visibility".into());
                }
                shown = true;
            }
        }
        if self.monitor(self.active_monitor).is_none()
            || self.monitors.iter().any(|m| !self.active.contains_key(&m.id))
        {
            return Err("active monitor mapping is incomplete".into());
        }
        for (&monitor, &workspace) in &self.active {
            if self.workspaces.get(workspace.index()).is_none_or(|w| w.monitor != monitor) {
                return Err("active workspace is on wrong monitor".into());
            }
        }
        if self.focused.is_some_and(|id| {
            self.windows.get(&id).is_none_or(|w| w.suspended || !self.window_visible(w))
        }) {
            return Err("focus is absent or hidden".into());
        }
        Ok(())
    }
    fn set_focus(&mut self, id: Option<WindowId>) {
        let id = id.filter(|id| self.windows.get(id).is_some_and(|w| !w.suspended));
        if let Some(id) = id {
            self.select_tab(id);
        }
        self.focused = id;
        let borrowed = self.borrowed_window();
        if let Some(id) = id
            && let Some(window) = self.windows.get_mut(&id)
        {
            window.last_focus = self.revision;
            if borrowed == Some(id) {
                return;
            }
            let workspace = &mut self.workspaces[window.workspace.index()];
            workspace.focused = Some(id);
            self.active_monitor = workspace.monitor;
        }
    }
    fn focus_window(&mut self, id: WindowId) -> bool {
        self.select_tab(id);
        let Some(window) = self.windows.get(&id).filter(|w| !w.suspended) else {
            return false;
        };
        if window.scratchpad.is_some_and(|s| !s.shown) {
            return false;
        }
        if !self.window_visible(window) {
            self.switch_workspace(window.workspace);
        }
        self.set_focus(Some(id));
        true
    }
    fn fallback_focus(&self, workspace: WorkspaceId) -> Option<WindowId> {
        self.workspaces[workspace.index()]
            .focused
            .filter(|id| {
                !self.games.sessions.contains_key(id)
                    && self.windows.get(id).is_some_and(|w| !w.suspended && self.window_visible(w))
            })
            .or_else(|| {
                self.windows
                    .iter()
                    .filter(|(id, w)| {
                        w.workspace == workspace
                            && !w.suspended
                            && self.window_visible(w)
                            && !self.games.sessions.contains_key(id)
                    })
                    .max_by_key(|(_, w)| w.last_focus)
                    .map(|(&id, _)| id)
            })
            .or_else(|| {
                self.windows
                    .iter()
                    .filter(|(id, w)| {
                        w.pinned
                            && !w.suspended
                            && !self.games.sessions.contains_key(id)
                            && self.workspaces[w.workspace.index()].monitor
                                == self.workspaces[workspace.index()].monitor
                    })
                    .max_by_key(|(_, w)| w.last_focus)
                    .map(|(&id, _)| id)
            })
    }
    fn switch_workspace(&mut self, id: WorkspaceId) {
        // Apps on switch must see the returning tile before matching its saved slots.
        if self.loan.is_some_and(|loan| loan.host != id) {
            self.end_loan();
        }
        let monitor = self.workspaces[id.index()].monitor;
        self.active.insert(monitor, id);
        self.active_monitor = monitor;
        self.dismiss_inactive_scratchpad();
        self.set_focus(self.fallback_focus(id));
    }
    fn remove_window(&mut self, id: WindowId) {
        self.detach_tab(id, false);
        if self.native_fullscreen.is_some_and(|(window, _)| window == id) {
            self.native_fullscreen = None;
        }
        self.fullscreen_presenters.retain(|_, window| *window != id);
        if let Some(window) = self.windows.remove(&id) {
            let workspace = &mut self.workspaces[window.workspace.index()];
            workspace.tree.remove(id);
            if workspace.focused == Some(id) {
                workspace.focused = None;
            }
            if self.focused == Some(id) {
                self.set_focus(self.fallback_focus(self.current_workspace()));
            }
        }
    }
    fn move_window_to(&mut self, id: WindowId, target: WorkspaceId, follow: bool) {
        let Some(window) = self.windows.get(&id) else { return };
        let old = window.workspace;
        if old == target {
            if follow {
                self.switch_workspace(target);
                self.set_focus(Some(id));
            }
            return;
        }
        let floating = window.floating;
        self.workspaces[old.index()].tree.remove(id);
        if self.workspaces[old.index()].focused == Some(id) {
            self.workspaces[old.index()].focused = None;
        }
        let anchor = self.workspaces[target.index()].focused;
        if !floating {
            self.workspaces[target.index()].tree.insert(id, anchor);
        }
        self.relocate_window(id, target);
        self.workspaces[target.index()].focused = Some(id);
        if follow {
            self.switch_workspace(target);
            self.set_focus(Some(id));
        } else if self.focused == Some(id) {
            self.set_focus(self.fallback_focus(self.current_workspace()));
        }
    }
    fn relocate_window(&mut self, id: WindowId, target: WorkspaceId) {
        let old = self.windows[&id].workspace;
        let monitor = self.workspaces[target.index()].monitor;
        let from = self.monitor(self.workspaces[old.index()].monitor).unwrap().work_area;
        let to = self.monitor(monitor).unwrap().work_area;
        let group = self.take_tab_group(id, old);
        let members = group.as_ref().map_or(std::slice::from_ref(&id), |group| &group.members);
        for member in members {
            let window = self.windows.get_mut(member).unwrap();
            window.workspace = target;
            window.placement.workspace_change = Some(WorkspaceChange::Manual);
            window.native_dialog_geometry = false;
            window.info.monitor = monitor;
            window.remap_floating_rect(from, to);
        }
        if let Some(group) = group {
            self.workspaces[target.index()].tabs.push(group);
        }
    }
    fn tile_drop(&mut self, id: WindowId, target: WindowId, zone: DropZone) -> Result<(), String> {
        if id == target {
            return Err("Choose another tile as the destination".into());
        }
        if !self.can_drop(id) || !self.can_drop(target) {
            return Err("Both windows must be available desktop tiles".into());
        }
        let from = self.windows[&id].workspace;
        let to = self.windows[&target].workspace;
        let swapped = zone == DropZone::Center;
        let changed = if let Some(edge) = zone.edge() {
            self.workspaces[from.index()].tree.remove(id)
                && self.workspaces[to.index()].tree.split_at(target, id, edge)
        } else if from == to {
            self.workspaces[from.index()].tree.swap(id, target)
        } else {
            self.workspaces[from.index()].tree.replace_window(id, target)
                && self.workspaces[to.index()].tree.replace_window(target, id)
        };
        if !changed {
            return Err("Tile membership changed. Refresh the overview and try again".into());
        }
        if from != to {
            if self.workspaces[from.index()].focused == Some(id) {
                self.workspaces[from.index()].focused = swapped.then_some(target);
            }
            self.workspaces[to.index()].focused = Some(id);
            if swapped {
                self.relocate_window(target, from);
                self.remember_window_workspace(target)?;
            }
            // If both windows belong to one app, remember the one the user dragged.
            self.relocate_window(id, to);
            self.remember_window_workspace(id)?;
        }
        if self.workspace_visible(to) {
            self.set_focus(Some(id));
        } else if self.focused == Some(id) {
            self.set_focus(self.fallback_focus(self.current_workspace()));
        }
        Ok(())
    }
    fn set_floating(&mut self, id: WindowId, floating: bool) {
        if floating {
            self.detach_tab(id, true);
        }
        let Some(window) = self.windows.get(&id) else { return };
        if window.floating == floating {
            return;
        }
        let workspace = window.workspace;
        if floating {
            let area = self.monitor(self.workspaces[workspace.index()].monitor).unwrap().work_area;
            let rect = if window.app_dialog {
                dialog_rect(window.floating_rect, area)
            } else {
                let placed = self
                    .plan()
                    .placements
                    .into_iter()
                    .find(|p| p.id == id)
                    .map(|p| p.rect)
                    .unwrap_or(window.info.rect);
                area.centered(Size {
                    width: placed.width.min(area.width * 3 / 4),
                    height: placed.height.min(area.height * 3 / 4),
                })
            };
            self.workspaces[workspace.index()].tree.remove(id);
            let window = self.windows.get_mut(&id).unwrap();
            window.floating = true;
            window.floating_rect = rect;
        } else {
            self.windows.get_mut(&id).unwrap().floating = false;
            self.workspaces[workspace.index()].tree.insert(id, None);
        }
    }
    fn cycle_focus(&mut self, previous: bool) {
        let workspace = self.current_workspace();
        if self.paused || self.games.foreground.is_some() || self.games.covers(self.active_monitor)
        {
            return;
        }
        // Tree order for tiles, then stable WindowId order for floats. Recency
        // changes on every focus event, so sorting by it would trap a cycle.
        let mut tree = Cow::Borrowed(&self.workspaces[workspace.index()].tree);
        self.project_loan(workspace, &mut tree);
        let mut order = tree.windows();
        order.extend(self.windows.iter().filter_map(|(&id, window)| {
            (window.floating
                && self.window_visible(window)
                && self.workspaces[window.workspace.index()].monitor == self.active_monitor)
                .then_some(id)
        }));
        order.retain(|id| !self.windows[id].suspended && !self.games.sessions.contains_key(id));
        if previous {
            order.reverse();
        }
        let next = order
            .iter()
            .position(|&id| self.focused == Some(id))
            .and_then(|index| order.get(index + 1))
            .or_else(|| order.first());
        if let Some(&id) = next {
            self.set_focus(Some(id));
        }
    }
    fn neighbor_monitor(&self, from: MonitorId, direction: Direction) -> Option<MonitorId> {
        let origin = self.monitor(from)?.bounds.center();
        self.monitors
            .iter()
            .filter(|m| m.id != from)
            .filter_map(|m| {
                let p = m.bounds.center();
                let dx = i64::from(p.x) - i64::from(origin.x);
                let dy = i64::from(p.y) - i64::from(origin.y);
                let (primary, secondary) = match direction {
                    Direction::Left => (-dx, dy),
                    Direction::Right => (dx, dy),
                    Direction::Up => (-dy, dx),
                    Direction::Down => (dy, dx),
                };
                (primary > 0).then_some((primary * primary + secondary * secondary, m.id))
            })
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, id)| id)
    }
    fn command(
        &mut self,
        command: Command,
        effects: &mut Plan,
        target: Option<WindowId>,
    ) -> Result<(), String> {
        let focused = target.or(self.focused);
        if focused.is_some()
            && focused == self.borrowed_window()
            && command.layout_label().is_some()
            && !matches!(
                command,
                Command::Balance
                    | Command::ScratchpadShow
                    | Command::ScratchpadHide
                    | Command::ScratchpadToggle
                    | Command::ScratchpadToggleNamed(_)
            )
        {
            return Err("Return the borrowed window before changing its layout".into());
        }
        match command {
            Command::TabNext | Command::TabPrevious => {
                self.cycle_tab(command == Command::TabPrevious)
            }
            Command::FocusNext | Command::FocusPrevious => {
                self.cycle_focus(command == Command::FocusPrevious);
            }
            Command::Focus(direction) => {
                let neighbor = focused.and_then(|id| {
                    let window = &self.windows[&id];
                    let workspace = self.displayed_workspace(window);
                    let mut tree = Cow::Borrowed(&self.workspaces[workspace.index()].tree);
                    self.exclude_unavailable(workspace, &mut tree);
                    self.project_loan(workspace, &mut tree);
                    tree.neighbor(id, direction, &|id| self.windows[&id].last_focus)
                });
                if let Some(next) = neighbor {
                    self.set_focus(Some(next));
                } else if let Some(monitor) = self.neighbor_monitor(self.active_monitor, direction)
                {
                    self.active_monitor = monitor;
                    self.set_focus(self.fallback_focus(self.current_workspace()));
                }
            }
            Command::Move(direction) => {
                if let Some(id) = focused {
                    let window = &self.windows[&id];
                    let workspace = window.workspace;
                    if window.floating {
                        let delta = 32;
                        let (dx, dy) = match direction {
                            Direction::Left => (-delta, 0),
                            Direction::Right => (delta, 0),
                            Direction::Up => (0, -delta),
                            Direction::Down => (0, delta),
                        };
                        let area = self
                            .monitor(self.workspaces[workspace.index()].monitor)
                            .unwrap()
                            .work_area;
                        let w = self.windows.get_mut(&id).unwrap();
                        w.floating_rect = w.floating_rect.translated(dx, dy).clamped_within(&area);
                        w.native_dialog_geometry = false;
                    } else {
                        self.workspaces[workspace.index()].tree.move_visible_window(
                            id,
                            direction,
                            &|id| {
                                let window = &self.windows[&id];
                                (!window.suspended && !self.games.sessions.contains_key(&id))
                                    .then_some(window.last_focus)
                            },
                        );
                    }
                }
            }
            Command::Resize { axis, delta } => {
                if let Some(id) = focused {
                    if !delta.is_finite() || delta.abs() > 1.0 {
                        return Err("resize delta must be finite and between -1 and 1".into());
                    }
                    let window = &self.windows[&id];
                    let workspace = window.workspace;
                    if window.floating {
                        let area = self
                            .monitor(self.workspaces[workspace.index()].monitor)
                            .unwrap()
                            .work_area;
                        let w = self.windows.get_mut(&id).unwrap();
                        match axis {
                            Axis::Horizontal => {
                                w.floating_rect.width +=
                                    (f64::from(area.width) * delta).round() as i32
                            }
                            Axis::Vertical => {
                                w.floating_rect.height +=
                                    (f64::from(area.height) * delta).round() as i32
                            }
                        };
                        w.floating_rect = w.floating_rect.clamped_within(&area);
                        w.native_dialog_geometry = false;
                    } else {
                        self.workspaces[workspace.index()].tree.resize(id, axis, delta, None);
                    }
                }
            }
            Command::CycleShare(axis) => {
                if let Some(id) = focused
                    && self.games.foreground.is_none()
                    && self.can_drop(id)
                    && self.window_visible(&self.windows[&id])
                {
                    let ws = self.windows[&id].workspace;
                    // A launch outline takes part in the displayed split but has no
                    // saved weight. Cycling the live tree would move that outline.
                    if self.presenting_on(self.workspaces[ws.index()].monitor)
                        || self.reservations.contains_key(&ws)
                    {
                        return Ok(());
                    }
                    if self.loan.is_some_and(|loan| loan.host == ws) {
                        return Ok(());
                    }
                    let available =
                        |id| !self.windows[&id].suspended && !self.games.sessions.contains_key(&id);
                    if self.minimums.is_empty() {
                        self.workspaces[ws.index()]
                            .tree
                            .cycle_share(id, axis, &available, |_| true);
                    } else {
                        // Reject a preset that would immediately be clamped by a measured floor.
                        let mut candidate = self.workspaces[ws.index()].tree.clone();
                        if candidate
                            .cycle_share(id, axis, &available, |tree| self.fits_minimums(ws, tree))
                        {
                            self.workspaces[ws.index()].tree = candidate;
                        }
                    }
                }
            }
            Command::Balance => {
                let ws = self.current_workspace();
                if !self.paused && !self.games.covers(self.active_monitor) {
                    self.workspaces[ws.index()].tree.balance();
                }
            }
            Command::ToggleDirection => {
                let ws = self.current_workspace();
                self.workspaces[ws.index()].tree.toggle_direction(focused);
            }
            Command::Direction(axis) => {
                let ws = self.current_workspace();
                self.workspaces[ws.index()].tree.set_direction(focused, axis);
            }
            Command::Close => effects.close.extend(focused),
            Command::Pin | Command::Unpin | Command::TogglePin => {
                if let Some(id) = focused {
                    let pin = command == Command::Pin
                        || (command == Command::TogglePin && !self.windows[&id].pinned);
                    self.set_pinned(id, pin)?;
                }
            }
            Command::ScratchpadStash => {
                if let Some(id) = focused {
                    self.stash(id)?;
                }
            }
            Command::ScratchpadShow => self.show_scratchpad(target)?,
            Command::ScratchpadHide => self.hide_scratchpad(target)?,
            Command::ScratchpadToggle => {
                if self.shown_scratchpad().is_some() {
                    self.hide_scratchpad(None)?;
                } else {
                    self.show_scratchpad(None)?;
                }
            }
            Command::ScratchpadToggleNamed(name) => {
                let id = self.named_scratchpad(&name)?;
                if self.shown_scratchpad() == Some(id) {
                    self.hide_scratchpad(Some(id))?;
                } else {
                    self.show_scratchpad(Some(id))?;
                }
            }
            Command::ScratchpadRelease => self.release_scratchpad(target)?,
            Command::ToggleFullscreen => {
                if let Some(id) = focused {
                    self.detach_tab(id, true);
                    self.leave_overlay(id);
                    let window = self.windows.get_mut(&id).unwrap();
                    window.fullscreen = !window.fullscreen;
                    window.native_dialog_geometry = false;
                }
            }
            Command::ToggleFloating | Command::SetFloating | Command::SetTiling => {
                if let Some(id) = focused {
                    let floating = match command {
                        Command::ToggleFloating => !self.windows[&id].floating,
                        Command::SetFloating => true,
                        _ => false,
                    };
                    self.leave_overlay(id);
                    self.choose_floating(id, floating);
                }
            }
            Command::Workspace(name) => {
                let id = self.workspace_named(&name)?;
                self.switch_workspace(id);
            }
            Command::MoveToWorkspace { workspace, follow } => {
                let target = self.workspace_named(&workspace)?;
                if let Some(id) = focused {
                    let overlay = self.leave_overlay(id);
                    self.move_window_to(id, target, follow);
                    if !overlay {
                        self.remember_window_workspace(id)?;
                    }
                }
            }
            Command::FocusMonitor(direction) => {
                if let Some(monitor) = self.neighbor_monitor(self.active_monitor, direction) {
                    self.active_monitor = monitor;
                    self.set_focus(self.fallback_focus(self.current_workspace()));
                }
            }
            Command::MoveToMonitor(direction) => {
                if let Some(id) = focused
                    && let Some(monitor) = self.neighbor_monitor(
                        self.workspaces[self.windows[&id].workspace.index()].monitor,
                        direction,
                    )
                {
                    let overlay = self.leave_overlay(id);
                    self.move_window_to(id, self.active[&monitor], true);
                    if !overlay {
                        self.remember_window_workspace(id)?;
                    }
                }
            }
            Command::Pause => self.paused = !self.paused,
            Command::Mode(mode) => {
                if mode != "default" && !self.config.modes.contains_key(&mode) {
                    return Err(format!("unknown binding mode {mode:?}"));
                }
                self.mode = mode;
            }
            Command::Exec(command) => effects.launch.push(command),
            Command::Ignore => {
                if let Some(id) = focused {
                    self.remove_window(id);
                }
            }
            Command::Reload => effects.control = Some(Control::Reload),
            Command::Restart => effects.control = Some(Control::Restart),
            Command::Exit => effects.control = Some(Control::Exit),
            Command::StartGame => effects.control = Some(Control::StartGame),
            Command::EndGame => effects.control = Some(Control::EndGame),
            Command::Restore => effects.control = Some(Control::Restore),
            Command::CheatSheet => effects.control = Some(Control::CheatSheet),
            Command::Settings => effects.control = Some(Control::Settings),
            Command::Overview => effects.control = Some(Control::Overview),
            Command::Undo => effects.control = Some(Control::Undo),
            Command::Redo => effects.control = Some(Control::Redo),
        }
        Ok(())
    }
}

/// Keep the application's position when any of it is on the destination
/// display. A dialog created on another display keeps its size and is centered.
fn dialog_rect(rect: Rect, area: Rect) -> Rect {
    if rect.intersects(&area) {
        rect.clamped_within(&area)
    } else {
        area.centered(Size { width: rect.width, height: rect.height })
    }
}

fn rule_floating(commands: &[RuleCommand]) -> Option<bool> {
    // Rules historically run against a tiled window, including toggle-floating.
    commands.iter().fold(None, |state, rule| match rule.command {
        Command::ToggleFloating => Some(!state.unwrap_or(false)),
        Command::SetFloating => Some(true),
        Command::SetTiling => Some(false),
        _ => state,
    })
}

fn unassigned_app(info: &WindowInfo, commands: &[RuleCommand]) -> Option<String> {
    let process = crate::config::executable_stem(&info.process);
    (!process.is_empty()
        && !commands.iter().any(|rule| {
            matches!(
                rule.command,
                Command::Ignore
                    | Command::Pin
                    | Command::MoveToWorkspace { .. }
                    | Command::MoveToMonitor(_)
            )
        }))
    .then(|| process.to_ascii_lowercase())
}

pub fn reduce(world: &World, event: Event) -> Result<Transition, String> {
    let edit = !world.config.workspace_launch.is_empty()
        && match &event {
            Event::Command(command) => command.layout_label().is_some(),
            Event::WindowAction { action, .. } => action.layout_label().is_some(),
            Event::TileDrop { .. } | Event::GroupTabs { .. } => true,
            _ => false,
        };
    let mut focus_requested = matches!(
        &event,
        Event::LaunchWorkspace(_)
            | Event::WindowAction {
                action: crate::command::WindowAction::Focus
                    | crate::command::WindowAction::BorrowHere
                    | crate::command::WindowAction::ScratchpadShow
                    | crate::command::WindowAction::MoveToWorkspace { follow: true, .. },
                ..
            }
            | Event::Command(
                Command::Focus(_)
                    | Command::FocusNext
                    | Command::TabNext
                    | Command::TabPrevious
                    | Command::FocusPrevious
                    | Command::Workspace(_)
                    | Command::FocusMonitor(_)
                    | Command::MoveToMonitor(_)
                    | Command::MoveToWorkspace { follow: true, .. }
            )
    );
    // Native focus may have moved to an unmanaged app. A repeated show can
    // refocus its scratchpad window, never an unrelated remembered selection.
    if matches!(&event, Event::Command(Command::ScratchpadShow)) {
        focus_requested = world.focused.is_some_and(|id| {
            world.can_stash(id) && world.windows[&id].scratchpad.is_some_and(|s| s.shown)
        });
    }
    let visible_dialog_change = matches!(&event, Event::VisibleDialogChanged(_));
    let mut next = world.clone();
    next.revision = next.revision.saturating_add(1);
    let mut effects = Plan::default();
    match event {
        Event::WindowAdded(info) => {
            if next.windows.contains_key(&info.id) {
                return reduce(world, Event::WindowChanged(info));
            }
            next.add_window(info, None, true, &mut effects)?;
        }
        Event::DialogAdded { info, monitor, activate } => {
            if next.windows.contains_key(&info.id) {
                return reduce(world, Event::DialogRecognized(info.id, None));
            }
            next.add_window(info, Some(monitor), activate, &mut effects)?;
        }
        Event::DialogRecognized(id, native_frame) => {
            if !next.recognize_dialog(id, native_frame)? {
                next.revision = world.revision;
            }
        }
        Event::WindowRemoved(id) => next.remove_window(id),
        Event::WindowFocused(id) => {
            next.focus_window(id);
        }
        Event::WindowChanged(mut info) | Event::VisibleDialogChanged(mut info) => {
            let update_rect = next.windows.get(&info.id).is_some_and(|window| {
                window.floating
                    && !window.fullscreen
                    && (!window.suspended
                        || visible_dialog_change
                            && window.native_dialog_geometry
                            && !info.rect.is_empty())
                    && next.window_visible(window)
                    && next.monitors.iter().any(|m| info.rect.intersects(&m.work_area))
            });
            if let Some(window) = next.windows.get_mut(&info.id) {
                if update_rect {
                    window.floating_rect = info.rect;
                    window.native_dialog_geometry =
                        window.app_dialog && window.explicit_floating.is_none();
                } else if window.native_dialog_geometry {
                    // Metadata can change while an app or Moon hides the dialog.
                    // Only a presented frame can replace its last visible geometry.
                    info.rect = window.info.rect;
                }
                if info.process_id != window.info.process_id {
                    window.scratchpad_name = None;
                }
                window.info = info;
            }
        }
        Event::DialogResumed { id, frame } => {
            if let Some(window) = next.windows.get(&id) {
                let area = next
                    .monitor(next.workspaces[window.workspace.index()].monitor)
                    .unwrap()
                    .work_area;
                let requested = window.requested_dialog_frame(frame, area);
                let window = next.windows.get_mut(&id).unwrap();
                window.suspended = false;
                if let Some(requested) = requested {
                    // A stale native echo needs one corrective move before the
                    // application can own subsequent geometry again.
                    window.native_dialog_geometry = requested == frame;
                    window.floating_rect = requested;
                    window.info.rect = requested;
                }
            }
        }
        Event::WindowSuspended { id, suspended } => {
            if let Some(window) = next.windows.get_mut(&id) {
                window.suspended = suspended;
                next.refresh_tabs(id);
                let window = next.windows.get_mut(&id).unwrap();
                if suspended {
                    if let Some(scratchpad) = &mut window.scratchpad {
                        scratchpad.shown = false;
                    }
                    let workspace = &mut next.workspaces[window.workspace.index()];
                    if workspace.focused == Some(id) {
                        workspace.focused = None;
                    }
                    if next.focused == Some(id) {
                        next.set_focus(next.fallback_focus(next.current_workspace()));
                    }
                }
            }
        }
        Event::GamesChanged(games) => {
            next.games = games;
            next.release_protected_tabs();
        }
        Event::LaunchWorkspace(name) => next.launch_workspace(&name)?,
        Event::LaunchFailed(process) => next.finish_launch(&process),
        Event::NativeFullscreen { foreground, presenters, games } => {
            next.native_fullscreen = foreground;
            next.fullscreen_presenters = presenters;
            next.games = games;
            next.release_protected_tabs();
        }
        // A temporary split may be too small for either app. Try the
        // unmodified layout before changing any permanent tile to a float.
        Event::PlacementRejected(id) | Event::SizeRefused { id, .. }
            if next.loan.is_some_and(|loan| {
                next.windows
                    .get(&id)
                    .is_some_and(|w| !w.floating && next.displayed_workspace(w) == loan.host)
            }) =>
        {
            next.end_loan();
        }
        Event::PlacementRejected(id) => next.float_refused(id, None),
        Event::SizeRefused { id, target, actual } => next.fit_minimum(id, target, actual),
        Event::MinimumReleased(id) => {
            next.minimums.remove(&id);
        }
        Event::Command(command) => next.command(command, &mut effects, None)?,
        Event::GroupTabs { source, target } => {
            next.group_tabs(source, target)?;
            focus_requested = next.focused == Some(source);
        }
        Event::TileDrop { id, target, zone } => {
            next.tile_drop(id, target, zone)?;
            focus_requested = next.focused == Some(id);
        }
        Event::WindowAction { id, action } => {
            use crate::command::WindowAction;
            let window =
                next.windows.get(&id).ok_or("Window is no longer managed; refresh the overview")?;
            if next.game_protected(id) {
                return Err("End game mode before changing this window".into());
            }
            if next.paused || window.suspended {
                return Err("Window actions are unavailable while Moon is paused or the window is suspended".into());
            }
            if window.scratchpad.is_some_and(|s| !s.shown)
                && !matches!(
                    action,
                    WindowAction::ScratchpadShow
                        | WindowAction::ScratchpadRelease
                        | WindowAction::ScratchpadName { .. }
                )
            {
                return Err("Show this scratchpad window before changing it".into());
            }
            if next.inactive_tab(id)
                && !matches!(action, WindowAction::Focus | WindowAction::Ungroup)
            {
                return Err("Select the tab before changing its tile".into());
            }
            match action {
                WindowAction::Ungroup => {
                    if !next.detach_tab(id, true) {
                        return Err("This window is no longer grouped".into());
                    }
                    if next.window_visible(&next.windows[&id]) {
                        next.set_focus(Some(id));
                        focus_requested = true;
                    }
                }
                WindowAction::RememberPlacement => next.remember_placement(id)?,
                WindowAction::ForgetPlacement => next.forget_placement(id)?,
                WindowAction::ScratchpadName { name } => next.set_scratchpad_name(id, name)?,
                WindowAction::BorrowHere => next.borrow_here(id)?,
                WindowAction::ReturnBorrowed => {
                    if next.borrowed_window() != Some(id) {
                        return Err("This window is no longer borrowed. Refresh Overview.".into());
                    }
                    next.end_loan();
                }
                WindowAction::Focus => {
                    next.focus_window(id);
                }
                action => next.command(
                    action.into_command().ok_or("Unsupported window action")?,
                    &mut effects,
                    Some(id),
                )?,
            }
        }
        Event::ConfigChanged(config) => {
            next.end_loan();
            let mut rebuilt = World::with_previous(*config, next.monitors.clone(), Some(&next))?;
            rebuilt.disconnected_workspaces.retain(|name, _| {
                rebuilt.config.workspaces.iter().find(|w| &w.name == name).is_some_and(|new| {
                    next.config
                        .workspaces
                        .iter()
                        .find(|w| &w.name == name)
                        .is_some_and(|old| old.monitor == new.monitor)
                })
            });
            rebuilt.revision = next.revision;
            rebuilt.paused = next.paused;
            rebuilt.native_fullscreen = next.native_fullscreen;
            rebuilt.fullscreen_presenters = next.fullscreen_presenters.clone();
            rebuilt.games = next.games.clone();
            for old in &next.workspaces {
                if let Ok(id) = rebuilt.workspace_named(&old.name) {
                    rebuilt.workspaces[id.index()].tree = old.tree.clone();
                    rebuilt.workspaces[id.index()].tabs = old.tabs.clone();
                    rebuilt.workspaces[id.index()].focused = old.focused;
                }
            }
            for (&id, window) in &next.windows {
                let mut window = window.clone();
                let old = &next.workspaces[window.workspace.index()];
                window.workspace = rebuilt.workspace_named(&old.name).unwrap_or_else(|_| {
                    window.placement.workspace_change = Some(WorkspaceChange::WorkspaceRemoved);
                    WorkspaceId(0)
                });
                let monitor = rebuilt.workspaces[window.workspace.index()].monitor;
                if monitor != old.monitor {
                    let from = next.monitor(old.monitor).unwrap().work_area;
                    let to = rebuilt.monitor(monitor).unwrap().work_area;
                    window.remap_floating_rect(from, to);
                }
                window.info.monitor = monitor;
                if !window.floating
                    && !rebuilt.workspaces[window.workspace.index()]
                        .tabs
                        .iter()
                        .any(|group| group.active != id && group.members.contains(&id))
                    && !rebuilt.workspaces[window.workspace.index()].tree.contains(id)
                {
                    rebuilt.workspaces[window.workspace.index()].tree.insert(id, None);
                }
                rebuilt.windows.insert(id, window);
            }
            rebuilt.preserve_visible_workspaces(&next);
            rebuilt.active_monitor = next.active_monitor;
            rebuilt.mode =
                if next.mode == "default" || rebuilt.config.modes.contains_key(&next.mode) {
                    next.mode.clone()
                } else {
                    "default".into()
                };
            if let Ok(current) =
                rebuilt.workspace_named(&next.workspaces[next.current_workspace().index()].name)
            {
                rebuilt.active_monitor = rebuilt.workspaces[current.index()].monitor;
                rebuilt.active.insert(rebuilt.active_monitor, current);
            }
            if let Some(id) = next.focused {
                let workspace = rebuilt.windows[&id].workspace;
                rebuilt.active_monitor = rebuilt.workspaces[workspace.index()].monitor;
                if !rebuilt.windows[&id].pinned {
                    rebuilt.active.insert(rebuilt.active_monitor, workspace);
                }
                rebuilt.set_focus(Some(id));
            }
            rebuilt.dismiss_inactive_scratchpad();
            rebuilt.resume_launches(&next);
            next = rebuilt;
        }
        Event::MonitorsChanged(monitors) => {
            validate_monitors(&monitors)?;
            if let Some(loan) = next.loan {
                let home = next.windows[&loan.id].workspace;
                if [home, loan.host]
                    .iter()
                    .any(|ws| !monitors.iter().any(|m| m.id == next.workspaces[ws.index()].monitor))
                {
                    next.end_loan();
                }
            }
            next.update_monitors(world, monitors)?;
        }
    }
    next.reconcile_loan();
    next.reconcile_minimums(world);
    if edit {
        next.remember_edits(world);
    }
    if next.paused || next.games.foreground.is_some() {
        next.reservations.clear();
    } else {
        next.reservations.retain(|id, _| !next.games.covers(next.workspaces[id.index()].monitor));
    }
    next.check()?;
    let mut plan = next.plan();
    plan.close = effects.close;
    plan.launch = effects.launch;
    plan.control = effects.control;
    // Metadata/location echoes never steal focus back from a user's foreground app.
    if next.focused == world.focused && !focus_requested {
        plan.focus = None;
    }
    Ok(Transition { world: next, plan })
}

fn workspace_monitors(
    config: &Config,
    monitors: &[Monitor],
    previous: Option<&World>,
    display_change: bool,
) -> Result<Vec<MonitorId>, String> {
    let mut assignments = Vec::with_capacity(config.workspaces.len());
    let mut movable = Vec::with_capacity(config.workspaces.len());
    let mut counts = BTreeMap::<MonitorId, usize>::new();
    for (index, configured) in config.workspaces.iter().enumerate() {
        let explicit = configured
            .monitor
            .as_ref()
            .and_then(|name| monitors.iter().find(|m| &m.name == name))
            .map(|m| m.id);
        let old =
            previous.and_then(|world| world.workspaces.iter().find(|w| w.name == configured.name));
        let retained = old.map(|w| w.monitor).filter(|id| monitors.iter().any(|m| m.id == *id));
        let reconnected = previous
            .and_then(|world| world.disconnected_workspaces.get(&configured.name).copied())
            .filter(|id| monitors.iter().any(|m| m.id == *id));
        let pin = explicit.filter(|id| {
            !display_change
                || retained.is_none()
                || previous.is_some_and(|world| world.monitor(*id).is_none())
        });
        let fallback =
            if display_change && old.is_some() { 0 } else { index.min(monitors.len() - 1) };
        let monitor = pin.or(reconnected).or(retained).unwrap_or(monitors[fallback].id);
        let was_visible =
            old.is_some_and(|w| previous.is_some_and(|world| world.workspace_visible(w.id)));
        assignments.push(monitor);
        movable.push((
            explicit.is_none(),
            was_visible,
            reconnected.is_some() || retained.is_some(),
        ));
        *counts.entry(monitor).or_default() += 1;
    }
    for monitor in monitors {
        if counts.contains_key(&monitor.id) {
            continue;
        }
        let index = movable
            .iter()
            .enumerate()
            .filter(|&(index, (automatic, _, _))| *automatic && counts[&assignments[index]] > 1)
            .min_by_key(|&(index, (_, was_visible, retained))| (*was_visible, *retained, index))
            .map(|(index, _)| index)
            .ok_or("at least one workspace per connected monitor is required")?;
        *counts.get_mut(&assignments[index]).unwrap() -= 1;
        assignments[index] = monitor.id;
        counts.insert(monitor.id, 1);
    }
    Ok(assignments)
}

fn validate_monitors(monitors: &[Monitor]) -> Result<(), String> {
    if monitors.is_empty() {
        return Err("no connected monitors".into());
    }
    let mut ids = BTreeSet::new();
    for m in monitors {
        if !ids.insert(m.id)
            || m.bounds.is_empty()
            || m.work_area.is_empty()
            || !m.scale.is_finite()
            || m.scale <= 0.0
            || m.scale > 8.0
        {
            return Err("invalid monitor geometry, scale or duplicate id".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::WindowAction;
    pub(super) fn monitor(id: u32, x: i32) -> Monitor {
        Monitor {
            id: MonitorId(id),
            name: format!("monitor-{id}"),
            bounds: Rect::new(x, 0, 1920, 1080),
            work_area: Rect::new(x, 0, 1920, 1080),
            scale: 1.0,
        }
    }
    fn world() -> World {
        World::new(Config::default(), vec![monitor(1, 0)]).unwrap()
    }
    pub(super) fn window(id: u64) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            process_id: id as u32,
            process: format!("testwin-{id}"),
            class: "Test".into(),
            title: format!("Test {id}"),
            rect: Rect::new(100, 100, 600, 400),
            monitor: MonitorId(1),
        }
    }
    pub(super) fn apply(world: &mut World, event: Event) {
        *world = reduce(world, event).unwrap().world;
    }

    #[test]
    fn disabling_the_middle_rule_changes_new_admissions_and_current_matches_only() {
        use crate::desktop::{LayoutUndo, catalog};
        let config = |enabled: bool| {
            Config::load(&format!(
                r#"
[[rules]]
commands=['move-to-workspace 2']
matches=[{{process={{equals='ToggleFixture'}}}}]
[[rules]]
enabled={enabled}
commands=['move-to-workspace 3','set-floating']
game-mode='always'
matches=[{{process={{equals='ToggleFixture'}}}}]
[[rules]]
commands=[]
matches=[{{process={{equals='ToggleFixture'}}}}]
"#
            ))
            .unwrap()
        };
        let mut w = World::new(config(true), vec![monitor(1, 0)]).unwrap();
        let add =
            |id| Event::WindowAdded(WindowInfo { process: "ToggleFixture".into(), ..window(id) });
        let count = w.config.rules.len();
        let disabled = config(false);
        apply(&mut w, add(1));
        let placement = w.windows[&WindowId(1)].placement;
        assert_eq!(placement.workspace_rule, Some(count - 1));
        assert_eq!(placement.initial_workspace, Some(3));
        assert!(w.windows[&WindowId(1)].floating);
        apply(&mut w, Event::ConfigChanged(Box::new(disabled)));
        apply(&mut w, add(2));
        let status = LayoutUndo::default().status(&w, false);
        let births = [(WindowId(1), 111), (WindowId(2), 222)].into();
        let live = catalog(&w, &births, "test".into(), false, status);
        for item in &live.windows {
            assert_eq!(
                item.rules.iter().map(|r| r.index).collect::<Vec<_>>(),
                [count - 3, count - 1]
            );
        }
        assert_eq!(live.windows[0].placement, placement);
        assert_eq!(live.windows[0].workspace, "3");
        assert!(live.windows[0].state.floating);
        assert_eq!(live.windows[1].workspace, "2");
        assert!(!live.windows[1].state.floating);
        assert!(w.config.game_rule("ToggleFixture", "", "").is_none());
        apply(&mut w, Event::ConfigChanged(Box::new(config(true))));
        apply(&mut w, add(3));
        assert_eq!(w.windows[&WindowId(3)].placement.workspace_rule, Some(count - 1));
        assert!(w.windows[&WindowId(3)].floating);
    }
    #[test]
    fn pin_does_not_select_its_home_workspace_on_focus_reload_or_unpin() {
        let mut w = world();
        let id = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::Pin));
        assert!(w.windows[&id].pinned && w.windows[&id].floating);
        assert!(!w.can_stash(id));
        assert!(w.workspaces[0].tree.windows().is_empty());
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, Event::WindowAdded(window(2)));
        let active = w.active.clone();
        let history = w.app_workspaces.clone();
        assert!(w.plan().placements.iter().all(|p| p.visible));
        assert!(!w.workspace_visible(w.windows[&id].workspace));
        apply(&mut w, Event::WindowFocused(id));
        assert_eq!(w.focused, Some(id));
        assert_eq!(w.active, active);
        apply(&mut w, Event::Command(Command::FocusNext));
        assert_eq!(w.focused, Some(WindowId(2)));
        apply(&mut w, Event::Command(Command::FocusPrevious));
        assert_eq!(w.focused, Some(id));
        let mut info = window(1);
        info.rect = Rect::new(25, 30, 500, 600);
        apply(&mut w, Event::WindowChanged(info.clone()));
        assert_eq!(w.windows[&id].floating_rect, info.rect);
        let config = w.config.clone();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.active, active);
        assert_eq!(w.focused, Some(id));
        for command in [Command::Unpin, Command::TogglePin, Command::SetTiling] {
            let next = reduce(&w, Event::Command(command.clone())).unwrap().world;
            let window = &next.windows[&id];
            assert!(!window.pinned);
            assert_eq!(window.floating, command != Command::SetTiling);
            assert_eq!(window.workspace, w.current_workspace());
            assert_eq!(next.active, active);
            assert_eq!(next.app_workspaces, history);
            assert_eq!(next.focused, Some(id));
        }
        let reloaded: World = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(reloaded.plan(), w.plan());
        assert!(reloaded.windows[&id].pinned);
    }

    #[test]
    fn pin_rules_survive_paused_effects_without_pinning_a_presenter_or_game() {
        let config = Config::load(
            r#"
[[rules]]
matches = [{class={equals="Test"}}]
commands = ["pin"]
"#,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::Command(Command::Pause));
        apply(&mut w, Event::WindowAdded(window(1)));
        assert!(w.plan().placements.is_empty());
        assert!(!w.can_pin(WindowId(1)));
        apply(&mut w, Event::Command(Command::Pause));
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        assert!(w.windows[&WindowId(1)].pinned);
        assert!(w.plan().placements[0].visible);

        let game = WindowId(3);
        let presenter = WindowId(4);
        let mut games = crate::gaming::Games::default();
        games.sessions.insert(
            game,
            crate::gaming::Game {
                process: "game".into(),
                process_id: 3,
                process_birth: 1,
                monitor: MonitorId(1),
                presenting: true,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        apply(
            &mut w,
            Event::NativeFullscreen {
                foreground: Some((presenter, MonitorId(1))),
                presenters: Default::default(),
                games,
            },
        );
        for n in [2, 3, 4] {
            apply(&mut w, Event::WindowAdded(window(n)));
            assert!(!w.can_pin(WindowId(n)));
        }
        assert!(w.plan().placements.is_empty());
        apply(
            &mut w,
            Event::NativeFullscreen {
                foreground: None,
                presenters: Default::default(),
                games: Default::default(),
            },
        );
        assert!(w.windows[&WindowId(2)].pinned);
        for id in [game, presenter] {
            let window = &w.windows[&id];
            assert!(!window.pinned && !window.floating);
            assert_eq!(window.placement.mode_source, ModeSource::Tiled);
        }
    }

    #[test]
    fn pin_rules_compose_with_routing_and_ignore_dialogs_and_app_history() {
        for commands in
            [r#""pin", "move-to-workspace 3""#, r#""move-to-workspace 3", "pin""#, r#""pin""#]
        {
            let config = Config::load(&format!(
                r#"
[[rules]]
matches = [{{class={{equals="Test"}}}}]
commands = [{commands}]
"#
            ))
            .unwrap();
            let n = config.rules.len();
            let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
            w.remember_app_workspace("testwin-1".into(), WorkspaceId(1));
            let history = w.app_workspaces.clone();
            apply(&mut w, Event::WindowAdded(window(1)));
            let pin = &w.windows[&WindowId(1)];
            assert!(pin.pinned && pin.floating && w.window_visible(pin));
            assert_eq!(pin.placement.mode_rule, Some(n));
            assert_eq!(pin.placement.initial_floating, Some(true));
            assert_eq!(pin.workspace, WorkspaceId(if commands.contains("move") { 2 } else { 0 }));
            assert_eq!(w.current_workspace(), WorkspaceId(0));
            assert_eq!(w.app_workspaces, history);
            apply(
                &mut w,
                Event::DialogAdded { info: window(2), monitor: MonitorId(1), activate: false },
            );
            let dialog = &w.windows[&WindowId(2)];
            assert!(dialog.app_dialog && dialog.floating && !dialog.pinned);
            assert_eq!(dialog.placement.mode_source, ModeSource::Dialog);
            assert_eq!(w.app_workspaces, history);
        }
    }

    #[test]
    fn named_scratchpad_switches_only_the_requested_window_and_keeps_rotation() {
        use crate::command::WindowAction;
        let mut w = world();
        let assign = |id, name: &str| Event::WindowAction {
            id: WindowId(id),
            action: WindowAction::ScratchpadName { name: name.into() },
        };
        let toggle = |name: &str| Event::Command(Command::ScratchpadToggleNamed(name.into()));
        for (id, name) in [(1, "Shell"), (2, "Web")] {
            let mut info = window(id);
            info.process = name.into();
            apply(&mut w, Event::WindowAdded(info));
            assert!(reduce(&w, assign(id, name)).is_err());
            apply(&mut w, Event::Command(Command::ScratchpadStash));
            apply(&mut w, assign(id, name));
        }
        assert!(reduce(&w, assign(2, "SHELL")).is_err());
        assert_eq!(w.named_scratchpad("web"), Ok(WindowId(2)));
        apply(&mut w, assign(1, "Build shell"));
        assert!(w.named_scratchpad("Shell").is_err());
        apply(&mut w, assign(2, "Shell"));
        let history = w.app_workspaces.clone();
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, toggle("shell"));
        assert_eq!(w.shown_scratchpad(), Some(WindowId(2)));
        let transition = reduce(&w, toggle("Build shell")).unwrap();
        assert_eq!(transition.plan.focus, Some(WindowId(1)));
        assert!(transition.plan.launch.is_empty());
        assert!(transition.plan.placements.iter().all(|p| p.visible == (p.id == WindowId(1))));
        let mut undo = crate::desktop::LayoutUndo::default();
        assert!(undo.record(&w, &transition.world, "Switch scratchpad"));
        assert_eq!(
            undo.transition(&transition.world).unwrap().world.shown_scratchpad(),
            Some(WindowId(2))
        );
        w = transition.world;
        assert_eq!(w.windows[&WindowId(1)].workspace, w.current_workspace());
        apply(&mut w, toggle("BUILD SHELL"));
        assert_eq!(w.shown_scratchpad(), None);
        apply(&mut w, Event::Command(Command::ScratchpadToggle));
        assert_eq!(w.shown_scratchpad(), Some(WindowId(2)));
        assert_eq!(w.app_workspaces, history);
        apply(&mut w, assign(2, ""));
        assert!(reduce(&w, toggle("shell")).is_err());
        assert_eq!(w.shown_scratchpad(), Some(WindowId(2)));
    }

    #[test]
    fn named_scratchpad_expires_on_release_close_restart_and_identity_changes() {
        use crate::command::WindowAction;
        let mut w = world();
        let id = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::ScratchpadStash));
        apply(
            &mut w,
            Event::WindowAction {
                id,
                action: WindowAction::ScratchpadName { name: "PrivateName".into() },
            },
        );
        let toggle = || Event::Command(Command::ScratchpadToggleNamed("PrivateName".into()));
        let reload = reduce(&w, Event::ConfigChanged(Box::new(w.config.clone()))).unwrap().world;
        assert!(reduce(&reload, toggle()).is_ok());
        let saved = serde_json::to_string(&w).unwrap();
        assert!(!saved.contains("PrivateName"));
        let restored: World = serde_json::from_str(&saved).unwrap();
        let mut changed = window(1);
        changed.process_id += 500;
        let mut recycled = reduce(&w, Event::WindowRemoved(id)).unwrap().world;
        apply(&mut recycled, Event::WindowAdded(window(1)));
        apply(&mut recycled, Event::Command(Command::ScratchpadStash));
        let released =
            reduce(&w, Event::WindowAction { id, action: WindowAction::ScratchpadRelease })
                .unwrap()
                .world;
        let mut undo = crate::desktop::LayoutUndo::default();
        assert!(undo.record(&w, &released, "Release"));
        for state in [
            restored,
            reduce(&w, Event::WindowChanged(changed)).unwrap().world,
            recycled,
            undo.transition(&released).unwrap().world,
            released,
        ] {
            assert!(reduce(&state, toggle()).unwrap_err().contains("unavailable"));
        }
        for event in
            [Event::WindowSuspended { id, suspended: true }, Event::Command(Command::Pause)]
        {
            let unavailable = reduce(&w, event).unwrap().world;
            assert!(reduce(&unavailable, toggle()).is_err());
        }
    }

    #[test]
    fn scratchpad_show_prefers_a_hidden_window_over_the_one_already_shown() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::ScratchpadStash));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        apply(&mut w, Event::WindowAdded(window(2)));
        apply(&mut w, Event::Command(Command::ScratchpadStash));
        assert_eq!(w.shown_scratchpad(), Some(WindowId(1)));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.shown_scratchpad(), Some(WindowId(2)));
        assert_eq!(w.focused, Some(WindowId(2)));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.shown_scratchpad(), Some(WindowId(1)));
    }

    #[test]
    fn scratchpad_show_no_op_keeps_focus_and_the_last_undo_checkpoint() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        let show = || Event::Command(Command::ScratchpadShow);
        assert_eq!(reduce(&w, show()).unwrap().plan.focus, None);
        apply(&mut w, Event::Command(Command::ScratchpadStash));
        let first = reduce(&w, show()).unwrap().world;
        let repeated = reduce(&first, show()).unwrap();
        assert_eq!(repeated.plan.focus, Some(WindowId(1)));
        let again = repeated.world;
        let mut undo = crate::desktop::LayoutUndo::default();
        assert!(undo.record(&w, &first, "Show"));
        assert!(!undo.record(&first, &again, "Show"));
        assert_eq!(undo.transition(&again).unwrap().world.shown_scratchpad(), None);
    }

    #[test]
    fn scratchpad_rotates_hidden_windows_and_ignores_native_focus_geometry_and_dialog_echoes() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        for n in [3, 2] {
            apply(&mut w, Event::WindowAdded(window(n)));
            if n == 2 {
                apply(&mut w, Event::Command(Command::SetFloating));
            }
            apply(&mut w, Event::Command(Command::ScratchpadStash));
            assert_eq!(w.focused, Some(WindowId(1)));
            assert_eq!(w.workspaces[0].tree.windows(), [WindowId(1)]);
            assert!(w.windows[&WindowId(n)].floating);
            assert!(!w.can_pin(WindowId(n)));
            assert!(w.plan().placements.iter().all(|p| p.visible == (p.id == WindowId(1))));
        }
        let history = w.app_workspaces.clone();
        let id = WindowId(3);
        let rect = w.windows[&id].floating_rect;
        apply(&mut w, Event::WindowFocused(id));
        apply(&mut w, Event::WindowChanged(window(3)));
        apply(&mut w, Event::DialogRecognized(id, None));
        apply(&mut w, Event::Command(Command::FocusNext));
        assert_eq!(w.focused, Some(WindowId(1)));
        assert_eq!(w.windows[&id].floating_rect, rect);
        assert!(!w.window_visible(&w.windows[&id]));
        for action in [
            WindowAction::Focus,
            WindowAction::Float,
            WindowAction::Tile,
            WindowAction::MoveToWorkspace { workspace: "2".into(), follow: true },
        ] {
            assert!(reduce(&w, Event::WindowAction { id, action }).is_err());
        }
        apply(&mut w, Event::Command(Command::ScratchpadToggle));
        assert_eq!(w.focused, Some(id));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.focused, Some(WindowId(2)));
        assert!(!w.window_visible(&w.windows[&id]));
        apply(&mut w, Event::Command(Command::ScratchpadToggle));
        assert_eq!(w.focused, Some(WindowId(1)));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.focused, Some(id));
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        assert_eq!(w.shown_scratchpad(), None);
        apply(&mut w, Event::WindowFocused(id));
        assert_eq!(w.current_workspace(), WorkspaceId(1));
        assert_eq!(w.focused, None);
        apply(&mut w, Event::WindowAction { id, action: WindowAction::ScratchpadShow });
        assert_eq!(w.focused, Some(id));
        assert_eq!(w.windows[&id].workspace, w.current_workspace());
        apply(&mut w, Event::Command(Command::ScratchpadRelease));
        assert!(w.can_drop(id));
        assert_eq!(w.workspaces[1].tree.windows(), [id]);
        assert_eq!(w.app_workspaces, history);
        assert_eq!(w.windows[&id].scratchpad, None);
        assert!(w.windows[&WindowId(2)].scratchpad.is_some());
    }

    #[test]
    fn scratchpad_remaps_across_displays_and_suspension_requires_an_explicit_show() {
        let displays = vec![monitor(1, 0), monitor(2, 1920)];
        let mut w = World::new(Config::default(), displays.clone()).unwrap();
        let id = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::ScratchpadStash));
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.windows[&id].info.monitor, MonitorId(2));
        assert_eq!(w.windows[&id].floating_rect.center(), displays[1].work_area.center());
        apply(&mut w, Event::WindowSuspended { id, suspended: true });
        assert_eq!(w.shown_scratchpad(), None);
        assert!(w.plan().placements.is_empty());
        assert!(
            reduce(&w, Event::WindowAction { id, action: WindowAction::ScratchpadShow }).is_err()
        );
        apply(&mut w, Event::WindowSuspended { id, suspended: false });
        assert!(!w.plan().placements[0].visible);
        let reloaded: World = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(reloaded.plan(), w.plan());
        assert!(reloaded.windows[&id].scratchpad.is_some());
        apply(&mut w, Event::MonitorsChanged(vec![monitor(1, 0)]));
        assert!(!w.plan().placements[0].visible);
        let mut config = w.config.clone();
        config.rules.clear();
        config.workspaces.remove(1);
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert!(!w.plan().placements[0].visible);
        apply(&mut w, Event::Command(Command::ScratchpadShow));
        assert_eq!(w.windows[&id].info.monitor, MonitorId(1));
        assert_eq!(w.windows[&id].floating_rect.center(), displays[0].work_area.center());
        apply(&mut w, Event::DialogRecognized(id, None));
        assert!(w.windows[&id].app_dialog && w.windows[&id].scratchpad.is_none());
    }

    #[test]
    fn pin_and_stash_reject_unavailable_windows_and_game_displays() {
        let mut w = world();
        let id = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(1)));
        let unavailable = |w: &World| {
            assert!(!w.can_pin(id) && !w.can_stash(id));
            for action in [WindowAction::Pin, WindowAction::ScratchpadStash] {
                assert!(reduce(w, Event::WindowAction { id, action }).is_err());
            }
        };
        for event in [
            Event::WindowRemoved(id),
            Event::Command(Command::Pause),
            Event::WindowSuspended { id, suspended: true },
            Event::DialogRecognized(id, None),
            Event::Command(Command::ToggleFullscreen),
            Event::NativeFullscreen {
                foreground: Some((id, MonitorId(1))),
                presenters: Default::default(),
                games: Default::default(),
            },
        ] {
            unavailable(&reduce(&w, event).unwrap().world);
        }
        w.games.sessions.insert(
            WindowId(3),
            crate::gaming::Game {
                process: "game".into(),
                process_id: 3,
                process_birth: 1,
                monitor: MonitorId(1),
                presenting: true,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        unavailable(&w);
        assert!(w.plan().placements.is_empty());
        assert!(reduce(&w, Event::Command(Command::Pin)).is_err());
        assert!(reduce(&w, Event::Command(Command::ScratchpadStash)).is_err());
    }

    #[test]
    fn tile_drop_zones_use_normalized_quarters_and_reject_outside_points() {
        let rect = Rect::new(-100, -50, 200, 100);
        for (x, y, zone) in [
            (-51, 0, DropZone::Left),
            (50, 0, DropZone::Right),
            (0, -26, DropZone::Top),
            (0, 25, DropZone::Bottom),
            (49, 24, DropZone::Center),
            (-50, -25, DropZone::Center),
            (-80, -35, DropZone::Left),
            (-80, -45, DropZone::Top),
        ] {
            assert_eq!(DropZone::at(rect, Point::new(x, y)), Some(zone));
        }
        for (x, y) in [(-101, 0), (100, 0), (0, -51), (0, 50)] {
            assert_eq!(DropZone::at(rect, Point::new(x, y)), None);
        }
        assert_eq!(DropZone::at(Rect::default(), Point::default()), None);
        assert_eq!(
            DropZone::at(Rect::new(i32::MAX, 0, 1, 1), Point::new(i32::MAX, 0)),
            Some(DropZone::Center)
        );
    }

    #[test]
    fn tile_drop_uses_post_removal_geometry_and_preview_preserves_input_state() {
        let mut w = world();
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let before = w.clone();
        let event = |zone| Event::TileDrop { id: WindowId(3), target: WindowId(1), zone };
        let split = reduce(&w, event(DropZone::Bottom)).unwrap();
        assert_eq!(w, before);
        assert_eq!(split.plan, reduce(&w, event(DropZone::Bottom)).unwrap().plan);
        let frame =
            |plan: &Plan, id| plan.placements.iter().find(|p| p.id == WindowId(id)).unwrap().rect;
        let a = frame(&split.plan, 1);
        let b = frame(&split.plan, 2);
        let c = frame(&split.plan, 3);
        assert_eq!((a.x, a.width), (c.x, c.width));
        assert_eq!(a.width, b.width);
        assert_eq!(a.height, c.height);
        assert_eq!(a.bottom() + w.config.gaps.inner, c.y);
        assert_eq!(split.plan.focus, Some(WindowId(3)));
        let swapped = reduce(
            &split.world,
            Event::TileDrop { id: WindowId(2), target: WindowId(3), zone: DropZone::Center },
        )
        .unwrap();
        assert_eq!(frame(&swapped.plan, 1), a);
        assert_eq!(frame(&swapped.plan, 2), c);
        assert_eq!(frame(&swapped.plan, 3), b);
        assert_eq!(swapped.plan.focus, Some(WindowId(2)));
        assert_eq!(swapped.world.app_workspaces, w.app_workspaces);
    }

    #[test]
    fn a_swap_previews_both_unequal_frames_in_their_own_monitor_coordinates() {
        let mut other = monitor(2, -1280);
        other.bounds.width = 1280;
        other.work_area.width = 1280;
        other.scale = 1.5;
        let mut w = World::new(Config::default(), vec![monitor(1, 0), other]).unwrap();
        for id in 1..=3 {
            let mut info = window(id);
            if id == 3 {
                info.monitor = MonitorId(2);
                info.rect.x = -900;
            }
            apply(&mut w, Event::WindowAdded(info));
        }
        let (source, target) = (WindowId(1), WindowId(3));
        let original = w.clone();
        let event = Event::TileDrop { id: source, target, zone: DropZone::Center };
        let preview = reduce(&w, event.clone()).unwrap().plan;
        let frames = preview.drop_frames(source, target, DropZone::Center).unwrap();
        assert!(frames.rect.x < 0 && frames.return_rect.unwrap().x >= 0);
        assert_ne!(frames.rect.width, frames.return_rect.unwrap().width);
        assert_eq!(original, w);
        let mut closed = w.clone();
        apply(&mut closed, Event::WindowRemoved(target));
        let reflow = closed.plan();
        assert!(reflow.drop_frames(source, target, DropZone::Center).is_none());
        assert!(reduce(&closed, event.clone()).is_err());
        assert_eq!(closed.plan(), reflow);
        apply(&mut w, event);
        let actual = w.plan();
        let frame = |id| actual.placements.iter().find(|p| p.id == id).unwrap().rect;
        assert_eq!(frames.rect, frame(source));
        assert_eq!(frames.return_rect, Some(frame(target)));
        assert!(serde_json::to_value(frames).unwrap().get("return_rect").is_some());
        let split =
            reduce(&original, Event::TileDrop { id: source, target, zone: DropZone::Right })
                .unwrap()
                .plan;
        let single = split.drop_frames(source, target, DropZone::Right).unwrap();
        assert_eq!(single.return_rect, None);
        assert!(serde_json::to_value(single).unwrap().get("return_rect").is_none());
    }

    #[test]
    fn tile_drop_preserves_visible_workspaces_and_updates_monitor_assignment_and_history() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, -1920)]).unwrap();
        for n in 1..=4 {
            let mut info = window(n);
            if n > 2 {
                info.monitor = MonitorId(2);
                info.rect.x -= 1920;
            }
            apply(&mut w, Event::WindowAdded(info));
        }
        let id = WindowId(2);
        let target = WindowId(4);
        apply(&mut w, Event::WindowFocused(id));
        for zone in [DropZone::Center, DropZone::Top] {
            let changed = reduce(&w, Event::TileDrop { id, target, zone }).unwrap();
            let next = &changed.world;
            assert_eq!(next.active, w.active);
            assert_eq!(next.active_monitor, MonitorId(2));
            assert_eq!(next.focused, Some(id));
            assert_eq!(next.windows[&id].info.monitor, MonitorId(2));
            assert_eq!(next.windows[&id].placement.workspace_change, Some(WorkspaceChange::Manual));
            assert_eq!(next.app_workspaces["testwin-2"], "2");
            assert_eq!(next.windows[&id].floating_rect.x, w.windows[&id].floating_rect.x - 1920);
            if zone == DropZone::Center {
                assert_eq!(next.windows[&target].info.monitor, MonitorId(1));
                assert_eq!(next.workspaces[0].focused, Some(target));
                assert_eq!(next.app_workspaces["testwin-4"], "1");
            } else {
                assert_eq!(next.workspaces[0].tree.windows(), [WindowId(1)]);
                assert_eq!(next.app_workspaces["testwin-4"], "2");
            }
            let mut undo = crate::desktop::LayoutUndo::default();
            assert!(undo.record(&w, next, "Drop tile"));
            let restored = undo.transition(next).unwrap();
            assert_eq!(restored.plan, w.plan());
            assert_eq!(restored.world.app_workspaces, w.app_workspaces);
            assert_eq!(restored.world.workspaces, w.workspaces);
        }
    }

    #[test]
    fn tile_drop_to_hidden_workspace_stays_put_and_undo_preserves_same_app_history() {
        let mut w = world();
        let id = WindowId(4);
        let target = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(id.0)));
        let mut other = window(target.0);
        other.process = w.windows[&id].info.process.clone();
        apply(&mut w, Event::WindowAdded(other));
        apply(
            &mut w,
            Event::Command(Command::MoveToWorkspace { workspace: "2".into(), follow: false }),
        );
        assert_eq!(w.app_workspaces["testwin-4"], "2");
        for zone in [DropZone::Left, DropZone::Center] {
            let next = reduce(&w, Event::TileDrop { id, target, zone }).unwrap().world;
            assert_eq!(next.active, w.active);
            assert_eq!(next.focused, (zone == DropZone::Center).then_some(target));
            assert_eq!(next.app_workspaces["testwin-4"], "2");
            let mut undo = crate::desktop::LayoutUndo::default();
            undo.record(&w, &next, "Drop tile");
            assert_eq!(undo.transition(&next).unwrap().world.app_workspaces, w.app_workspaces);
        }
    }

    #[test]
    fn tile_drop_rejects_unavailable_endpoints_and_pause() {
        let mut w = world();
        let id = WindowId(1);
        let target = WindowId(2);
        for n in 1..=2 {
            apply(&mut w, Event::WindowAdded(window(n)));
        }
        let drop = |id, target| Event::TileDrop { id, target, zone: DropZone::Left };
        assert!(reduce(&w, drop(id, id)).is_err());
        let unavailable = |w: &World| {
            assert!(!w.can_drop(target));
            assert!(reduce(w, drop(id, target)).is_err());
            assert!(reduce(w, drop(target, id)).is_err());
        };
        for event in [
            Event::WindowRemoved(target),
            Event::Command(Command::Pause),
            Event::WindowSuspended { id: target, suspended: true },
            Event::Command(Command::ToggleFullscreen),
            Event::Command(Command::SetFloating),
            Event::NativeFullscreen {
                foreground: Some((target, MonitorId(1))),
                presenters: Default::default(),
                games: Default::default(),
            },
        ] {
            unavailable(&reduce(&w, event).unwrap().world);
        }
        let mut dialog = w.clone();
        apply(&mut dialog, Event::Command(Command::SetTiling));
        apply(&mut dialog, Event::DialogRecognized(target, None));
        assert!(!dialog.windows[&target].floating);
        unavailable(&dialog);
        w.games.sessions.insert(
            target,
            crate::gaming::Game {
                process: "game".into(),
                process_id: 2,
                process_birth: 1,
                monitor: MonitorId(1),
                presenting: false,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        unavailable(&w);
        w.games.sessions.get_mut(&target).unwrap().presenting = true;
        assert!(!w.can_drop(id));
    }

    #[test]
    fn admission_reasons_capture_effective_rule_numbers_without_capturing_user_text() {
        let config = Config::load(
            r#"
[aliases]
send = ["move-to-workspace 3", "set-floating"]
skip = ["ignore"]
[[rules]]
matches = [{title={equals="Private document"}}]
commands = ["move-to-workspace 2", "set-tiling"]
[[rules]]
matches = [{title={equals="Private document"}}]
commands = ["send", "move-to-monitor right"]
[[rules]]
matches = [{title={equals="Ignored document"}}]
commands = ["skip"]
"#,
        )
        .unwrap();
        let n = config.rules.len();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        let mut info = window(1);
        info.title = "Ignored document".into();
        assert_eq!(w.ignoring_rule(&info), Some(n));
        apply(&mut w, Event::WindowAdded(info.clone()));
        assert!(w.windows.is_empty());
        info.title = "Private document".into();
        assert_eq!(w.ignoring_rule(&info), None);
        apply(&mut w, Event::WindowAdded(info.clone()));
        let reason = w.windows[&info.id].placement;
        assert_eq!(
            serde_json::to_value(reason).unwrap(),
            serde_json::json!({
                "initial_workspace": 3, "workspace_source":"rule", "workspace_rule": n - 1,
                "initial_floating":true, "mode_source":"rule", "mode_rule": n - 1,
                "workspace_change":null, "mode_change":null
            })
        );
        info.title = "New title".into();
        apply(&mut w, Event::WindowChanged(info.clone()));
        apply(&mut w, Event::ConfigChanged(Box::default()));
        let mut saved = serde_json::to_value(&w).unwrap();
        let restored: World = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(restored.windows[&info.id].placement, reason);
        saved["windows"]["1"].as_object_mut().unwrap().remove("placement");
        let legacy: World = serde_json::from_value(saved).unwrap();
        assert_eq!(legacy.windows[&info.id].placement, PlacementReason::default());
        assert_eq!(legacy.plan(), restored.plan());
    }

    #[test]
    fn admission_reasons_distinguish_history_dialog_and_later_reclassification() {
        let mut w = world();
        let id = WindowId(1);
        apply(&mut w, Event::WindowAdded(window(1)));
        assert_eq!(w.windows[&id].placement.workspace_source, WorkspaceSource::ActiveWorkspace);
        apply(
            &mut w,
            Event::Command(Command::MoveToWorkspace { workspace: "2".into(), follow: false }),
        );
        apply(&mut w, Event::WindowRemoved(id));
        apply(&mut w, Event::WindowAdded(window(1)));
        let reason = w.windows[&id].placement;
        assert_eq!(reason.workspace_source, WorkspaceSource::AppHistory);
        assert_eq!(reason.initial_workspace, Some(2));
        assert_eq!(reason.mode_source, ModeSource::Tiled);
        apply(&mut w, Event::DialogRecognized(id, None));
        assert_eq!(w.windows[&id].placement.mode_change, Some(ModeChange::Dialog));
        let config = Config::load("workspaces = [{name = '1'}]").unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(
            w.windows[&id].placement.workspace_change,
            Some(WorkspaceChange::WorkspaceRemoved)
        );
        assert_eq!(w.windows[&id].placement.initial_workspace, Some(2));
        apply(
            &mut w,
            Event::DialogAdded { info: window(2), monitor: MonitorId(1), activate: false },
        );
        let dialog = w.windows[&WindowId(2)].placement;
        assert_eq!(dialog.workspace_source, WorkspaceSource::InvokingDialog);
        assert_eq!(dialog.mode_source, ModeSource::Dialog);
        assert_eq!(dialog.initial_floating, Some(true));
        apply(&mut w, Event::WindowAdded(window(3)));
        apply(&mut w, Event::PlacementRejected(WindowId(3)));
        assert_eq!(
            w.windows[&WindowId(3)].placement.mode_change,
            Some(ModeChange::PlacementRefused)
        );
    }

    #[test]
    fn lone_tile_width_uses_effective_tree_and_monitor_scale() {
        let mut screen = monitor(1, -1920);
        screen.scale = 1.5;
        let mut w =
            World::new(Config::load("single-window-max-width=801").unwrap(), vec![screen]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        let full = w.tiling_area(w.current_workspace());
        let single = full.centered(Size { width: 1202, height: full.height });
        assert_eq!(w.plan().placements[0].rect, single);
        apply(&mut w, Event::Command(Command::ToggleFullscreen));
        assert_eq!(w.plan().placements[0].rect, w.monitors[0].bounds);
        apply(&mut w, Event::Command(Command::ToggleFullscreen));
        apply(&mut w, Event::WindowAdded(window(2)));
        let both = w.plan().placements;
        assert_eq!(both[0].rect.x, full.x);
        assert_eq!(both[1].rect.right(), full.right());
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        assert_eq!(w.plan().placements[0].rect, single);
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: false });
        assert_eq!(w.plan().placements, both);
        apply(&mut w, Event::WindowFocused(WindowId(2)));
        apply(&mut w, Event::Command(Command::SetFloating));
        assert_eq!(w.plan().placements[0].rect, single);
        w.config.single_window_max_width = 16384;
        assert_eq!(w.plan().placements[0].rect, full);
    }

    #[test]
    fn dialogs_use_the_invoking_workspace_without_disturbing_tiles_or_app_history() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        let main = window(1);
        apply(&mut w, Event::WindowAdded(main.clone()));
        let main_rect = w.plan().placements[0].rect;
        let mut dialog = window(2);
        dialog.process = main.process.clone();
        dialog.rect = Rect::new(2200, 80, 500, 310);
        let id = dialog.id;
        let active = w.active[&MonitorId(2)];
        let opened = reduce(
            &w,
            Event::DialogAdded { info: dialog.clone(), monitor: MonitorId(2), activate: true },
        )
        .unwrap();
        assert_eq!(opened.plan.focus, Some(id));
        assert_eq!(
            opened.plan.placements.iter().find(|p| p.id == main.id).unwrap().rect,
            main_rect
        );
        w = opened.world;
        assert!(w.windows[&id].app_dialog);
        assert!(w.windows[&id].floating);
        assert_eq!(w.windows[&id].workspace, active);
        assert_eq!(w.windows[&id].floating_rect, dialog.rect);
        assert!(!w.workspaces[active.index()].tree.contains(id));

        apply(
            &mut w,
            Event::Command(Command::MoveToWorkspace { workspace: "4".into(), follow: true }),
        );
        assert_eq!(w.app_workspaces[&main.process], "1");
        apply(&mut w, Event::WindowRemoved(id));
        dialog.process = "no-main-window".into();
        apply(&mut w, Event::DialogAdded { info: dialog, monitor: MonitorId(1), activate: true });
        let area = w.monitor(MonitorId(1)).unwrap().work_area;
        assert_eq!(w.windows[&id].floating_rect, area.centered(Size { width: 500, height: 310 }));
        assert!(!w.app_workspaces.contains_key("no-main-window"));
        w.check().unwrap();
    }

    #[test]
    fn title_changes_on_an_inactive_workspace_preserve_the_visible_dialog_frame() {
        let mut w = world();
        let mut info = window(1);
        let id = info.id;
        let opening = info.rect;
        let area = w.monitors[0].work_area;
        apply(
            &mut w,
            Event::DialogAdded { info: info.clone(), monitor: MonitorId(1), activate: true },
        );
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        assert!(!w.plan().placements[0].visible);
        assert!(!w.windows[&id].suspended);

        info.title = "Background update".into();
        info.rect = Rect::new(0, 0, 1, 1);
        apply(&mut w, Event::WindowChanged(info));
        assert_eq!(w.windows[&id].info.title, "Background update");
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        assert_eq!(w.plan().placements[0].rect, opening);
        assert_eq!(w.windows[&id].requested_dialog_frame(opening, area), Some(opening));
    }

    #[test]
    fn a_foreground_dialog_keeps_native_focus_while_desktop_membership_settles() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        let dialog = window(2);
        let id = dialog.id;
        let frame = dialog.rect;
        apply(&mut w, Event::DialogAdded { info: dialog, monitor: MonitorId(1), activate: true });
        assert_eq!(w.focused, Some(id));

        let mut pending = reduce(&w, Event::WindowSuspended { id, suspended: true }).unwrap();
        assert_eq!(pending.plan.focus, Some(WindowId(1)));
        pending.observe_opening_foreground(&w, id);
        assert_eq!(pending.plan.focus, None);
        assert_eq!(pending.world.focused, Some(WindowId(1)));
        assert!(pending.plan.placements.iter().all(|p| p.id != id));

        let mut resumed = reduce(&pending.world, Event::DialogResumed { id, frame }).unwrap();
        resumed.observe_opening_foreground(&pending.world, id);
        assert_eq!(resumed.plan.focus, None);
        assert_eq!(resumed.world.focused, Some(id));
        assert_eq!(resumed.plan.placements, w.plan().placements);
    }

    #[test]
    fn an_app_resize_survives_suspension_and_a_posted_opening_frame() {
        let mut w = world();
        let opening = Rect::new(67, 80, 382, 242);
        let compact = Rect::new(67, 80, 290, 184);
        let area = w.monitors[0].work_area;
        let mut info = window(1);
        info.rect = opening;
        let id = info.id;
        apply(
            &mut w,
            Event::DialogAdded { info: info.clone(), monitor: MonitorId(1), activate: true },
        );
        assert_eq!(w.windows[&id].requested_dialog_frame(compact, area), Some(compact));

        // The native resize reached metadata while the old plan and native
        // frame still described the opening size.
        let mut split = w.clone();
        split.windows.get_mut(&id).unwrap().info.rect = compact;
        assert_eq!(split.plan().placements[0].rect, opening);
        assert_eq!(split.windows[&id].requested_dialog_frame(opening, area), Some(compact));
        let mut resuming = split.clone();
        apply(&mut resuming, Event::WindowSuspended { id, suspended: true });
        apply(&mut resuming, Event::DialogResumed { id, frame: opening });
        assert_eq!(resuming.windows[&id].floating_rect, compact);
        assert_eq!(resuming.windows[&id].requested_dialog_frame(opening, area), None);
        let confirmed = split.windows[&id].info.clone();
        apply(&mut split, Event::WindowChanged(confirmed));
        assert_eq!(split.plan().placements[0].rect, compact);

        apply(&mut w, Event::WindowSuspended { id, suspended: true });
        info.rect = Rect::new(0, 0, 1, 1);
        apply(&mut w, Event::WindowChanged(info.clone()));
        assert_eq!(w.windows[&id].info.rect, opening);
        assert_eq!(w.windows[&id].floating_rect, opening);
        info.rect = compact;
        apply(&mut w, Event::VisibleDialogChanged(info));
        assert!(w.plan().placements.is_empty());
        assert_eq!(w.windows[&id].floating_rect, compact);
        apply(&mut w, Event::DialogResumed { id, frame: compact });
        assert_eq!(w.plan().placements[0].rect, compact);

        apply(&mut w, Event::WindowFocused(id));
        let before = w.clone();
        apply(&mut w, Event::Command(Command::Move(Direction::Right)));
        let mut undo = crate::desktop::LayoutUndo::default();
        undo.record(&before, &w, "Move");
        let undone = undo.transition(&w).unwrap().world;
        assert_eq!(undone.windows[&id].floating_rect, compact);
        assert_eq!(
            undone.windows[&id].requested_dialog_frame(w.windows[&id].floating_rect, area),
            None
        );

        let mut full = before;
        apply(&mut full, Event::Command(Command::ToggleFullscreen));
        apply(&mut full, Event::Command(Command::ToggleFullscreen));
        assert_eq!(full.windows[&id].requested_dialog_frame(area, area), None);
        assert_eq!(full.plan().placements[0].rect, compact);
        assert_eq!(w.windows[&id].requested_dialog_frame(compact, area), None);
        let requested = w.windows[&id].floating_rect;
        apply(&mut w, Event::DialogResumed { id, frame: compact });
        assert_eq!(w.windows[&id].floating_rect, requested);
    }

    #[test]
    fn showing_a_modeless_dialog_preserves_document_focus_until_native_activation() {
        let mut w = world();
        let main = window(1);
        apply(&mut w, Event::WindowAdded(main.clone()));
        let ws = w.current_workspace();
        let mut dialog = window(2);
        dialog.process = main.process.clone();
        let id = dialog.id;
        let transition = reduce(
            &w,
            Event::DialogAdded { info: dialog, monitor: w.active_monitor, activate: false },
        )
        .unwrap();
        assert!(transition.plan.placements.iter().any(|p| p.id == id && p.visible && p.floating));
        assert_eq!(transition.plan.focus, None);
        w = transition.world;
        assert_eq!(w.focused, Some(main.id));
        assert_eq!(w.workspaces[ws.index()].focused, Some(main.id));
        // A modeless host can shrink to its content after its first show.
        let mut resized = w.windows[&id].info.clone();
        let content = Rect::new(100, 100, 360, 240);
        resized.rect = content;
        let resized = reduce(&w, Event::WindowChanged(resized)).unwrap();
        assert_eq!(resized.plan.focus, None);
        assert!(resized.plan.placements.iter().any(|p| p.id == id && p.rect == content));
        w = resized.world;
        assert_eq!(w.windows[&id].floating_rect, content);
        assert_eq!(w.focused, Some(main.id));
        apply(&mut w, Event::WindowFocused(id));
        assert_eq!(w.focused, Some(id));
    }

    #[test]
    fn dialog_placement_preserves_natural_bounds_and_honors_explicit_rules() {
        let config = Config::load(
            r#"
[[rules]]
commands=['set-floating', 'move-to-workspace 1']
matches=[{title={equals='Routed'}}]
[[rules]]
commands=['set-tiling']
matches=[{title={equals='Tile'}}]
[[rules]]
commands=['ignore']
matches=[{title={equals='Ignored'}}]
"#,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        let mut dialog = window(1);
        let id = dialog.id;
        dialog.title = "Routed".into();
        dialog.rect = Rect::new(-8, 900, 450, 240);
        apply(
            &mut w,
            Event::DialogAdded { info: dialog.clone(), monitor: MonitorId(2), activate: true },
        );
        assert_eq!(w.windows[&id].workspace, w.workspace_named("1").unwrap());
        assert_eq!(w.windows[&id].floating_rect, Rect::new(0, 840, 450, 240));
        assert_eq!(w.windows[&id].explicit_floating, Some(true));

        apply(&mut w, Event::WindowRemoved(id));
        dialog.title = "Tile".into();
        apply(
            &mut w,
            Event::DialogAdded { info: dialog.clone(), monitor: MonitorId(1), activate: true },
        );
        assert!(!w.windows[&id].floating);
        assert!(w.workspaces[0].tree.contains(id));
        assert_eq!(w.windows[&id].explicit_floating, Some(false));
        apply(&mut w, Event::Command(Command::ToggleFloating));
        assert_eq!(w.windows[&id].floating_rect, Rect::new(0, 840, 450, 240));

        apply(&mut w, Event::WindowRemoved(id));
        dialog.title = "Ignored".into();
        apply(&mut w, Event::DialogAdded { info: dialog, monitor: MonitorId(2), activate: true });
        assert!(!w.windows.contains_key(&id));
        assert!(w.app_workspaces.is_empty());
    }

    #[test]
    fn recognizing_a_legacy_tile_uses_the_original_frame_and_preserves_focus_and_workspace() {
        let config = Config::load(
            r#"
[[rules]]
commands=['exec example','move-to-workspace 3']
matches=[{title={equals='Export'}}]
"#,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        let mut dialog = window(2);
        dialog.title = "Export".into();
        let id = dialog.id;
        let original = dialog.rect;
        let added = reduce(&w, Event::WindowAdded(dialog.clone())).unwrap();
        assert_eq!(added.plan.launch, ["example"]);
        w = added.world;
        dialog.rect = Rect::new(15, 40, 1870, 1000);
        apply(&mut w, Event::WindowChanged(dialog));
        // The older journal did not store either dialog classification or explicit mode.
        let json = serde_json::to_string(&w).unwrap();
        assert!(!json.contains("app_dialog") && !json.contains("explicit_floating"));
        let legacy: World = serde_json::from_str(&json).unwrap();
        let requested = Rect::new(90, 100, 432, 231);
        let resized = reduce(&legacy, Event::DialogRecognized(id, Some(requested))).unwrap();
        assert_eq!(resized.world.windows[&id].floating_rect, requested);
        let restored = reduce(&legacy, Event::DialogRecognized(id, None)).unwrap();
        assert!(restored.plan.launch.is_empty());
        assert_eq!(restored.plan.focus, None);
        assert_eq!(restored.world.focused, legacy.focused);
        assert_eq!(restored.world.windows[&id].workspace, legacy.windows[&id].workspace);
        assert_eq!(restored.world.windows[&id].floating_rect, original);
        assert!(restored.world.windows[&id].floating);
        assert!(!restored.plan.placements.iter().find(|p| p.id == id).unwrap().visible);
        let duplicate = reduce(&restored.world, Event::DialogRecognized(id, None)).unwrap();
        assert_eq!(duplicate.world, restored.world);
        assert_eq!(duplicate.plan, restored.plan);
        duplicate.world.check().unwrap();
    }

    #[test]
    fn an_explicit_tile_choice_survives_late_dialog_recognition_and_restart() {
        let mut w = world();
        let dialog = window(1);
        let id = dialog.id;
        apply(&mut w, Event::WindowAdded(dialog.clone()));
        apply(&mut w, Event::WindowAction { id, action: crate::command::WindowAction::Tile });
        let mut resumed: World = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        apply(&mut resumed, Event::DialogRecognized(id, None));
        assert!(resumed.windows[&id].app_dialog);
        assert!(!resumed.windows[&id].floating);
        assert!(resumed.workspaces[0].tree.contains(id));
        apply(&mut resumed, Event::Command(Command::SetFloating));
        assert_eq!(resumed.windows[&id].floating_rect, dialog.rect);
        assert_eq!(resumed.windows[&id].explicit_floating, Some(true));
        resumed.check().unwrap();
    }

    #[test]
    fn foreground_reopen_selects_the_assigned_workspace_before_placement() {
        for reuse_window in [false, true] {
            let mut w = world();
            apply(&mut w, Event::WindowAdded(window(1)));
            let mut chat = window(2);
            chat.process = "ChatGPT".into();
            apply(&mut w, Event::WindowAdded(chat.clone()));
            let mut peer = window(3);
            peer.process = "claude".into();
            apply(&mut w, Event::WindowAdded(peer));
            apply(&mut w, Event::WindowFocused(chat.id));
            let reopen = if reuse_window {
                apply(&mut w, Event::WindowSuspended { id: chat.id, suspended: true });
                Event::WindowSuspended { id: chat.id, suspended: false }
            } else {
                apply(&mut w, Event::WindowRemoved(chat.id));
                chat.id = WindowId(4);
                chat.process_id = 4;
                Event::WindowAdded(chat.clone())
            };
            apply(&mut w, Event::Command(Command::Workspace("1".into())));
            let before = w.plan().placements.into_iter().find(|p| p.visible).unwrap();
            let mut opened = reduce(&w, reopen).unwrap();
            opened.observe_opening_foreground(&w, chat.id);
            opened.world.check().unwrap();
            assert_eq!(opened.world.focused, Some(chat.id));
            assert_eq!(opened.world.current_workspace(), w.workspace_named("10").unwrap());
            assert_eq!(opened.plan.focus, None);
            assert_eq!(opened.plan.placements.len(), 3);
            for placement in &opened.plan.placements {
                assert_eq!(placement.visible, placement.id != before.id);
            }
            let scene = crate::scene::derive(&opened.world, &BTreeMap::new(), None);
            let selected: Vec<_> = scene.bars[0]
                .items
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.command.as_deref())
                .collect();
            assert_eq!(selected, [Some("workspace 10")]);
            let back =
                reduce(&opened.world, Event::Command(Command::Workspace("1".into()))).unwrap();
            assert_eq!(back.world.focused, Some(before.id));
            assert_eq!(
                back.plan.placements.into_iter().filter(|p| p.visible).collect::<Vec<_>>(),
                [before]
            );
        }
    }

    #[test]
    fn background_discovery_does_not_follow_an_old_foreground_window() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        let mut chat = window(2);
        chat.process = "ChatGPT".into();
        let mut background = reduce(&w, Event::WindowAdded(chat.clone())).unwrap();
        background.observe_opening_foreground(&w, WindowId(1));
        assert_eq!(background.world.focused, Some(WindowId(1)));
        assert_eq!(background.world.current_workspace(), w.workspace_named("1").unwrap());
        assert!(background.plan.placements.iter().any(|p| p.id == chat.id && !p.visible));

        w = background.world;
        apply(&mut w, Event::WindowFocused(chat.id));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        let mut discovery = reduce(&w, Event::WindowAdded(window(3))).unwrap();
        discovery.observe_opening_foreground(&w, chat.id);
        assert_eq!(discovery.world.active, w.active);
        assert!(discovery.plan.placements.iter().any(|p| p.id == chat.id && !p.visible));
    }

    #[test]
    fn unassigned_app_reopens_in_its_last_workspace() {
        let mut w = world();
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        let mut app = window(1);
        app.process = "Reader.EXE".into();
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert_eq!(w.windows[&app.id].workspace, w.workspace_named("2").unwrap());

        apply(
            &mut w,
            Event::WindowAction {
                id: app.id,
                action: crate::command::WindowAction::MoveToWorkspace {
                    workspace: "3".into(),
                    follow: false,
                },
            },
        );
        apply(&mut w, Event::WindowRemoved(app.id));
        apply(&mut w, Event::WindowAdded(window(2)));
        app.id = WindowId(3);
        app.process_id = 481;
        app.process = "reader".into();
        app.title = "Another document".into();
        apply(&mut w, Event::WindowAdded(app.clone()));

        assert_eq!(w.windows[&app.id].workspace, w.workspace_named("3").unwrap());
        assert_eq!(w.windows[&WindowId(2)].workspace, w.workspace_named("2").unwrap());
        assert_eq!(w.focused, Some(WindowId(2)));
    }

    #[test]
    fn an_explicit_workspace_alias_takes_precedence_over_app_history() {
        let config = Config::load(
            r#"[aliases]
route-reader=['move-to-workspace 4']
[[rules]]
commands=['route-reader']
matches=[{title={equals='Assigned document'}}]
[[rules]]
commands=['ignore']
matches=[{title={equals='Ignored document'}}]
[[rules]]
commands=['set-floating']
matches=[{class={equals='Reader tools'}}]
"#,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        let mut app = window(1);
        app.process = "reader".into();
        apply(&mut w, Event::WindowAdded(app.clone()));
        apply(&mut w, Event::WindowRemoved(app.id));

        apply(&mut w, Event::Command(Command::Workspace("5".into())));
        app.id = WindowId(2);
        app.title = "Assigned document".into();
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert_eq!(w.windows[&app.id].workspace, w.workspace_named("4").unwrap());
        app.id = WindowId(3);
        app.title = "Ignored document".into();
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert!(!w.windows.contains_key(&app.id));
        app.id = WindowId(4);
        app.title.clear();
        app.class = "Reader tools".into();
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert_eq!(w.windows[&app.id].workspace, w.workspace_named("2").unwrap());
        assert!(w.windows[&app.id].floating);
    }

    #[test]
    fn remembered_workspace_uses_its_name_and_falls_back_when_removed() {
        let config = Config::load("workspaces=[{name='Desk'},{name='Read'}]").unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        apply(&mut w, Event::Command(Command::Workspace("Read".into())));
        let app = window(1);
        apply(&mut w, Event::WindowAdded(app.clone()));
        apply(&mut w, Event::WindowRemoved(app.id));

        let reordered = Config::load("workspaces=[{name='Read'},{name='Desk'}]").unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(reordered)));
        apply(&mut w, Event::Command(Command::Workspace("Desk".into())));
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert_eq!(w.windows[&app.id].workspace, WorkspaceId(0));
        apply(&mut w, Event::WindowRemoved(app.id));

        let removed = Config::load("workspaces=[{name='Desk'}]").unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(removed)));
        apply(&mut w, Event::WindowAdded(app.clone()));
        assert_eq!(w.windows[&app.id].workspace, w.workspace_named("Desk").unwrap());
        assert_eq!(w.app_workspaces[&app.process], "Desk");
    }

    #[test]
    fn move_follow_switch_and_serialization_preserve_layout() {
        let mut w = world();
        for id in 1..=4 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        apply(&mut w, Event::Command("move-to-workspace 2 --follow".parse().unwrap()));
        assert_eq!(w.current_workspace(), WorkspaceId(1));
        assert_eq!(w.plan().placements.iter().filter(|p| p.visible).count(), 1);
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        assert_eq!(w.current_workspace(), WorkspaceId(0));
        let restored: World = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        restored.check().unwrap();
        assert_eq!(w.plan(), restored.plan());
    }
    #[test]
    fn floating_and_fullscreen_never_lose_membership() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        for _ in 0..4 {
            apply(&mut w, Event::Command(Command::ToggleFloating));
            apply(&mut w, Event::Command(Command::ToggleFullscreen));
            w.check().unwrap();
        }
        assert_eq!(w.windows.len(), 1);
    }
    #[test]
    fn detach_monitor_preserves_every_window() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::MoveToMonitor(Direction::Right)));
        apply(&mut w, Event::MonitorsChanged(vec![monitor(1, 0)]));
        w.check().unwrap();
        assert_eq!(w.windows.len(), 1);
        assert!(w.plan().placements.iter().all(|p| p.visible && p.rect.x < 1920));
        assert_eq!(w.focused, Some(WindowId(1)));
        apply(&mut w, Event::MonitorsChanged(vec![monitor(1, 0), monitor(2, 1920)]));
        assert!(w.plan().placements.iter().all(|p| p.visible && p.rect.x >= 1920));
    }
    #[test]
    fn a_configured_workspace_returns_to_its_monitor_when_it_reconnects() {
        let mut config = Config::default();
        config.workspaces[0].monitor = Some("monitor-2".into());
        let displays = vec![monitor(1, 0), monitor(2, 1920)];
        let mut w = World::new(config, displays.clone()).unwrap();
        assert_eq!(w.workspaces[0].monitor, MonitorId(2));
        assert_eq!(w.workspaces[1].monitor, MonitorId(1));
        let mut on_second = window(1);
        on_second.monitor = MonitorId(2);
        apply(&mut w, Event::WindowAdded(on_second));
        apply(&mut w, Event::MonitorsChanged(vec![monitor(1, 0)]));
        assert_eq!(w.workspaces[0].monitor, MonitorId(1));
        assert!(w.plan().placements[0].visible);
        apply(&mut w, Event::MonitorsChanged(displays));
        assert_eq!(w.workspaces[0].monitor, MonitorId(2));
        assert_eq!(w.focused, Some(WindowId(1)));
        assert!(w.plan().placements[0].visible);
        assert!(w.plan().placements[0].rect.x >= 1920);
    }
    #[test]
    fn cycle_share_uses_visible_siblings_and_only_records_an_actual_change() {
        let mut w = world();
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let mut undo = crate::desktop::LayoutUndo::default();
        let cycle = Command::CycleShare(Axis::Horizontal);
        let step = reduce(&w, Event::Command(cycle.clone())).unwrap();
        assert_eq!(step.plan.focus, None);
        assert_eq!(step.world.focused, Some(WindowId(3)));
        assert!(undo.record(&w, &step.world, cycle.layout_label().unwrap()));
        let other = Command::CycleShare(Axis::Vertical);
        let same = reduce(&step.world, Event::Command(other.clone())).unwrap().world;
        assert!(!undo.record(&step.world, &same, other.layout_label().unwrap()));
        assert_eq!(undo.transition(&same).unwrap().plan, w.plan());
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        let step = reduce(&w, Event::Command(cycle.clone())).unwrap();
        let width =
            |id| step.plan.placements.iter().find(|p| p.id == WindowId(id)).unwrap().rect.width;
        assert!((width(3) - 2 * width(1)).abs() <= 1);
        let mut restored = step.world;
        apply(&mut restored, Event::WindowSuspended { id: WindowId(2), suspended: false });
        let middle = |world: &World| {
            world.plan().placements.iter().find(|p| p.id == WindowId(2)).unwrap().rect.width
        };
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: false });
        assert!((middle(&w) - middle(&restored)).abs() <= 1);
        apply(&mut w, Event::Command(Command::SetFloating));
        let unchanged = reduce(&w, Event::Command(cycle)).unwrap();
        assert_eq!(unchanged.world.windows, w.windows);
        assert_eq!(unchanged.world.workspaces, w.workspaces);
    }
    #[test]
    fn balance_only_edits_the_current_workspace_and_undo_restores_weights() {
        let mut w = world();
        for (ws, start) in [("2", 1), ("1", 3)] {
            apply(&mut w, Event::Command(Command::Workspace(ws.into())));
            apply(&mut w, Event::WindowAdded(window(start)));
            apply(&mut w, Event::WindowAdded(window(start + 1)));
            apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.2 }));
        }
        apply(&mut w, Event::WindowAdded(window(5)));
        apply(&mut w, Event::Command(Command::SetFloating));
        let edit = reduce(&w, Event::Command(Command::Balance)).unwrap();
        assert_eq!(edit.plan.focus, None);
        assert_eq!(edit.world.focused, Some(WindowId(5)));
        assert_eq!(edit.world.windows, w.windows);
        assert_eq!(edit.world.workspaces[1], w.workspaces[1]);
        let width =
            |id| edit.plan.placements.iter().find(|p| p.id == WindowId(id)).unwrap().rect.width;
        assert_eq!(width(3), width(4));
        assert_ne!(width(1), width(2));
        let mut undo = crate::desktop::LayoutUndo::default();
        let label = Command::Balance.layout_label().unwrap();
        assert!(undo.record(&w, &edit.world, label));
        let again = reduce(&edit.world, Event::Command(Command::Balance)).unwrap().world;
        assert!(!undo.record(&edit.world, &again, label));
        let cycled = reduce(&again, Event::Command(Command::FocusPrevious)).unwrap().world;
        assert!(Command::FocusPrevious.layout_label().is_none());
        undo.reconcile(&cycled);
        assert_eq!(undo.transition(&cycled).unwrap().plan, w.plan());
    }
    #[test]
    fn cycle_wraps_in_layout_order_then_stable_float_order_on_one_workspace() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        let mut other = window(7);
        other.monitor = MonitorId(2);
        apply(&mut w, Event::WindowAdded(other));
        apply(&mut w, Event::Command(Command::Workspace("1".into())));
        for id in [6, 4, 3, 2, 1] {
            apply(&mut w, Event::WindowAdded(window(id)));
            if [4, 2, 1].contains(&id) {
                apply(&mut w, Event::Command(Command::SetFloating));
            }
        }
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        apply(&mut w, Event::WindowFocused(WindowId(6)));
        let layout = w.plan().placements;
        let tree = w.workspaces[0].tree.clone();
        let active = w.active.clone();
        for (command, ids) in
            [(Command::FocusNext, [3, 1, 4, 6]), (Command::FocusPrevious, [4, 1, 3, 6])]
        {
            for id in ids {
                let step = reduce(&w, Event::Command(command.clone())).unwrap();
                assert_eq!(step.plan.focus, Some(WindowId(id)));
                assert_eq!(step.plan.placements, layout);
                w = step.world;
                assert_eq!(w.workspaces[0].tree, tree);
                assert_eq!(w.active, active);
                assert_eq!(w.active_monitor, MonitorId(1));
            }
        }
        w.focused = None;
        apply(&mut w, Event::Command(Command::FocusPrevious));
        assert_eq!(w.focused, Some(WindowId(4)));
    }
    #[test]
    fn cycle_skips_suspended_and_game_windows_and_handles_empty_workspaces() {
        let mut w = world();
        assert_eq!(reduce(&w, Event::Command(Command::FocusNext)).unwrap().plan.focus, None);
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        w.games.sessions.insert(
            WindowId(1),
            crate::gaming::Game {
                process: "game".into(),
                process_id: 1,
                process_birth: 1,
                monitor: MonitorId(1),
                presenting: false,
                source: crate::gaming::GameSource::Manual,
                windows_attribution: None,
            },
        );
        for command in [Command::FocusNext, Command::FocusPrevious] {
            let step = reduce(&w, Event::Command(command)).unwrap();
            assert_eq!(step.plan.focus, Some(WindowId(3)));
        }
        apply(&mut w, Event::WindowAdded(window(4)));
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 }));
        for paused in [true, false] {
            w.paused = paused;
            w.games.sessions.get_mut(&WindowId(1)).unwrap().presenting = !paused;
            for command in [
                Command::FocusNext,
                Command::FocusPrevious,
                Command::Balance,
                Command::CycleShare(Axis::Horizontal),
            ] {
                let step = reduce(&w, Event::Command(command)).unwrap();
                assert_eq!(step.plan.focus, None);
                assert_eq!(step.world.workspaces, w.workspaces);
                assert_eq!(step.world.focused, w.focused);
            }
        }
    }
    #[test]
    fn directional_focus_returns_from_an_empty_monitor() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::Focus(Direction::Right)));
        assert_eq!(w.active_monitor, MonitorId(2));
        assert_eq!(w.focused, None);
        apply(&mut w, Event::Command(Command::Focus(Direction::Left)));
        assert_eq!(w.active_monitor, MonitorId(1));
        assert_eq!(w.focused, Some(WindowId(1)));
    }
    #[test]
    fn directional_move_crosses_a_suspended_tile_in_one_command() {
        let mut w = world();
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        apply(&mut w, Event::WindowFocused(WindowId(1)));
        assert!(w.plan().placements[0].rect.x < w.plan().placements[1].rect.x);
        apply(&mut w, Event::Command(Command::Move(Direction::Right)));
        let placements = w.plan().placements;
        assert_eq!(placements.len(), 2);
        assert!(placements[0].rect.x > placements[1].rect.x);
        assert_eq!(w.workspaces[0].tree.windows(), [WindowId(3), WindowId(2), WindowId(1)]);
    }
    #[test]
    fn reload_retains_active_workspace_by_name_when_order_changes() {
        let mut w = world();
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        let mut config = w.config.clone();
        config.workspaces.swap(1, 2);
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.workspaces[w.current_workspace().index()].name, "2");
    }
    #[test]
    fn reload_removes_workspace_without_losing_windows() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command("move-to-workspace 10 --follow".parse().unwrap()));
        let c = Config::load("workspaces=[{name='1'}]").unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(c)));
        assert_eq!(w.windows.len(), 1);
        w.check().unwrap();
    }
    #[test]
    fn suspended_windows_keep_their_tree_slots_without_effects() {
        let mut w = world();
        for id in 1..=2 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let before = w.plan().placements;
        let tree = w.workspaces[0].tree.clone();
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: true });
        assert_eq!(w.workspaces[0].tree, tree);
        assert_eq!(w.plan().placements.len(), 1);
        assert_eq!(w.focused, Some(WindowId(1)));
        assert_eq!(w.plan().placements[0].rect, w.tiling_area(WorkspaceId(0)));
        apply(&mut w, Event::WindowSuspended { id: WindowId(2), suspended: false });
        assert_eq!(w.plan().placements, before);
        w.check().unwrap();
    }
    #[test]
    fn last_border_tracks_actual_window_visibility_through_close() {
        let mut w = world();
        let id = WindowId(1);
        let borders = |world: &World| crate::scene::derive(world, &BTreeMap::new(), None).borders;
        apply(&mut w, Event::WindowAdded(window(1)));
        let original = borders(&w);
        assert_eq!(original.len(), 1);
        // A close request may open a save prompt or be cancelled by the app.
        let requested = reduce(&w, Event::Command(Command::Close)).unwrap();
        assert_eq!(requested.plan.close, [id]);
        w = requested.world;
        assert_eq!(borders(&w), original);
        apply(&mut w, Event::WindowSuspended { id, suspended: true });
        assert!(borders(&w).is_empty());
        apply(&mut w, Event::WindowSuspended { id, suspended: false });
        assert_eq!(borders(&w)[0].rect, original[0].rect);
        apply(&mut w, Event::WindowRemoved(id));
        assert!(borders(&w).is_empty());
    }
    #[test]
    fn explicit_workspace_focus_is_not_suppressed_as_an_echo() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        let transition = reduce(&w, Event::Command(Command::Workspace("1".into()))).unwrap();
        assert_eq!(transition.plan.focus, Some(WindowId(1)));
        let transition = reduce(&w, Event::WindowChanged(window(1))).unwrap();
        assert_eq!(transition.plan.focus, None);
    }
    #[test]
    fn monitor_and_workspace_overrides_resolve_before_dpi_scaling() {
        let config = Config::load(
            r#"
            workspaces=[{name="one",gaps={inner=8,outer=4}}]
            [[monitors]]
            name="monitor-1"
            gaps={inner=20,outer=10}
            bar-height=64
        "#,
        )
        .unwrap();
        let mut screen = monitor(1, 0);
        screen.scale = 1.25;
        let mut w = World::new(config, vec![screen]).unwrap();
        for id in 1..=2 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let placements = w.plan().placements;
        assert_eq!(placements[0].rect, Rect::new(5, 85, 950, 990));
        assert_eq!(placements[1].rect.x, 965);
        let mut config = w.config.clone();
        config.workspaces[0].gaps = None;
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.tiling_area(WorkspaceId(0)), Rect::new(13, 93, 1894, 974));
        let mut config = w.config.clone();
        config.monitors[0].bar_enabled = Some(false);
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.tiling_area(WorkspaceId(0)).y, 13);
    }
    #[test]
    fn reload_applies_explicit_monitor_assignment_and_preserves_unconfigured_assignment() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        apply(&mut w, Event::WindowAdded(window(1)));
        let config = Config::load(
            r#"workspaces=[{name="1",monitor="monitor-2"},{name="2",monitor="monitor-1"}]"#,
        )
        .unwrap();
        apply(&mut w, Event::ConfigChanged(Box::new(config)));
        assert_eq!(w.workspaces[0].monitor, MonitorId(2));
        assert_eq!(w.windows[&WindowId(1)].info.monitor, MonitorId(2));
        assert_eq!(w.active_monitor, MonitorId(2));
        apply(&mut w, Event::ConfigChanged(Box::default()));
        assert_eq!(w.workspaces[0].monitor, MonitorId(2));
        assert_eq!(w.workspaces[1].monitor, MonitorId(1));
        w.check().unwrap();
    }
    #[test]
    fn dialog_rules_keep_natural_size_and_assignment_does_not_steal_focus() {
        let config = Config::load(
            r##"[[rules]]
commands=["move-to-workspace 2"]
matches=[{process={equals="testwin"},class={equals="#32770"}}]
"##,
        )
        .unwrap();
        let mut w = World::new(config, vec![monitor(1, 0)]).unwrap();
        let mut info = window(1);
        info.process = "testwin".into();
        info.class = "#32770".into();
        apply(&mut w, Event::WindowAdded(info));
        let placement = &w.plan().placements[0];
        assert!(placement.floating);
        assert!(!placement.visible);
        assert_eq!(placement.rect, Rect::new(660, 340, 600, 400));
        assert_eq!(w.focused, None);
        let mut ignore = window(2);
        ignore.process = "EXCEL".into();
        ignore.class = "Dialog".into();
        apply(&mut w, Event::WindowAdded(ignore));
        assert_eq!(w.windows.len(), 1);
    }
    #[test]
    fn existing_windows_keep_rule_assignments_across_adoption_order_and_foreground() {
        let config = Config::load(
            r#"[[rules]]
commands=["move-to-workspace 1"]
matches=[{process={equals="browser"}}]
[[rules]]
commands=["move-to-workspace 2"]
matches=[{process={equals="terminal"}}]
[[rules]]
commands=["move-to-workspace 10"]
matches=[{process={regex="^(chat|assistant)$"}}]
"#,
        )
        .unwrap();
        let applications = ["browser", "terminal", "chat", "assistant"];
        let destinations = [WorkspaceId(0), WorkspaceId(1), WorkspaceId(9), WorkspaceId(9)];
        for order in [[1, 2, 3, 4], [4, 3, 2, 1], [3, 1, 4, 2]] {
            for foreground in 1..=4 {
                let mut w = World::new(config.clone(), vec![monitor(1, 0)]).unwrap();
                // Initial enumeration has no OS effects between WindowAdded
                // events. Each rule must target its new window, not prior focus.
                for id in order {
                    let mut info = window(id);
                    info.process = applications[(id - 1) as usize].into();
                    apply(&mut w, Event::WindowAdded(info));
                }
                let trees: Vec<_> = w.workspaces.iter().map(|ws| ws.tree.clone()).collect();
                apply(&mut w, Event::WindowFocused(WindowId(foreground)));
                assert_eq!(w.focused, Some(WindowId(foreground)));
                assert_eq!(w.current_workspace(), destinations[(foreground - 1) as usize]);
                assert_eq!(w.windows.len(), 4);
                for (index, destination) in destinations.iter().enumerate() {
                    assert_eq!(w.windows[&WindowId(index as u64 + 1)].workspace, *destination);
                }
                for (workspace, original_tree) in w.workspaces.iter().zip(&trees) {
                    assert_eq!(&workspace.tree, original_tree);
                }
                let placements = w.plan().placements;
                assert_eq!(placements.len(), 4);
                for placement in &placements {
                    assert!(!placement.floating && !placement.fullscreen);
                    assert_eq!(
                        placement.visible,
                        w.windows[&placement.id].workspace == w.current_workspace()
                    );
                    assert!(placement.rect.width > 0 && placement.rect.height > 0);
                    assert_eq!(
                        placement.rect.clamped_within(&monitor(1, 0).work_area),
                        placement.rect
                    );
                }
                let chat = &placements.iter().find(|p| p.id == WindowId(3)).unwrap().rect;
                let assistant = &placements.iter().find(|p| p.id == WindowId(4)).unwrap().rect;
                assert!(!chat.intersects(assistant));
                w.check().unwrap();
            }
        }
    }
    #[test]
    fn every_default_binding_executes_against_a_live_world() {
        let mut fixture = world();
        for id in 1..=4 {
            apply(&mut fixture, Event::WindowAdded(window(id)));
        }
        for (chord, commands) in &fixture.config.bindings {
            let mut current = fixture.clone();
            for text in commands {
                for command in fixture.config.commands(text).unwrap() {
                    current = reduce(&current, Event::Command(command))
                        .unwrap_or_else(|error| panic!("{chord}: {error}"))
                        .world;
                }
            }
            current.check().unwrap();
        }
        for key in [
            "alt+h",
            "alt+l",
            "alt+j",
            "alt+k",
            "alt+left",
            "alt+right",
            "alt+up",
            "alt+down",
            "alt+f",
            "alt+shift+oem_minus",
            "alt+shift+oem_plus",
            "alt+oem_question",
            "alt+shift+space",
            "alt+shift+r",
            "alt+shift+e",
            "alt+shift+q",
        ] {
            assert!(fixture.config.bindings.contains_key(key), "missing live binding {key}");
        }
        for n in 0..=9 {
            assert!(fixture.config.bindings.contains_key(&format!("alt+{n}")));
            assert!(fixture.config.bindings.contains_key(&format!("alt+shift+{n}")));
        }
    }
    #[test]
    fn focusing_a_hidden_workspace_restores_all_its_tiles_without_reordering() {
        let mut w = world();
        apply(&mut w, Event::WindowAdded(window(1)));
        apply(&mut w, Event::Command(Command::ToggleDirection));
        for id in 2..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let original_tiles = w.plan().placements;
        let original_tree = w.workspaces[0].tree.snapshot();
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        for id in 4..=5 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let other_tree = w.workspaces[1].tree.snapshot();
        let transition = reduce(&w, Event::WindowFocused(WindowId(1))).unwrap();
        assert_eq!(transition.plan.focus, Some(WindowId(1)));
        w = transition.world;
        assert_eq!(w.current_workspace(), WorkspaceId(0));
        assert_eq!(w.workspaces[0].tree.snapshot(), original_tree);
        assert_eq!(w.workspaces[1].tree.snapshot(), other_tree);
        assert_eq!(
            w.plan().placements.into_iter().filter(|p| p.visible).collect::<Vec<_>>(),
            original_tiles
        );
        assert!(original_tiles.iter().all(|p| p.rect != w.tiling_area(WorkspaceId(0))));
        w.check().unwrap();
    }
    #[test]
    fn focusing_within_a_workspace_preserves_active_workspaces_and_tile_order() {
        let mut w = World::new(Config::default(), vec![monitor(1, 0), monitor(2, 1920)]).unwrap();
        for id in 1..=4 {
            let mut info = window(id);
            if id > 2 {
                info.monitor = MonitorId(2);
                info.rect.x += 1920;
            }
            apply(&mut w, Event::WindowAdded(info));
        }
        let active = w.active.clone();
        let trees: Vec<_> = w.workspaces.iter().map(|ws| ws.tree.snapshot()).collect();
        let placements = w.plan().placements;
        for id in [3, 4, 1, 2] {
            apply(&mut w, Event::WindowFocused(WindowId(id)));
            assert_eq!(w.focused, Some(WindowId(id)));
            assert_eq!(w.active, active);
            assert_eq!(w.plan().placements, placements);
            assert_eq!(w.workspaces.iter().map(|ws| ws.tree.snapshot()).collect::<Vec<_>>(), trees);
        }
        apply(&mut w, Event::Command(Command::Focus(Direction::Left)));
        assert_eq!(w.focused, Some(WindowId(1)));
        w.check().unwrap();
    }
    #[test]
    fn animation_reload_and_restart_preserve_resized_tiling_and_membership() {
        let mut w = world();
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let before = w.workspaces[0].tree.snapshot();
        apply(&mut w, Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.1 }));
        let resized = w.workspaces[0].tree.snapshot();
        assert_ne!(before, resized);
        let plan = w.plan();
        for enabled in [false, true] {
            let mut config = w.config.clone();
            config.workspace_animation = enabled;
            apply(&mut w, Event::ConfigChanged(Box::new(config)));
            assert_eq!(w.workspaces[0].tree.snapshot(), resized);
            assert_eq!(w.plan(), plan);
            let restored: World =
                serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
            assert_eq!(restored.config.workspace_animation, enabled);
            assert_eq!(restored.plan(), plan);
            restored.check().unwrap();
        }
        let mut old = serde_json::to_value(&w).unwrap();
        old["config"].as_object_mut().unwrap().remove("workspace-animation");
        let restored: World = serde_json::from_value(old).unwrap();
        assert!(restored.config.workspace_animation);
        assert_eq!(restored.plan(), plan);
    }
    #[test]
    fn focusing_a_hidden_floating_window_preserves_fullscreen_and_tiled_siblings() {
        let mut w = world();
        for id in 1..=3 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        apply(&mut w, Event::Command(Command::SetFloating));
        apply(&mut w, Event::Command(Command::ToggleFullscreen));
        let before = w.plan().placements;
        let tree = w.workspaces[0].tree.snapshot();
        let floating = w.windows[&WindowId(3)].floating_rect;
        apply(&mut w, Event::Command(Command::Workspace("2".into())));
        apply(&mut w, Event::WindowAdded(window(4)));
        apply(&mut w, Event::WindowFocused(WindowId(3)));
        assert_eq!(w.current_workspace(), WorkspaceId(0));
        assert_eq!(w.workspaces[0].tree.snapshot(), tree);
        assert_eq!(
            w.plan().placements.into_iter().filter(|p| p.visible).collect::<Vec<_>>(),
            before
        );
        assert_eq!(w.windows[&WindowId(3)].floating_rect, floating);
        assert!(w.windows[&WindowId(3)].floating && w.windows[&WindowId(3)].fullscreen);
        w.check().unwrap();
    }
    #[test]
    fn one_hundred_thousand_command_sequences_keep_invariants() {
        let mut w = world();
        for id in 1..=8 {
            apply(&mut w, Event::WindowAdded(window(id)));
        }
        let mut seed = 0x12a4_6789u64;
        let fixture = w;
        for sequence in 0..100_000 {
            let mut w = fixture.clone();
            // Keep one long evolution as well as independent short sequences.
            let length = if sequence == 0 { 100_000 } else { (seed % 8 + 1) as usize };
            for _ in 0..length {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let direction = Direction::ALL[(seed as usize >> 4) % 4];
                let command = match seed % 9 {
                    0 => Command::Focus(direction),
                    1 => Command::Move(direction),
                    2 => Command::Resize {
                        axis: direction.axis(),
                        delta: if seed & 32 == 0 { 0.02 } else { -0.02 },
                    },
                    3 => Command::ToggleDirection,
                    4 => Command::ToggleFloating,
                    5 => Command::ToggleFullscreen,
                    6 => Command::Workspace(((seed >> 8) % 10 + 1).to_string()),
                    7 => Command::MoveToWorkspace {
                        workspace: ((seed >> 12) % 10 + 1).to_string(),
                        follow: true,
                    },
                    _ => Command::MoveToMonitor(direction),
                };
                apply(&mut w, Event::Command(command));
                let placements = w.plan().placements;
                for p in &placements {
                    assert!(p.rect.width > 0 && p.rect.height > 0);
                    assert!(
                        p.rect.x >= 0
                            && p.rect.y >= 0
                            && p.rect.right() <= 1920
                            && p.rect.bottom() <= 1080
                    );
                }
                for (i, p) in placements
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.visible && !p.floating && !p.fullscreen)
                {
                    for q in placements
                        .iter()
                        .skip(i + 1)
                        .filter(|q| q.visible && !q.floating && !q.fullscreen)
                    {
                        assert!(!p.rect.intersects(&q.rect));
                    }
                }
            }
        }
    }
}

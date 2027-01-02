//! Labels for the two on-screen shortcut surfaces. Only a matched binding reaches
//! here. In particular, never display command lines, window titles or raw input.
use super::shortcuts;
use crate::{
    command::Command,
    config::{Config, KeyChord, parse_chord},
    geometry::{Axis, Direction, Rect},
    ids::{MonitorId, WindowId, WorkspaceId},
    tree::Tree,
    world::World,
};
use std::collections::BTreeMap;

impl KeyChord {
    fn modifiers(bits: u8) -> impl Iterator<Item = &'static str> {
        [(4, "Ctrl"), (1, "Alt"), (2, "Shift"), (8, "Win")]
            .into_iter()
            .filter_map(move |(bit, name)| (bits & bit != 0).then_some(name))
    }

    /// The legend of the base key. Shift is shown separately on its own keycap.
    fn legend(self) -> String {
        match self.key {
            0x08 => "Backspace",
            0x09 => "Tab",
            0x0d => "Enter",
            0x1b => "Esc",
            0x20 => "Space",
            0x21 => "PgUp",
            0x22 => "PgDn",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "←",
            0x26 => "↑",
            0x27 => "→",
            0x28 => "↓",
            0x2e => "Delete",
            0xba => ";",
            0xbb => "=",
            0xbd => "−",
            0xbf => "/",
            0xdb => "[",
            0xdd => "]",
            0x70..=0x87 => return format!("F{}", self.key - 0x6f),
            _ => return char::from_u32(self.key).unwrap_or('�').to_string(),
        }
        .into()
    }

    pub fn keycaps(self) -> Vec<String> {
        Self::modifiers(self.modifiers).map(str::to_owned).chain([self.legend()]).collect()
    }

    fn with_keys(bits: u8, keys: &str) -> String {
        let mut parts = Vec::from_iter(Self::modifiers(bits));
        parts.push(keys);
        parts.join(" + ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuideGroup {
    Windows,
    Workspaces,
    Moon,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GuideRow {
    pub group: GuideGroup,
    pub action: String,
    pub keys: String,
    /// A legend shared by the rows in this section, when the keys are bound.
    pub hint: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ShortcutGuide {
    pub rows: Vec<GuideRow>,
    pub status: String,
    pub emergency: Option<String>,
}

// Use the same expansion limits and aliases as the actual command dispatcher.
// A sequence occupies one line. The built-in, paired resize is one action.
enum Action {
    Single(Command),
    ResizeBoth(f64),
    Sequence(Command, usize),
}

impl Action {
    fn resolve(config: &Config, texts: &[String]) -> Option<Self> {
        let mut commands = texts.iter().flat_map(|text| config.commands(text).unwrap_or_default());
        let first = commands.next()?;
        let Some(second) = commands.next() else {
            return Some(Self::Single(first));
        };
        let rest = commands.count();
        if rest == 0
            && let (Command::Resize { axis: x, delta: a }, Command::Resize { axis: y, delta: b }) =
                (&first, second)
            && *x != y
            && *a == b
        {
            return Some(Self::ResizeBoth(b));
        }
        Some(Self::Sequence(first, rest + 1))
    }

    fn label(&self, after: Option<&World>) -> String {
        match self {
            Self::Single(command) => describe(command, after),
            Self::Sequence(command, more) => format!("{} + {more} more", describe(command, after)),
            Self::ResizeBoth(delta) => resize("window", *delta, after.is_some()),
        }
    }

    fn group(&self) -> GuideGroup {
        match self {
            Self::Single(Command::Workspace(_) | Command::MoveToWorkspace { .. }) => {
                GuideGroup::Workspaces
            }
            Self::Single(
                Command::Overview
                | Command::Settings
                | Command::CheatSheet
                | Command::Undo
                | Command::Redo
                | Command::Mode(_)
                | Command::Pause
                | Command::Reload
                | Command::Restart
                | Command::Restore
                | Command::Exit
                | Command::StartGame
                | Command::EndGame
                | Command::Exec(_),
            )
            | Self::Sequence(..) => GuideGroup::Moon,
            _ => GuideGroup::Windows,
        }
    }
}

fn resize(what: &str, delta: f64, completed: bool) -> String {
    let verb = match (delta > 0., completed) {
        (true, false) => "Increase",
        (true, true) => "Increased",
        (false, false) => "Decrease",
        (false, true) => "Decreased",
    };
    if what == "window" {
        return match (delta > 0., completed) {
            (true, false) => "Enlarge window",
            (true, true) => "Enlarged window",
            (false, false) => "Shrink window",
            (false, true) => "Shrank window",
        }
        .into();
    }
    format!("{verb} {what}")
}

fn name(text: &str) -> String {
    let mut chars = text.chars().filter(|c| !c.is_control());
    let mut result = chars.by_ref().take(48).collect::<String>();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

fn describe(command: &Command, after: Option<&World>) -> String {
    use Command::*;
    let verb = |base, past| if after.is_some() { past } else { base };
    let focused = after.and_then(|w| w.focused.and_then(|id| w.windows.get(&id)));
    match command {
        Focus(d) => format!("{} {}", verb("Focus", "Focused"), d.name()),
        FocusNext => verb("Focus next window", "Focused next window").into(),
        FocusPrevious => verb("Focus previous", "Focused previous window").into(),
        TabNext => verb("Next tab", "Selected next tab").into(),
        TabPrevious => verb("Previous tab", "Selected previous tab").into(),
        Move(d) => format!("{} window {}", verb("Move", "Moved"), d.name()),
        Resize { axis, delta } => resize(
            if *axis == Axis::Horizontal { "width" } else { "height" },
            *delta,
            after.is_some(),
        ),
        CycleShare(Axis::Horizontal) => verb("Cycle tile width", "Changed tile width").into(),
        CycleShare(Axis::Vertical) => verb("Cycle tile height", "Changed tile height").into(),
        Balance => verb("Balance layout", "Balanced layout").into(),
        ToggleDirection => match after {
            None => "Switch split direction",
            Some(w) => split(w.workspaces[w.current_workspace().index()].tree.direction(w.focused)),
        }
        .into(),
        Direction(axis) => split(*axis).into(),
        Close => verb("Close window", "Closing window").into(),
        ToggleFullscreen => match focused {
            None => "Toggle fullscreen",
            Some(w) if w.fullscreen => "Entered fullscreen",
            Some(_) => "Left fullscreen",
        }
        .into(),
        ToggleFloating | SetFloating | SetTiling => match focused {
            Some(w) if w.floating => "Floated window",
            Some(_) => "Tiled window",
            None if *command == SetFloating => "Float window",
            None if *command == SetTiling => "Tile window",
            None => "Float or tile",
        }
        .into(),
        Pin | Unpin | TogglePin => match focused {
            Some(w) if w.pinned => "Pinned window",
            Some(_) => "Unpinned window",
            None if *command == Pin => "Pin window",
            None if *command == Unpin => "Unpin window",
            None => "Pin or unpin",
        }
        .into(),
        ScratchpadStash => verb("Stash window", "Stashed window").into(),
        ScratchpadShow => verb("Show scratchpad", "Opened scratchpad").into(),
        ScratchpadHide => verb("Hide scratchpad", "Hid scratchpad").into(),
        ScratchpadToggle => match after {
            None => "Toggle scratchpad",
            Some(w) if w.windows.values().any(|w| w.scratchpad.is_some_and(|s| s.shown)) => {
                "Opened scratchpad"
            }
            Some(_) => "Hid scratchpad",
        }
        .into(),
        ScratchpadToggleNamed(value) => {
            let verb = match after {
                None => "Toggle scratchpad",
                Some(w)
                    if w.named_scratchpad(value)
                        .ok()
                        .is_some_and(|id| w.windows[&id].scratchpad.is_some_and(|s| s.shown)) =>
                {
                    "Opened scratchpad"
                }
                Some(_) => "Hid scratchpad",
            };
            format!("{verb} {}", name(value))
        }
        ScratchpadRelease => verb("Release window", "Released from scratchpad").into(),
        Workspace(ws) => format!("{} {}", verb("Switch to", "Switched to workspace"), name(ws)),
        MoveToWorkspace { workspace, follow } => {
            let ws = name(workspace);
            match (follow, after.is_some()) {
                (true, true) => format!("Moved window to workspace {ws}"),
                (false, true) => format!("Sent window to workspace {ws}"),
                (true, false) => format!("Move to {ws} and follow"),
                (false, false) => format!("Send window to {ws}"),
            }
        }
        FocusMonitor(d) => format!("{} monitor {}", verb("Focus", "Focused"), d.name()),
        MoveToMonitor(d) => format!("{} monitor {}", verb("Move to", "Moved to"), d.name()),
        Pause => match after {
            Some(w) if w.paused => "Paused Moon",
            Some(_) => "Resumed Moon",
            None => "Pause or resume",
        }
        .into(),
        Reload => verb("Reload settings", "Reloaded settings").into(),
        Restart => "Restart Moon".into(),
        Exit | Restore => "Quit and restore".into(),
        StartGame => verb("Start game mode", "Started game mode").into(),
        EndGame => verb("End game mode", "Ended game mode").into(),
        CheatSheet => verb("Shortcut guide", "Toggled shortcut guide").into(),
        Settings => verb("Open Settings", "Opened Settings").into(),
        Overview => verb("Find a window", "Opened Overview").into(),
        Undo => verb("Undo layout change", "Undid layout change").into(),
        Redo => verb("Redo layout change", "Redid layout change").into(),
        Mode(mode) => format!("{} {} mode", verb("Use", "Entered"), name(mode)),
        Exec(_) => verb("Run command", "Ran command").into(),
        Ignore => verb("Ignore window", "Ignored window").into(),
    }
}

fn split(axis: Axis) -> &'static str {
    match axis {
        Axis::Horizontal => "Horizontal split",
        Axis::Vertical => "Vertical split",
    }
}

/// Capture only the parts of the initial layout needed to recognize an edge
/// or a no-op. A successful dispatch need not have moved a window.
pub struct ShortcutFeedback {
    pub chord: KeyChord,
    action: Action,
    monitor: MonitorId,
    focus: Option<WindowId>,
    workspace: WorkspaceId,
    layout: Option<(Tree, Option<Rect>)>,
}

/// Results of host actions which do not live in the tiling model.
#[derive(Default)]
pub struct ShortcutStatus {
    pub guide_open: bool,
    pub has_error: bool,
}

impl ShortcutFeedback {
    pub fn prepare(world: &World, chord: KeyChord, commands: &[String]) -> Option<Self> {
        if !world.config.shortcut_overlay || world.games.foreground.is_some() {
            return None;
        }
        let action = Action::resolve(&world.config, commands)?;
        let layout = matches!(
            action,
            Action::Single(
                Command::Move(_)
                    | Command::Resize { .. }
                    | Command::CycleShare(_)
                    | Command::Balance
            ) | Action::ResizeBoth(_)
        )
        .then(|| {
            (world.workspaces[world.current_workspace().index()].tree.clone(), floating_rect(world))
        });
        let workspace = if matches!(action, Action::Single(Command::MoveToWorkspace { .. })) {
            world.focused.and_then(|id| world.windows.get(&id)).map(|w| w.workspace)
        } else {
            None
        }
        .unwrap_or_else(|| world.current_workspace());
        Some(Self {
            chord,
            action,
            monitor: world.active_monitor,
            focus: world.focused,
            workspace,
            layout,
        })
    }

    pub fn caption(self, world: &World, status: ShortcutStatus) -> String {
        use Command::*;
        let same_layout = self.layout.is_some_and(|(tree, rect)| {
            tree == world.workspaces[world.current_workspace().index()].tree
                && rect == floating_rect(world)
        });
        let same_monitor = self.monitor == world.active_monitor;
        match self.action {
            Action::Single(CheatSheet) if status.guide_open => "Opened shortcut guide".into(),
            Action::Single(CheatSheet) => "Closed shortcut guide".into(),
            Action::Single(Reload) if status.has_error => "Couldn’t reload settings".into(),
            Action::Single(Workspace(ref ws)) if self.workspace == world.current_workspace() => {
                format!("Workspace {}", name(ws))
            }
            Action::Single(MoveToWorkspace { ref workspace, .. })
                if world.workspace_named(workspace) == Ok(self.workspace) =>
            {
                format!("Already on workspace {}", name(workspace))
            }
            Action::Single(Focus(_) | FocusNext | FocusPrevious | TabNext | TabPrevious)
                if same_monitor && self.focus == world.focused =>
            {
                "Focus unchanged".into()
            }
            Action::Single(FocusMonitor(_) | MoveToMonitor(_)) if same_monitor => {
                "No monitor in that direction".into()
            }
            Action::Single(Move(_)) if same_layout => "Window position unchanged".into(),
            Action::Single(Balance) if same_layout => "Layout already balanced".into(),
            Action::Single(Resize { .. } | CycleShare(_)) | Action::ResizeBoth(_)
                if same_layout =>
            {
                "Window size unchanged".into()
            }
            _ => self.action.label(Some(world)),
        }
    }
}

fn floating_rect(world: &World) -> Option<Rect> {
    world
        .focused
        .and_then(|id| world.windows.get(&id))
        .filter(|w| w.floating)
        .map(|w| w.floating_rect)
}

type Bindings = BTreeMap<KeyChord, Action>;

// Group only complete sets with the expected directions and modifiers. A
// remapped key must never be implied by a range or by an alternate key set.
fn direction_rows(bindings: &mut Bindings, modifiers: u8, rows: &mut Vec<GuideRow>) {
    use Direction::*;
    type Family = (fn(Direction) -> Command, &'static str);
    let families: [Family; 4] = [
        (Command::Focus, "Focus window"),
        (Command::Move, "Move window"),
        (Command::FocusMonitor, "Focus monitor"),
        (Command::MoveToMonitor, "Move to monitor"),
    ];
    for (command, label) in families {
        let mut keys = Vec::new();
        let mut hint = None;
        for (codes, legend) in [([0x25, 0x28, 0x26, 0x27], "arrows"), (*b"HJKL", "H J K L")] {
            let set = codes.map(|key| KeyChord { key: u32::from(key), modifiers });
            if set.iter().zip([Left, Down, Up, Right]).all(|(chord, d)| {
                matches!(bindings.get(chord), Some(Action::Single(action)) if *action == command(d))
            }) {
                for chord in set {
                    bindings.remove(&chord);
                }
                if codes == *b"HJKL" {
                    hint = Some("H ←    J ↓    K ↑    L →");
                }
                keys.push(legend);
            }
        }
        if !keys.is_empty() {
            rows.push(GuideRow {
                group: GuideGroup::Windows,
                action: label.into(),
                keys: KeyChord::with_keys(modifiers, &keys.join(" or ")),
                hint,
            });
        }
    }
}

fn workspace_rows(bindings: &mut Bindings, modifiers: u8, rows: &mut Vec<GuideRow>) {
    for (kind, label) in [
        (None, "Switch workspace"),
        (Some(true), "Move window and follow"),
        (Some(false), "Send window"),
    ] {
        let mut digits = Vec::new();
        for number in 1..=10 {
            let chord = KeyChord { key: u32::from(b'0') + number % 10, modifiers };
            let expected = match kind {
                None => Command::Workspace(number.to_string()),
                Some(follow) => Command::MoveToWorkspace { workspace: number.to_string(), follow },
            };
            if matches!(bindings.get(&chord), Some(Action::Single(action)) if *action == expected) {
                digits.push(number);
                bindings.remove(&chord);
            }
        }
        if digits.is_empty() {
            continue;
        }
        let hint = digits.contains(&10).then_some("0 selects workspace 10");
        let mut ranges = Vec::new();
        let mut digits = digits.into_iter().peekable();
        while let Some(start) = digits.next() {
            let mut end = start;
            while end < 9 && digits.next_if_eq(&(end + 1)).is_some() {
                end += 1;
            }
            ranges.push(if start == 10 {
                "0".into()
            } else if start == end {
                start.to_string()
            } else {
                format!("{start}–{end}")
            });
        }
        rows.push(GuideRow {
            group: GuideGroup::Workspaces,
            action: label.into(),
            keys: KeyChord::with_keys(modifiers, &ranges.join(", ")),
            hint,
        });
    }
}

impl ShortcutGuide {
    /// Each column repeats its first heading. Account for headings when
    /// dividing a large keymap so no page ends with an orphaned heading.
    pub fn columns(&self, max_lines: usize) -> Vec<&[GuideRow]> {
        let mut columns = Vec::new();
        let mut remaining = self.rows.as_slice();
        while !remaining.is_empty() {
            let mut group = None;
            let mut lines = 0;
            let count = remaining
                .iter()
                .take_while(|row| {
                    lines += 1 + usize::from(group != Some(row.group));
                    group = Some(row.group);
                    lines <= max_lines.max(2)
                })
                .count();
            let (column, rest) = remaining.split_at(count);
            columns.push(column);
            remaining = rest;
        }
        columns
    }

    pub fn current(world: &World, hook_enabled: bool) -> Self {
        let help = shortcuts(world, hook_enabled);
        let status = if help.game_focused {
            "Game mode".into()
        } else if !help.hook_enabled {
            "Disabled".into()
        } else if help.paused {
            "Paused".into()
        } else if help.mode != "default" {
            format!("{} mode", name(&help.mode))
        } else {
            String::new()
        };
        let emergency = help.emergency_enabled.then(|| {
            parse_chord(help.emergency).expect("valid emergency chord").keycaps().join(" + ")
        });
        let mut bindings = Bindings::new();
        for binding in help.bindings {
            let Ok(chord) = parse_chord(&binding.chord) else { continue };
            let Some(action) = Action::resolve(&world.config, &binding.commands) else { continue };
            if let Action::Single(
                Command::Workspace(ws) | Command::MoveToWorkspace { workspace: ws, .. },
            ) = &action
                && world.workspace_named(ws).is_err()
            {
                continue;
            }
            bindings.insert(chord, action);
        }
        let mut rows = Vec::new();
        let modifiers: std::collections::BTreeSet<_> =
            bindings.keys().map(|key| key.modifiers).collect();
        for mods in modifiers {
            direction_rows(&mut bindings, mods, &mut rows);
            workspace_rows(&mut bindings, mods, &mut rows);
        }
        // Keep close/quit at the end of their groups, away from common actions.
        let mut singles: Vec<_> = bindings.into_iter().collect();
        singles.sort_by_key(|(_, action)| match action {
            Action::Single(
                Command::Overview | Command::Undo | Command::Redo | Command::CheatSheet,
            ) => 0,
            Action::Single(Command::Close | Command::Exit | Command::Restore) => 2,
            _ => 1,
        });
        for (chord, action) in singles {
            rows.push(GuideRow {
                group: action.group(),
                action: action.label(None),
                keys: chord.keycaps().join(" + "),
                hint: None,
            });
        }
        rows.sort_by_key(|row| row.group);
        Self { rows, status, emergency }
    }
}

//! One command language for key bindings, rules, the CLI and IPC.
use crate::geometry::{Axis, Direction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", content = "args", rename_all = "kebab-case")]
pub enum Command {
    Focus(Direction),
    FocusNext,
    FocusPrevious,
    TabNext,
    TabPrevious,
    Move(Direction),
    Resize { axis: Axis, delta: f64 },
    CycleShare(Axis),
    Balance,
    ToggleDirection,
    Direction(Axis),
    Close,
    ToggleFullscreen,
    ToggleFloating,
    SetFloating,
    SetTiling,
    Pin,
    Unpin,
    TogglePin,
    ScratchpadStash,
    ScratchpadShow,
    ScratchpadHide,
    ScratchpadToggle,
    ScratchpadToggleNamed(String),
    ScratchpadRelease,
    Workspace(String),
    MoveToWorkspace { workspace: String, follow: bool },
    FocusMonitor(Direction),
    MoveToMonitor(Direction),
    Pause,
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
    Mode(String),
    Exec(String),
    Ignore,
}

pub fn validate_scratchpad_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name != name.trim()
        || name.chars().count() > 32
        || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return Err(
            "Use 1 to 32 letters, numbers, spaces, hyphens or underscores for the scratchpad name."
                .into(),
        );
    }
    Ok(())
}

impl FromStr for Command {
    type Err = String;
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.len() > 16_384 {
            return Err("command exceeds 16 KiB".into());
        }
        let input = input.trim();
        let (verb, args) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
        let args = args.trim();
        let workspace_name = |name: &str| {
            if name.starts_with('"')
                && let Ok(decoded) = serde_json::from_str::<String>(name)
            {
                decoded
            } else {
                name.into()
            }
        };
        let (first_arg, remaining) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
        let remaining = remaining.trim_start();
        match (verb, first_arg) {
            ("scratchpad", "toggle") if !remaining.is_empty() => {
                validate_scratchpad_name(remaining)?;
                return Ok(Self::ScratchpadToggleNamed(remaining.into()));
            }
            ("workspace", _) if !args.is_empty() => {
                return Ok(Self::Workspace(workspace_name(args)));
            }
            ("focus", "--workspace") if !remaining.is_empty() => {
                return Ok(Self::Workspace(workspace_name(remaining)));
            }
            ("move", "--workspace") if !remaining.is_empty() => {
                return Ok(Self::MoveToWorkspace {
                    workspace: workspace_name(remaining),
                    follow: false,
                });
            }
            ("move-to-workspace", _) if !args.is_empty() => {
                let (name, follow) = match args.rsplit_once(char::is_whitespace) {
                    Some((name, "--follow")) => (name.trim_end(), true),
                    _ => (args, false),
                };
                return Ok(Self::MoveToWorkspace { workspace: workspace_name(name), follow });
            }
            _ => {}
        }
        let words: Vec<_> = input.split_whitespace().collect();
        let direction = |text: &str| {
            Direction::parse(text)
                .ok_or_else(|| format!("unknown direction {text:?}; use left, right, up or down"))
        };
        let axis = |text: &str| match text {
            "width" | "--width" | "horizontal" => Ok(Axis::Horizontal),
            "height" | "--height" | "vertical" => Ok(Axis::Vertical),
            _ => Err(format!("unknown axis {text:?}; use width or height")),
        };
        match words.as_slice() {
            ["focus", "next"] => Ok(Self::FocusNext),
            ["tab", "next"] => Ok(Self::TabNext),
            ["tab", "previous"] => Ok(Self::TabPrevious),
            ["focus", "previous" | "prev"] => Ok(Self::FocusPrevious),
            ["focus", d] | ["focus", "--direction", d] => Ok(Self::Focus(direction(d)?)),
            ["move", d] | ["move", "--direction", d] => Ok(Self::Move(direction(d)?)),
            ["cycle-share", a] => Ok(Self::CycleShare(axis(a)?)),
            ["balance"] => Ok(Self::Balance),
            ["resize", a, amount] => {
                let amount = amount
                    .strip_suffix('%')
                    .ok_or("resize amount must be a percentage, such as +2%")?;
                let delta: f64 = amount.parse().map_err(|_| "invalid resize percentage")?;
                if !delta.is_finite() || delta.abs() > 100.0 {
                    return Err("resize must be between -100% and +100%".into());
                }
                Ok(Self::Resize { axis: axis(a)?, delta: delta / 100.0 })
            }
            ["toggle-direction" | "toggle-tiling-direction"] => Ok(Self::ToggleDirection),
            ["direction", a] => Ok(Self::Direction(axis(a)?)),
            ["close"] => Ok(Self::Close),
            ["toggle-fullscreen" | "fullscreen"] => Ok(Self::ToggleFullscreen),
            ["toggle-floating" | "float"] | ["toggle-floating", "--centered"] => {
                Ok(Self::ToggleFloating)
            }
            ["set-floating"] => Ok(Self::SetFloating),
            ["set-tiling"] => Ok(Self::SetTiling),
            ["pin"] => Ok(Self::Pin),
            ["unpin"] => Ok(Self::Unpin),
            ["toggle-pin"] => Ok(Self::TogglePin),
            ["scratchpad", "stash"] => Ok(Self::ScratchpadStash),
            ["scratchpad", "show"] => Ok(Self::ScratchpadShow),
            ["scratchpad", "hide"] => Ok(Self::ScratchpadHide),
            ["scratchpad", "toggle"] => Ok(Self::ScratchpadToggle),
            ["scratchpad", "release"] => Ok(Self::ScratchpadRelease),
            ["focus-monitor", d] => Ok(Self::FocusMonitor(direction(d)?)),
            ["move-to-monitor", d] => Ok(Self::MoveToMonitor(direction(d)?)),
            ["pause" | "toggle-pause"] => Ok(Self::Pause),
            ["reload" | "wm-reload-config"] => Ok(Self::Reload),
            ["restart"] => Ok(Self::Restart),
            ["exit" | "quit" | "wm-exit"] => Ok(Self::Exit),
            ["game-mode", "start"] => Ok(Self::StartGame),
            ["game-mode", "end"] => Ok(Self::EndGame),
            ["restore"] => Ok(Self::Restore),
            ["cheatsheet" | "help-bindings"] => Ok(Self::CheatSheet),
            ["settings"] => Ok(Self::Settings),
            ["overview" | "window-search"] => Ok(Self::Overview),
            ["undo" | "layout-undo"] => Ok(Self::Undo),
            ["redo" | "layout-redo"] => Ok(Self::Redo),
            ["mode", name] => Ok(Self::Mode((*name).into())),
            ["ignore"] => Ok(Self::Ignore),
            ["exec" | "shell-exec", ..] if words.len() > 1 => Ok(Self::Exec(args.into())),
            _ => Err(format!("unknown command {input:?}; see moon help")),
        }
    }
}

/// Deliberate layout edits eligible for in-memory layout history.
impl Command {
    pub fn layout_label(&self) -> Option<&'static str> {
        Some(match self {
            Self::Move(_) => "Move window",
            Self::Resize { .. } => "Resize window",
            Self::CycleShare(Axis::Horizontal) => "Cycle tile width",
            Self::CycleShare(Axis::Vertical) => "Cycle tile height",
            Self::Balance => "Balance layout",
            Self::ToggleDirection | Self::Direction(_) => "Change split direction",
            Self::ToggleFloating | Self::SetFloating | Self::SetTiling => "Change floating state",
            Self::Pin | Self::Unpin | Self::TogglePin => "Change pin",
            Self::ScratchpadStash => "Stash window",
            Self::ScratchpadShow
            | Self::ScratchpadHide
            | Self::ScratchpadToggle
            | Self::ScratchpadToggleNamed(_) => "Change scratchpad visibility",
            Self::ScratchpadRelease => "Release scratchpad window",
            Self::ToggleFullscreen => "Change fullscreen state",
            Self::MoveToWorkspace { .. } => "Move window to workspace",
            Self::MoveToMonitor(_) => "Move window to monitor",
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum WindowAction {
    Focus,
    BorrowHere,
    ReturnBorrowed,
    Ungroup,
    RememberPlacement,
    ForgetPlacement,
    MoveToWorkspace { workspace: String, follow: bool },
    Float,
    Tile,
    Pin,
    Unpin,
    ScratchpadStash,
    ScratchpadShow,
    ScratchpadHide,
    ScratchpadRelease,
    ScratchpadName { name: String },
}
impl WindowAction {
    pub(crate) fn into_command(self) -> Option<Command> {
        Some(match self {
            Self::Focus
            | Self::BorrowHere
            | Self::ReturnBorrowed
            | Self::Ungroup
            | Self::RememberPlacement
            | Self::ScratchpadName { .. }
            | Self::ForgetPlacement => return None,
            Self::MoveToWorkspace { workspace, follow } => {
                Command::MoveToWorkspace { workspace, follow }
            }
            Self::Float => Command::SetFloating,
            Self::Tile => Command::SetTiling,
            Self::Pin => Command::Pin,
            Self::Unpin => Command::Unpin,
            Self::ScratchpadStash => Command::ScratchpadStash,
            Self::ScratchpadShow => Command::ScratchpadShow,
            Self::ScratchpadHide => Command::ScratchpadHide,
            Self::ScratchpadRelease => Command::ScratchpadRelease,
        })
    }
    pub fn layout_label(&self) -> Option<&'static str> {
        if *self == Self::Ungroup {
            return Some("Remove from group");
        }
        self.clone().into_command()?.layout_label()
    }
}

pub(crate) fn workspace_command(name: &str) -> String {
    if name.trim() == name && !name.starts_with('"') && !name.chars().any(char::is_control) {
        format!("workspace {name}")
    } else {
        format!("workspace {}", serde_json::Value::String(name.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_and_scratchpad_commands_require_exact_arguments_and_support_undo() {
        for (input, expected) in [
            ("pin", Command::Pin),
            ("unpin", Command::Unpin),
            ("toggle-pin", Command::TogglePin),
            ("scratchpad stash", Command::ScratchpadStash),
            ("scratchpad show", Command::ScratchpadShow),
            ("scratchpad hide", Command::ScratchpadHide),
            ("scratchpad toggle", Command::ScratchpadToggle),
            ("scratchpad release", Command::ScratchpadRelease),
        ] {
            assert_eq!(input.parse::<Command>().unwrap(), expected);
            assert!(expected.layout_label().is_some());
            if expected != Command::ScratchpadToggle {
                assert!(format!("{input} extra").parse::<Command>().is_err());
            }
        }
        assert!("scratchpad".parse::<Command>().is_err());
    }

    #[test]
    fn named_scratchpad_shortcuts_accept_a_single_bounded_name() {
        assert_eq!(
            "scratchpad toggle Build ログ".parse(),
            Ok(Command::ScratchpadToggleNamed("Build ログ".into()))
        );
        for name in ["", " x", "x ", "a;b", "x\ny", "x\ty", &"x".repeat(33)] {
            assert!(validate_scratchpad_name(name).is_err());
        }
        assert!("scratchpad toggle a/b".parse::<Command>().is_err());
    }
    #[test]
    fn validates_percentages_and_arguments() {
        assert!("resize width NaN%".parse::<Command>().is_err());
        assert!("resize width +101%".parse::<Command>().is_err());
        assert!("close anything".parse::<Command>().is_err());
        assert_eq!(
            "resize width -2%".parse::<Command>().unwrap(),
            Command::Resize { axis: Axis::Horizontal, delta: -0.02 }
        );
        assert_eq!(
            "exec cmd /c echo hello".parse::<Command>().unwrap(),
            Command::Exec("cmd /c echo hello".into())
        );
    }

    #[test]
    fn cycle_share_requires_one_axis() {
        assert_eq!("cycle-share width".parse(), Ok(Command::CycleShare(Axis::Horizontal)));
        assert_eq!("cycle-share height".parse(), Ok(Command::CycleShare(Axis::Vertical)));
        for command in ["cycle-share", "cycle-share bigger", "cycle-share width 50%"] {
            assert!(command.parse::<Command>().is_err());
        }
    }

    #[test]
    fn workspace_navigation_and_balance_accept_only_their_own_arguments() {
        assert_eq!("focus next".parse(), Ok(Command::FocusNext));
        assert_eq!("focus previous".parse(), Ok(Command::FocusPrevious));
        assert_eq!("focus prev".parse(), Ok(Command::FocusPrevious));
        assert_eq!("balance".parse(), Ok(Command::Balance));
        for text in ["focus next next", "move next", "focus --direction prev", "balance all"] {
            assert!(text.parse::<Command>().is_err(), "{text}");
        }
    }

    #[test]
    fn workspace_commands_preserve_names_with_spaces_and_escaped_text() {
        for (name, command) in [
            ("Web Browsing", "workspace Web Browsing"),
            ("Web  Browsing", "focus --workspace Web  Browsing"),
            (" Quoted \"name\" ", r#"workspace " Quoted \"name\" ""#),
        ] {
            let expected = Command::Workspace(name.into());
            assert_eq!(command.parse(), Ok(expected.clone()));
            assert_eq!(workspace_command(name).parse(), Ok(expected));
        }
        assert_eq!(
            "move-to-workspace Web Browsing --follow".parse(),
            Ok(Command::MoveToWorkspace { workspace: "Web Browsing".into(), follow: true })
        );
        assert_eq!(
            r#"move-to-workspace "Web --follow""#.parse(),
            Ok(Command::MoveToWorkspace { workspace: "Web --follow".into(), follow: false })
        );
    }
}

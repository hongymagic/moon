//! Read-only product help derived from the committed state, never a draft file.
mod display;
pub use display::{GuideGroup, GuideRow, ShortcutFeedback, ShortcutGuide, ShortcutStatus};

use crate::{command::Command, world::World};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shortcut {
    pub chord: String,
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shortcuts {
    pub mode: String,
    pub paused: bool,
    pub hook_enabled: bool,
    pub bindings: Vec<Shortcut>,
    pub game_focused: bool,
    pub emergency_enabled: bool,
    pub emergency: &'static str,
}

impl Shortcuts {
    pub fn text(&self) -> String {
        let mut text = format!(
            "Moon — shortcuts\r\nMode: {}{}\r\nConfigured shortcuts: {}\r\nEmergency restore: {}\r\n\r\n",
            self.mode,
            if self.paused { " (paused)" } else { "" },
            if self.hook_enabled { "enabled" } else { "disabled for this session" },
            if self.emergency_enabled { self.emergency } else { "quit Moon from its tray menu" },
        );
        for binding in &self.bindings {
            text.push_str(&format!("{:<24} {}\r\n", binding.chord, binding.commands.join("; ")));
        }
        text
    }
}

/// The same resolver drives the keyboard hook and its live help.
pub fn configured_bindings(world: &World) -> Vec<Shortcut> {
    let source = if world.mode == "default" {
        &world.config.bindings
    } else {
        world.config.modes.get(&world.mode).unwrap_or(&world.config.bindings)
    };
    source
        .iter()
        .filter(|(_, texts)| {
            texts.iter().any(|text| {
                world.config.commands(text).is_ok_and(|commands| {
                    if world.paused {
                        commands.iter().any(|command| {
                            matches!(
                                command,
                                Command::Pause
                                    | Command::Reload
                                    | Command::Exit
                                    | Command::Restore
                                    | Command::Overview
                                    | Command::Settings
                                    | Command::CheatSheet
                            )
                        })
                    } else {
                        !commands.is_empty()
                    }
                })
            })
        })
        .map(|(chord, commands)| Shortcut { chord: chord.clone(), commands: commands.clone() })
        .collect()
}
pub fn shortcuts(world: &World, hook_enabled: bool) -> Shortcuts {
    let game_focused = world.games.foreground.is_some();
    let mut bindings = if game_focused { Vec::new() } else { configured_bindings(world) };
    if !world.games.sessions.is_empty() {
        bindings
            .retain(|b| !crate::config::parse_chord(&b.chord).is_ok_and(|c| c.is_task_switch()));
    }
    Shortcuts {
        game_focused,
        emergency_enabled: !game_focused || !world.config.gaming.pass_every_key,
        mode: world.mode.clone(),
        paused: world.paused,
        hook_enabled,
        bindings,
        emergency: "ctrl+alt+shift+f12",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkspaceOverview {
    pub name: String,
    pub windows: usize,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Overview {
    pub managed_windows: usize,
    pub active_workspace: Option<String>,
    pub workspaces: Vec<WorkspaceOverview>,
}

pub fn overview(world: &World) -> Overview {
    let mut counts = vec![0; world.workspaces.len()];
    for window in world.windows.values() {
        counts[window.workspace.index()] += 1;
    }
    Overview {
        managed_windows: world.windows.len(),
        active_workspace: world
            .active
            .get(&world.active_monitor)
            .map(|id| world.workspaces[id.index()].name.clone()),
        workspaces: world
            .workspaces
            .iter()
            .map(|workspace| WorkspaceOverview {
                name: workspace.name.clone(),
                windows: counts[workspace.id.index()],
                active: world.active.get(&workspace.monitor) == Some(&workspace.id),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        geometry::Rect,
        ids::{MonitorId, WindowId},
        world::{Event, Monitor, WindowInfo, reduce},
    };

    fn world(config: Config) -> World {
        World::new(
            config,
            vec![Monitor {
                id: MonitorId(1),
                name: "fixture".into(),
                bounds: Rect::new(0, 0, 1920, 1080),
                work_area: Rect::new(0, 0, 1920, 1080),
                scale: 1.0,
            }],
        )
        .unwrap()
    }

    #[test]
    fn guide_fits_default_shortcuts_into_two_workspace_rows_and_complete_direction_sets() {
        let world = world(Config::default());
        let guide = ShortcutGuide::current(&world, true);
        let rows = |group| {
            guide
                .rows
                .iter()
                .filter(|r| r.group == group)
                .map(|r| (r.action.as_str(), r.keys.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(GuideGroup::Workspaces),
            [
                ("Switch workspace", "Alt + 1–9, 0"),
                ("Move window and follow", "Alt + Shift + 1–9, 0"),
            ]
        );
        let windows = rows(GuideGroup::Windows);
        assert!(windows.contains(&("Focus window", "Alt + arrows or H J K L")));
        assert!(windows.contains(&("Move window", "Alt + Shift + arrows or H J K L")));
        assert!(windows.contains(&("Move to monitor", "Ctrl + Alt + H J K L")));
        assert!(windows.contains(&("Shrink window", "Alt + Shift + −")));
        assert!(rows(GuideGroup::Moon).contains(&("Shortcut guide", "Alt + Shift + /")));
        assert!(guide.rows.len() <= 18);
        let columns = guide.columns(10);
        assert_eq!(columns.len(), 2);
        assert!(columns[0].iter().all(|r| r.group == GuideGroup::Windows));
        for max_lines in 1..15 {
            let columns = guide.columns(max_lines);
            assert!(columns.iter().all(|column| !column.is_empty()));
            assert!(columns.into_iter().flatten().eq(&guide.rows));
        }
        assert_eq!(guide.emergency.as_deref(), Some("Ctrl + Alt + Shift + F12"));
        assert!(guide.status.is_empty());
    }

    #[test]
    fn guide_preserves_exceptions_aliases_and_mode_without_exposing_shell_commands() {
        let mut world = world(
            Config::load(
                r#"
            [bindings]
            'alt+2'=[]
            'alt+6'=['workspace 4']
            'alt+5'=['pick']
            'Alt + L'=['exec private-app --secret']
            [aliases]
            pick=['workspace 5']
            [modes.presentation]
            'super+f10'=['pick']
            'esc'=['pause']
        "#,
            )
            .unwrap(),
        );
        let guide = ShortcutGuide::current(&world, true);
        assert!(guide.rows.iter().any(|r| r.keys == "Alt + 1, 3–5, 7–9, 0"));
        assert!(guide.rows.iter().any(|r| r.keys == "Alt + 6" && r.action == "Switch to 4"));
        assert!(guide.rows.iter().any(|r| r.keys == "Alt + arrows"));
        assert!(guide.rows.iter().any(|r| r.keys == "Alt + L" && r.action == "Run command"));
        assert!(!format!("{guide:?}").contains("private-app"));
        world.mode = "presentation".into();
        let guide = ShortcutGuide::current(&world, true);
        assert_eq!(guide.status, "presentation mode");
        assert_eq!(guide.rows.len(), 2);
        assert!(guide.rows.iter().any(|r| r.keys == "Win + F10" && r.action == "Switch to 5"));
        assert!(guide.rows.iter().all(|r| r.hint.is_none()));
        world.paused = true;
        let guide = ShortcutGuide::current(&world, true);
        assert_eq!(guide.status, "Paused");
        assert_eq!(guide.rows.len(), 1);
        assert_eq!(guide.rows[0].keys, "Esc");
        assert_eq!(ShortcutGuide::current(&world, false).status, "Disabled");
    }

    #[test]
    fn captions_follow_the_committed_workspace_and_host_outcome() {
        let w = world(Config::load("shortcut-overlay=true").unwrap());
        let key = crate::config::parse_chord("alt+2").unwrap();
        let prepare = |world: &World, command: &str| {
            ShortcutFeedback::prepare(world, key, &[command.into()]).unwrap()
        };
        let feedback = prepare(&w, "workspace 2");
        let w = reduce(&w, Event::Command(Command::Workspace("2".into()))).unwrap().world;
        assert_eq!(feedback.caption(&w, ShortcutStatus::default()), "Switched to workspace 2");
        assert_eq!(
            prepare(&w, "workspace 2").caption(&w, ShortcutStatus::default()),
            "Workspace 2"
        );
        let open = ShortcutStatus { guide_open: true, ..Default::default() };
        assert_eq!(prepare(&w, "cheatsheet").caption(&w, open), "Opened shortcut guide");
        assert_eq!(
            prepare(&w, "cheatsheet").caption(&w, ShortcutStatus::default()),
            "Closed shortcut guide"
        );
        let failed = ShortcutStatus { has_error: true, ..Default::default() };
        assert_eq!(prepare(&w, "reload").caption(&w, failed), "Couldn’t reload settings");
    }

    #[test]
    fn compact_guide_does_not_claim_an_unbound_zero_or_absent_workspaces() {
        let w = world(
            Config::load("workspaces=[{name='1'},{name='2'},{name='3'},{name='4'}]").unwrap(),
        );
        let guide = ShortcutGuide::current(&w, true);
        let mut rows = guide.rows.iter().filter(|row| row.group == GuideGroup::Workspaces);
        let switch = rows.next().unwrap();
        assert_eq!(switch.keys, "Alt + 1–4");
        assert!(switch.hint.is_none());
        assert_eq!(rows.next().unwrap().keys, "Alt + Shift + 1–4");
        assert_eq!(rows.next(), None);
    }

    #[test]
    fn overlay_is_opt_in_and_reports_the_actual_chord_and_result_after_an_edit() {
        let mut w = world(Config::default());
        let chord = crate::config::parse_chord("Shift + Alt + Right").unwrap();
        let commands = &["move right".to_owned()];
        assert!(!w.config.shortcut_overlay);
        assert!(ShortcutFeedback::prepare(&w, chord, commands).is_none());
        assert!(Config::load("shortcut-overlay='yes'").is_err());
        w.config = Config::load("shortcut-overlay=true").unwrap();
        for id in 1..=2 {
            w = reduce(
                &w,
                Event::WindowAdded(WindowInfo {
                    id: WindowId(id),
                    process_id: id as u32,
                    process: "editor".into(),
                    class: "fixture".into(),
                    title: "Private title".into(),
                    rect: Rect::new(0, 0, 500, 400),
                    monitor: MonitorId(1),
                }),
            )
            .unwrap()
            .world;
        }
        w = reduce(&w, Event::WindowFocused(WindowId(1))).unwrap().world;
        let feedback = ShortcutFeedback::prepare(&w, chord, commands).unwrap();
        assert_eq!(feedback.chord.keycaps(), ["Alt", "Shift", "→"]);
        w = reduce(&w, Event::Command(commands[0].parse().unwrap())).unwrap().world;
        assert_eq!(feedback.caption(&w, ShortcutStatus::default()), "Moved window right");
        let feedback = ShortcutFeedback::prepare(&w, chord, commands).unwrap();
        assert_eq!(feedback.caption(&w, ShortcutStatus::default()), "Window position unchanged");
        let alt = crate::config::parse_chord("alt+shift+l").unwrap();
        assert_eq!(
            ShortcutFeedback::prepare(&w, alt, commands).unwrap().chord.keycaps(),
            ["Alt", "Shift", "L"]
        );
        let run =
            ShortcutFeedback::prepare(&w, alt, &["exec private-tool --token".into()]).unwrap();
        assert_eq!(run.caption(&w, ShortcutStatus::default()), "Ran command");
        w.games.foreground = Some(WindowId(1));
        assert!(ShortcutFeedback::prepare(&w, chord, commands).is_none());
    }

    #[test]
    fn default_and_legacy_profiles_leave_the_windows_task_switcher_free() {
        for config in [
            Config::default(),
            Config::load("[bindings]\n'Alt + Tab'=['recent-workspace']\n'alt+shift+tab'=['move-workspace right']").unwrap(),
        ] {
            let bindings = configured_bindings(&world(config));
            assert!(bindings.iter().all(|binding| !crate::config::parse_chord(&binding.chord).unwrap().is_task_switch()));
        }
    }

    #[test]
    fn live_shortcuts_follow_mode_pause_aliases_and_disabled_bindings() {
        let config = Config::load(
            "[bindings]\n'alt+h'=[]\n'alt+l'=['nothing']\n[aliases]\nnothing=[]\nresume=['pause']\n[modes.edit]\n'alt+p'=['resume']\n'alt+h'=['focus left']\n",
        )
        .unwrap();
        let mut world = world(config);
        let normal = shortcuts(&world, true);
        assert!(!normal.bindings.iter().any(|b| b.chord == "alt+h" || b.chord == "alt+l"));
        world = reduce(&world, Event::Command(Command::Mode("edit".into()))).unwrap().world;
        let mode = shortcuts(&world, true);
        assert_eq!(mode.mode, "edit");
        assert_eq!(mode.bindings.len(), 2);
        world = reduce(&world, Event::Command(Command::Pause)).unwrap().world;
        let paused = shortcuts(&world, true);
        assert!(paused.paused);
        assert_eq!(
            paused.bindings,
            vec![Shortcut { chord: "alt+p".into(), commands: vec!["resume".into()] }]
        );
        assert_eq!(paused.emergency, "ctrl+alt+shift+f12");
        let text = paused.text();
        assert!(text.contains("Mode: edit (paused)") && text.contains("alt+p"));
        assert!(!text.contains("alt+h") && text.contains(paused.emergency));
        world = reduce(&world, Event::Command(Command::Pause)).unwrap().world;
        assert_eq!(shortcuts(&world, true), mode);
    }

    #[test]
    fn live_help_matches_canonical_overrides_and_preserves_workspace_command_text() {
        let world = world(Config::load(
            "workspaces=[{name='Web Browsing'}]\n[bindings]\n'Shift + Alt + H'=['workspace Web Browsing']\n'alt+l'=['noop']\n[aliases]\nnoop=[]\n",
        ).unwrap());
        let help = shortcuts(&world, true);
        let chord = crate::config::parse_chord("alt+shift+h").unwrap();
        let matches = help
            .bindings
            .iter()
            .filter(|binding| crate::config::parse_chord(&binding.chord).unwrap() == chord)
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].chord, "Shift + Alt + H");
        assert_eq!(matches[0].commands, ["workspace Web Browsing"]);
        assert_eq!(
            world.config.commands(&matches[0].commands[0]).unwrap(),
            [Command::Workspace("Web Browsing".into())]
        );
        assert!(!help.bindings.iter().any(|binding| binding.chord == "alt+l"));
    }

    #[test]
    fn disabled_hooks_retain_configured_bindings_but_never_claim_they_are_active() {
        let world = world(Config::default());
        let active = shortcuts(&world, true);
        let disabled = shortcuts(&world, false);
        assert!(active.hook_enabled);
        assert!(!disabled.hook_enabled);
        assert_eq!(disabled.bindings, active.bindings);
        assert_eq!(disabled.emergency, active.emergency);
        assert!(!disabled.bindings.is_empty());
        let text = disabled.text();
        assert!(text.contains("Configured shortcuts: disabled for this session"));
        assert!(text.contains(disabled.emergency));
        assert!(!text.contains("active shortcuts"));
        assert_eq!(serde_json::to_value(disabled).unwrap()["hook_enabled"], false);
    }

    #[test]
    fn overview_explains_rule_assignments_without_exposing_window_titles() {
        let config = Config::load(
            "[[rules]]\ncommands=['move-to-workspace 2']\nmatches=[{process={equals='chat'}}]\n",
        )
        .unwrap();
        let mut world = world(config);
        for (id, process) in [(1, "editor"), (2, "chat"), (3, "chat")] {
            world = reduce(
                &world,
                Event::WindowAdded(WindowInfo {
                    id: WindowId(id),
                    process_id: id as u32,
                    process: process.into(),
                    class: "fixture".into(),
                    title: "private fixture title".into(),
                    rect: Rect::new(0, 0, 600, 400),
                    monitor: MonitorId(1),
                }),
            )
            .unwrap()
            .world;
        }
        let before = overview(&world);
        assert_eq!(before.managed_windows, 3);
        assert_eq!(before.active_workspace.as_deref(), Some("1"));
        assert_eq!((before.workspaces[0].windows, before.workspaces[1].windows), (1, 2));
        assert!(!before.workspaces[1].active);
        world = reduce(&world, Event::WindowFocused(WindowId(2))).unwrap().world;
        let after = overview(&world);
        assert_eq!(after.active_workspace.as_deref(), Some("2"));
        assert!(after.workspaces[1].active);
        assert_eq!(after.workspaces[1].windows, 2);
        assert!(!serde_json::to_string(&after).unwrap().contains("private fixture title"));
    }

    #[test]
    fn empty_desktop_and_disabled_mode_still_explain_emergency_recovery() {
        let mut world = world(Config::load("[modes.quiet]\n'alt+h'=[]\n").unwrap());
        let empty = overview(&world);
        assert_eq!(empty.managed_windows, 0);
        assert_eq!(empty.active_workspace.as_deref(), Some("1"));
        assert!(empty.workspaces.iter().all(|workspace| workspace.windows == 0));
        world = reduce(&world, Event::Command(Command::Mode("quiet".into()))).unwrap().world;
        for paused in [false, true] {
            world.paused = paused;
            let help = shortcuts(&world, true);
            assert!(help.bindings.is_empty());
            assert_eq!(help.emergency, "ctrl+alt+shift+f12");
        }
    }
}

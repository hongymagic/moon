//! A session survives an Alt+Tab round trip. Keyboard and display ownership differ.
use crate::{
    config::GameRule,
    ids::{MonitorId, WindowId},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameSource {
    Rule,
    Windows,
    Manual,
}

impl GameSource {
    pub fn detect(
        rule: Option<GameRule>,
        automatic: bool,
        game_power: bool,
        native_fullscreen: bool,
        moon_fullscreen: bool,
    ) -> Option<Self> {
        match rule {
            Some(GameRule::Always) => Some(Self::Rule),
            Some(GameRule::Never) => None,
            None if automatic && game_power && native_fullscreen && !moon_fullscreen => {
                Some(Self::Windows)
            }
            None => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub process: String,
    pub process_id: u32,
    pub process_birth: u64,
    pub monitor: MonitorId,
    pub presenting: bool,
    pub source: GameSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_attribution: Option<WindowsAttribution>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowsAttribution {
    FullscreenWithGameMode,
    ConfirmedGameProcess,
    NewGameModeNotification,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Games {
    pub sessions: BTreeMap<WindowId, Game>,
    /// Session receiving input, including through its owned dialogs or overlay.
    pub foreground: Option<WindowId>,
}
impl Games {
    pub fn covers(&self, monitor: MonitorId) -> bool {
        self.sessions.values().any(|game| game.presenting && game.monitor == monitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        geometry::Rect,
        scene,
        world::{self, Event, Monitor, WindowInfo, World},
    };

    #[test]
    fn previous_game_journals_resume_without_attribution_or_monitor_presenters() {
        let monitor = Monitor {
            id: MonitorId(1),
            name: "fixture".into(),
            bounds: Rect::new(0, 0, 800, 600),
            work_area: Rect::new(0, 0, 800, 560),
            scale: 1.0,
        };
        let mut saved =
            serde_json::to_value(World::new(Config::default(), vec![monitor]).unwrap()).unwrap();
        saved.as_object_mut().unwrap().remove("fullscreen_presenters");
        saved["native_fullscreen"] = serde_json::json!([9, 1]);
        saved["games"] = serde_json::json!({"foreground":9,"sessions":{"9":{
            "process":"fixture","process_id":12,"process_birth":43,"monitor":1,"presenting":true,"source":"windows"}}});
        let restored: World = serde_json::from_value(saved).unwrap();
        restored.check().unwrap();
        assert_eq!(restored.fullscreen_on(MonitorId(1)), Some(WindowId(9)));
        assert_eq!(restored.games.sessions[&WindowId(9)].windows_attribution, None);
    }

    #[test]
    fn rules_override_windows_and_application_fullscreen_is_required() {
        let config = Config::load("[[rules]]\ngame-mode='always'\nmatches=[{process={equals='runner'}}]\n[[rules]]\ngame-mode='never'\nmatches=[{process={equals='runner'},class={equals='Launcher'}}]").unwrap();
        assert_eq!(config.game_rule("RUNNER", "Play", "Game"), Some(GameRule::Always));
        assert_eq!(
            Config::load("[[rules]]\ngame-mode='always'\nmatches=[{process={equals='Race.EXE'}}]")
                .unwrap()
                .game_rule("race", "", ""),
            Some(GameRule::Always)
        );
        let launcher = config.game_rule("Runner", "Launcher", "");
        assert_eq!(GameSource::detect(launcher, true, true, true, false), None);
        assert_eq!(
            GameSource::detect(Some(GameRule::Always), false, false, false, false),
            Some(GameSource::Rule)
        );
        assert_eq!(GameSource::detect(None, true, true, true, false), Some(GameSource::Windows));
        for (auto, power, full, manual_full) in [
            (false, true, true, false),
            (true, false, true, false),
            (true, true, false, false),
            (true, true, true, true),
        ] {
            assert_eq!(GameSource::detect(None, auto, power, full, manual_full), None);
        }
    }

    #[test]
    fn game_monitor_yields_its_bar_and_placements_without_losing_the_tree() {
        let monitors = [1, 2].map(|n| Monitor {
            id: MonitorId(n),
            name: n.to_string(),
            bounds: Rect::new((n as i32 - 1) * 1280, 0, 1280, 720),
            work_area: Rect::new((n as i32 - 1) * 1280, 0, 1280, 680),
            scale: 1.0,
        });
        let mut w = World::new(Config::default(), monitors.to_vec()).unwrap();
        for m in monitors {
            w = world::reduce(
                &w,
                Event::WindowAdded(WindowInfo {
                    id: WindowId(m.id.0 as u64),
                    process_id: m.id.0,
                    process: format!("fixture-{}", m.id.0),
                    class: "fixture".into(),
                    title: "fixture".into(),
                    rect: m.work_area,
                    monitor: m.id,
                }),
            )
            .unwrap()
            .world;
        }
        let mut neighbor = w.windows[&WindowId(1)].info.clone();
        neighbor.id = WindowId(3);
        w = world::reduce(&w, Event::WindowAdded(neighbor)).unwrap().world;
        let baseline = w.plan();
        let workspaces = w.workspaces.clone();
        for chord in ["alt+tab", "alt+shift+tab"] {
            w.config.bindings.insert(chord.into(), vec!["workspace 2".into()]);
        }
        let game = WindowId(1);
        let mut games = Games { foreground: Some(game), ..Default::default() };
        games.sessions.insert(
            game,
            Game {
                process: "game".into(),
                process_id: 1,
                process_birth: 10,
                monitor: MonitorId(1),
                presenting: true,
                source: GameSource::Rule,
                windows_attribution: None,
            },
        );
        w = world::reduce(&w, Event::GamesChanged(games.clone())).unwrap().world;
        assert!(crate::help::shortcuts(&w, true).bindings.is_empty());
        w.config.gaming.pass_every_key = true;
        assert!(!crate::help::shortcuts(&w, true).emergency_enabled);
        let sc = scene::derive(&w, &BTreeMap::new(), None);
        assert!(!sc.bars[0].visible && sc.bars[1].visible);
        assert!(sc.borders.iter().all(|b| b.monitor == MonitorId(2)));
        assert_eq!(w.plan().placements.iter().map(|p| p.id).collect::<Vec<_>>(), [WindowId(2)]);
        assert_eq!(w.plan().focus, None);
        games.foreground = None;
        w = world::reduce(&w, Event::GamesChanged(games)).unwrap().world;
        let help = crate::help::shortcuts(&w, true);
        assert!(help.emergency_enabled && help.bindings.iter().any(|b| b.chord == "alt+h"));
        assert!(!help.bindings.iter().any(|b| b.chord == "alt+tab" || b.chord == "alt+shift+tab"));
        assert!(w.games.covers(MonitorId(1)));
        assert_eq!(w.workspaces, workspaces);
        // An already tiled game may become covered when the player tabs out.
        // The desktop window then fills the workspace until the game returns.
        let mut covered = w.games.clone();
        covered.sessions.get_mut(&game).unwrap().presenting = false;
        w = world::reduce(&w, Event::GamesChanged(covered)).unwrap().world;
        let desktop = WindowId(3);
        let placement = w.plan().placements.into_iter().find(|p| p.id == desktop).unwrap();
        assert_eq!(placement.rect, w.tiling_area(w.windows[&desktop].workspace));
        assert_eq!(w.workspaces, workspaces);
        w = world::reduce(&w, Event::GamesChanged(Games::default())).unwrap().world;
        assert!(crate::help::shortcuts(&w, true).bindings.iter().any(|b| b.chord == "alt+tab"));
        assert_eq!(w.plan(), baseline);
        assert!(scene::derive(&w, &BTreeMap::new(), None).bars.iter().all(|b| b.visible));
    }
}

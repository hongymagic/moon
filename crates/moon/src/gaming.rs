//! Game classification runs on the daemon thread, outside input callbacks.
use anyhow::{Context, Result};
use moon_core::{
    config::{Config, GameRule},
    gaming::{Game, GameSource, Games, WindowsAttribution},
    ids::{MonitorId, WindowId},
    world::{WindowInfo, World},
};
use moon_win::{platform, runtime};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Identity {
    pid: u32,
    birth: u64,
}
impl Identity {
    fn current(id: WindowId, pid: u32) -> Option<Self> {
        let birth = runtime::process_birth(pid).ok()?;
        (platform::process_id(id) == pid).then_some(Self { pid, birth })
    }
    fn live(self, id: WindowId) -> bool {
        self.matches(id) == Some(true)
    }
    fn matches(self, id: WindowId) -> Option<bool> {
        if platform::process_id(id) != self.pid {
            return Some(false);
        }
        runtime::process_matches(self.pid, self.birth).ok()
    }
}
pub(crate) type Overrides = BTreeMap<WindowId, (Identity, bool)>;

const OBSERVATION_GRACE: Duration = Duration::from_secs(2);
const RETRY_INTERVAL: Duration = Duration::from_millis(150);
#[derive(Clone, Copy)]
struct ObservationFailure {
    first: Instant,
    last: Instant,
}
impl ObservationFailure {
    fn waiting(self, now: Instant) -> bool {
        now.duration_since(self.last) < RETRY_INTERVAL && self.retain(now)
    }
    fn retain(self, now: Instant) -> bool {
        now.duration_since(self.first) < OBSERVATION_GRACE
    }
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
enum PowerSignal {
    #[default]
    Pending,
    Unavailable(i32),
    Inactive,
    Active,
}

fn candidate_reason(
    sessions: &Games,
    who: Identity,
    active_edge: bool,
) -> Option<WindowsAttribution> {
    if sessions.sessions.is_empty() {
        Some(WindowsAttribution::FullscreenWithGameMode)
    } else if sessions.sessions.values().any(|game| {
        game.source == GameSource::Windows
            && game.process_id == who.pid
            && game.process_birth == who.birth
    }) {
        Some(WindowsAttribution::ConfirmedGameProcess)
    } else if active_edge {
        Some(WindowsAttribution::NewGameModeNotification)
    } else {
        None
    }
}

#[derive(Default)]
pub struct Tracker {
    power: PowerSignal,
    power_edge: Option<(WindowId, Identity, Instant)>,
    decision: &'static str,
    failures: BTreeMap<WindowId, ObservationFailure>,
    last_app: Option<(WindowId, Identity)>,
    pub desktop: Option<(WindowId, u32)>,
    pub observed_foreground: Option<WindowId>,
    last_game: Option<WindowId>,
    pub(crate) manual: Overrides,
    leaving_fullscreen: BTreeMap<WindowId, Instant>,
}
impl Tracker {
    pub fn power_changed(&mut self, active: bool, foreground: Option<WindowId>, received: Instant) {
        // Registration also invokes the callback. Only an observed off→on
        // transition may attribute a new, different process during an existing session.
        if active && !matches!(self.power, PowerSignal::Active) {
            self.power_edge = if matches!(self.power, PowerSignal::Inactive)
                && foreground == platform::foreground()
                && received.elapsed() < OBSERVATION_GRACE
            {
                foreground.and_then(|id| {
                    Identity::current(id, platform::process_id(id)).map(|who| (id, who, received))
                })
            } else {
                None
            };
        } else if !active {
            self.power_edge = None;
        }
        self.power = if active { PowerSignal::Active } else { PowerSignal::Inactive };
    }
    pub fn power_unavailable(&mut self, error: i32) {
        self.power_edge = None;
        self.power = PowerSignal::Unavailable(error);
    }
    pub fn diagnostics(&self) -> serde_json::Value {
        serde_json::json!({"power_signal": self.power, "foreground_decision": self.decision,
            "retrying_windows": self.failures.keys().collect::<Vec<_>>()})
    }
    pub fn resume(&mut self, games: &Games, overrides: Overrides) {
        self.manual = overrides;
        for (&id, game) in &games.sessions {
            let who = Identity { pid: game.process_id, birth: game.process_birth };
            if game.source == GameSource::Manual && who.live(id) {
                self.manual.insert(id, (who, true));
            }
        }
        self.last_game = games.foreground;
    }
    pub fn forget(&mut self, id: WindowId) {
        self.manual.remove(&id);
        self.failures.remove(&id);
        if self.power_edge.is_some_and(|(window, _, _)| window == id) {
            self.power_edge = None;
        }
        if self.desktop.is_some_and(|(h, _)| h == id) {
            self.desktop = None;
        }
        self.leaving_fullscreen.remove(&id);
        if self.last_app.is_some_and(|(app, _)| app == id) {
            self.last_app = None;
        }
        if self.last_game == Some(id) {
            self.last_game = None;
        }
    }
    pub fn start(&mut self) -> Result<()> {
        let (id, identity) = self
            .last_app
            .filter(|(id, who)| who.live(*id))
            .context("Focus the game window before starting game mode from the tray")?;
        self.manual.insert(id, (identity, true));
        Ok(())
    }
    pub fn end(&mut self, games: &Games) -> Result<WindowId> {
        let id = games
            .foreground
            .or(self.last_game.filter(|id| games.sessions.contains_key(id)))
            .or_else(|| games.sessions.keys().next().copied())
            .context("No game session is active")?;
        let game = &games.sessions[&id];
        self.manual
            .insert(id, (Identity { pid: game.process_id, birth: game.process_birth }, false));
        Ok(id)
    }
    fn rule(&self, config: &Config, info: &WindowInfo) -> Option<GameRule> {
        if let Some(&(who, on)) = self.manual.get(&info.id)
            && who.pid == info.process_id
            && who.live(info.id)
        {
            return Some(if on { GameRule::Always } else { GameRule::Never });
        }
        config.game_rule(&info.process, &info.class, &info.title)
    }
    pub fn excluded(&self, world: &World, info: &WindowInfo) -> bool {
        world.games.sessions.contains_key(&info.id)
            || self.rule(&world.config, info) == Some(GameRule::Always)
    }

    pub fn observe(
        &mut self,
        world: &World,
        foreground: Option<WindowId>,
        native: Option<(WindowId, MonitorId)>,
        only: Option<&str>,
        workspace_handoff: bool,
    ) -> Games {
        self.observed_foreground = foreground;
        let now = Instant::now();
        self.decision = "no-eligible-foreground";
        self.manual.retain(|id, (who, _)| who.matches(*id) != Some(false));
        // Ordinary foreground location and title events do not need process
        // metadata again when no recognition input can start a session.
        if world.games.sessions.is_empty()
            && self.manual.is_empty()
            && !(matches!(self.power, PowerSignal::Active)
                && world.config.gaming.automatic
                && native.is_some())
            && !world.config.rules.iter().any(|r| r.enabled && r.game_mode.is_some())
            && self.last_app.is_some_and(|(id, who)| {
                foreground == Some(id) && platform::process_id(id) == who.pid
            })
        {
            self.decision = "ordinary-desktop";
            return Games::default();
        }
        let mut games = world.games.clone();
        let front = foreground
            .filter(|id| !self.failures.get(id).is_some_and(|failure| failure.waiting(now)))
            .and_then(|id| platform::window_info(id).ok());
        let front_monitor = front
            .as_ref()
            .map(|w| w.monitor)
            .or_else(|| foreground.and_then(platform::window_monitor));
        // A switcher, notification surface or owned popup can briefly take focus.
        let overlay = front.as_ref().is_some_and(|w| {
            ["GameBar", "GameBarFTServer", "GameOverlayUI", "GameBarWidgets"]
                .iter()
                .any(|s| w.process.eq_ignore_ascii_case(s))
                || matches!(
                    w.class.as_str(),
                    "MultitaskingViewFrame" | "XamlExplorerHostIslandWindow"
                )
        });
        let front_root = foreground.map(platform::root_owner);
        games.foreground = None;
        games.sessions.retain(|id, game| {
            let who = Identity { pid: game.process_id, birth: game.process_birth };
            let identity = who.matches(*id);
            if identity == Some(false) {
                return false;
            }
            let observed;
            let waiting = self.failures.get(id).is_some_and(|failure| failure.waiting(now));
            let info = if waiting || identity.is_none() {
                None
            } else if foreground == Some(*id) {
                front.as_ref()
            } else {
                observed = platform::window_info(*id).ok();
                observed.as_ref()
            };
            let mine = foreground == Some(*id);
            let minimized = platform::is_minimized(*id);
            if let Some(info) = info {
                if who.pid != info.process_id { return false; }
                self.failures.remove(id);
                let rule = self.rule(&world.config, info);
                let fullscreen = native.is_some_and(|(h, _)| h == *id);
                // An exclusive game may leave fullscreen before Windows changes
                // the foreground or completes display-mode negotiation.
                let stays_automatic = if !mine || fullscreen || minimized {
                    self.leaving_fullscreen.remove(id);
                    true
                } else {
                    now.duration_since(*self.leaving_fullscreen.entry(*id).or_insert(now))
                        < Duration::from_millis(500)
                };
                game.source = match (self.manual.get(id), rule, game.source) {
                    (Some((_, true)), _, _) => GameSource::Manual,
                    (_, Some(GameRule::Always), _) => GameSource::Rule,
                    (_, None, GameSource::Windows) if world.config.gaming.automatic && stays_automatic => GameSource::Windows,
                    _ => return false,
                };
                game.monitor = info.monitor;
                if game.source != GameSource::Windows { game.windows_attribution = None; }
            } else {
                let failure = self.failures.entry(*id).or_insert(ObservationFailure { first: now, last: now });
                if !waiting { failure.last = now; }
                if !failure.retain(now) || self.manual.get(id) == Some(&(who, false)) { return false; }
            }
            let input = mine
                || front_root == Some(*id)
                || (overlay && front_monitor == Some(game.monitor) && self.last_game == Some(*id));
            let visible = world.monitor(game.monitor).is_some() && !minimized
                && platform::visible_uncloaked(*id)
                // During a handoff Explorer may be busy. Protect an already
                // visible game using native hit testing and the last presentation
                // state; ordinary reconciliation verifies its shell desktop again.
                && (input || workspace_handoff || platform::window_on_current_virtual_desktop(*id).unwrap_or(false));
            game.presenting = visible
                && (input
                    || (foreground.is_none() && game.presenting)
                    || (front_monitor != Some(game.monitor)
                        && info.map(|w| w.rect).or_else(|| platform::window_rect(*id).ok())
                            .and_then(|rect| platform::window_at_point(rect.center()))
                            .is_some_and(|hit| hit == *id || platform::root_owner(hit) == *id)));
            if input {
                games.foreground = Some(*id);
                self.decision = if info.is_some() { "tracked-game-or-owned-overlay" } else { "retrying-game-metadata" };
            }
            true
        });
        self.leaving_fullscreen.retain(|id, _| games.sessions.contains_key(id));
        self.failures.retain(|id, _| games.sessions.contains_key(id));
        // The tray takes foreground itself. A manual start targets the external
        // app captured before that happened, even if another app now has focus.
        let manual_targets: Vec<_> = self
            .manual
            .iter()
            .filter_map(|(&id, &(_, on))| {
                (on && !games.sessions.contains_key(&id) && foreground != Some(id)).then_some(id)
            })
            .collect();
        for id in manual_targets {
            if self.manual[&id].0.live(id)
                && let Ok(info) = platform::window_info(id)
            {
                let who = self.manual[&id].0;
                games.sessions.insert(
                    id,
                    Game {
                        process: info.process,
                        process_id: who.pid,
                        process_birth: who.birth,
                        monitor: info.monitor,
                        presenting: false,
                        source: GameSource::Manual,
                        windows_attribution: None,
                    },
                );
            }
        }
        if let Some(info) = front
            && !overlay
            && games.foreground.is_none()
            && (platform::is_manageable(info.id) || native.is_some_and(|(id, _)| id == info.id))
            && only.is_none_or(|name| name.eq_ignore_ascii_case(&info.process))
            && !info.process.eq_ignore_ascii_case("moon-settings")
            && let Some(who) = Identity::current(info.id, info.process_id)
        {
            self.last_app = Some((info.id, who));
            let reason = candidate_reason(
                &games,
                who,
                self.power_edge.is_some_and(|(id, owner, at)| {
                    id == info.id && owner == who && at.elapsed() < OBSERVATION_GRACE
                }),
            );
            let rule = self.rule(&world.config, &info);
            let source = GameSource::detect(
                rule,
                world.config.gaming.automatic,
                matches!(self.power, PowerSignal::Active) && reason.is_some(),
                native.is_some_and(|(id, _)| id == info.id),
                world.windows.get(&info.id).is_some_and(|w| w.fullscreen),
            );
            if let Some(mut source) = source {
                if self.manual.get(&info.id).is_some_and(|(_, on)| *on) {
                    source = GameSource::Manual;
                }
                self.decision = match source {
                    GameSource::Manual => "manual-override",
                    GameSource::Rule => "matching-game-rule",
                    GameSource::Windows => "windows-game-mode",
                };
                games.foreground = Some(info.id);
                games.sessions.insert(
                    info.id,
                    Game {
                        process: info.process,
                        process_id: who.pid,
                        process_birth: who.birth,
                        monitor: info.monitor,
                        presenting: true,
                        source,
                        windows_attribution: reason.filter(|_| source == GameSource::Windows),
                    },
                );
            } else {
                self.decision = if rule == Some(GameRule::Never) {
                    "excluded-by-rule-or-override"
                } else if matches!(self.power, PowerSignal::Active)
                    && reason.is_none()
                    && native.is_some()
                {
                    "ambiguous-device-wide-signal"
                } else {
                    "ordinary-desktop"
                };
                self.desktop = Some((info.id, who.pid));
            }
        }
        if self.desktop.is_some_and(|(id, _)| games.sessions.contains_key(&id)) {
            self.desktop = None;
        }
        if let Some(id) = games.foreground {
            self.last_game = Some(id);
        }
        games
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_device_signal_does_not_attach_another_fullscreen_process() {
        let game = Identity { pid: 42, birth: 100 };
        let mut sessions = Games::default();
        assert!(candidate_reason(&sessions, game, false).is_some());
        sessions.sessions.insert(
            WindowId(1),
            Game {
                process: "fixture".into(),
                process_id: game.pid,
                process_birth: game.birth,
                monitor: MonitorId(1),
                presenting: false,
                source: GameSource::Windows,
                windows_attribution: None,
            },
        );
        assert!(candidate_reason(&sessions, game, false).is_some());
        let replacement = Identity { birth: 101, ..game };
        assert_eq!(candidate_reason(&sessions, replacement, false), None);
        assert!(candidate_reason(&sessions, replacement, true).is_some());
        sessions.sessions.get_mut(&WindowId(1)).unwrap().source = GameSource::Rule;
        assert_eq!(candidate_reason(&sessions, game, false), None);
    }

    #[test]
    fn transient_metadata_retries_have_an_absolute_expiry() {
        let start = Instant::now();
        let mut failure = ObservationFailure { first: start, last: start };
        assert!(failure.waiting(start + RETRY_INTERVAL / 2));
        assert!(!failure.waiting(start + RETRY_INTERVAL));
        failure.last = start + OBSERVATION_GRACE - Duration::from_millis(1);
        assert!(failure.retain(failure.last));
        assert!(!failure.waiting(start + OBSERVATION_GRACE));
        assert!(!failure.retain(start + OBSERVATION_GRACE));
    }
}

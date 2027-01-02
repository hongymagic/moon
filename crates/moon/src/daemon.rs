mod drag;
mod update;

use crate::{
    Options, config_path,
    frame_limits::{self, Refusal, Response as FrameResponse},
    handoff::{Applied, Handoff, Target, frames_match},
    journal::{self, Journal, OriginalWindow, UpdateHandoff, WorkspaceHistory},
    load_config,
    workspace_shortcuts::{self, Shortcut, WorkspaceShortcuts},
};
use anyhow::{Context, Result, bail};
use moon_core::{
    config::KeyChord,
    desktop::HistoryStep,
    geometry::Rect,
    ids::WindowId,
    world::{self, Control, Event, Placement, Plan, WindowInfo, World},
};
use moon_win::{
    carousel::{Carousel, PageWindow, Transition as CarouselTransition, WindowRef},
    hooks::{self, HookBinding, Hooks, PlatformEvent, SystemEvent},
    ipc::{self, PipeRequest, PipeServer},
    platform,
    providers::Providers,
    runtime,
    surfaces::Surfaces,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::Write,
    path::PathBuf,
    process::{self, Stdio},
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommandSource {
    Keyboard { chord: KeyChord, repeated: bool },
    User,
    Hook,
}

enum Intake {
    Platform(PlatformEvent),
    Request(PipeRequest),
    Providers(BTreeMap<String, String>),
}

struct Daemon {
    options: Options,
    world: World,
    prompt_origin: Option<moon_core::ids::MonitorId>,
    owned_dialogs: BTreeSet<WindowId>,
    named_scratchpads: BTreeMap<WindowId, platform::ScratchpadIdentity>,
    gaming: crate::gaming::Tracker,
    input_changed: Instant,
    journal: Journal,
    journal_writer: Option<journal::JournalWriter>,
    path: PathBuf,
    applied: BTreeMap<WindowId, Placement>,
    // A posted resize can leave the old tiled frame readable until the app's
    // thread runs. Never let that observation overwrite the new floating size.
    dialog_resizes: BTreeMap<WindowId, (Rect, Instant)>,
    handoff: Handoff,
    handoff_focus: Option<WindowId>,
    handoff_foreground: Option<WindowId>,
    handoff_error: Option<String>,
    handoff_retry: bool,
    hooks: Hooks,
    surfaces: Option<Surfaces>,
    carousel: Carousel,
    drag: drag::Drag,
    launches: crate::workspace_launch::Queue,
    values: BTreeMap<String, String>,
    error: Option<String>,
    last_focus_refusal: Option<String>,
    diagnostics: crate::diagnostics::History,
    subscribers: Vec<(Value, SyncSender<Value>)>,
    started: Instant,
    config_modified: Option<SystemTime>,
    quit: bool,
    restart: bool,
    provider_config: Sender<moon_core::config::Config>,
    refusals: BTreeMap<WindowId, Refusal>,
    minimum_checks: BTreeMap<WindowId, Instant>,
    placement_started: BTreeMap<WindowId, Instant>,
    pending_input: VecDeque<Instant>,
    workspace_shortcuts: WorkspaceShortcuts,
    key_latencies: VecDeque<u64>,
    dispatch_latencies: VecDeque<u64>,
    ready_us: u128,
    session_suspended: bool,
    desktop_generation: u64,
    desktop_opened: Instant,
    undo: moon_core::desktop::LayoutUndo,
    undo_births: BTreeMap<WindowId, u64>,
}

/// Covers errors and unwinds before the main loop's recovery path exists.
/// Declared after Instance so restoration remains serialized with other starts.
struct StartupRecovery {
    path: PathBuf,
    armed: bool,
}
impl Drop for StartupRecovery {
    fn drop(&mut self) {
        if !self.armed || !self.path.exists() {
            return;
        }
        let record = Journal::read(&self.path);
        if record.as_ref().is_ok_and(update::guarded_elsewhere) {
            return;
        }
        let ours = record.is_ok_and(|record| record.owner == process::id());
        if let Err(error) = journal::restore(&self.path, ours) {
            eprintln!("moon: startup recovery retained for retry: {error:#}");
        }
    }
}

fn bindings(world: &World) -> Vec<HookBinding> {
    moon_core::help::configured_bindings(world)
        .into_iter()
        .map(|binding| HookBinding { chord: binding.chord, commands: binding.commands })
        .collect()
}

fn handoff_may_focus(
    foreground: Option<WindowId>,
    original: Option<WindowId>,
    focus: WindowId,
    is_desktop_or_arriving: impl FnOnce(WindowId) -> bool,
) -> bool {
    foreground.is_some_and(|id| Some(id) == original || id == focus || is_desktop_or_arriving(id))
}

fn foreground_is_prompt() -> bool {
    platform::foreground().is_some_and(|id| platform::native_prompt(id).is_some())
}

fn is_lifecycle_command(command: &moon_core::command::Command) -> bool {
    use moon_core::command::Command;
    matches!(command, Command::Exit | Command::Restore | Command::Restart)
}

fn accepts_desktop_request(
    config: &moon_core::config::Config,
    action: &moon_core::protocol::RequestAction,
    active: bool,
    received: Instant,
    opened: Instant,
) -> bool {
    use moon_core::protocol::RequestAction;
    if active && received >= opened {
        return true;
    }
    match action {
        RequestAction::Query { .. }
        | RequestAction::Subscribe {}
        | RequestAction::Lifecycle { .. } => true,
        RequestAction::Command { commands, .. } => commands.iter().all(|text| {
            config.commands(text).is_ok_and(|expanded| expanded.iter().all(is_lifecycle_command))
        }),
        _ => false,
    }
}

fn check_close_foreground(id: WindowId, foreground: Option<WindowId>) -> Result<()> {
    if foreground != Some(id) {
        bail!("The foreground window changed before it could be closed");
    }
    Ok(())
}

fn forward<T: Send + 'static>(
    rx: Receiver<T>,
    tx: Sender<Intake>,
    main: u32,
    wrap: fn(T) -> Intake,
) {
    thread::spawn(move || {
        while let Ok(value) = rx.recv() {
            if tx.send(wrap(value)).is_err() {
                break;
            }
            runtime::wake(main);
        }
    });
}

fn add_options(command: &mut process::Command, options: &Options) {
    if let Some(config) = &options.config {
        command.arg("--config").arg(config);
    }
    if let Some(only) = &options.only {
        command.args(["--only", only]);
    }
    if let Some(enabled) = options.hook {
        command.arg(if enabled { "--hook" } else { "--no-hook" });
    }
    if options.no_surfaces {
        command.arg("--no-surfaces");
    }
    if options.surfaces {
        command.arg("--surfaces");
    }
}

fn surfaces_enabled(options: &Options) -> bool {
    !options.no_surfaces && (options.only.is_none() || options.surfaces)
}

fn effective_config(options: &Options) -> Result<moon_core::config::Config> {
    let mut config = load_config(options)?;
    if !surfaces_enabled(options) {
        config.bar.enabled = false;
        config.borders.enabled = false;
    }
    Ok(config)
}

pub fn background(options: Options) -> Result<()> {
    load_config(&options)?;
    let query = json!({"version":1,"id":1,"method":"query","query":"stats"});
    if ipc::request(&query).is_ok() {
        bail!("moon is already running in this logon session");
    }
    fs::create_dir_all(journal::data_dir())?;
    let path = journal::data_dir().join("moon.log");
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 8 * 1024 * 1024) {
        let previous = path.with_extension("previous.log");
        if previous.exists() {
            fs::remove_file(&previous)?;
        }
        fs::rename(&path, previous)?;
    }
    let mut output = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .context("open background Moon log")?;
    let launch = (|| {
        let mut command = runtime::internal_command().context("prepare background Moon command")?;
        command.arg("start");
        add_options(&mut command, &options);
        if options.resume {
            command.arg("--resume");
        }
        if let Some(parent) = options.wait_parent {
            command.arg("--wait-parent").arg(parent.to_string());
        }
        if options.takeover {
            command.arg("--takeover");
        }
        let stdout = output.try_clone().context("duplicate Moon log for background stdout")?;
        let stderr = output.try_clone().context("duplicate Moon log for background stderr")?;
        command.stdin(Stdio::null()).stdout(stdout).stderr(stderr);
        runtime::spawn_internal(&mut command, runtime::InternalStdio::Log)
            .context("spawn background Moon process")
    })();
    let mut child = record_background_launch(&mut output, launch)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait()? {
            bail!("background startup failed ({status}); see {}", path.display());
        }
        if let Ok(reply) = ipc::request_to(&query, Some(child.id()), None)
            && reply["result"]["process_id"].as_u64() == Some(u64::from(child.id()))
        {
            println!("{}", json!({"process_id":child.id(),"ready":true,"log":path}));
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!(
                "background process {} has not reported ready; inspect {}",
                child.id(),
                path.display()
            );
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn record_background_launch<T>(output: &mut impl Write, result: Result<T>) -> Result<T> {
    if let Err(error) = &result {
        // This runs in the short-lived launcher, before the child's redirected
        // stderr exists. Logging must never replace the original Windows error.
        let _ = writeln!(output, "moon: background launch failed: {error:#}");
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Ordinary,
    Update { parent: u32, birth: u64 },
    Recovery,
}

pub fn run(mut options: Options) -> Result<()> {
    let _com = platform::Apartment::new()?;
    let _ = platform::enable_dpi_awareness(); // Manifest may already establish PMv2.
    let mut start = match (options.wait_parent, options.update_ready) {
        (Some(pid), Some(ready)) => {
            Start::Update { parent: pid, birth: update::preflight(&options, pid, ready)? }
        }
        (Some(pid), None) => {
            if let Ok(parent) = runtime::Process::open(pid) {
                parent.wait();
            }
            Start::Ordinary
        }
        _ => Start::Ordinary,
    };
    let mut instance = update::acquire(start)?;
    let mut watchdog = None;
    // Each scope owns its hooks, surfaces, IPC listeners and the instance
    // lock. Drop all of them before waiting for the successor to take over.
    while let Some(standby) = run_session(options.clone(), start, instance, watchdog)? {
        let Some((reacquired, original)) = standby.supervise()? else {
            return Ok(());
        };
        instance = reacquired;
        watchdog = Some(original);
        start = Start::Recovery;
        options.resume = true;
        options.takeover = false;
    }
    Ok(())
}

fn run_session(
    options: Options,
    start: Start,
    _instance: runtime::Instance,
    retained: Option<runtime::InternalChild>,
) -> Result<Option<update::Standby>> {
    let started = Instant::now();
    let path = journal::default_path();
    let mut adoption = update::Adoption::begin(start, &path)?;
    let mut startup_recovery = StartupRecovery { path: path.clone(), armed: true };
    let competitors = competing_managers()?;
    if options.only.is_none() && !competitors.is_empty() {
        if options.takeover {
            takeover(&competitors)?;
        } else {
            bail!(
                "another window manager is running: {}; exit it or use --takeover",
                competitors.join(", ")
            );
        }
    }
    let config = if start == Start::Recovery {
        Journal::read(&path)?.restart_world()?.config
    } else {
        effective_config(&options)?
    };
    let birth = runtime::process_birth(process::id())?;
    let mut record = Journal::new(birth);
    let mut world =
        World::new(config.clone(), platform::monitors()?).map_err(anyhow::Error::msg)?;
    if path.exists() {
        if options.resume {
            record = Journal::read(&path)?;
            let mut saved = record.restart_world()?;
            let mut stale = Vec::new();
            for &id in saved.windows.keys() {
                let Some(original) = record.windows.get(&id) else {
                    stale.push(id);
                    continue;
                };
                if platform::process_id(id) != original.process_id
                    || !runtime::process_matches(original.process_id, original.process_birth)
                        .with_context(|| format!("verify recovery identity for window {id}"))?
                {
                    stale.push(id);
                } else if !platform::can_manage_process(original.process_id) {
                    // Preserve the complete handoff for an appropriately signed
                    // successor instead of partially restoring it with this token.
                    startup_recovery.armed = false;
                    bail!(
                        "cannot resume window {id} with this process token; use the signed UIAccess installation"
                    );
                } else if let Some(role) = platform::native_prompt(id) {
                    let tile = (role == platform::NativePrompt::OwnedDialog)
                        .then(|| original.saved_tile(&saved))
                        .flatten();
                    original.release_managed_prompt(tile.as_ref(), false)?;
                    stale.push(id);
                }
            }
            for id in stale {
                saved = world::reduce(&saved, Event::WindowRemoved(id))
                    .map_err(anyhow::Error::msg)?
                    .world;
                record.windows.remove(&id);
            }
            // Rebuilding an unchanged configuration can reapply a configured
            // monitor preference over a live workspace the user moved by hand.
            let monitors = platform::monitors()?;
            if start == Start::Ordinary || saved.monitors != monitors {
                saved = world::reduce(&saved, Event::MonitorsChanged(monitors))
                    .map_err(anyhow::Error::msg)?
                    .world;
            }
            world = if start != Start::Ordinary && saved.config == config {
                saved
            } else {
                world::reduce(&saved, Event::ConfigChanged(Box::new(config)))
                    .map_err(anyhow::Error::msg)?
                    .world
            };
            if !adoption.pending {
                record.adopting_update = None;
            }
            record.owner = process::id();
            record.owner_birth = birth;
            record.successor = None;
        } else {
            journal::restore(&path, false)?;
        }
    }
    let history =
        WorkspaceHistory::open(config_path(&options).with_extension("app-workspaces-v1.json"));
    world.app_workspaces = history.saved.clone();
    world.saved_layouts = history.layouts.clone();
    world.saved_placements =
        journal::placements::read(&config_path(&options).with_extension("placements-v1.json"))
            .unwrap_or_else(|error| {
                eprintln!("moon: read app placements: {error:#}");
                Default::default()
            })
            .into();
    let mut gaming = crate::gaming::Tracker::default();
    gaming.resume(&world.games, record.game_overrides.clone());
    let foreground = platform::foreground();
    let native = platform::fullscreen_at(foreground).unwrap_or(None);
    world.fullscreen_presenters =
        platform::fullscreen_presenters(&world.monitors, foreground, native);
    world.native_fullscreen =
        native.filter(|(id, m)| world.fullscreen_presenters.get(m) == Some(id));
    world.games = gaming.observe(&world, foreground, native, options.only.as_deref(), false);
    record.world = serde_json::to_value(&world)?;
    record.app_workspaces = world.app_workspaces.clone();
    record.saved_layouts = world.saved_layouts.clone();
    // A successor may publish ownership only once its replacement watcher exists.
    let mut watchdog = if let Some(child) = retained {
        child
    } else {
        let mut watchdog_command = runtime::internal_command()?;
        watchdog_command
            .args(["watchdog", &process::id().to_string(), &birth.to_string()])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        runtime::spawn_internal(&mut watchdog_command, runtime::InternalStdio::Null)
            .context("start recovery watchdog")?
    };
    record.save(&path)?;
    let journal_writer = journal::JournalWriter::start(path.clone(), Some(history))?;
    let main = runtime::message_thread();
    if start != Start::Recovery {
        runtime::install_shutdown_handler(main)?;
    }
    let (tx, rx) = mpsc::channel();
    let (hook_tx, hook_rx) = mpsc::channel();
    let hook = Hooks::with_input(
        bindings(&world),
        hook_tx,
        options.hook_enabled(),
        Some(hooks::GameInput { playing: true, ..Default::default() }),
    )?;
    hook.set_pointer_tracking(world.config.focus_follows_cursor && options.only.is_none())?;
    forward(hook_rx, tx.clone(), main, Intake::Platform);
    let (pipe_tx, pipe_rx) = mpsc::channel();
    let _pipe = PipeServer::start(pipe_tx)?;
    forward(pipe_rx, tx.clone(), main, Intake::Request);
    let surfaces = if !surfaces_enabled(&options) { None } else { Some(Surfaces::new()?) };
    let provider_tx = tx.clone();
    let (provider_config, provider_rx) = mpsc::channel();
    if surfaces.is_some() {
        provider_config.send(world.config.clone())?;
        thread::spawn(move || {
            let mut providers = Providers::new();
            loop {
                if let Some(config) = provider_rx.try_iter().last() {
                    providers.set_config(&config);
                }
                if provider_tx.send(Intake::Providers(providers.sample())).is_err() {
                    break;
                }
                runtime::wake(main);
                thread::sleep(Duration::from_secs(1));
            }
        });
    }
    let config_modified = modified(&config_path(&options));
    let desktop_generation = hook.desktop().generation();
    let mut daemon = Daemon {
        options,
        world,
        prompt_origin: foreground
            .filter(|&id| platform::native_prompt(id).is_none())
            .and_then(platform::window_monitor),
        named_scratchpads: BTreeMap::new(),
        owned_dialogs: record
            .windows
            .values()
            .filter(|w| w.dialog_owner.is_some())
            .map(|w| w.id)
            .collect(),
        gaming,
        input_changed: started,
        journal: record,
        journal_writer: Some(journal_writer),
        path,
        applied: BTreeMap::new(),
        dialog_resizes: BTreeMap::new(),
        handoff: Handoff::start(main, hook.desktop().clone())?,
        handoff_focus: None,
        handoff_foreground: None,
        handoff_error: None,
        handoff_retry: false,
        hooks: hook,
        surfaces,
        carousel: Carousel::new()?,
        drag: drag::Drag::new(),
        launches: Default::default(),
        values: BTreeMap::new(),
        error: None,
        last_focus_refusal: None,
        diagnostics: Default::default(),
        subscribers: Vec::new(),
        started,
        config_modified,
        quit: false,
        restart: false,
        provider_config,
        refusals: BTreeMap::new(),
        minimum_checks: BTreeMap::new(),
        placement_started: BTreeMap::new(),
        pending_input: VecDeque::new(),
        workspace_shortcuts: WorkspaceShortcuts::default(),
        key_latencies: VecDeque::new(),
        dispatch_latencies: VecDeque::new(),
        ready_us: 0,
        session_suspended: !desktop_generation.is_multiple_of(2),
        desktop_generation,
        desktop_opened: started,
        undo: moon_core::desktop::LayoutUndo::default(),
        undo_births: BTreeMap::new(),
    };
    let mut updates = update::Monitor::new(start);
    let mut transferred = false;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        daemon.sync_native_fullscreen()?;
        daemon.adopt_existing(Some(start))?;
        daemon.refresh_surfaces()?;
        if start == Start::Ordinary && daemon.desktop_active() {
            daemon.run_commands(daemon.world.config.hooks.startup.clone(), CommandSource::Hook)?;
        }
        daemon.ready_us = started.elapsed().as_micros();
        if start != Start::Ordinary && watchdog.try_wait()?.is_some() {
            bail!("The replacement recovery watchdog exited during startup");
        }
        adoption.complete(&mut daemon)?;
        println!(
            "moon ready: {} windows, {} monitors; emergency Ctrl+Alt+Shift+F12",
            daemon.world.windows.len(),
            daemon.world.monitors.len()
        );
        let mut maintenance = Instant::now();
        let mut check_update = false;
        let mut pending = None;
        let frame_timer = runtime::FrameTimer::new();
        while !daemon.quit {
            // The native pump may have drained wake messages for more than one
            // batch. Keep dispatching if a close or other input is still queued.
            let wait_ms = if pending.is_some() {
                0
            } else {
                daemon.workspace_shortcuts.wait_ms(Instant::now()).unwrap_or(1000).min(1000)
            };
            let deadline = daemon
                .carousel
                .next_frame_deadline()
                .into_iter()
                .chain(daemon.surfaces.as_ref().and_then(Surfaces::shortcut_deadline))
                .min();
            if !frame_timer.pump(wait_ms, deadline) || runtime::shutdown_requested() {
                break;
            }
            let mut changed = Vec::new();
            let mut workspace_received = false;
            for input in pending.take().into_iter().chain(rx.try_iter()).take(4096) {
                match input {
                    Intake::Platform(PlatformEvent::Window { kind, id }) => {
                        if daemon.desktop_active() {
                            changed.push((id, kind));
                        }
                    }
                    Intake::Platform(PlatformEvent::Commands {
                        chord,
                        repeated,
                        commands,
                        received,
                        foreground,
                        desktop_generation,
                    }) => {
                        if daemon.hooks.desktop().current() != Some(desktop_generation)
                            || (repeated
                                && !workspace_shortcuts::repeats(&daemon.world.config, &commands))
                        {
                            continue;
                        }
                        let shortcut = Shortcut {
                            chord,
                            repeated,
                            commands,
                            received,
                            foreground,
                            desktop_generation,
                        };
                        if workspace_shortcuts::is_absolute_workspace(
                            &daemon.world.config,
                            &shortcut.commands,
                        ) {
                            if daemon.desktop_active() && !daemon.world.paused {
                                daemon.workspace_shortcuts.submit(shortcut);
                                if !workspace_received {
                                    // Start promptly; later targets in this drain
                                    // replace one another before the next deadline.
                                    daemon.flush_workspace_shortcut(&mut changed, false);
                                }
                                workspace_received = true;
                            }
                        } else {
                            daemon.flush_workspace_shortcut(&mut changed, true);
                            daemon.flush_windows(&mut changed);
                            daemon.dispatch_shortcut(shortcut);
                        }
                    }
                    Intake::Platform(PlatformEvent::EmergencyRestore) => {
                        if !daemon.desktop_active() {
                            continue;
                        }
                        daemon.workspace_shortcuts.clear();
                        daemon.quit = true;
                        break;
                    }
                    Intake::Platform(PlatformEvent::HookError(error)) => {
                        daemon.error = Some(error);
                    }
                    Intake::Platform(PlatformEvent::DesktopBoundary { event, generation }) => {
                        changed.clear();
                        if let Err(error) = daemon.desktop_boundary(event, generation) {
                            daemon.report(error);
                        }
                    }
                    Intake::Platform(PlatformEvent::System(event)) => {
                        if let Err(error) = daemon.system_event(event) {
                            daemon.report(error);
                        }
                    }
                    Intake::Platform(PlatformEvent::PointerMoved { desktop_generation }) => {
                        if daemon.hooks.desktop().current() != Some(desktop_generation) {
                            continue;
                        }
                        if daemon.world.config.focus_follows_cursor {
                            daemon.flush_workspace_shortcut(&mut changed, true);
                        }
                        let point = daemon.hooks.take_pointer();
                        if daemon.desktop_active()
                            && daemon.drag.source().is_none()
                            && daemon.world.games.foreground.is_none()
                            && daemon.world.config.focus_follows_cursor
                            && let Some(id) = platform::window_at_point(point)
                            && !daemon.world.game_protected(id)
                            && daemon.world.windows.contains_key(&id)
                            && daemon.world.focused != Some(id)
                            && !foreground_is_prompt()
                            && let Err(error) =
                                daemon.commit(Event::WindowFocused(id), "pointer-focus")
                        {
                            daemon.report(error);
                        }
                    }
                    Intake::Request(request) => {
                        daemon.flush_workspace_shortcut(&mut changed, true);
                        daemon.flush_windows(&mut changed);
                        daemon.request(request);
                    }
                    Intake::Providers(values) => {
                        daemon.values = values;
                    }
                }
            }
            if daemon.quit {
                break;
            }
            daemon.flush_windows(&mut changed);
            // A full input batch skips sleeping, never a due workspace dispatch.
            // Otherwise a sustained producer could postpone its final target.
            daemon.flush_workspace_shortcut(&mut changed, false);
            daemon.expire_launches();
            daemon.advance_handoff();
            let handoff_pending = daemon.handoff_pending();
            if !daemon.desktop_active() {
                daemon.carousel.suspend();
            } else if let Err(error) = daemon.carousel.tick_handoff(handoff_pending) {
                daemon.carousel.cancel();
                daemon.report(error.into());
            }
            daemon.measure_placement();
            let clicks = daemon.surfaces.as_ref().map(Surfaces::drain_commands).unwrap_or_default();
            if !clicks.is_empty() && daemon.desktop_active() {
                daemon.flush_workspace_shortcut(&mut changed, true);
                if let Err(error) = daemon.commands(clicks) {
                    daemon.report(error);
                }
            }
            if maintenance.elapsed() >= Duration::from_secs(1) {
                daemon.flush_workspace_shortcut(&mut changed, true);
                daemon.maintain()?;
                maintenance = Instant::now();
                check_update = true;
            }
            daemon.refresh_surfaces()?;
            pending = rx.try_recv().ok();
            // Maintenance itself can enqueue more events. Drain those before
            // committing, even when a provider wakes us on every timer tick.
            if check_update && pending.is_none() && !daemon.quit {
                check_update = false;
                if updates.poll(&mut daemon, &mut watchdog) {
                    transferred = true;
                    break;
                }
            }
        }
        Ok(())
    }));
    daemon.launches = Default::default();
    daemon.drag.cancel();
    daemon.carousel.cancel();
    daemon.handoff_retry = false;
    if let Err(error) = daemon.handoff.shutdown() {
        // Only the watchdog can safely restore after a stalled COM caller is gone.
        // Keep the journal and watcher alive until this process exits.
        startup_recovery.armed = false;
        return Err(error);
    }
    if transferred {
        startup_recovery.armed = false;
        return Ok(Some(updates.standby(watchdog)));
    }
    drop(updates);
    if adoption.pending {
        // The previous manager can resume its journal without restoring
        // windows. StartupRecovery remains armed if that manager is gone.
        return outcome
            .unwrap_or_else(|_| {
                Err(anyhow::anyhow!("the new Moon process panicked during adoption"))
            })
            .map(|_| None);
    }
    if daemon.restart && matches!(&outcome, Ok(Ok(()))) {
        match daemon.spawn_restart(None) {
            Ok(mut child) => match daemon.commit_successor(child.id(), None) {
                Ok(()) => {
                    startup_recovery.armed = false;
                    return Ok(None);
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    daemon.report(error.context("restart handoff was not saved"));
                }
            },
            Err(error) => daemon.report(error),
        }
    }
    let _ = daemon.run_commands(daemon.world.config.hooks.shutdown.clone(), CommandSource::Hook);
    // Remove AppBars and native border modifications before restoring positions.
    daemon.surfaces.take();
    // No queued checkpoint may recreate the journal after restoration removes it.
    if let Some(writer) = daemon.journal_writer.take()
        && let Err(error) = writer.flush()
    {
        daemon.report(error.context("flush final Moon state"));
    }
    let recovery = journal::restore(&daemon.path, true);
    if recovery.is_ok() {
        let _ = watchdog.kill();
        let _ = watchdog.wait();
    }
    recovery?;
    startup_recovery.armed = false;
    match outcome {
        Ok(result) => result.map(|_| None),
        Err(_) => bail!("window manager panicked; original windows restored"),
    }
}

impl Daemon {
    fn spawn_restart(
        &self,
        update: Option<(&runtime::UpdateReady, &str)>,
    ) -> Result<runtime::InternalChild> {
        let mut restart = runtime::internal_command()?;
        restart.args(["start", "--resume", "--wait-parent", &process::id().to_string()]);
        if let Some((ready, version)) = update {
            restart.args(["--update-ready", version, &ready.id().to_string()]);
        }
        add_options(&mut restart, &self.options);
        restart.stdin(Stdio::null()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
        Ok(runtime::spawn_internal(&mut restart, runtime::InternalStdio::Log)?)
    }

    fn checkpoint(&self) -> Result<()> {
        let writer = self.journal_writer.as_ref().expect("writer exists until shutdown");
        writer.submit(self.journal.clone())?;
        writer.flush()
    }

    fn commit_successor(&mut self, pid: u32, handoff: Option<UpdateHandoff>) -> Result<()> {
        self.journal.successor = Some(pid);
        self.journal.adopting_update = handoff;
        if let Err(error) = self.checkpoint() {
            self.journal.successor = None;
            self.journal.adopting_update = None;
            return Err(error);
        }
        self.journal_writer.take();
        Ok(())
    }

    fn desktop_active(&self) -> bool {
        !self.session_suspended && self.hooks.desktop().current().is_some()
    }
    fn dispatch_shortcut(&mut self, shortcut: Shortcut) {
        if !self.desktop_active()
            || self.hooks.desktop().current() != Some(shortcut.desktop_generation)
        {
            return;
        }
        let foreground = platform::foreground();
        if foreground.is_some_and(|id| self.hooks.credential_prompt_foreground() == Some(id))
            || foreground != shortcut.foreground
                && foreground.is_some_and(|id| {
                    platform::foreground_keys(id) != platform::ForegroundKeys::Bindings
                })
        {
            return;
        }
        if !self.world.games.sessions.is_empty() || shortcut.received < self.input_changed {
            if foreground != shortcut.foreground {
                return;
            }
            if self.gaming.observed_foreground != foreground
                && let Err(error) = self.sync_native_fullscreen()
            {
                self.report(error);
                return;
            }
            if self.world.games.foreground.is_some() {
                return;
            }
        }
        if self.pending_input.len() == 256 {
            self.pending_input.pop_front();
        }
        self.pending_input.push_back(shortcut.received);
        self.dispatch_latencies
            .push_back(shortcut.received.elapsed().as_micros().min(u128::from(u64::MAX)) as u64);
        if self.dispatch_latencies.len() > 256 {
            self.dispatch_latencies.pop_front();
        }
        let feedback = self.surfaces.as_ref().and_then(|_| {
            moon_core::help::ShortcutFeedback::prepare(
                &self.world,
                shortcut.chord,
                &shortcut.commands,
            )
        });
        match self.run_commands(
            shortcut.commands.to_vec(),
            CommandSource::Keyboard { chord: shortcut.chord, repeated: shortcut.repeated },
        ) {
            Err(error) => self.report(error),
            Ok(())
                if !self.quit
                    && self.hooks.desktop().current() == Some(shortcut.desktop_generation) =>
            {
                if let (Some(feedback), Some(surfaces)) = (feedback, &mut self.surfaces) {
                    let status = moon_core::help::ShortcutStatus {
                        guide_open: surfaces.shortcut_guide_open(),
                        has_error: self.error.is_some(),
                    };
                    surfaces.flash_shortcut(
                        self.world.active_monitor,
                        feedback.chord,
                        feedback.caption(&self.world, status),
                    );
                }
            }
            Ok(()) => {}
        }
    }
    fn flush_workspace_shortcut(&mut self, changed: &mut Vec<(WindowId, u32)>, boundary: bool) {
        if !self.desktop_active() || self.world.paused || self.quit {
            self.workspace_shortcuts.clear();
            return;
        }
        let pending = if boundary {
            self.workspace_shortcuts.flush()
        } else {
            self.workspace_shortcuts.take_due(Instant::now())
        };
        if let Some(shortcut) = pending {
            self.flush_windows(changed);
            self.dispatch_shortcut(shortcut);
        }
    }
    fn exclusion(
        &self,
        world: &World,
        info: &WindowInfo,
        foreground: Option<WindowId>,
    ) -> Option<&'static str> {
        let id = info.id;
        if !self.in_scope(&info.process) {
            Some("outside-scope")
        } else if self.gaming.excluded(world, info) {
            Some("game")
        } else if foreground != Some(id)
            && platform::fullscreen_monitor(id).ok().flatten().is_some()
        {
            Some("background-fullscreen")
        } else if platform::cloaked(id).unwrap_or(0) != 0 {
            Some("cloaked")
        } else if !platform::can_manage_process(info.process_id) {
            Some("insufficient-access")
        } else if self
            .journal
            .windows
            .get(&id)
            .is_some_and(|original| original.process_id == info.process_id)
        {
            Some("already-released")
        } else {
            None
        }
    }

    fn window_admission(
        &self,
        world: &World,
        info: WindowInfo,
        foreground: Option<WindowId>,
    ) -> Result<Option<world::Transition>> {
        let id = info.id;
        if self.exclusion(world, &info, foreground).is_some() {
            return Ok(None);
        }
        let event = if platform::application_dialog(id) {
            // A custom dialog can have no native owner. Only use an invoking
            // window's monitor if Windows focus ties it to the same process.
            // Otherwise the app's own opening position identifies the display.
            let invoker = if foreground == Some(id) { self.world.focused } else { foreground };
            let monitor = invoker
                .and_then(|id| world.windows.get(&id))
                .filter(|w| {
                    w.info.process_id == info.process_id
                        && !w.app_dialog
                        && !w.suspended
                        && world.window_visible(w)
                })
                .map_or(info.monitor, |w| world.displayed_monitor(w));
            Event::DialogAdded { info, monitor, activate: foreground == Some(id) }
        } else {
            Event::WindowAdded(info)
        };
        let activated_dialog = matches!(event, Event::DialogAdded { activate: true, .. });
        let mut transition = world::reduce(world, event).map_err(anyhow::Error::msg)?;
        if activated_dialog && transition.plan.focus == Some(id) {
            // Windows already activated the dialog. Replaying that activation
            // after saving the journal could steal focus back after dismissal.
            transition.plan.focus = None;
        }
        // An ignored document can still close its launch slot. Commit that
        // reflow without admitting, journaling or touching the ignored HWND.
        Ok((transition.world.windows.contains_key(&id)
            || world.pending_launches() != transition.world.pending_launches())
        .then_some(transition))
    }

    fn newly_recognized_dialog(&self, world: &World, id: WindowId) -> Option<Event> {
        let window = world.windows.get(&id)?;
        if window.app_dialog
            || window.scratchpad.is_some_and(|s| !s.shown)
            || window.fullscreen
            || world.game_protected(id)
            || world.is_native_presenter(id)
            || platform::process_id(id) != window.info.process_id
            || !platform::application_dialog(id)
        {
            return None;
        }
        // A dialog may request a new size as its presenter changes. Trust an
        // on-screen frame that differs from Moon's settled tile. Otherwise
        // restore the natural bounds recorded before Moon first tiled it.
        let native_frame = self
            .applied
            .get(&id)
            .filter(|p| p.visible && !p.floating)
            .filter(|_| {
                !window.suspended
                    && world.window_visible(window)
                    && self
                        .placement_started
                        .get(&id)
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
            })
            .and_then(|p| {
                platform::window_rect(id).ok().filter(|r| {
                    !r.is_empty()
                        && !frames_match(*r, p.rect)
                        && world.monitors.iter().any(|m| r.intersects(&m.work_area))
                })
            });
        Some(Event::DialogRecognized(id, native_frame))
    }

    fn adopt_existing(&mut self, start: Option<Start>) -> Result<()> {
        let startup = start.is_some();
        // The foreground can be an unmanaged application. Preserve the
        // journal's logical focus without activating a window on update.
        let keep_foreground = start != Some(Start::Ordinary);
        let started = Instant::now();
        let foreground = platform::foreground();
        let windows = platform::enumerate_window_ids()?;
        for &id in &windows {
            if platform::modal_owner(id).is_some() {
                self.owned_dialogs.insert(id);
                self.retire_managed_prompt(id, platform::NativePrompt::OwnedDialog)?;
            }
        }
        let mut next = self.world.clone();
        let mut effects = Plan::default();
        let mut changed = false;
        let kind = if startup { "adopt" } else { "discover" };
        // Count the full batch before the first admission, including a second
        // candidate later in z-order. Do no extra OS work without preferences.
        let eligible = next.batch_placements(windows.iter().filter_map(|&id| {
            if next.windows.contains_key(&id)
                || !platform::is_manageable(id)
                || platform::application_dialog(id)
            {
                return None;
            }
            let info = platform::window_info(id).ok()?;
            (self.exclusion(&next, &info, foreground).is_none()
                && next.ignoring_rule(&info).is_none())
            .then_some(info.process)
        }));
        for id in windows {
            if next.windows.contains_key(&id) {
                // A resumed journal can contain a popup tiled by an older
                // version. Some applications also finish setting its styles
                // after the last show notification.
                if let Some(event) = self.newly_recognized_dialog(&next, id) {
                    next = world::reduce(&next, event).map_err(anyhow::Error::msg)?.world;
                    changed = true;
                }
                continue;
            }
            if !platform::is_manageable(id) {
                continue;
            }
            let Ok(info) = platform::window_info(id) else { continue };
            // Restrict recall only for this admission. A collision must never
            // remove a preference from the catalog or the next session.
            let original = std::mem::replace(&mut next.saved_placements, eligible.clone());
            let admission = self.window_admission(&next, info, foreground)?;
            next.saved_placements = original;
            let Some(mut transition) = admission else { continue };
            transition.world.saved_placements.clone_from(&next.saved_placements);
            next = transition.world;
            effects.close.extend(transition.plan.close);
            effects.launch.extend(transition.plan.launch);
            changed = true;
            if let Some(control) = transition.plan.control {
                let mut plan = next.plan();
                plan.close = std::mem::take(&mut effects.close);
                plan.launch = std::mem::take(&mut effects.launch);
                plan.control = Some(control);
                if keep_foreground {
                    plan.focus = None;
                }
                self.commit_transition(world::Transition { world: next, plan }, kind, started)?;
                next = self.world.clone();
                changed = false;
                if self.quit {
                    return Ok(());
                }
            }
        }
        if changed {
            let focus = if startup && self.options.resume { None } else { foreground };
            if let Some(id) = focus
                && next.windows.get(&id).is_some_and(|window| {
                    !window.suspended && (startup || next.window_visible(window))
                })
                && next.focused != Some(id)
            {
                next = world::reduce(&next, Event::WindowFocused(id))
                    .map_err(anyhow::Error::msg)?
                    .world;
            }
            let mut plan = next.plan();
            if keep_foreground {
                plan.focus = None;
            } else if !self.options.resume {
                plan.focus = foreground.filter(|id| next.windows.contains_key(id));
            }
            plan.close = effects.close;
            plan.launch = effects.launch;
            self.commit_transition(world::Transition { world: next, plan }, kind, started)?;
        } else if startup && !self.quit {
            let mut plan = self.world.plan();
            if keep_foreground {
                plan.focus = None;
            } else if !self.options.resume {
                plan.focus = foreground.filter(|id| self.world.windows.contains_key(id));
            }
            self.apply(plan, false, false)?;
        }
        Ok(())
    }
    fn in_scope(&self, process: &str) -> bool {
        self.options.only.as_ref().is_none_or(|only| only.eq_ignore_ascii_case(process))
    }
    fn report(&mut self, error: anyhow::Error) {
        eprintln!("moon: {error:#}");
        self.error = Some(format!("{error:#}"));
    }
    fn refresh_surfaces(&mut self) -> Result<()> {
        if self.desktop_active()
            && let Some(surfaces) = &mut self.surfaces
        {
            surfaces.update(&self.world, &self.values, self.error.as_deref())?;
            if let Err(error) = surfaces
                .update_shortcuts(&self.world, self.hooks.credential_prompt_foreground().is_some())
            {
                // A failed accessory window must not stop tiling or input.
                self.report(error.into());
            }
        }
        Ok(())
    }
    fn commit(&mut self, event: Event, kind: &'static str) -> Result<()> {
        let started = Instant::now();
        let interactive = matches!(event, Event::Command(_) | Event::WindowAction { .. });
        let named_toggle =
            matches!(event, Event::Command(moon_core::command::Command::ScratchpadToggleNamed(_)));
        if named_toggle {
            self.check_interactive_action()?;
        }
        let invalidates_undo = moon_core::desktop::LayoutUndo::invalidates(&event);
        let label = match &event {
            Event::GroupTabs { .. } => Some("Group windows"),
            Event::LaunchWorkspace(_) => Some("Recall workspace layout"),
            Event::Command(command) => command.layout_label(),
            Event::WindowAction { action, .. } => action.layout_label(),
            _ => None,
        };
        let transition = world::reduce(&self.world, event).map_err(anyhow::Error::msg)?;
        // Check both sides of a switch, including a named window reached by
        // ordinary rotation. A destroy notification may still be in the queue.
        if interactive && (named_toggle || !self.named_scratchpads.is_empty()) {
            let before = self.world.shown_scratchpad();
            let after = transition.world.shown_scratchpad();
            let leaving = before.filter(|_| before != after);
            let entering = after.filter(|_| before != after || transition.plan.focus == after);
            for id in [leaving, entering].into_iter().flatten() {
                let name = self.world.windows[&id].scratchpad_name.as_deref();
                if named_toggle || name.is_some() {
                    self.check_scratchpad_target(id).with_context(|| match name {
                        Some(name) => format!("Scratchpad “{name}” is unavailable"),
                        None => "The visible scratchpad window is unavailable".to_string(),
                    })?;
                }
            }
        }
        let revision = transition.world.revision;
        let result = self.commit_edit(transition, kind, started, label, None);
        if invalidates_undo && self.world.revision == revision {
            self.undo.clear();
            self.undo_births.clear();
        }
        result
    }
    fn commit_edit(
        &mut self,
        transition: world::Transition,
        kind: &'static str,
        started: Instant,
        label: Option<&str>,
        resize: Option<(KeyChord, bool)>,
    ) -> Result<()> {
        let before = label.map(|_| self.world.clone());
        let revision = transition.world.revision;
        let result = self.commit_transition(transition, kind, started);
        // A failed native effect can follow a successful durable state commit.
        // Keep the inverse for that committed edit, never for a failed journal write.
        if self.world.revision == revision
            && let (Some(before), Some(label)) = (before, label)
        {
            let births: BTreeMap<_, _> = self
                .world
                .windows
                .keys()
                .filter_map(|id| {
                    self.journal.windows.get(id).map(|original| (*id, original.process_birth))
                })
                .collect();
            if births != self.undo_births {
                self.undo.clear();
            }
            if self.undo.record_edit(&before, &self.world, label, resize) {
                self.undo_births = births;
            } else if self.undo.is_empty() {
                self.undo_births.clear();
            }
        }
        result
    }
    fn commit_transition(
        &mut self,
        mut transition: world::Transition,
        kind: &'static str,
        started: Instant,
    ) -> Result<()> {
        // Activation can be the first (and only) event that admits a window.
        // Sample again after classification, before journaling or hiding it.
        if matches!(kind, "create" | "discover" | "visibility")
            && let Some(id) = platform::foreground()
            && let Some(window) = transition.world.windows.get(&id)
            && platform::process_id(id) == window.info.process_id
            && (!window.suspended || platform::visible_on_screen(id, &transition.world.monitors))
        {
            transition.observe_opening_foreground(&self.world, id);
        }
        let reduce_us = started.elapsed().as_micros();
        if transition.world.games != self.world.games {
            self.input_changed = Instant::now();
            if let Some(surfaces) = &mut self.surfaces {
                surfaces.bindings_changed();
            }
            if transition.world.games.foreground.is_some()
                && transition.world.games.foreground != self.world.games.foreground
            {
                self.workspace_shortcuts.clear();
            }
        }
        let carousel = self.carousel_transitions(&transition.world, &transition.plan, kind);
        let journal_started = Instant::now();
        let previous_mode = self.world.mode.clone();
        let previous_paused = self.world.paused;
        let previous_monitor = self.world.active_monitor;
        let mut record = Journal {
            version: self.journal.version,
            owner: self.journal.owner,
            owner_birth: self.journal.owner_birth,
            successor: self.journal.successor,
            adopting_update: self.journal.adopting_update.clone(),
            windows: self.journal.windows.clone(),
            world: serde_json::to_value(transition.world.recovery_state())?,
            app_workspaces: transition.world.app_workspaces.clone(),
            saved_layouts: transition.world.saved_layouts.clone(),
            game_overrides: self.gaming.manual.clone(),
        };
        let mut originals_changed = false;
        for (&id, window) in &transition.world.windows {
            if window.app_dialog
                && window.floating
                && !window.native_dialog_geometry
                && self.world.windows.get(&id).is_none_or(|old| {
                    !old.app_dialog
                        || old.floating_rect != window.floating_rect
                        || old.workspace != window.workspace
                        || old.fullscreen != window.fullscreen
                })
                && let Ok(previous) = platform::window_rect(id)
                && !frames_match(previous, window.floating_rect)
            {
                self.dialog_resizes.insert(id, (previous, Instant::now()));
            }
            if record
                .windows
                .get(&id)
                .is_none_or(|entry| entry.process_id != window.info.process_id)
            {
                originals_changed = true;
                let original = OriginalWindow {
                    id,
                    process_id: window.info.process_id,
                    process_birth: runtime::process_birth(window.info.process_id)?,
                    rect: window.original_rect,
                    dialog_owner: None,
                    native: Some(platform::capture_placement(id)?),
                };
                if platform::process_id(id) != original.process_id {
                    bail!("window {id} changed owner during admission");
                }
                record.windows.insert(id, original);
            }
        }
        let previous_originals = record.windows.len();
        record.windows.retain(|id, original| {
            transition.world.windows.contains_key(id)
                || (platform::process_id(*id) == original.process_id
                    && !(kind == "native-prompt" && self.world.windows.contains_key(id)))
        });
        let writer = self.journal_writer.as_ref().expect("writer exists until shutdown");
        writer.submit(record.clone())?;
        let editing_preference = !std::sync::Arc::ptr_eq(
            &self.world.saved_placements,
            &transition.world.saved_placements,
        ) && self.world.saved_placements
            != transition.world.saved_placements;
        if editing_preference || originals_changed || record.windows.len() != previous_originals {
            // Original placements must be durable before any native effect.
            writer.flush()?;
        }
        if editing_preference {
            // Flush the fallible checkpoint first. Once the file is published,
            // commit the preference without asking Windows to reapply frames.
            transition.world.saved_placements = journal::placements::update(
                &config_path(&self.options).with_extension("placements-v1.json"),
                &self.world.saved_placements,
                &transition.world.saved_placements,
            )?
            .into();
        }
        self.journal = record;
        let journal_us = journal_started.elapsed().as_micros();
        let animated = if carousel.is_empty() {
            // Unrelated native echo events must not cut short an active transition.
            if self.carousel.is_active() && matches!(kind, "gaming" | "native-fullscreen") {
                for monitor in &transition.world.monitors {
                    if transition.world.presenting_on(monitor.id) {
                        self.carousel.cancel_on(monitor.bounds);
                    }
                }
            } else if self.carousel.is_active()
                && (matches!(
                    kind,
                    "command"
                        | "foreground"
                        | "pointer-focus"
                        | "config"
                        | "display"
                        | "visibility"
                        | "stale-window"
                        | "destroy"
                        | "create"
                ) || self.world.plan().placements != transition.plan.placements
                    || transition.world.paused
                    || transition.plan.control.is_some())
            {
                self.carousel.cancel();
            }
            false
        } else {
            match self.carousel.prepare(&carousel) {
                Ok(prepared) => prepared,
                Err(error) => {
                    self.carousel.cancel();
                    self.report(error.into());
                    false
                }
            }
        };
        if matches!(kind, "config" | "display" | "adopt")
            || !transition.plan.close.is_empty()
            || !transition.plan.launch.is_empty()
            || (kind == "window"
                && self.world.windows.iter().any(|(id, old)| {
                    transition
                        .world
                        .windows
                        .get(id)
                        .is_some_and(|new| old.floating_rect != new.floating_rect)
                }))
        {
            self.undo.clear();
        }
        self.undo.reconcile(&transition.world);
        if self.undo.is_empty() {
            self.undo_births.clear();
        }
        let workspace_changed = self.world.active != transition.world.active;
        let refresh_pins = workspace_changed
            || self.world.focused != transition.world.focused
            || transition.world.windows.iter().any(|(id, w)| {
                w.pinned
                    && self
                        .world
                        .windows
                        .get(id)
                        .is_none_or(|old| !old.pinned || old.suspended != w.suspended)
            });
        let owner_moved = !self.owned_dialogs.is_empty()
            && self.world.windows.iter().any(|(id, old)| {
                transition.world.windows.get(id).is_none_or(|new| {
                    new.workspace != old.workspace
                        || new.info.monitor != old.info.monitor
                        || self.world.window_visible(old) != transition.world.window_visible(new)
                })
            });
        // A new committed revision invalidates the cached drag targets.
        if let Some(id) = self.drag.source() {
            self.drag.cancel();
            self.applied.remove(&id);
        }
        self.world = transition.world;
        self.named_scratchpads.retain(|id, _| {
            self.world.windows.get(id).is_some_and(|w| w.scratchpad_name.is_some())
        });
        if editing_preference {
            return self.notify_subscribers();
        }
        if !self.launches.is_empty() {
            self.launches.reconcile(&self.world.pending_launches());
        }
        let apply_started = Instant::now();
        if workspace_changed || owner_moved {
            self.sync_owned_dialogs(true)?;
        }
        if let Err(error) = self.apply(transition.plan, kind == "command", workspace_changed) {
            self.carousel.cancel();
            return Err(error);
        }
        if refresh_pins {
            self.raise_pins();
        }
        if !self.desktop_active() {
            self.carousel.suspend();
        } else if animated && let Err(error) = self.carousel.animate() {
            self.carousel.cancel();
            self.report(error.into());
        }
        let apply_us = apply_started.elapsed().as_micros();
        if self.desktop_active()
            && self.world.games.foreground.is_none()
            && !matches!(kind, "gaming" | "discover" | "tile-drop")
            && self.world.config.cursor_jump
            && self.world.active_monitor != previous_monitor
            && let Some(monitor) = self.world.monitor(self.world.active_monitor)
        {
            platform::cursor_jump(monitor.work_area.center())?;
        }
        if kind == "config"
            || self.world.mode != previous_mode
            || self.world.paused != previous_paused
        {
            self.hooks.update_bindings(bindings(&self.world))?;
            if let Some(surfaces) = &mut self.surfaces {
                surfaces.bindings_changed();
            }
        }
        self.diagnostics.record(crate::diagnostics::Transaction {
            revision: self.world.revision,
            event: kind,
            elapsed_us: started.elapsed().as_micros(),
            reduce_us,
            journal_us,
            apply_us,
            windows: self.world.windows.len(),
        });
        self.notify_subscribers()
    }
    fn notify_subscribers(&mut self) -> Result<()> {
        let revision = self.world.revision;
        if !self.subscribers.is_empty() {
            let state = serde_json::to_value(&self.world)?;
            self.subscribers.retain(|(id, sender)| {
                sender.try_send(response(id.clone(), Ok(state.clone()), revision)).is_ok()
            });
        }
        Ok(())
    }
    fn carousel_transitions(
        &self,
        next: &World,
        plan: &Plan,
        kind: &'static str,
    ) -> Vec<CarouselTransition> {
        if !self.desktop_active()
            || self.handoff.slow()
            || self.handoff_retry
            || self.world.paused
            || next.paused
            || !self.world.config.workspace_animation
            || !next.config.workspace_animation
            || !matches!(kind, "command" | "foreground" | "pointer-focus")
            || foreground_is_prompt()
            || self.world.active == next.active
        {
            return Vec::new();
        }
        let previous = self.world.plan();
        let mut transitions = Vec::new();
        for monitor in &next.monitors {
            if next.presenting_on(monitor.id) || self.world.presenting_on(monitor.id) {
                continue;
            }
            let Some(old_monitor) = self.world.monitor(monitor.id) else { continue };
            if old_monitor.bounds != monitor.bounds || old_monitor.work_area != monitor.work_area {
                continue;
            }
            let (Some(&old_workspace), Some(&new_workspace)) =
                (self.world.active.get(&monitor.id), next.active.get(&monitor.id))
            else {
                continue;
            };
            if old_workspace == new_workspace {
                continue;
            }
            // Keep shared windows stationary. A full-page thumbnail would
            // obscure a pin or briefly reveal a dismissed scratchpad.
            if [next, &self.world].iter().any(|state| {
                state.windows.values().any(|w| {
                    (w.pinned
                        || w.scratchpad.is_some_and(|s| s.shown)
                        || state.borrowed_window() == Some(w.info.id))
                        && !w.suspended
                        && state.displayed_monitor(w) == monitor.id
                })
            }) {
                continue;
            }
            // A workspace is one canvas. Preserve tile geometry and place floating
            // windows above tiles; the focused floating window is drawn last.
            let page = |state: &World, placements: &[Placement], workspace| {
                let mut placements: Vec<_> = placements
                    .iter()
                    .filter(|p| {
                        p.visible
                            && state.windows.get(&p.id).is_some_and(|w| w.workspace == workspace)
                    })
                    .collect();
                placements.sort_by_key(|p| (p.floating, state.focused == Some(p.id)));
                placements
                    .into_iter()
                    .map(|placement| {
                        let window = state.windows.get(&placement.id)?;
                        if placement.fullscreen
                            || !self.owns_native_window(placement.id)
                            || platform::process_id(placement.id) != window.info.process_id
                        {
                            return None;
                        }
                        Some(PageWindow {
                            window: WindowRef {
                                id: placement.id,
                                process_id: window.info.process_id,
                            },
                            rect: placement.rect,
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            };
            let (Some(from), Some(to)) = (
                page(&self.world, &previous.placements, old_workspace),
                page(next, &plan.placements, new_workspace),
            ) else {
                continue;
            };
            if from.is_empty() && to.is_empty() {
                continue;
            }
            let direction = if new_workspace.index() >= old_workspace.index() { 1 } else { -1 };
            let mut viewport = monitor.work_area;
            if next.config.bar_enabled_on(&monitor.name) {
                let bottom = monitor.bounds.y
                    + (f64::from(next.config.bar_height_on(&monitor.name)) * monitor.scale).round()
                        as i32;
                let inset = (bottom - viewport.y).max(0).min(viewport.height - 1);
                viewport.y += inset;
                viewport.height -= inset;
            }
            transitions.push(CarouselTransition {
                from_workspace: old_workspace,
                to_workspace: new_workspace,
                from,
                to,
                viewport,
                direction,
            });
        }
        transitions
    }
    fn app_owns_frame(&self, id: WindowId) -> bool {
        self.world.game_protected(id)
            || self
                .world
                .windows
                .get(&id)
                .is_some_and(|w| !w.fullscreen && self.world.is_native_presenter(id))
    }
    fn automatic_dialog(&self, placement: &Placement) -> bool {
        placement.floating
            && !placement.fullscreen
            && self
                .world
                .windows
                .get(&placement.id)
                .is_some_and(|w| w.app_dialog && w.explicit_floating.is_none())
    }
    fn record_placement(&mut self, placement: Placement, result: Result<()>) {
        match result {
            Ok(()) => {
                self.placement_started.insert(placement.id, Instant::now());
                self.refusals.remove(&placement.id);
                self.applied.insert(placement.id, placement);
            }
            Err(error) => {
                self.diagnostics.failed(
                    self.world.revision,
                    Some(placement.id),
                    if placement.visible { "place-or-reveal" } else { "hide" },
                );
                self.error = Some(format!("Window {} could not be placed: {error}", placement.id));
            }
        }
    }
    fn place_immediately(&mut self, placements: Vec<Placement>) {
        let mut visible = Vec::new();
        let mut outgoing = Vec::new();
        for placement in placements {
            if self.app_owns_frame(placement.id) || !self.owns_native_window(placement.id) {
                continue;
            }
            if self.applied.get(&placement.id) == Some(&placement) {
                continue;
            }
            if !platform::window_on_current_virtual_desktop(placement.id).unwrap_or(false) {
                continue;
            }
            if placement.visible {
                let cloaked = platform::cloaked(placement.id).unwrap_or(0) != 0;
                visible.push((placement, cloaked));
            } else {
                outgoing.push(placement);
            }
        }
        // Query the shell before posting native moves. Interleaving those
        // synchronous queries with async placement serializes Explorer's updates.
        let mut incoming = Vec::new();
        for (placement, cloaked) in visible {
            if !self.owns_native_window(placement.id) {
                continue;
            }
            let id = placement.id;
            let was_hidden = self.applied.get(&id).is_some_and(|p| !p.visible);
            if !cloaked
                && !was_hidden
                && self.automatic_dialog(&placement)
                && !self.placement_started.contains_key(&id)
                && !self.dialog_resizes.contains_key(&id)
                && platform::window_rect(id).is_ok_and(|frame| {
                    let window = &self.world.windows[&id];
                    let monitor = self.world.displayed_monitor(window);
                    let area =
                        self.world.monitor(monitor).expect("live workspace monitor").work_area;
                    frames_match(frame, placement.rect)
                        || window.requested_dialog_frame(frame, area).is_some()
                })
            {
                // An app-owned dialog can finish measuring its contents during
                // our journal write. Let its native frame stand; the location
                // event or maintenance publishes the new geometry.
                self.applied.insert(id, placement);
                continue;
            }
            let result = platform::place_if(id, placement.rect, || {
                self.desktop_active() && self.owns_native_window(id)
            });
            if cloaked || was_hidden {
                incoming.push((placement, cloaked, result));
            } else {
                self.record_placement(placement, result.map_err(Into::into));
            }
        }
        // Cross-thread SetWindowPos is asynchronous. Let responsive destinations
        // reach their final rectangles while the old page still covers the
        // monitor. One shared budget keeps a hung or size-constrained app from
        // delaying every other window or holding up subsequent shortcuts.
        let until = Instant::now() + Duration::from_millis(32);
        while self.desktop_active()
            && Instant::now() < until
            && incoming.iter().any(|(p, _, positioned)| {
                positioned.is_ok()
                    && platform::window_rect(p.id).is_ok_and(|r| !frames_match(r, p.rect))
            })
        {
            thread::sleep(Duration::from_millis(1));
        }
        for (placement, cloaked, positioned) in incoming {
            if !self.owns_native_window(placement.id) {
                continue;
            }
            let result = if cloaked {
                platform::set_hidden_if(placement.id, false, || {
                    self.desktop_active() && self.owns_native_window(placement.id)
                })
                .and(positioned)
            } else {
                positioned
            };
            self.record_placement(placement, result.map_err(Into::into));
        }
        for placement in outgoing {
            if self.owns_native_window(placement.id) {
                let current = || self.desktop_active() && self.owns_native_window(placement.id);
                let result = if placement.parked_tab {
                    platform::park_tab_if(placement.id, current)
                } else {
                    platform::set_hidden_if(placement.id, true, current).map(|_| ())
                };
                self.record_placement(placement, result.map_err(Into::into));
            }
        }
    }
    fn focus_native(&mut self, focus: Option<WindowId>) {
        if !self.desktop_active() {
            return;
        }
        if let Some(id) = focus
            && self.world.games.foreground.is_none()
            && !self.world.game_protected(id)
            && self.owns_native_window(id)
            && platform::foreground() != Some(id)
            && !platform::is_minimized(id)
            && platform::window_enabled(id)
            && platform::window_on_current_virtual_desktop(id).unwrap_or(false)
            && self.world.windows.get(&id).is_some_and(|window| !window.suspended)
            && !self.prompt_holds_focus()
            && platform::focus_if(id, || self.desktop_active() && !self.prompt_holds_focus())
                .is_err()
        {
            // Windows may keep the foreground even between ordinary applications.
            // This is diagnostic history, not an error a config reload can fix.
            self.diagnostics.failed(self.world.revision, Some(id), "focus");
            self.last_focus_refusal = Some(format!("Windows declined to focus window {id}"));
        }
    }
    fn handoff_pending(&self) -> bool {
        self.handoff.pending.as_ref().is_some_and(|targets| !targets.is_empty())
    }

    fn prompt_holds_focus(&self) -> bool {
        let Some(id) = platform::foreground() else { return false };
        match platform::native_prompt(id) {
            Some(platform::NativePrompt::OwnedDialog) => platform::modal_owner(id)
                .and_then(|owner| self.managed_dialog_owner(owner))
                .and_then(|owner| self.world.windows.get(&owner))
                .is_none_or(|w| self.world.window_visible(w)),
            Some(_) => true,
            None => false,
        }
    }

    fn retire_managed_prompt(&mut self, id: WindowId, role: platform::NativePrompt) -> Result<()> {
        if self.world.windows.contains_key(&id)
            && let Some(original) = self.journal.windows.get(&id)
            && platform::process_id(id) == original.process_id
            && runtime::process_matches(original.process_id, original.process_birth)?
        {
            let pending = self.handoff.pending.as_ref().and_then(|targets| {
                targets.iter().find(|t| t.placement.id == id).map(|t| t.placement.clone())
            });
            if pending.is_some() {
                self.handoff.cancel();
                self.handoff_retry = true;
            }
            let tile = pending
                .as_ref()
                .or_else(|| self.applied.get(&id))
                .filter(|p| role == platform::NativePrompt::OwnedDialog && !p.floating);
            original.release_managed_prompt(tile, pending.is_some())?;
            self.applied.remove(&id);
            self.commit(Event::WindowRemoved(id), "native-prompt")?;
        }
        Ok(())
    }

    fn sync_owned_dialogs(&mut self, align_to_owner: bool) -> Result<()> {
        if !self.desktop_active() {
            return Ok(());
        }
        for id in self.owned_dialogs.iter().copied().collect::<Vec<_>>() {
            if let Some(owner) = platform::modal_owner(id) {
                self.sync_owned_dialog(id, owner, align_to_owner)?;
            } else {
                if self.journal.windows.get(&id).is_some_and(|w| w.dialog_owner.is_some()) {
                    self.restore_owned_dialog(id)?;
                }
                self.owned_dialogs.remove(&id);
            }
        }
        Ok(())
    }

    fn managed_dialog_owner(&self, mut owner: WindowId) -> Option<WindowId> {
        // A modal may itself own a modal. Keep the closest managed ancestor.
        for _ in 0..32 {
            if self.world.windows.contains_key(&owner) && self.owns_native_window(owner) {
                return Some(owner);
            }
            owner = platform::window_owner(owner)?;
        }
        None
    }

    fn restore_owned_dialog(&mut self, id: WindowId) -> Result<()> {
        let original = &self.journal.windows[&id];
        if platform::process_id(id) == original.process_id
            && runtime::process_matches(original.process_id, original.process_birth)?
        {
            original.release_prompt()?;
        }
        self.journal.windows.remove(&id);
        self.journal_writer.as_ref().expect("running journal").submit(self.journal.clone())
    }

    fn sync_owned_dialog(
        &mut self,
        id: WindowId,
        owner: WindowId,
        align_to_owner: bool,
    ) -> Result<()> {
        let process_id = platform::process_id(id);
        let parked = if let Some(prior) =
            self.journal.windows.get(&id).filter(|w| w.dialog_owner.is_some())
        {
            if prior.process_id != process_id
                || !runtime::process_matches(process_id, prior.process_birth)?
            {
                self.journal.windows.remove(&id);
                false
            } else if prior.dialog_owner != Some(owner) {
                self.restore_owned_dialog(id)?;
                false
            } else {
                true
            }
        } else {
            false
        };
        let managed_owner = self.managed_dialog_owner(owner);
        let hidden_owner =
            managed_owner.is_some_and(|id| !self.world.window_visible(&self.world.windows[&id]));
        if !hidden_owner {
            if parked {
                self.restore_owned_dialog(id)?;
            }
            if (parked || align_to_owner)
                && !platform::is_hidden_by_app(id)
                && !platform::is_minimized(id)
                && let Some(parent_id) = managed_owner
                && let Some(parent) = self.world.windows.get(&parent_id)
                && let Some(monitor) = self.world.monitor(self.world.displayed_monitor(parent))
                && platform::window_monitor(id).is_some_and(|current| current != monitor.id)
                && platform::window_on_current_virtual_desktop(parent_id).unwrap_or(false)
            {
                platform::center_dialog(id, monitor, || {
                    self.desktop_active()
                        && platform::process_id(id) == process_id
                        && platform::modal_owner(id) == Some(owner)
                })?;
            }
            return Ok(());
        }
        // The shell normally cloaks the entire owner group. The compatibility
        // fallback parks only the owner, and a separate modal can remain visible.
        if platform::is_minimized(id)
            || platform::is_hidden_by_app(id)
            || platform::cloaked(id).unwrap_or(1) != 0
            || !managed_owner
                .is_some_and(|id| platform::window_on_current_virtual_desktop(id).unwrap_or(false))
        {
            return Ok(());
        }
        let rect = platform::window_rect(id)?;
        if rect.x <= -30_000 && rect.y <= -30_000 {
            return Ok(());
        }
        if !platform::can_manage_process(process_id) {
            return Ok(());
        }
        if !parked {
            let original = OriginalWindow {
                id,
                process_id,
                process_birth: runtime::process_birth(process_id)?,
                rect,
                dialog_owner: Some(owner),
                native: Some(platform::capture_placement(id)?),
            };
            let mut record = self.journal.clone();
            record.windows.insert(id, original);
            let writer = self.journal_writer.as_ref().expect("running journal");
            writer.submit(record.clone())?;
            writer.flush()?;
            self.journal = record;
        }
        if self.desktop_active()
            && platform::process_id(id) == process_id
            && platform::modal_owner(id) == Some(owner)
        {
            platform::move_dialog(id, -32_000, -32_000)?;
        }
        Ok(())
    }
    fn submit_handoff(&mut self, placements: Vec<Placement>, focus: Option<WindowId>) {
        let mut targets = Vec::new();
        for placement in placements {
            if self.applied.get(&placement.id) == Some(&placement)
                || self.app_owns_frame(placement.id)
            {
                continue;
            }
            let Some(original) = self.journal.windows.get(&placement.id) else { continue };
            let Some(window) = self.world.windows.get(&placement.id) else { continue };
            if window.info.process_id != original.process_id {
                continue;
            }
            // A superseded worker may already have affected this HWND. Its last
            // completed diff becomes trustworthy only after the winning request.
            self.applied.remove(&placement.id);
            targets.push(Target {
                placement,
                pid: original.process_id,
                birth: original.process_birth,
                monitor: self.world.displayed_monitor(window),
            });
        }
        self.handoff_retry = false;
        if self.handoff.pending.is_none() || self.handoff_focus != focus {
            self.handoff_foreground = platform::foreground();
        }
        self.handoff_focus = focus;
        if targets.is_empty() && self.handoff.pending.is_none() {
            self.focus_native(focus);
        } else {
            let suspended = self
                .world
                .windows
                .iter()
                .filter(|(_, w)| w.suspended)
                .filter_map(|(&id, w)| {
                    self.journal
                        .windows
                        .get(&id)
                        .filter(|entry| entry.process_id == w.info.process_id)
                        .map(|entry| (id, entry.process_id, entry.process_birth))
                })
                .collect();
            self.handoff.submit(targets, suspended);
        }
    }
    fn advance_handoff(&mut self) {
        if !self.desktop_active() {
            return;
        }
        let Some(result) = self.handoff.completion() else { return };
        let targets = self.handoff.pending.take().unwrap_or_default();
        let applied =
            result.unwrap_or_else(|error| Applied { error: Some(error), ..Default::default() });
        let confirmed: BTreeSet<_> = applied.confirmed.into_iter().collect();
        if let Some(error) = applied.error {
            self.diagnostics.failed(self.world.revision, None, "workspace-switch");
            self.handoff_retry = true;
            let message = format!("{error:#}");
            if self.handoff_error.as_ref() != Some(&message) {
                self.handoff_error = Some(message);
                self.report(error);
            }
        } else if self.handoff_error.take().is_some_and(|e| self.error.as_ref() == Some(&e)) {
            self.error = None;
        }
        for target in targets {
            if confirmed.contains(&target.placement.id)
                && self.owns_native_window(target.placement.id)
                && self.journal.windows.get(&target.placement.id).is_some_and(|entry| {
                    entry.process_id == target.pid && entry.process_birth == target.birth
                })
            {
                let id = target.placement.id;
                let visible_float = target.placement.visible && target.placement.floating;
                self.record_placement(target.placement, Ok(()));
                if visible_float {
                    // The worker verified this frame before reporting completion.
                    self.placement_started.remove(&id);
                }
            }
        }
        // Native desktop eligibility was checked on the worker. Minimize, close,
        // process replacement and later workspace generations can race its reply.
        for ((id, pid, birth), suspended) in applied
            .inactive
            .into_iter()
            .map(|window| (window, true))
            .chain(applied.resumed.into_iter().map(|window| (window, false)))
        {
            if !self.quit
                && !self.session_suspended
                && self.owns_native_window(id)
                && self
                    .journal
                    .windows
                    .get(&id)
                    .is_some_and(|entry| entry.process_id == pid && entry.process_birth == birth)
                && self.world.windows.get(&id).is_some_and(|w| w.suspended != suspended)
                && (suspended || (!platform::is_minimized(id) && !platform::is_hidden_by_app(id)))
            {
                self.handoff_retry = true;
                if let Err(error) = self.commit_suspension(id, suspended) {
                    self.report(error);
                }
            }
        }
        if !self.quit
            && !self.session_suspended
            && !self.world.paused
            && !self.handoff_pending()
            && let Some(focus) = self.handoff_focus
            && self.world.focused == Some(focus)
            && self.applied.get(&focus).is_some_and(|p| p.visible)
            && handoff_may_focus(platform::foreground(), self.handoff_foreground, focus, |id| {
                platform::is_desktop_window(id)
                    || confirmed.contains(&id)
                        && self.applied.get(&id).is_some_and(|p| p.visible)
                        && self.world.displayed_workspace(&self.world.windows[&id])
                            == self.world.displayed_workspace(&self.world.windows[&focus])
            })
        {
            self.handoff_focus = None;
            self.focus_native(Some(focus));
        }
        self.raise_pins();
    }
    // A pin can sit above ordinary tiles on its own display. Never make
    // a client globally topmost or raise it over a prompt, game or presenter.
    fn raise_pins(&mut self) {
        if self.quit
            || self.world.paused
            || self.handoff_pending()
            || self.handoff_retry
            || self.world.games.foreground.is_some()
            || !self.desktop_active()
            || !self.world.windows.values().any(|w| w.pinned && !w.suspended)
        {
            return;
        }
        let Some(id) = platform::foreground() else { return };
        let Some(tile) = self.world.windows.get(&id) else { return };
        let monitor = self.world.displayed_monitor(tile);
        if tile.floating
            || tile.fullscreen
            || tile.app_dialog
            || tile.suspended
            || !self.world.window_visible(tile)
            || !self.owns_native_window(id)
            || self.world.presenting_on(monitor)
            || self.prompt_holds_focus()
        {
            return;
        }
        for (&pin, w) in &self.world.windows {
            if w.pinned
                && !w.suspended
                && self.world.displayed_monitor(w) == monitor
                && self.journal.windows.get(&pin).is_some_and(|original| {
                    original.process_id == w.info.process_id
                        && runtime::process_matches(original.process_id, original.process_birth)
                            .unwrap_or(false)
                })
                && platform::window_enabled(pin)
                && platform::window_on_current_virtual_desktop(pin).unwrap_or(false)
                && platform::visible_on_screen(pin, &self.world.monitors)
                && self.owns_native_window(pin)
                && self.desktop_active()
                && platform::foreground() == Some(id)
                && platform::raise_without_activation(pin).is_err()
            {
                self.diagnostics.failed(self.world.revision, Some(pin), "raise-pin");
            }
        }
    }
    fn apply(
        &mut self,
        plan: Plan,
        require_foreground_for_close: bool,
        workspace_changed: bool,
    ) -> Result<()> {
        if self.desktop_active() {
            let live: BTreeSet<_> = plan.placements.iter().map(|p| p.id).collect();
            self.applied.retain(|id, _| live.contains(id));
            self.dialog_resizes.retain(|id, _| live.contains(id));
            self.placement_started.retain(|id, _| live.contains(id));
            self.refusals.retain(|id, _| live.contains(id));
            self.minimum_checks.retain(|id, _| self.world.tile_minimum(*id).is_some());
            if self.handoff.is_running()
                && (workspace_changed || self.handoff.pending.is_some() || self.handoff_retry)
            {
                self.submit_handoff(plan.placements, plan.focus);
            } else {
                self.place_immediately(plan.placements);
                self.focus_native(plan.focus);
            }
            for id in plan.close {
                if self.world.game_protected(id) {
                    bail!("End game mode before closing this window");
                }
                if require_foreground_for_close {
                    check_close_foreground(id, platform::foreground())?;
                }
                if self.desktop_active() && self.owns_native_window(id) {
                    platform::close(id)?;
                }
            }
            for command in plan.launch {
                if !self.desktop_active() {
                    break;
                }
                runtime::shell_launch(&command)?;
            }
        }
        if let Some(control) = plan.control {
            if !self.desktop_active()
                && !matches!(control, Control::Restore | Control::Restart | Control::Exit)
            {
                bail!("Windows session is suspended");
            }
            match control {
                Control::Exit | Control::Restore => self.quit = true,
                Control::Restart => {
                    self.restart = true;
                    self.quit = true;
                }
                Control::StartGame => {
                    self.check_session_action()?;
                    self.gaming.start()?;
                    self.sync_native_fullscreen()?;
                }
                Control::EndGame => {
                    self.check_session_action()?;
                    let id = self.gaming.end(&self.world.games)?;
                    self.sync_native_fullscreen()?;
                    self.window_event(id, 0x8002)?;
                }
                Control::Reload => self.reload()?,
                Control::CheatSheet => self.cheatsheet()?,
                Control::Settings => crate::open_settings(&self.options)?,
                Control::Overview => crate::open_settings_page(&self.options, Some("overview"))?,
                Control::Undo => self.history_step(HistoryStep::Undo)?,
                Control::Redo => self.history_step(HistoryStep::Redo)?,
            }
        }
        Ok(())
    }
    fn flush_resizes(
        &mut self,
        pending: &mut Option<(world::Transition, Instant)>,
        source: CommandSource,
    ) -> Result<()> {
        if let Some((transition, started)) = pending.take() {
            let gesture = match source {
                CommandSource::Keyboard { chord, repeated } => Some((chord, repeated)),
                _ => None,
            };
            self.commit_edit(transition, "command", started, Some("Resize window"), gesture)?;
        }
        Ok(())
    }
    fn launch_workspace(&mut self, name: &str) -> Result<()> {
        let desktop = self.hooks.desktop().clone();
        let generation = desktop.current().context("Windows session is suspended")?;
        let revision = self.world.revision;
        let result = self.commit(Event::LaunchWorkspace(name.to_owned()), "command");
        // The command may be durable even if a later native placement failed.
        // In that case its slots still need a deadline and a cancellation path.
        if self.world.revision != revision
            && let Some(row) =
                self.world.config.workspace_launch.iter().find(|row| row.workspace == name)
        {
            self.launches.start(
                row,
                &self.world.pending_launches(),
                generation,
                Instant::now(),
                move |job| {
                    runtime::open_workspace_app(&job.path, || {
                        platform::session_interactive().unwrap_or(false)
                            && !foreground_is_prompt()
                            && job.active(desktop.current(), Instant::now())
                    })
                },
            );
        }
        result
    }

    fn expire_launches(&mut self) {
        if self.launches.is_empty() {
            return;
        }
        let Some(generation) = self.hooks.desktop().current() else { return };
        for (process, reason) in self.launches.failures(generation, Instant::now()) {
            if let Err(error) = self.commit(Event::LaunchFailed(process.clone()), "launch-failed") {
                self.report(error);
                break;
            }
            self.diagnostics.failed(self.world.revision, None, "workspace-launch");
            self.report(anyhow::anyhow!("Workspace launch failed for {process} ({reason})"));
        }
    }

    fn commands(&mut self, commands: Vec<String>) -> Result<()> {
        self.run_commands(commands, CommandSource::User)
    }

    fn run_commands(&mut self, commands: Vec<String>, source: CommandSource) -> Result<()> {
        use moon_core::command::Command;
        let mut pending: Option<(world::Transition, Instant)> = None;
        for text in commands {
            if text == "open-config" {
                if !self.desktop_active() {
                    bail!("Windows session is suspended");
                }
                self.flush_resizes(&mut pending, source)?;
                let path = config_path(&self.options);
                if !path.exists() {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                        Ok(mut file) => file.write_all(b"config-version = 1\n")?,
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                runtime::shell_execute("notepad.exe", &format!("\"{}\"", path.display()))?;
                continue;
            }
            let commands = match self.world.config.commands(&text) {
                Ok(commands) => commands,
                Err(error) => {
                    // Earlier valid commands retain their effects when a later
                    // command fails to parse, as with the unbatched path.
                    self.flush_resizes(&mut pending, source)?;
                    return Err(anyhow::Error::msg(error));
                }
            };
            for command in commands {
                if !self.desktop_active() && !is_lifecycle_command(&command) {
                    bail!("Windows session is suspended");
                }
                if command == Command::CheatSheet {
                    // A reference window never edits the layout, advances its
                    // revision, interrupts a drag or reapplies window positions.
                    self.flush_resizes(&mut pending, source)?;
                    self.cheatsheet()?;
                    continue;
                }
                if matches!(command, Command::Undo | Command::Redo) {
                    self.flush_resizes(&mut pending, source)?;
                    self.history_step(if command == Command::Undo {
                        HistoryStep::Undo
                    } else {
                        HistoryStep::Redo
                    })?;
                    continue;
                }
                if let Command::Workspace(name) = &command
                    && source != CommandSource::Hook
                    && self.options.only.is_none()
                    && self.world.config.workspace_launch.iter().any(|row| row.workspace == *name)
                    && !self.world.paused
                    && self.world.games.foreground.is_none()
                    && !foreground_is_prompt()
                {
                    self.flush_resizes(&mut pending, source)?;
                    self.launch_workspace(name)?;
                    continue;
                }
                let needs_foreground = command == Command::Close
                    || (matches!(source, CommandSource::Keyboard { .. })
                        && keyboard_targets_window(&command));
                if needs_foreground
                    && (self.world.focused.is_none()
                        || self.world.focused != platform::foreground())
                {
                    self.flush_resizes(&mut pending, source)?;
                    bail!("No managed window is in the foreground");
                }
                if matches!(&command, Command::Resize { .. }) {
                    let started =
                        pending.as_ref().map_or_else(Instant::now, |(_, started)| *started);
                    let current = pending.as_ref().map_or(&self.world, |(next, _)| &next.world);
                    match world::reduce(current, Event::Command(command)) {
                        Ok(transition) => pending = Some((transition, started)),
                        Err(error) => {
                            self.flush_resizes(&mut pending, source)?;
                            return Err(anyhow::Error::msg(error));
                        }
                    }
                } else {
                    self.flush_resizes(&mut pending, source)?;
                    self.commit(Event::Command(command), "command")?;
                }
            }
        }
        self.flush_resizes(&mut pending, source)
    }
    fn reload(&mut self) -> Result<()> {
        let path = config_path(&self.options);
        // A manual reload also consumes the file change observed by the watcher.
        // Capture before reading so a concurrent replacement gets another pass.
        self.config_modified = modified(&path);
        let config = match effective_config(&self.options) {
            Ok(config) => config,
            Err(error) => {
                self.report(error);
                return Ok(());
            }
        };
        let started = Instant::now();
        let reconcile_apps = config.rules != self.world.config.rules
            || config.gaming.automatic != self.world.config.gaming.automatic;
        let transition = match world::reduce(&self.world, Event::ConfigChanged(Box::new(config))) {
            Ok(transition) => transition,
            Err(error) => {
                self.report(
                    anyhow::Error::msg(error).context(format!("config {}", path.display())),
                );
                return Ok(());
            }
        };
        let mut transition = transition;
        let foreground = platform::foreground();
        let native = platform::fullscreen_at(foreground).unwrap_or(None);
        transition.world.fullscreen_presenters =
            platform::fullscreen_presenters(&transition.world.monitors, foreground, native);
        transition.world.native_fullscreen =
            native.filter(|(id, m)| transition.world.fullscreen_presenters.get(m) == Some(id));
        self.gaming.desktop = None;
        transition.world.games = self.gaming.observe(
            &transition.world,
            foreground,
            native,
            self.options.only.as_deref(),
            self.handoff.pending.is_some() || self.handoff_retry,
        );
        let effective_plan = transition.world.plan();
        transition.plan.placements = effective_plan.placements;
        transition.plan.focus =
            transition.plan.focus.filter(|id| effective_plan.focus == Some(*id));
        self.hooks.set_game_input(hooks::GameInput::new(
            foreground,
            self.gaming.desktop,
            &transition.world.games,
            transition.world.config.gaming.pass_every_key,
        ))?;
        self.commit_transition(transition, "config", started)?;
        if reconcile_apps {
            self.adopt_existing(None)?;
        }
        self.hooks.set_pointer_tracking(
            self.world.config.focus_follows_cursor && self.options.only.is_none(),
        )?;
        let _ = self.provider_config.send(self.world.config.clone());
        self.error = None;
        self.run_commands(self.world.config.hooks.reload.clone(), CommandSource::Hook)
    }
    fn toggle_shortcut_guide(&mut self) -> Result<()> {
        self.surfaces
            .as_mut()
            .context("Moon was started without desktop surfaces.")?
            .toggle_shortcut_guide(self.world.active_monitor, self.options.hook_enabled());
        Ok(())
    }
    fn cheatsheet(&mut self) -> Result<()> {
        if self.surfaces.is_some() {
            return self.toggle_shortcut_guide();
        }
        // Explicitly headless sessions keep their existing out-of-process help.
        if crate::settings_companion_present(&crate::settings_companion()?)? {
            return crate::open_settings_page(&self.options, Some("shortcuts"));
        }
        let path = journal::data_dir().join("bindings.txt");
        fs::write(
            &path,
            moon_core::help::shortcuts(&self.world, self.options.hook_enabled()).text(),
        )?;
        runtime::shell_execute("notepad.exe", &format!("\"{}\"", path.display()))?;
        Ok(())
    }

    fn window_event(&mut self, id: WindowId, kind: u32) -> Result<()> {
        // A destroy notification can arrive while the HWND is still valid.
        // Retire the tile before querying its visibility or window metadata.
        if kind == 0x8001 || !platform::is_window(id) {
            self.owned_dialogs.remove(&id);
            self.gaming.forget(id);
            if self.world.windows.contains_key(&id) {
                self.commit(Event::WindowRemoved(id), "destroy")?;
            } else if self.world.is_native_presenter(id) {
                let mut presenters = self.world.fullscreen_presenters.clone();
                presenters.retain(|_, presenter| *presenter != id);
                let native = self.world.native_fullscreen.filter(|(window, _)| *window != id);
                self.commit(
                    Event::NativeFullscreen {
                        foreground: native,
                        presenters,
                        games: self.world.games.clone(),
                    },
                    "native-fullscreen",
                )?;
            }
            self.journal.windows.remove(&id);
            if self.world.games.sessions.contains_key(&id) {
                let mut games = self.world.games.clone();
                games.sessions.remove(&id);
                if games.foreground == Some(id) {
                    games.foreground = None;
                }
                self.hooks.set_game_input(hooks::GameInput::new(
                    None,
                    self.gaming.desktop,
                    &games,
                    self.world.config.gaming.pass_every_key,
                ))?;
                self.commit(Event::GamesChanged(games), "gaming")?;
                if platform::foreground() != Some(id) {
                    self.sync_native_fullscreen()?;
                }
            }
            return Ok(());
        }
        // A queued event can outlive its HWND. Check its current owner before
        // accepting placement echoes, changing suspension, or issuing effects.
        if self.world.windows.contains_key(&id) && !self.owns_native_window(id) {
            self.commit(Event::WindowRemoved(id), "stale-window")?;
        }
        if self.drag_event(id, kind)? {
            return Ok(());
        }
        let dialog_event = matches!(kind, 3 | 0x8002 | 0x800a)
            .then(|| self.newly_recognized_dialog(&self.world, id))
            .flatten();
        let recognized_dialog = dialog_event.is_some();
        if let Some(event) = dialog_event {
            self.commit(event, "dialog")?;
        }
        if matches!(kind, 3 | 0x8002 | 0x800a)
            && self.world.windows.contains_key(&id)
            && let Some(role) = platform::native_prompt(id)
        {
            // A window can become modal after creation. Retire Moon's placement
            // before accepting the activation, which could otherwise switch pages.
            self.retire_managed_prompt(id, role)?;
        }
        if kind == 0x800b
            && self
                .handoff
                .pending
                .as_ref()
                .is_some_and(|targets| targets.iter().any(|t| t.placement.id == id))
        {
            // Intermediate locations are expected while the worker stages this HWND.
            // Drag-end, hide, foreground and destroy notifications are independent.
            if platform::foreground() == Some(id)
                && platform::fullscreen_at(Some(id))? != self.world.native_fullscreen
            {
                self.sync_native_fullscreen()?;
            }
            return Ok(());
        }
        let foreground = platform::foreground();
        if matches!(kind, 3 | 0x8002 | 0x800b)
            && self.desktop_active()
            && let Some(owner) = platform::modal_owner(id)
        {
            self.owned_dialogs.insert(id);
            self.sync_owned_dialog(id, owner, kind != 0x800b)?;
        }
        if matches!(kind, 3 | 0x8002) && foreground == Some(id) {
            match platform::native_prompt(id) {
                Some(role) => {
                    if matches!(
                        role,
                        platform::NativePrompt::PasswordPanel | platform::NativePrompt::System
                    ) {
                        self.workspace_shortcuts.clear();
                        self.input_changed = Instant::now();
                    }
                    // An external panel keeps native focus for its whole interaction,
                    // including a broker opened by the panel and native dismissal.
                    self.carousel.cancel();
                    if role != platform::NativePrompt::OwnedDialog || self.prompt_holds_focus() {
                        self.handoff_focus = None;
                    }
                    if role == platform::NativePrompt::PasswordPanel
                        && self.in_scope("1Password")
                        && self.desktop_active()
                        && let Some(monitor) = platform::window_owner(id)
                            .and_then(|owner| self.managed_dialog_owner(owner))
                            .and_then(|owner| self.world.windows.get(&owner))
                            .filter(|w| self.world.window_visible(w))
                            .map(|w| self.world.displayed_monitor(w))
                            .or(self.prompt_origin)
                            .and_then(|monitor| self.world.monitor(monitor))
                            .or_else(|| self.world.monitor(self.world.active_monitor))
                    {
                        platform::align_password_panel(id, monitor)?;
                    }
                }
                None if kind == 3 => {
                    self.prompt_origin = if platform::is_desktop_window(id) {
                        Some(self.world.active_monitor)
                    } else {
                        platform::window_monitor(id)
                    };
                }
                None => {}
            }
        } else if kind == 3
            && foreground.is_some_and(|current| platform::native_prompt(current).is_some())
            && let Some(window) = self.world.windows.get(&id)
            && self.world.window_visible(window)
            && self.owns_native_window(id)
        {
            // An invoker and its panel can both gain focus before the pump drains
            // their ordered notifications. Use the prior visible window's monitor
            // as context only; never replay its stale focus or switch workspaces.
            self.prompt_origin = Some(self.world.displayed_monitor(window));
        }
        if kind == 3
            || self.world.games.sessions.contains_key(&id)
            || foreground == Some(id)
            || self.world.is_native_presenter(id)
        {
            // When the last window leaves, Windows can give the desktop focus.
            // That is the expected destination of an empty-page animation.
            if kind == 3
                && foreground == Some(id)
                && !self.world.windows.contains_key(&id)
                && !(self.world.focused.is_none() && platform::is_desktop_window(id))
                && let Some(monitor) =
                    platform::window_monitor(id).and_then(|m| self.world.monitor(m))
            {
                self.carousel.cancel_on(monitor.bounds);
            }
            self.sync_native_fullscreen()?;
        }
        if kind == 0x800b
            && let Some(placement) = self.applied.get(&id)
            && placement.visible
            && platform::window_rect(id).is_ok_and(|rect| rect == placement.rect)
        {
            if placement.floating {
                self.placement_started.remove(&id);
            }
            // A completed native move echoes the already committed placement.
            // Name, visibility, desktop and drag-end changes have separate events.
            self.dialog_resizes.remove(&id);
            if self.automatic_dialog(placement) && !self.world.windows[&id].native_dialog_geometry {
                let mut info = self.world.windows[&id].info.clone();
                info.rect = placement.rect;
                self.commit(Event::WindowChanged(info), "window")?;
            }
            return Ok(());
        }
        if self.world.windows.contains_key(&id) {
            self.sync_suspension(id)?;
        }
        // SHOW and UNCLOAKED can arrive without a matching HIDE. An app
        // can also move its parked frame back after our async move settles.
        if let Some(placement) = self.applied.get(&id).filter(|p| !p.visible)
            && (matches!(kind, 0x8002 | 0x8018)
                || kind == 0x800b
                    && self
                        .placement_started
                        .get(&id)
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(100)))
        {
            self.reconcile_hidden_placement(placement.clone())?;
        }
        if kind == 3 && self.world.windows.contains_key(&id) {
            if self.world.windows[&id].scratchpad.is_some_and(|s| !s.shown) {
                if let Some(placement) = self.applied.get(&id).filter(|p| !p.visible) {
                    self.reconcile_hidden_placement(placement.clone())?;
                }
                return Ok(());
            }
            if self.handoff_pending()
                && self.handoff_foreground == Some(id)
                && self.world.windows.get(&id).is_some_and(|w| !self.world.window_visible(w))
            {
                // An old foreground notification can reach the pump while its
                // workspace still covers an incoming client that is busy resizing.
                return Ok(());
            }
            if platform::foreground() == Some(id)
                && !self.world.game_protected(id)
                && self.world.focused != Some(id)
            {
                self.commit(Event::WindowFocused(id), "foreground")?;
            }
        } else if !recognized_dialog
            && (self.world.windows.contains_key(&id) || platform::is_manageable(id))
            && let Ok(mut info) = platform::window_info(id)
        {
            if let Some(current) = self.world.windows.get(&id) {
                if !self.in_scope(&info.process) || self.gaming.excluded(&self.world, &info) {
                    return Ok(());
                }
                if let Some(&(previous, _)) = self.dialog_resizes.get(&id) {
                    if current.floating && kind != 0x000b && frames_match(info.rect, previous) {
                        info.rect = current.floating_rect;
                    } else {
                        self.dialog_resizes.remove(&id);
                    }
                }
                let echo = self
                    .handoff
                    .pending
                    .as_ref()
                    .and_then(|targets| {
                        targets.iter().find(|t| t.placement.id == id).map(|t| &t.placement)
                    })
                    .or_else(|| self.applied.get(&id))
                    .is_some_and(|p| !p.visible || p.rect == info.rect);
                // Location echoes are verified by maintenance. Interactive drag end
                // invalidates the diff so tiling can reclaim the window immediately.
                let moved = kind == 0x000b && !echo;
                if moved {
                    self.applied.remove(&id);
                }
                if current.info.title != info.title
                    || current.info.class != info.class
                    || moved
                    || (current.floating && !echo)
                {
                    let event = if current.suspended
                        && current.native_dialog_geometry
                        && !platform::is_minimized(id)
                        && !platform::is_hidden_by_app(id)
                        && platform::cloaked(id).is_ok_and(|flags| flags == 0)
                    {
                        Event::VisibleDialogChanged(info)
                    } else {
                        Event::WindowChanged(info)
                    };
                    self.commit(event, "window")?;
                }
            } else if let Some(transition) = self.window_admission(&self.world, info, foreground)? {
                self.commit_transition(transition, "create", Instant::now())?;
            }
        }
        Ok(())
    }
    fn flush_windows(&mut self, changed: &mut Vec<(WindowId, u32)>) {
        if !self.desktop_active() {
            changed.clear();
            return;
        }
        for (id, kind) in coalesced_window_events(changed) {
            if let Err(error) = self.window_event(id, kind) {
                self.report(error);
            }
        }
    }
    fn measure_placement(&mut self) {
        if self.pending_input.is_empty() || self.handoff_pending() || self.handoff_retry {
            return;
        }
        let placed = self.applied.values().all(|p| {
            if !p.visible {
                return platform::cloaked(p.id).is_ok_and(|v| v != 0)
                    || platform::window_rect(p.id).is_ok_and(|r| r.x < -30000);
            }
            platform::window_rect(p.id).is_ok_and(|r| frames_match(r, p.rect))
        });
        if placed {
            for received in self.pending_input.drain(..) {
                self.key_latencies
                    .push_back(received.elapsed().as_micros().min(u128::from(u64::MAX)) as u64);
                if self.key_latencies.len() > 256 {
                    self.key_latencies.pop_front();
                }
            }
        }
    }
    fn maintain(&mut self) -> Result<()> {
        self.journal_writer.as_ref().expect("writer exists until shutdown").check()?;
        if !self.desktop_active() {
            return self.resume_desktop();
        }
        // WTS registration can be unavailable during startup. Check from the
        // existing maintenance timer, never inside a keyboard callback.
        if !platform::session_interactive().unwrap_or(false) {
            let generation = self.hooks.desktop().invalidate();
            return self.desktop_boundary(SystemEvent::Suspended, generation);
        }
        self.reconcile_desktop()
    }
    fn reconcile_desktop(&mut self) -> Result<()> {
        if self.drag.expired() {
            self.drag.cancel();
        }
        self.sync_owned_dialogs(false)?;
        // If the application constrained the requested frame or ignored the
        // resize, accept its live bounds. An actual drag end takes precedence
        // immediately. Only newly recognized dialogs can enter this set.
        let expired: Vec<_> = self
            .dialog_resizes
            .iter()
            .filter(|(_, (_, since))| since.elapsed() >= Duration::from_secs(2))
            .map(|(&id, _)| id)
            .collect();
        for id in expired {
            self.dialog_resizes.remove(&id);
            self.window_event(id, 0x800b)?;
        }
        if self.handoff_retry && !self.world.paused {
            if !self.handoff.is_running() {
                self.handoff =
                    Handoff::start(runtime::message_thread(), self.hooks.desktop().clone())?;
            }
            let plan = self.world.plan();
            self.submit_handoff(plan.placements, self.handoff_focus);
        }
        let current = modified(&config_path(&self.options));
        if current != self.config_modified
            && let Err(error) = self.reload()
        {
            self.report(error);
        }
        self.sync_native_fullscreen()?;
        let monitors = platform::monitors()?;
        if monitors != self.world.monitors {
            let started = Instant::now();
            let transition = match world::reduce(&self.world, Event::MonitorsChanged(monitors)) {
                Ok(transition) => transition,
                Err(error) => {
                    self.report(anyhow::Error::msg(error));
                    return Ok(());
                }
            };
            self.commit_transition(transition, "display", started)?;
        }
        for id in self.world.windows.keys().copied().collect::<Vec<_>>() {
            self.sync_suspension(id)?;
        }
        if !self.world.paused {
            // Some windows become eligible after the last WinEvent arrives.
            if let Err(error) = self.adopt_existing(None) {
                self.report(error.context("discover unmanaged windows"));
            }
            if self.quit {
                return Ok(());
            }
            for placement in self.world.plan().placements {
                if self.drag.source() == Some(placement.id) {
                    self.refusals.remove(&placement.id);
                    continue;
                }
                if self
                    .minimum_checks
                    .get(&placement.id)
                    .is_some_and(|last| frame_limits::probe_due(&placement, last.elapsed()))
                    && self.release_relaxed_minimum(placement.id)?
                {
                    break;
                }
                if !placement.visible {
                    let revision = self.world.revision;
                    self.reconcile_hidden_placement(placement)?;
                    if self.world.revision != revision {
                        // Following an activation replaced this entire plan.
                        break;
                    }
                    continue;
                }
                if self
                    .handoff
                    .pending
                    .as_ref()
                    .is_some_and(|targets| targets.iter().any(|t| t.placement.id == placement.id))
                    || (placement.floating && !self.automatic_dialog(&placement))
                    || self.app_owns_frame(placement.id)
                    || !self.owns_native_window(placement.id)
                {
                    continue;
                }
                if placement.floating {
                    self.reconcile_dialog_frame(&placement);
                    continue;
                }
                let revision = self.world.revision;
                self.check_tile_frame(&placement)?;
                // A successful adjustment or fallback has replaced this whole plan.
                if self.world.revision != revision {
                    break;
                }
            }
        }
        Ok(())
    }

    // Only limits independently confirmed by the app enter minimum_checks.
    // A parked tab's offscreen rectangle is never a refusal or a release.
    fn release_relaxed_minimum(&mut self, id: WindowId) -> Result<bool> {
        let Some(limit) = self.world.tile_minimum(id) else { return Ok(false) };
        if self.handoff_pending()
            || self.handoff_retry
            || self.app_owns_frame(id)
            || self.world.presenting_on(self.world.displayed_monitor(&self.world.windows[&id]))
            || self
                .placement_started
                .get(&id)
                .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
            || !self.owns_native_window(id)
            || platform::moving_or_sizing(id)
        {
            return Ok(false);
        }
        self.minimum_checks.insert(id, Instant::now());
        let released =
            platform::minimum_frame_size(id).is_some_and(|size| frame_limits::relaxed(limit, size));
        if !released || !self.owns_native_window(id) {
            return Ok(false);
        }
        self.refusals.remove(&id);
        self.commit(Event::MinimumReleased(id), "minimum-released")?;
        Ok(true)
    }

    fn check_tile_frame(&mut self, placement: &Placement) -> Result<()> {
        use moon_core::geometry::Size;
        let id = placement.id;
        let target = placement.rect;
        if placement.fullscreen
            || self.world.windows[&id].app_dialog
            || self.world.presenting_on(
                self.world.workspaces[self.world.windows[&id].workspace.index()].monitor,
            )
            || self
                .placement_started
                .get(&id)
                .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return Ok(());
        }
        let Ok(actual) = platform::window_rect(id) else {
            self.refusals.remove(&id);
            return Ok(());
        };
        let matched = frames_match(actual, target);
        let limit = self.world.tile_minimum(id);
        if actual.is_empty() || ((!matched || limit.is_some()) && platform::moving_or_sizing(id)) {
            self.refusals.remove(&id);
            return Ok(());
        }

        // A smaller window during the first placement could be a stale
        // native frame. Only a previously accepted tile can relax this way.
        let shrank = limit.is_some_and(|limit| {
            !self.placement_started.contains_key(&id)
                && frame_limits::relaxed(limit, Size { width: actual.width, height: actual.height })
        });
        if matched {
            self.refusals.remove(&id);
            self.placement_started.remove(&id);
            return Ok(());
        }

        match self.refusals.entry(id).or_default().observe(target, actual) {
            FrameResponse::Wait => {}
            FrameResponse::Reposition if shrank => {}
            FrameResponse::Reposition => {
                platform::place_if(id, target, || {
                    self.desktop_active() && self.owns_native_window(id)
                })?;
                self.placement_started.insert(id, Instant::now());
            }
            response => {
                self.refusals.remove(&id);
                if shrank {
                    return self.commit(Event::MinimumReleased(id), "minimum-released");
                }
                let (event, kind) = match response {
                    FrameResponse::Adjust(actual) => {
                        (Event::SizeRefused { id, target, actual }, "size-refused")
                    }
                    _ if limit.is_some()
                        && (actual.width.abs_diff(target.width) > 1
                            || actual.height.abs_diff(target.height) > 1) =>
                    {
                        let size = Size { width: actual.width, height: actual.height };
                        (Event::SizeRefused { id, target, actual: size }, "size-refused")
                    }
                    _ => (Event::PlacementRejected(id), "placement-refused"),
                };
                self.commit(event, kind)?;
                if self.world.windows[&id].floating {
                    self.diagnostics.failed(self.world.revision, Some(id), "frame-refused");
                } else if let Some(limit) = self.world.tile_minimum(id)
                    && self.owns_native_window(id)
                    && platform::minimum_frame_size(id)
                        .is_some_and(|reply| frame_limits::confirms(limit, reply))
                {
                    self.minimum_checks.insert(id, Instant::now());
                }
            }
        }
        Ok(())
    }
    fn reconcile_hidden_placement(&mut self, placement: Placement) -> Result<()> {
        let id = placement.id;
        // The last applied placement can outlive a failed reveal. Only
        // repair a currently hidden workspace after the handoff finishes.
        if self.world.paused
            || self.handoff_pending()
            || self.handoff_retry
            || self
                .world
                .windows
                .get(&id)
                .is_none_or(|w| w.suspended || self.world.window_visible(w))
            || self.app_owns_frame(id)
            || !self.owns_native_window(id)
            || !platform::visible_on_screen(id, &self.world.monitors)
        {
            return Ok(());
        }
        if platform::foreground() == Some(id) && self.world.windows[&id].scratchpad.is_none() {
            self.commit(Event::WindowFocused(id), "foreground")?;
        } else {
            self.applied.remove(&id);
            self.place_immediately(vec![placement]);
        }
        Ok(())
    }
    fn reconcile_dialog_frame(&mut self, placement: &Placement) {
        let id = placement.id;
        if self.applied.get(&id) != Some(placement) || self.dialog_resizes.contains_key(&id) {
            return;
        }
        let Ok(frame) = platform::window_rect(id) else { return };
        let window = &self.world.windows[&id];
        let monitor = self.world.displayed_monitor(window);
        let area = self.world.monitor(monitor).expect("live workspace monitor").work_area;
        let requested = window.requested_dialog_frame(frame, area).unwrap_or(frame);
        if frame == placement.rect && requested == frame {
            self.placement_started.remove(&id);
            return;
        }
        // An out-of-context LOCATIONCHANGE can run before DWM reports the final
        // frame. Recheck visible automatic dialogs even if no later event arrives.
        let outstanding = self.placement_started.get(&id).map(Instant::elapsed);
        if dialog_size_changed(requested, window.floating_rect, outstanding)
            && frame.intersects(&area)
            && platform::cloaked(id).is_ok_and(|flags| flags == 0)
        {
            let mut info = window.info.clone();
            info.rect = requested;
            if requested != frame {
                // A stale post reinstated the old rectangle after the app
                // reported its desired size. Follow that post with the repair.
                self.dialog_resizes.insert(id, (frame, Instant::now()));
            }
            self.placement_started.remove(&id);
            if let Err(error) = self.commit(Event::WindowChanged(info), "window") {
                self.report(error);
            }
        }
    }
    fn reapply_without_focus(&mut self) -> Result<()> {
        let mut plan = self.world.plan();
        plan.focus = None;
        self.apply(plan, false, false)?;
        self.refresh_surfaces()
    }
    fn sync_suspension(&mut self, id: WindowId) -> Result<()> {
        if !self.owns_native_window(id) {
            if self.world.windows.contains_key(&id) {
                self.commit(Event::WindowRemoved(id), "stale-window")?;
            }
            return Ok(());
        }
        let suspended = platform::is_minimized(id)
            || platform::is_hidden_by_app(id)
            || if self.handoff.pending.is_some() || self.handoff_retry {
                // Only a confirmed native desktop can resume an old suspended
                // window. The worker checks its candidates on a separate apartment.
                self.world.windows[&id].suspended
            } else {
                !platform::window_on_current_virtual_desktop(id).unwrap_or(false)
            };
        if self.world.windows.get(&id).is_some_and(|window| window.suspended != suspended) {
            self.applied.remove(&id);
            self.commit_suspension(id, suspended)?;
        }
        Ok(())
    }
    fn commit_suspension(&mut self, id: WindowId, suspended: bool) -> Result<()> {
        let event = if !suspended
            && self
                .world
                .windows
                .get(&id)
                .is_some_and(|w| w.native_dialog_geometry && self.world.window_visible(w))
            && platform::cloaked(id).is_ok_and(|flags| flags == 0)
            && let Ok(frame) = platform::window_rect(id)
        {
            Event::DialogResumed { id, frame }
        } else {
            Event::WindowSuspended { id, suspended }
        };
        self.commit(event, "visibility")
    }
    fn owns_native_window(&self, id: WindowId) -> bool {
        self.world
            .windows
            .get(&id)
            .is_some_and(|window| platform::process_id(id) == window.info.process_id)
    }
    fn sync_native_fullscreen(&mut self) -> Result<()> {
        let foreground = platform::foreground();
        let native = platform::fullscreen_at(foreground).unwrap_or(None);
        let games = self.gaming.observe(
            &self.world,
            foreground,
            native,
            self.options.only.as_deref(),
            self.handoff.pending.is_some() || self.handoff_retry,
        );
        self.hooks.set_game_input(hooks::GameInput::new(
            foreground,
            self.gaming.desktop,
            &games,
            self.world.config.gaming.pass_every_key,
        ))?;
        if let Some((_, monitor)) = native
            && self.world.monitor(monitor).is_none()
        {
            // Display and foreground notifications can arrive in either order.
            let monitors = platform::monitors()?;
            if let Err(error) = self.commit(Event::MonitorsChanged(monitors), "display") {
                self.report(error);
                return Ok(());
            }
            if self.world.monitor(monitor).is_none() {
                return Ok(());
            }
        }
        let presenters = platform::fullscreen_presenters(&self.world.monitors, foreground, native);
        let native = native.filter(|(id, m)| presenters.get(m) == Some(id));
        if native != self.world.native_fullscreen || presenters != self.world.fullscreen_presenters
        {
            // Apply updated input and display ownership together. Applying the
            // old game policy between these changes can retile a new presenter.
            self.commit(
                Event::NativeFullscreen { foreground: native, presenters, games },
                "native-fullscreen",
            )?;
        } else if games != self.world.games {
            self.commit(Event::GamesChanged(games), "gaming")?;
        }
        Ok(())
    }
    fn desktop_boundary(&mut self, event: SystemEvent, generation: u64) -> Result<()> {
        if self.hooks.desktop().generation() != generation
            && !matches!(event, SystemEvent::SessionEnding)
        {
            return Ok(());
        }
        // Retire the old input sequence even when both WinEvents arrive after
        // the user has already returned to Default.
        self.session_suspended = true;
        self.drag.cancel();
        self.desktop_generation = generation;
        self.prompt_origin = None;
        // Also clear a coalesced pointer move when maintenance discovered a lost notification.
        self.hooks.take_pointer();
        self.workspace_shortcuts.clear();
        self.pending_input.clear();
        self.handoff.cancel();
        self.handoff_focus = None;
        self.handoff_foreground = None;
        self.handoff_retry = false;
        self.carousel.suspend();
        if let Some(surfaces) = &mut self.surfaces {
            surfaces.hide_bars();
            surfaces.drain_commands();
        }
        if matches!(event, SystemEvent::SessionEnding) {
            self.quit = true;
            return Ok(());
        }
        self.hooks.set_game_input(hooks::GameInput { playing: true, ..Default::default() })?;
        if matches!(
            event,
            SystemEvent::SessionUnlocked | SystemEvent::Resumed | SystemEvent::DesktopChanged
        ) {
            self.carousel.invalidate_display_rates();
            self.resume_desktop()?;
        }
        Ok(())
    }
    fn resume_desktop(&mut self) -> Result<()> {
        let desktop = self.hooks.desktop();
        if desktop.generation() == self.desktop_generation
            && platform::session_interactive().unwrap_or(false)
            && desktop.resume(self.desktop_generation)
        {
            self.desktop_opened = Instant::now();
            self.session_suspended = false;
            self.applied.clear();
            self.reconcile_desktop()?;
            self.reapply_without_focus()?;
        }
        Ok(())
    }
    fn system_event(&mut self, event: SystemEvent) -> Result<()> {
        if let SystemEvent::GamePowerUnavailable(error) = event {
            self.gaming.power_unavailable(error);
            return Ok(());
        }
        if let SystemEvent::GamePower { active, foreground, received } = event {
            self.gaming.power_changed(active, foreground, received);
            if self.desktop_active() {
                self.sync_native_fullscreen()?;
            }
            return Ok(());
        }
        if matches!(event, SystemEvent::DisplayChanged) {
            self.carousel.invalidate_display_rates();
        }
        self.carousel.cancel();
        self.applied.clear();
        if matches!(event, SystemEvent::ShellRestarted) {
            platform::invalidate_virtual_desktop_manager();
            if self.surfaces.is_some() {
                self.surfaces.take();
                self.surfaces = Some(Surfaces::new()?);
            }
        }
        if self.desktop_active() {
            self.reconcile_desktop()?;
            self.reapply_without_focus()?;
        }
        Ok(())
    }
    fn request(&mut self, request: PipeRequest) {
        let message = request.message;
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        let result = (|| -> Result<Value> {
            let parsed = moon_core::protocol::Request::parse(&message.to_string())
                .map_err(anyhow::Error::msg)?;
            let focus = self.world.focused.filter(|&id| platform::foreground() == Some(id));
            parsed.check_focus(focus).map_err(anyhow::Error::msg)?;
            if !accepts_desktop_request(
                &self.world.config,
                &parsed.action,
                self.desktop_active(),
                request.received,
                self.desktop_opened,
            ) {
                bail!("Windows input desktop changed; retry after returning to your desktop");
            }
            match parsed.action {
                moon_core::protocol::RequestAction::Command { commands, .. } => {
                    self.commands(commands)?;
                    Ok(json!({"revision":self.world.revision}))
                }
                moon_core::protocol::RequestAction::Query { query } => self.query(&query),
                moon_core::protocol::RequestAction::Subscribe {} => {
                    self.subscribers.push((id.clone(), request.reply.clone()));
                    Ok(serde_json::to_value(&self.world)?)
                }
                moon_core::protocol::RequestAction::Lifecycle { action } => {
                    use moon_core::protocol::LifecycleAction;
                    let command = match action {
                        LifecycleAction::Restart => moon_core::command::Command::Restart,
                        LifecycleAction::Exit => moon_core::command::Command::Exit,
                    };
                    self.commit(Event::Command(command), "command")?;
                    Ok(json!({"revision":self.world.revision}))
                }
                moon_core::protocol::RequestAction::Window {
                    generation,
                    revision,
                    target,
                    action,
                } => {
                    self.check_desktop_guard(&generation, &revision)?;
                    self.check_interactive_action()?;
                    let id = self.check_target(&target)?;
                    use moon_core::command::WindowAction;
                    let naming = matches!(&action, WindowAction::ScratchpadName { name } if !name.is_empty());
                    let new_marker = if naming && !self.named_scratchpads.contains_key(&id) {
                        let marker = platform::ScratchpadIdentity::attach(id)
                            .context("Windows could not verify this scratchpad window")?;
                        self.check_target(&target)?;
                        Some(marker)
                    } else {
                        None
                    };
                    let result = self.commit(Event::WindowAction { id, action }, "command");
                    if let Some(marker) = new_marker
                        && self.world.windows.get(&id).is_some_and(|w| w.scratchpad_name.is_some())
                    {
                        self.named_scratchpads.insert(id, marker);
                    }
                    result?;
                    Ok(Value::Null)
                }
                moon_core::protocol::RequestAction::GroupTabs {
                    generation,
                    revision,
                    source,
                    target,
                } => {
                    self.check_desktop_guard(&generation, &revision)?;
                    self.check_interactive_action()?;
                    let source = self.check_target(&source)?;
                    let target = self.check_target(&target)?;
                    self.commit(Event::GroupTabs { source, target }, "command")?;
                    Ok(Value::Null)
                }
                moon_core::protocol::RequestAction::TileDrop {
                    generation,
                    revision,
                    source,
                    target,
                    zone,
                    preview,
                } => {
                    self.check_desktop_guard(&generation, &revision)?;
                    let frames = self.tile_drop(&source, &target, zone, preview)?;
                    Ok(serde_json::to_value(frames)?)
                }
                moon_core::protocol::RequestAction::Undo { generation, revision } => {
                    self.check_desktop_guard(&generation, &revision)?;
                    self.history_step(HistoryStep::Undo)?;
                    Ok(Value::Null)
                }
                moon_core::protocol::RequestAction::Redo { generation, revision } => {
                    self.check_desktop_guard(&generation, &revision)?;
                    self.history_step(HistoryStep::Redo)?;
                    Ok(Value::Null)
                }
                moon_core::protocol::RequestAction::Control { generation, revision, action } => {
                    use moon_core::{command::Command, protocol::DesktopControl};
                    self.check_desktop_guard(&generation, &revision)?;
                    self.check_session_action()?;
                    let command = match action {
                        DesktopControl::Pause => Command::Pause,
                        DesktopControl::Reload => Command::Reload,
                        DesktopControl::Restore => Command::Restore,
                        DesktopControl::ShortcutGuide => {
                            self.toggle_shortcut_guide()?;
                            return Ok(Value::Null);
                        }
                    };
                    self.commit(Event::Command(command), "command")?;
                    Ok(Value::Null)
                }
            }
        })();
        let _ = request.reply.try_send(response(id, result, self.world.revision));
    }
    fn diagnostic_snapshot(&self, explain: bool) -> Result<Value> {
        self.check_session_action()?;
        let mut data = self.diagnostics.snapshot(&self.world, self.handoff_pending(), |id| {
            if !self.desktop_active() || !self.owns_native_window(id) {
                return None;
            }
            let o = platform::inspect_window(id, &self.world.monitors).ok()?;
            self.owns_native_window(id).then_some(o)
        });
        if explain {
            let mut excluded = Vec::new();
            let foreground = platform::foreground();
            for id in platform::enumerate_window_ids()? {
                if self.world.windows.contains_key(&id) {
                    continue;
                }
                if excluded.len() >= crate::diagnostics::WINDOW_LIMIT {
                    data["truncated"] = json!(true);
                    break;
                }
                let minimized = platform::is_minimized(id);
                if !minimized && !platform::is_manageable(id) {
                    continue;
                }
                let Ok(info) = platform::window_info(id) else {
                    excluded.push(json!({"id":id,"reason":"metadata-unavailable"}));
                    continue;
                };
                let reason = if minimized {
                    Some("minimized")
                } else {
                    self.exclusion(&self.world, &info, foreground)
                };
                let rule = reason.is_none().then(|| self.world.ignoring_rule(&info)).flatten();
                excluded.push(json!({"id":id,"app":info.process,"reason":reason.unwrap_or(if rule.is_some() {"ignore-rule"} else {"awaiting-admission"}),"rule":rule}));
            }
            if let Some(rows) = data["windows"].as_array_mut() {
                for row in rows {
                    if let Some(window) =
                        row["id"].as_u64().and_then(|id| self.world.windows.get(&WindowId(id)))
                    {
                        row["app"] = json!(window.info.process);
                        row["workspace_name"] =
                            json!(self.world.workspaces[window.workspace.index()].name);
                    }
                }
            }
            data["excluded"] = json!(excluded);
            data.as_object_mut().unwrap().remove("recent_transactions");
        }
        self.check_session_action()?;
        Ok(data)
    }

    fn query(&self, query: &str) -> Result<Value> {
        Ok(match query {
            "report" | "explain" => self.diagnostic_snapshot(query == "explain")?,
            "world" => serde_json::to_value(&self.world)?,
            "games" => {
                json!({"foreground": self.world.games.foreground, "sessions":self.world.games.sessions, "observed_foreground": self.gaming.observed_foreground,
                    "fullscreen_presenters": self.world.fullscreen_presenters, "detection": self.gaming.diagnostics()})
            }
            "windows" => serde_json::to_value(self.world.plan().placements)?,
            "monitors" => serde_json::to_value(&self.world.monitors)?,
            "config" => serde_json::to_value(&self.world.config)?,
            "restart-config" => serde_json::to_value(crate::restart_config(&self.options)?)?,
            "shortcuts" => serde_json::to_value(moon_core::help::shortcuts(
                &self.world,
                self.options.hook_enabled(),
            ))?,
            "overview" => serde_json::to_value(moon_core::help::overview(&self.world))?,
            "desktop" => serde_json::to_value(moon_core::desktop::catalog(
                &self.world,
                &self
                    .journal
                    .windows
                    .iter()
                    .map(|(&id, original)| (id, original.process_birth))
                    .collect(),
                self.generation(),
                self.session_suspended,
                self.undo.status(&self.world, self.session_suspended),
            ))?,
            "undo" => serde_json::to_value(self.undo.status(&self.world, self.session_suspended))?,
            "transactions" => serde_json::to_value(&self.diagnostics.transactions)?,
            "stats" => {
                json!({"process_id":process::id(),"version":env!("MOON_VERSION"),"executable":std::env::current_exe()?,"config_path":config_path(&self.options),"config_explicit":self.options.config.is_some(),"carousel_active":self.carousel.is_active(),"workspace_handoff":{"pending":self.handoff_pending(),"retry":self.handoff_retry,"last_duration_us":self.handoff.last_duration.as_micros(),"error":self.handoff_error},"session_suspended":!self.desktop_active(),"input_desktop_generation":self.hooks.desktop().generation(),"credential_prompt_foreground":self.hooks.credential_prompt_foreground(),"paused":self.world.paused,"token":platform::token_capabilities(process::id())?,"uptime_seconds":self.started.elapsed().as_secs_f64(),"ready_us":self.ready_us,"revision":self.world.revision,"managed_windows":self.world.windows.len(),"resources":runtime::resource_stats()?,"surface_pixel_bytes":self.surfaces.as_ref().map_or(0, Surfaces::surface_pixel_bytes),"renderer":self.surfaces.as_ref().map(Surfaces::diagnostics),"hooks":hooks::stats(),"pointer_tracking_active":self.hooks.pointer_tracking_active(),"key_to_placed_us":self.key_latencies,"key_to_dispatch_us":self.dispatch_latencies,"recent_transactions":self.diagnostics.transactions,"last_error":self.error,"last_focus_refusal":self.last_focus_refusal})
            }
            _ => bail!("unknown query {query:?}"),
        })
    }
    fn generation(&self) -> String {
        format!("{}:{}", self.journal.owner, self.journal.owner_birth)
    }
    fn check_desktop_guard(&self, generation: &str, revision: &str) -> Result<()> {
        moon_core::protocol::check_generation(
            generation,
            revision,
            &self.generation(),
            self.world.revision,
        )
        .map_err(anyhow::Error::msg)
    }
    fn check_interactive_action(&self) -> Result<()> {
        if self.world.paused {
            bail!("Resume Moon before changing windows");
        }
        self.check_session_action()
    }
    fn check_session_action(&self) -> Result<()> {
        if !self.desktop_active() || !platform::session_interactive().unwrap_or(false) {
            bail!("Windows session is suspended; try again after unlocking");
        }
        Ok(())
    }
    fn check_scratchpad_target(&self, id: WindowId) -> Result<()> {
        let window = self.world.windows.get(&id).context("The scratchpad window closed")?;
        let original =
            self.journal.windows.get(&id).context("The scratchpad window is no longer managed")?;
        self.check_target(&moon_core::protocol::WindowTarget {
            id: id.0.to_string(),
            process_id: window.info.process_id.to_string(),
            process_birth: original.process_birth.to_string(),
        })?;
        Ok(())
    }

    fn check_target(&self, target: &moon_core::protocol::WindowTarget) -> Result<WindowId> {
        let (id, process, birth) = target.numbers().map_err(anyhow::Error::msg)?;
        let original = self
            .journal
            .windows
            .get(&id)
            .context("Window is no longer managed; refresh the overview")?;
        let native_process = platform::process_id(id);
        if !runtime::process_matches(process, birth).unwrap_or(false) {
            bail!("Window process changed; refresh the overview and try again");
        }
        target
            .check(
                &self.world,
                original.process_birth,
                native_process,
                runtime::process_birth(process)?,
            )
            .map_err(anyhow::Error::msg)?;
        if platform::process_id(id) != process || original.process_id != process {
            bail!("Window identity changed; refresh the overview and try again");
        }
        if self.world.windows[&id].scratchpad_name.is_some()
            && !self.named_scratchpads.get(&id).is_some_and(platform::ScratchpadIdentity::current)
        {
            bail!("This scratchpad window is no longer available. Refresh Overview.");
        }
        if self.world.windows[&id].suspended
            || platform::is_minimized(id)
            || !platform::window_on_current_virtual_desktop(id).unwrap_or(false)
        {
            bail!(
                "This window is minimized or on another Windows desktop; restore it before changing its layout"
            );
        }
        Ok(id)
    }
    fn history_step(&mut self, step: HistoryStep) -> Result<()> {
        self.check_interactive_action()?;
        let transition = self.undo.step(&self.world, step).map_err(anyhow::Error::msg)?;
        // Recheck every affected native lifetime before restoring a saved layout.
        let checked = self.world.windows.iter().try_for_each(|(&id, window)| -> Result<()> {
            let original =
                self.journal.windows.get(&id).context("Original window identity is unavailable")?;
            if self.undo_births.get(&id) != Some(&original.process_birth) {
                bail!("Window lifetime changed. Layout history is unavailable.");
            }
            self.check_target(&moon_core::protocol::WindowTarget {
                id: id.0.to_string(),
                process_id: window.info.process_id.to_string(),
                process_birth: original.process_birth.to_string(),
            })?;
            Ok(())
        });
        if let Err(error) = checked {
            self.undo.clear();
            self.undo_births.clear();
            return Err(error);
        }
        let revision = transition.world.revision;
        let result = self.commit_transition(transition, "command", Instant::now());
        if self.world.revision == revision {
            self.undo.committed(step);
        }
        result
    }
}

fn dialog_size_changed(frame: Rect, remembered: Rect, outstanding: Option<Duration>) -> bool {
    !frame.is_empty()
        && frame != remembered
        && outstanding.is_none_or(|elapsed| elapsed >= Duration::from_secs(2))
}

fn coalesced_window_events(
    pending: &mut Vec<(WindowId, u32)>,
) -> impl Iterator<Item = (WindowId, u32)> {
    // Keep the last notification of each kind in delivery order. Sorting by
    // event code can replay an old destroy after a reused HWND's newer create.
    let mut seen = BTreeSet::new();
    pending.reverse();
    pending.retain(|event| seen.insert(*event));
    pending.drain(..).rev()
}

fn keyboard_targets_window(command: &moon_core::command::Command) -> bool {
    use moon_core::command::Command;
    matches!(
        command,
        Command::Move(_)
            | Command::Resize { .. }
            | Command::CycleShare(_)
            | Command::Pin
            | Command::Unpin
            | Command::TogglePin
            | Command::ScratchpadStash
            | Command::ScratchpadRelease
            | Command::ToggleFullscreen
            | Command::ToggleFloating
            | Command::SetFloating
            | Command::SetTiling
            | Command::MoveToWorkspace { .. }
            | Command::MoveToMonitor(_)
            | Command::Ignore
    )
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}
fn response(id: Value, result: Result<Value>, revision: u64) -> Value {
    match result {
        Ok(result) => {
            json!({"version":1,"id":id,"ok":true,"result":result,"error":null,"revision":revision})
        }
        Err(error) => {
            json!({"version":1,"id":id,"ok":false,"result":null,"error":format!("{error:#}"),"revision":revision})
        }
    }
}

pub fn client(words: &[String]) -> Result<()> {
    let first = words.first().map(String::as_str).unwrap_or("query");
    let mut request = match first {
        "report" | "explain" => {
            if words.len() != 1 {
                bail!("moon {first} takes no arguments");
            }
            json!({"version":1,"id":1,"method":"query","query":first})
        }
        "query" => {
            json!({"version":1,"id":1,"method":"query","query":words.get(1).map(String::as_str).unwrap_or("world")})
        }
        "subscribe" => json!({"version":1,"id":1,"method":"subscribe"}),
        _ => json!({"version":1,"id":1,"method":"command","commands":[words.join(" ")]}),
    };
    let executable = std::env::current_exe()?;
    let own_path = executable
        .file_name()
        .filter(|name| !name.eq_ignore_ascii_case("moon.exe"))
        .map(|_| executable.as_path());
    if first == "window" {
        let catalog = ipc::request_to(
            &json!({"version":1,"id":1,"method":"query","query":"desktop"}),
            None,
            own_path,
        )?;
        if catalog.get("ok").and_then(Value::as_bool) != Some(true) {
            bail!(
                "{}",
                catalog.get("error").and_then(Value::as_str).unwrap_or("Desktop query failed")
            );
        }
        request = crate::window_request(&words[1..], &catalog["result"])?;
    }
    if first == "subscribe" {
        ipc::subscribe_to(&request, own_path, |reply| {
            println!("{reply}");
            true
        })?;
    } else {
        let reply = ipc::request_to(&request, None, own_path)
            .context("connect to moon; start it first with `moon start`")?;
        if reply.get("ok").and_then(Value::as_bool) != Some(true) {
            bail!("{}", reply.get("error").and_then(Value::as_str).unwrap_or("IPC request failed"));
        }
        if first == "report" {
            crate::diagnostics::save(&report_path()?, &reply["result"])?;
        }
        println!("{}", serde_json::to_string_pretty(&reply["result"])?);
    }
    Ok(())
}

pub fn watchdog(words: &[String]) -> Result<()> {
    if words.len() != 3 {
        bail!("watchdog requires PID, creation time and journal path");
    }
    let pid = words[0].parse::<u32>()?;
    let birth = words[1].parse::<u64>()?;
    let path = PathBuf::from(&words[2]);
    if let Ok(parent) = runtime::Process::open(pid)
        && parent.birth()? == birth
    {
        parent.wait();
    }
    let _com = platform::Apartment::new()?;
    let record = loop {
        if !path.exists() {
            return Ok(());
        }
        let record = Journal::read(&path)?;
        if record.owner != pid || record.owner_birth != birth {
            return Ok(());
        }
        if !update::guarded_elsewhere(&record) {
            break record;
        }
        // An unsuccessful successor's watcher gives the still-running
        // previous manager first chance to reclaim the same windows.
        thread::sleep(Duration::from_millis(100));
    };
    if let Some(successor) = record.successor {
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(100));
            if !path.exists() || Journal::read(&path).is_ok_and(|j| j.owner == successor) {
                return Ok(());
            }
            if !platform::process_alive(successor) {
                break;
            }
        }
    }
    let _instance = match runtime::Instance::acquire() {
        Ok(instance) => instance,
        Err(error) if runtime::instance_is_running(&error) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    // A new daemon may have adopted the journal during the successor grace period.
    if !path.exists() {
        return Ok(());
    }
    let record = Journal::read(&path)?;
    if record.owner == pid && record.owner_birth == birth {
        if let Some(handoff) = &record.adopting_update {
            update::reject(&handoff.version);
        }
        journal::restore(&path, false)?;
    }
    Ok(())
}

fn competing_managers() -> Result<Vec<String>> {
    let session = runtime::session_id()?;
    Ok(platform::running_processes()?
        .into_iter()
        .filter_map(|(pid, name)| {
            (platform::process_session(pid).ok() == Some(session)
                && ["glazewm.exe", "komorebi.exe", "whim.exe"]
                    .iter()
                    .any(|candidate| name.eq_ignore_ascii_case(candidate)))
            .then_some(name)
        })
        .collect())
}
fn takeover(competitors: &[String]) -> Result<()> {
    for name in competitors {
        if name.eq_ignore_ascii_case("glazewm.exe") {
            let path =
                PathBuf::from(std::env::var_os("ProgramFiles").context("ProgramFiles missing")?)
                    .join("glzr.io/GlazeWM/glazewm.exe");
            runtime::shell_execute(&path.to_string_lossy(), "command wm-exit")?;
        } else {
            bail!("exit {name} before takeover");
        }
    }
    for _ in 0..50 {
        if competing_managers()?.is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    bail!("previous manager did not exit within five seconds")
}

fn report_path() -> Result<PathBuf> {
    Ok(journal::data_dir().join(format!("report-v1-session{}.json", runtime::session_id()?)))
}

pub fn doctor(options: &Options, words: &[String]) -> Result<()> {
    if words == ["--recent"] {
        println!(
            "{}",
            serde_json::to_string_pretty(&crate::diagnostics::recent(&report_path()?)?)?
        );
        return Ok(());
    }
    if words == ["--token"] {
        println!(
            "{}",
            serde_json::to_string_pretty(&platform::token_capabilities(process::id())?)?
        );
        return Ok(());
    }
    if !words.is_empty() {
        bail!("unknown doctor arguments: {}", words.join(" "));
    }

    let _com = platform::Apartment::new()?;
    let _ = platform::enable_dpi_awareness();
    let config = load_config(options);
    let token = platform::token_capabilities(process::id())?;
    let mut manageable_windows = Vec::new();
    let mut windows_blocked_by_token = Vec::new();
    let mut window_metadata_errors = Vec::new();
    for id in
        platform::enumerate_window_ids()?.into_iter().filter(|&id| platform::is_manageable(id))
    {
        let window = match platform::window_info(id) {
            Ok(window) => window,
            Err(error) => {
                window_metadata_errors.push(json!({"id": id, "error": error.to_string()}));
                continue;
            }
        };
        match platform::token_capabilities(window.process_id) {
            Ok(target) if token.can_manage(&target) => manageable_windows.push(window),
            Ok(target) => windows_blocked_by_token.push(json!({"window": window, "token": target})),
            Err(error) => {
                windows_blocked_by_token.push(json!({"window": window, "error": error.to_string()}))
            }
        }
    }
    let report = json!({
        "version": env!("MOON_VERSION"),
        "session": runtime::session_id()?,
        "token": token,
        "config_path": config_path(options),
        "config_valid": config.is_ok(),
        "config_error": config.err().map(|e| format!("{e:#}")),
        "competing_managers": competing_managers()?,
        "monitors": platform::monitors()?,
        "manageable_windows": manageable_windows,
        "windows_blocked_by_token": windows_blocked_by_token,
        "window_metadata_errors": window_metadata_errors,
        "resources": runtime::resource_stats()?,
        "journal_exists": journal::default_path().exists(),
        "uiaccess_build": cfg!(feature = "uiaccess"),
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(test)]
#[test]
fn queued_desktop_edits_expire_but_queries_and_lifecycle_remain_available() {
    use moon_core::protocol::{LifecycleAction, RequestAction};
    let config = moon_core::config::Config::default();
    let old = Instant::now();
    let resumed = old + Duration::from_millis(2);
    let edit =
        RequestAction::Command { commands: vec!["workspace 2".into()], expected_focus: None };
    for action in [
        RequestAction::Query { query: "stats".into() },
        RequestAction::Subscribe {},
        RequestAction::Lifecycle { action: LifecycleAction::Exit },
        RequestAction::Command { commands: vec!["restore".into()], expected_focus: None },
    ] {
        assert!(accepts_desktop_request(&config, &action, false, old, resumed));
    }
    assert!(!accepts_desktop_request(&config, &edit, false, old, old));
    assert!(!accepts_desktop_request(&config, &edit, true, old, resumed));
    assert!(accepts_desktop_request(&config, &edit, true, resumed, resumed));
}

#[test]
fn workspace_handoff_respects_external_focus_and_guards_close_until_activation() {
    let old = WindowId(1);
    let new = WindowId(2);
    let sibling = WindowId(3);
    let external = WindowId(4);
    assert!(handoff_may_focus(Some(old), Some(old), new, |_| false));
    assert!(handoff_may_focus(Some(sibling), Some(old), new, |id| id == sibling));
    assert!(!handoff_may_focus(Some(external), Some(old), new, |_| false));
    assert!(!handoff_may_focus(None, Some(old), new, |_| true));
    assert!(!handoff_may_focus(None, None, new, |_| true));
    assert!(check_close_foreground(new, Some(old)).is_err());
    assert!(check_close_foreground(new, Some(external)).is_err());
    assert!(check_close_foreground(new, Some(new)).is_ok());
}

#[cfg(test)]
#[test]
fn a_delayed_dialog_resize_can_be_observed_again_after_an_early_location_event() {
    let opening = Rect::new(68, 80, 380, 241);
    let compact = Rect::new(68, 80, 288, 183);
    assert!(!dialog_size_changed(opening, opening, None));
    assert!(dialog_size_changed(compact, opening, None));
    assert!(!dialog_size_changed(compact, compact, None));
    assert!(!dialog_size_changed(compact, opening, Some(Duration::from_millis(30))));
    assert!(dialog_size_changed(compact, opening, Some(Duration::from_secs(2))));
    assert!(!dialog_size_changed(Rect::default(), opening, None));
}

#[cfg(test)]
#[test]
fn coalescing_preserves_close_and_reopen_order_for_reused_handles() {
    let id = WindowId(42);
    let other = WindowId(17);
    let create = (id, 0x8000);
    let destroy = (id, 0x8001);
    let hide = (id, 0x8003);
    let show = (id, 0x8002);
    let location = (other, 0x800b);
    let mut pending = vec![show, location, hide, destroy, create, location, show];
    assert_eq!(
        coalesced_window_events(&mut pending).collect::<Vec<_>>(),
        [hide, destroy, create, location, show]
    );
    assert!(pending.is_empty());
}

#[cfg(test)]
mod background_tests {
    use super::*;

    #[test]
    fn launch_failure_logs_context_and_preserves_windows_error() {
        let mut log = Vec::new();
        let failure: Result<()> =
            Err(std::io::Error::from_raw_os_error(740)).context("spawn background Moon process");
        let error = record_background_launch(&mut log, failure).unwrap_err();
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(740));
        let text = String::from_utf8(log).unwrap();
        assert!(text.contains("background launch failed: spawn background Moon process"));
        assert!(text.contains("740"));
    }

    #[test]
    fn unavailable_log_does_not_replace_launch_failure() {
        struct Unavailable;
        impl Write for Unavailable {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let failure: Result<()> = Err(std::io::Error::from_raw_os_error(740).into());
        let error = record_background_launch(&mut Unavailable, failure).unwrap_err();
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(740));
    }
}

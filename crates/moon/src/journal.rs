//! Write-ahead recovery record. Persisted before the first effect on any window.
mod layouts;
use anyhow::{Context, Result, bail};
use layouts::Layouts;
use moon_core::{geometry::Rect, ids::WindowId};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

const JOURNAL_VERSION: u32 = 1;
const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;
const MAX_WORKSPACE_HISTORY_BYTES: u64 = 1024 * 1024;
type AppWorkspaces = BTreeMap<String, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OriginalWindow {
    pub id: WindowId,
    pub process_id: u32,
    pub process_birth: u64,
    pub rect: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog_owner: Option<WindowId>,
    #[cfg(windows)]
    #[serde(default)]
    pub native: Option<moon_win::platform::OriginalPlacement>,
}

impl OriginalWindow {
    pub fn saved_tile(
        &self,
        world: &moon_core::world::World,
    ) -> Option<moon_core::world::Placement> {
        let window = world.windows.get(&self.id)?;
        if window.info.process_id != self.process_id
            || window.floating
            || world.game_protected(self.id)
        {
            return None;
        }
        // Paused and minimized worlds suppress effects, but keep the tile's slot.
        // Its rectangle is evidence only when the dialog still matches it.
        let mut preview;
        let layout = if world.paused || window.suspended {
            preview = world.clone();
            preview.paused = false;
            preview.windows.get_mut(&self.id)?.suspended = false;
            &preview
        } else {
            world
        };
        layout.plan().placements.into_iter().find(|p| p.id == self.id)
    }
}

#[cfg(windows)]
impl OriginalWindow {
    pub fn release_managed_prompt(
        &self,
        tile: Option<&moon_core::world::Placement>,
        pending: bool,
    ) -> Result<()> {
        use moon_win::{platform, runtime};
        let id = self.id;
        if let Some(tile) = tile
            && !self.rect.is_empty()
            && let Some(owner) = platform::modal_owner(id)
        {
            platform::release_tiled_dialog_if(
                id,
                self.rect,
                self.native.as_ref().map(|placement| placement.normal),
                tile.rect,
                pending,
                || {
                    platform::process_id(id) == self.process_id
                        && platform::modal_owner(id) == Some(owner)
                },
            )?;
        }
        if platform::process_id(id) == self.process_id
            && runtime::process_matches(self.process_id, self.process_birth)?
        {
            self.release_prompt()?;
        }
        Ok(())
    }

    /// A previous Moon version may have parked or shell-cloaked a native prompt.
    /// Release only Moon's visibility and border effects, without showing or
    /// activating a prompt that the application has already dismissed.
    pub fn release_prompt(&self) -> Result<()> {
        use moon_win::platform;
        let id = self.id;
        let was_parked = |r: Rect| r.x <= -30_000 && r.y <= -30_000;
        if platform::is_minimized(id) {
            if let Some(native) = &self.native {
                platform::restore_minimized_dialog(id, native.normal)?;
            }
        } else if self.dialog_owner.is_some() || was_parked(platform::window_rect(id)?) {
            // The park and restore messages are queued on the same UI thread.
            // Even a quick switch back must put the restore *after* the park.
            platform::move_dialog(id, self.rect.x, self.rect.y)?;
            let deadline = std::time::Instant::now() + Duration::from_millis(120);
            while was_parked(platform::window_rect(id)?) {
                if std::time::Instant::now() >= deadline {
                    bail!("dialog {id} has not yet acknowledged its restored position");
                }
                thread::sleep(Duration::from_millis(4));
            }
        }
        // A companion record only owns the offscreen move. Its owner and the
        // OS retain any inherited cloak and border, including after a crash.
        if self.dialog_owner.is_some() {
            return Ok(());
        }
        platform::release_recovery_cloak(id)?;
        Ok(platform::set_border_color(id, self.native.as_ref().and_then(|p| p.border_color))?)
    }
}

/// The previous manager remains available for recovery until the successor
/// is ready. Process creation times protect against recycled IDs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateHandoff {
    pub version: String,
    pub successor_birth: u64,
    pub previous: u32,
    pub previous_birth: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Journal {
    pub version: u32,
    pub owner: u32,
    pub owner_birth: u64,
    pub successor: Option<u32>,
    /// Set by the previous owner until the new manager has a working desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopting_update: Option<UpdateHandoff>,
    pub windows: BTreeMap<WindowId, OriginalWindow>,
    pub world: serde_json::Value,
    #[serde(skip)]
    pub app_workspaces: Arc<AppWorkspaces>,
    #[serde(skip)]
    pub saved_layouts: Arc<Layouts>,
    #[cfg(windows)]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_overrides: crate::gaming::Overrides,
}

impl Journal {
    pub fn new(owner_birth: u64) -> Self {
        Self {
            version: JOURNAL_VERSION,
            owner: std::process::id(),
            owner_birth,
            successor: None,
            adopting_update: None,
            windows: BTreeMap::new(),
            world: serde_json::Value::Null,
            app_workspaces: Arc::default(),
            saved_layouts: Arc::default(),
            #[cfg(windows)]
            game_overrides: Default::default(),
        }
    }

    pub fn is_update_successor(
        &self,
        parent: u32,
        birth: u64,
        child: u32,
        child_birth: u64,
        version: &str,
    ) -> bool {
        self.owner == parent
            && self.owner_birth == birth
            && self.successor == Some(child)
            && self.adopting_update.as_ref().is_some_and(|handoff| {
                handoff.version == version
                    && handoff.successor_birth == child_birth
                    && handoff.previous == parent
                    && handoff.previous_birth == birth
            })
    }

    pub fn restart_world(&self) -> Result<moon_core::world::World> {
        let mut saved: moon_core::world::World =
            serde_json::from_value(self.world.clone()).context("read restart state")?;
        saved.config.remove_retired_workspace_commands();
        saved.config.validate().map_err(anyhow::Error::msg)?;
        saved.check().map_err(anyhow::Error::msg)?;
        saved.return_borrow();
        Ok(saved)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let file = File::open(path)
            .with_context(|| format!("open recovery journal {}", path.display()))?;
        let mut content = Vec::new();
        file.take(MAX_JOURNAL_BYTES + 1).read_to_end(&mut content)?;
        if content.len() as u64 > MAX_JOURNAL_BYTES {
            bail!("recovery journal exceeds 16 MiB");
        }
        let journal: Self = serde_json::from_slice(&content).context("parse recovery journal")?;
        if journal.version != JOURNAL_VERSION {
            bail!("unsupported recovery journal version {}", journal.version);
        }
        Ok(journal)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let content = serde_json::to_vec(self)?;
        if content.len() as u64 > MAX_JOURNAL_BYTES {
            bail!("recovery journal exceeds 16 MiB");
        }
        save_atomic(path, &content)
    }
}

pub(crate) fn save_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let parent = path.parent().context("state file has no parent directory")?;
    fs::create_dir_all(parent)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    publish_file(&tmp, path)
}

fn publish_file(tmp: &Path, path: &Path) -> Result<()> {
    #[cfg(windows)]
    moon_win::runtime::atomic_replace(tmp, path)?;
    #[cfg(not(windows))]
    fs::rename(tmp, path)?;
    Ok(())
}

/// A durable ordered suffix for either preference store when another session
/// holds the lock. Readers see only published, fully synchronized updates.
struct PendingFiles {
    directory: PathBuf,
    last_sequence: u64,
}

impl PendingFiles {
    fn new(path: &Path) -> Self {
        Self { directory: path.with_extension("pending"), last_sequence: 0 }
    }

    fn files(&self) -> Result<Vec<(u64, PathBuf)>> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(sequence) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            if sequence.len() == 16
                && let Ok(sequence) = u64::from_str_radix(sequence, 16)
                && entry.file_type()?.is_file()
            {
                files.push((sequence, entry.path()));
            }
        }
        files.sort_unstable();
        Ok(files)
    }

    fn merged_through(&self) -> Result<u64> {
        let mut file = match File::open(self.directory.join("merged-through")) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = [0u8; 8];
        file.read_exact(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn defer(&mut self, contents: &[u8]) -> Result<()> {
        let directory = &self.directory;
        fs::create_dir_all(directory)?;
        let mut sequence = self.last_sequence.max(self.merged_through()?);
        loop {
            sequence = sequence.checked_add(1).context("workspace history sequence exhausted")?;
            let dest = directory.join(format!("{sequence:016x}.json"));
            if dest.try_exists()? {
                continue;
            }
            let stage = dest.with_extension("tmp");
            // Reserve a name even when different machines share this config or a
            // previous writer crashed. A partial file is never visible to readers.
            let mut file = match File::create_new(&stage) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            };
            // A merger may have retired this sequence since our first read. Its
            // watermark is durable before it frees any name. A failed new write
            // leaves only an ignored reservation, so later writers cannot fill a
            // gap before an already published update.
            let retired = self.merged_through()?;
            if sequence <= retired || dest.try_exists()? {
                drop(file);
                fs::remove_file(&stage)?;
                sequence = sequence.max(retired);
                continue;
            }
            file.write_all(contents)?;
            file.sync_all()?;
            drop(file);
            publish_file(&stage, &dest)?;
            self.last_sequence = sequence;
            return Ok(());
        }
    }

    fn retire(&self, files: Vec<(u64, PathBuf)>) -> Result<()> {
        let Some(&(highest, _)) = files.last() else { return Ok(()) };
        if highest > self.merged_through()? {
            save_atomic(&self.directory.join("merged-through"), &highest.to_le_bytes())?;
        }
        // If interrupted midway, replaying the remaining suffix produces the same result.
        for (_, file) in files {
            fs::remove_file(file)?;
        }
        Ok(())
    }
}

pub struct WorkspaceHistory {
    path: PathBuf,
    pub saved: Arc<AppWorkspaces>,
    pub layouts: Arc<Layouts>,
    retry: bool,
    pending: PendingFiles,
    layout_pending: PendingFiles,
    retry_layouts: bool,
}

impl WorkspaceHistory {
    pub fn open(path: PathBuf) -> Self {
        let mut history = Self {
            pending: PendingFiles::new(&path),
            layout_pending: PendingFiles::new(&path.with_extension("layouts.json")),
            retry_layouts: false,
            path,
            layouts: Arc::default(),
            saved: Arc::default(),
            retry: false,
        };
        history.layouts = Arc::new(history.open_layouts().unwrap_or_else(|error| {
            eprintln!("moon: read workspace layouts: {error:#}");
            layouts::read(&history.path.with_extension("layouts.json")).unwrap_or_default()
        }));
        let opened = (|| -> Result<AppWorkspaces> {
            let mut pending = history.pending.files()?;
            if pending.is_empty() {
                return read_app_workspaces(&history.path);
            }
            history.pending.last_sequence = pending.last().unwrap().0;
            history.retry = true;
            if let Some(_lock) = history.try_lock()? {
                let merged = history.merge_pending()?;
                history.retry = false;
                return Ok(merged);
            }
            // Another session can finish merging between directory enumeration and
            // reading a delta. Its replacement base always precedes its first deletion.
            for _ in 0..3 {
                if let Some(values) = history.read_snapshot(&pending)? {
                    return Ok(values);
                }
                pending = history.pending.files()?;
            }
            // With sustained concurrent merges use one complete, newly published
            // base. Any outstanding delta remains durable for the worker to retry.
            read_app_workspaces(&history.path)
        })();
        match opened {
            Ok(saved) => history.saved = Arc::new(saved),
            Err(error) => {
                eprintln!("moon: read app workspace history {}: {error:#}", history.path.display());
                history.saved = Arc::new(read_app_workspaces(&history.path).unwrap_or_default());
            }
        }
        history
    }

    fn read_snapshot(&self, files: &[(u64, PathBuf)]) -> Result<Option<AppWorkspaces>> {
        let mut values = read_app_workspaces(&self.path)?;
        for (_, file) in files {
            let Some(changes) = read_workspace_file(file)? else { return Ok(None) };
            values.extend(changes);
        }
        Ok(Some(values))
    }

    fn try_lock(&self) -> Result<Option<File>> {
        let parent = self.path.parent().context("app workspace history has no parent directory")?;
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn defer(&mut self, changes: &AppWorkspaces) -> Result<()> {
        self.pending.defer(&workspace_bytes(changes)?)
    }

    fn merge_pending(&self) -> Result<AppWorkspaces> {
        let files = self.pending.files()?;
        let mut merged = read_app_workspaces(&self.path)?;
        if !files.is_empty() {
            for (_, file) in &files {
                merged.extend(read_app_workspaces(file)?);
            }
            save_app_workspaces(&self.path, &merged)?;
            self.pending.retire(files)?;
        }
        Ok(merged)
    }

    fn save_changes(&mut self, updated: &Arc<AppWorkspaces>) -> Result<()> {
        if !self.retry && self.saved == *updated {
            return Ok(());
        }
        let changes: AppWorkspaces = updated
            .iter()
            .filter(|(app, name)| self.saved.get(*app) != Some(*name))
            .map(|(app, name)| (app.clone(), name.clone()))
            .collect();
        let lock = self.try_lock()?;
        if lock.is_none() {
            if !changes.is_empty() {
                self.defer(&changes)?;
                self.retry = true;
            }
            self.saved = updated.clone();
            return Ok(());
        }
        let pending = self.pending.files()?;
        if !changes.is_empty() {
            if pending.is_empty() {
                let mut merged = read_app_workspaces(&self.path)?;
                merged.extend(changes);
                save_app_workspaces(&self.path, &merged)?;
            } else {
                self.defer(&changes)?;
                self.retry = true;
            }
        }
        self.saved = updated.clone();
        if self.retry || !pending.is_empty() {
            self.merge_pending()?;
            self.retry = false;
        }
        Ok(())
    }
}

fn save_app_workspaces(path: &Path, values: &AppWorkspaces) -> Result<()> {
    save_atomic(path, &workspace_bytes(values)?)
}

fn workspace_bytes(values: &AppWorkspaces) -> Result<Vec<u8>> {
    let contents = serde_json::to_vec(values)?;
    if contents.len() as u64 > MAX_WORKSPACE_HISTORY_BYTES {
        bail!("app workspace history exceeds 1 MiB");
    }
    Ok(contents)
}

fn read_app_workspaces(path: &Path) -> Result<AppWorkspaces> {
    Ok(read_workspace_file(path)?.unwrap_or_default())
}

fn read_workspace_file(path: &Path) -> Result<Option<AppWorkspaces>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let mut content = Vec::new();
    file.take(MAX_WORKSPACE_HISTORY_BYTES + 1).read_to_end(&mut content)?;
    if content.len() as u64 > MAX_WORKSPACE_HISTORY_BYTES {
        bail!("app workspace history exceeds 1 MiB");
    }
    serde_json::from_slice(&content)
        .map(Some)
        .with_context(|| format!("parse app workspace history {}", path.display()))
}

#[derive(Default)]
struct WriterState {
    pending: Option<(u64, Journal)>,
    submitted: u64,
    completed: u64,
    stopping: bool,
    error: Option<String>,
}

/// One active write and at most one pending snapshot. Original-window changes
/// require submit + flush before native effects; ordinary world checkpoints may
/// coalesce. Drop joins the worker before callers remove the recovery journal.
pub struct JournalWriter {
    state: Arc<(Mutex<WriterState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl JournalWriter {
    pub fn start(path: PathBuf, mut history: Option<WorkspaceHistory>) -> Result<Self> {
        let mut history_error = false;
        let mut layout_error = false;
        let mut layouts =
            history.as_ref().map_or_else(Arc::default, |history| history.layouts.clone());
        let retry = history.as_ref().is_some_and(|history| history.retry || history.retry_layouts);
        let mut desired =
            history.as_ref().map_or_else(Arc::default, |history| history.saved.clone());
        Self::worker(retry, move |checkpoint| {
            if let Some(journal) = checkpoint {
                journal.save(&path)?;
                desired = journal.app_workspaces;
                layouts = journal.saved_layouts;
            }
            if let Some(history) = &mut history {
                match history.save_changes(&desired) {
                    Ok(()) => history_error = false,
                    Err(error) if !history_error => {
                        eprintln!(
                            "moon: save app workspace history {}: {error:#}",
                            history.path.display()
                        );
                        history_error = true;
                    }
                    Err(_) => {}
                }
                // A layout sidecar is an optional preference. Its failure must
                // never prevent restoration or make a journal checkpoint fail.
                let retry_layout = match history.save_layouts(&layouts) {
                    Ok(retry) => {
                        layout_error = false;
                        retry
                    }
                    Err(error) => {
                        if !layout_error {
                            eprintln!("moon: save workspace layouts: {error:#}");
                            layout_error = true;
                        }
                        true
                    }
                };
                return Ok(history.retry || history_error || retry_layout);
            }
            Ok(false)
        })
    }

    #[cfg(test)]
    fn spawn(mut save: impl FnMut(Journal) -> Result<()> + Send + 'static) -> Result<Self> {
        Self::worker(false, move |checkpoint| {
            save(checkpoint.expect("test writer only receives submitted checkpoints"))?;
            Ok(false)
        })
    }

    fn worker(
        mut retry: bool,
        mut save: impl FnMut(Option<Journal>) -> Result<bool> + Send + 'static,
    ) -> Result<Self> {
        let state = Arc::new((Mutex::new(WriterState::default()), Condvar::new()));
        let shared = state.clone();
        let worker = thread::Builder::new().name("moon-journal".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                loop {
                    let checkpoint = {
                        let (lock, wake) = &*shared;
                        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
                        while state.pending.is_none() && !state.stopping {
                            if retry {
                                let (next, timeout) = wake
                                    .wait_timeout(state, Duration::from_secs(1))
                                    .unwrap_or_else(|error| error.into_inner());
                                state = next;
                                if timeout.timed_out() {
                                    break;
                                }
                            } else {
                                state = wake.wait(state).unwrap_or_else(|error| error.into_inner());
                            }
                        }
                        if state.stopping {
                            return;
                        }
                        state.pending.take()
                    };
                    let sequence = checkpoint.as_ref().map(|(sequence, _)| *sequence);
                    let result = save(checkpoint.map(|(_, journal)| journal));
                    let (lock, wake) = &*shared;
                    let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
                    match result {
                        Ok(again) => {
                            retry = again;
                            if let Some(sequence) = sequence {
                                state.completed = sequence;
                            }
                        }
                        Err(error) => {
                            state.error = Some(format!("journal checkpoint failed: {error:#}"));
                            state.pending = None;
                            state.stopping = true;
                        }
                    }
                    wake.notify_all();
                }
            }));
            if result.is_err() {
                let (lock, wake) = &*shared;
                let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
                state.error = Some("journal checkpoint worker panicked".into());
                state.pending = None;
                state.stopping = true;
                wake.notify_all();
            }
        })?;
        Ok(Self { state, worker: Some(worker) })
    }

    pub fn submit(&self, journal: Journal) -> Result<()> {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        Self::check_state(&state)?;
        state.submitted = state.submitted.checked_add(1).context("journal sequence exhausted")?;
        state.pending = Some((state.submitted, journal));
        wake.notify_all();
        Ok(())
    }

    pub fn flush(&self) -> Result<()> {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        let target = state.submitted;
        loop {
            Self::check_state(&state)?;
            if state.completed >= target {
                return Ok(());
            }
            state = wake.wait(state).unwrap_or_else(|error| error.into_inner());
        }
    }

    pub fn check(&self) -> Result<()> {
        let (lock, _) = &*self.state;
        Self::check_state(&lock.lock().unwrap_or_else(|error| error.into_inner()))
    }

    fn check_state(state: &WriterState) -> Result<()> {
        if let Some(error) = &state.error {
            bail!("{error}");
        }
        if state.stopping {
            bail!("journal checkpoint worker has stopped");
        }
        Ok(())
    }
}

impl Drop for JournalWriter {
    fn drop(&mut self) {
        let (lock, wake) = &*self.state;
        {
            let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
            state.stopping = true;
            state.pending = None;
            wake.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(windows)]
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("moon-local"))
        .join("moon")
}

#[cfg(windows)]
pub fn default_path() -> PathBuf {
    let session = moon_win::runtime::session_id().expect("current process has a Windows session");
    data_dir().join(format!("journal-v1-session{session}.json"))
}

#[cfg(windows)]
pub fn restore(path: &Path, force: bool) -> Result<usize> {
    use moon_win::{platform, runtime};
    if !path.exists() {
        return Ok(0);
    }
    let mut journal = Journal::read(path)?;
    if !force && runtime::process_matches(journal.owner, journal.owner_birth)? {
        bail!("moon is still running; use `moon exit` before restoring its windows");
    }
    // Original placements predate game recognition. Keep an application's
    // current native fullscreen frame when Moon exits or the watchdog recovers.
    let games: moon_core::gaming::Games = journal
        .world
        .get("games")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let saved_json = &journal.world;
    let saved_windows = saved_json.get("windows");
    let saved_layout = std::cell::OnceCell::new();
    let mut restored = 0;
    let mut failures = Vec::new();
    journal.windows.retain(|_, window| {
        if platform::process_id(window.id) != window.process_id {
            return false;
        }
        match runtime::process_matches(window.process_id, window.process_birth) {
            Ok(false) => return false,
            Ok(true) => {}
            Err(error) => {
                failures.push(format!("{}: cannot verify process identity: {error}", window.id));
                return true;
            }
        }
        if !platform::can_manage_process(window.process_id) {
            failures.push(format!(
                "{}: restoration requires the signed UIAccess installation or matching integrity",
                window.id
            ));
            return true;
        }
        let game_owns_frame = games.sessions.get(&window.id).is_some_and(|game| {
            game.process_id == window.process_id && game.process_birth == window.process_birth
        }) && !saved_windows
            .and_then(|ws| ws.get(window.id.0.to_string()))
            .and_then(|w| w.get("fullscreen"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
            && platform::fullscreen_monitor(window.id).ok().flatten().is_some();
        let result = if window.dialog_owner.is_some() {
            window.release_prompt()
        } else if let Some(role) = platform::native_prompt(window.id) {
            let tile = if role == platform::NativePrompt::OwnedDialog
                && saved_windows.is_some_and(|ws| ws.get(window.id.0.to_string()).is_some())
            {
                // A partial or older world can still recover its native originals.
                saved_layout
                    .get_or_init(|| {
                        let mut world =
                            serde_json::from_value::<moon_core::world::World>(saved_json.clone())
                                .ok()?;
                        world.config.remove_retired_workspace_commands();
                        world.config.validate().ok()?;
                        world.check().ok()?;
                        Some(world)
                    })
                    .as_ref()
                    .and_then(|w| window.saved_tile(w))
            } else {
                None
            };
            window.release_managed_prompt(tile.as_ref(), false)
        } else if game_owns_frame {
            platform::set_border_color(
                window.id,
                window.native.as_ref().and_then(|p| p.border_color),
            )
            .map_err(Into::into)
        } else if let Some(native) = &window.native {
            platform::restore_placement(window.id, native).map_err(Into::into)
        } else {
            platform::restore(window.id, window.rect).map_err(Into::into)
        };
        match result {
            Ok(()) => {
                restored += 1;
                false
            }
            Err(error) => {
                failures.push(format!("{}: {error}", window.id));
                true
            }
        }
    });
    if failures.is_empty() {
        fs::remove_file(path)?;
    } else {
        journal.save(path)?;
        bail!("restored {restored} windows; recovery remains for {}", failures.join(", "));
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    fn handoff() -> UpdateHandoff {
        UpdateHandoff {
            version: "new".to_owned(),
            successor_birth: 777,
            previous: std::process::id(),
            previous_birth: 123,
        }
    }

    #[test]
    fn update_adoption_requires_exact_owners_and_release() {
        let mut record = Journal::new(123);
        let pid = record.owner;
        let previous = serde_json::to_value(&record).unwrap();
        assert!(previous.get("adopting_update").is_none());
        let old: Journal = serde_json::from_value(previous).unwrap();
        assert!(!old.is_update_successor(pid, 123, 55, 777, "new"));
        record.successor = Some(55);
        assert!(!record.is_update_successor(pid, 123, 55, 777, "new"));
        record.adopting_update = Some(handoff());
        let restored: Journal =
            serde_json::from_value(serde_json::to_value(record).unwrap()).unwrap();
        assert!(restored.is_update_successor(pid, 123, 55, 777, "new"));
        assert!(!restored.is_update_successor(pid, 123, 54, 777, "new"));
        assert!(!restored.is_update_successor(pid, 123, 55, 776, "new"));
        assert!(!restored.is_update_successor(pid, 124, 55, 777, "new"));
        assert!(!restored.is_update_successor(pid.wrapping_add(1), 123, 55, 777, "new"));
        assert!(!restored.is_update_successor(pid, 123, 55, 777, "old"));
        assert!(restored.restart_world().is_err());
        let mut wrong_owner = restored;
        wrong_owner.adopting_update.as_mut().unwrap().previous_birth += 1;
        assert!(!wrong_owner.is_update_successor(pid, 123, 55, 777, "new"));
    }

    #[test]
    fn update_checkpoint_preserves_hidden_splits_floating_frames_and_focus() {
        use moon_core::{
            command::Command,
            config::Config,
            geometry::Axis,
            ids::MonitorId,
            world::{self, Event, Monitor, WindowInfo, World},
        };
        let bounds = Rect::new(0, 0, 1920, 1080);
        let monitor = Monitor {
            id: MonitorId(1),
            name: "Monitor".into(),
            bounds,
            work_area: bounds,
            scale: 1.0,
        };
        let mut live = World::new(Config::default(), vec![monitor]).unwrap();
        let second = live.workspaces[1].name.clone();
        let mut apply = |event| live = world::reduce(&live, event).unwrap().world;
        let add = |id| {
            Event::WindowAdded(WindowInfo {
                id: WindowId(id),
                process_id: 7,
                process: format!("editor{id}"),
                class: "Document".into(),
                title: String::new(),
                rect: Rect::new(85, 125, 400, 350),
                monitor: MonitorId(1),
            })
        };
        apply(add(1));
        apply(add(2));
        apply(Event::Command(Command::Resize { axis: Axis::Horizontal, delta: 0.12 }));
        apply(Event::Command(Command::Direction(Axis::Vertical)));
        apply(add(3));
        apply(Event::Command(Command::Workspace(second)));
        apply(add(4));
        apply(add(5));
        apply(Event::Command(Command::SetFloating));

        let mut checkpoint = Journal::new(123);
        checkpoint.successor = Some(70);
        checkpoint.adopting_update = Some(handoff());
        checkpoint.world = serde_json::to_value(&live).unwrap();
        let record: Journal =
            serde_json::from_slice(&serde_json::to_vec(&checkpoint).unwrap()).unwrap();
        let restored = record.restart_world().unwrap();
        // Tree serialization compacts internal node indices. The serialized
        // structure includes every ordered split, weight, hint and window ID.
        assert_eq!(
            serde_json::to_value(&restored.workspaces).unwrap(),
            serde_json::to_value(&live.workspaces).unwrap()
        );
        assert_eq!(restored.windows, live.windows);
        assert_eq!(restored.active, live.active);
        assert_eq!(restored.focused, live.focused);
        assert_eq!(restored.active_monitor, live.active_monitor);
        let plan = restored.plan();
        assert_eq!(plan.placements, live.plan().placements);
        assert!(plan.placements.iter().any(|p| p.visible && p.floating));
        assert_eq!(plan.placements.iter().filter(|p| !p.visible).count(), 3);

        // A checkpoint can be taken while a borrowed window is visible.
        // Restart must close the temporary split without rewriting either tree.
        let guest = world::reduce(
            &live,
            Event::WindowAction {
                id: WindowId(2),
                action: moon_core::command::WindowAction::Borrow,
            },
        )
        .unwrap()
        .world;
        assert!(guest.borrowed.is_some());
        checkpoint.world = serde_json::to_value(&guest).unwrap();
        let returned = checkpoint.restart_world().unwrap();
        assert!(returned.borrowed.is_none());
        returned.check().unwrap();
        assert_eq!(returned.plan(), live.plan());
        // App history is persisted independently of this journal.
        assert_eq!(guest.app_workspaces, live.app_workspaces);
        assert_eq!(returned.app_workspaces, restored.app_workspaces);
    }

    #[test]
    fn a_sleeping_tile_can_be_identified_without_resuming_its_world() {
        use moon_core::{
            config::Config,
            ids::MonitorId,
            world::{self, Event, Monitor, WindowInfo, World},
        };
        let bounds = Rect::new(0, 0, 1280, 800);
        let monitor = Monitor {
            id: MonitorId(1),
            name: "Monitor".into(),
            bounds,
            work_area: bounds,
            scale: 1.0,
        };
        let world = World::new(Config::default(), vec![monitor]).unwrap();
        let id = WindowId(45);
        let mut original = OriginalWindow {
            id,
            process_id: 7,
            process_birth: 5,
            rect: Rect::new(40, 80, 340, 290),
            dialog_owner: None,
            #[cfg(windows)]
            native: None,
        };
        let info = WindowInfo {
            id,
            process_id: 7,
            process: "editor".into(),
            class: "Document".into(),
            title: String::new(),
            rect: original.rect,
            monitor: MonitorId(1),
        };
        let w = world::reduce(&world, Event::WindowAdded(info)).unwrap().world;
        let tile = original.saved_tile(&w).unwrap();
        let mut paused =
            world::reduce(&w, Event::WindowSuspended { id, suspended: true }).unwrap().world;
        paused.paused = true;
        assert_eq!(original.saved_tile(&paused), Some(tile.clone()));
        let mut record = Journal::new(1);
        record.world = serde_json::to_value(&paused).unwrap();
        let restored = record.restart_world().unwrap();
        assert_eq!(restored.workspaces, paused.workspaces);
        assert_eq!(restored.active, paused.active);
        assert_eq!(restored.focused, paused.focused);
        assert_eq!(original.saved_tile(&restored), Some(tile));
        assert!(paused.paused && paused.windows[&id].suspended);
        original.process_id += 1;
        assert!(original.saved_tile(&paused).is_none());
    }

    fn checkpoint(revision: u64) -> Journal {
        let mut journal = Journal::new(42);
        journal.world = serde_json::json!({"revision":revision});
        journal
    }

    #[test]
    fn checkpoint_barrier_persists_latest_snapshot_before_returning() {
        let directory =
            std::env::temp_dir().join(format!("moon-journal-barrier-{}", std::process::id()));
        let path = directory.join("journal.json");
        let writer = JournalWriter::start(path.clone(), None).unwrap();
        writer.flush().unwrap();
        writer.submit(checkpoint(1)).unwrap();
        writer.submit(checkpoint(2)).unwrap();
        writer.flush().unwrap();
        writer.check().unwrap();
        assert_eq!(Journal::read(&path).unwrap().world["revision"], 2);
        drop(writer);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn app_history_survives_recovery_cleanup_and_merges_session_changes() {
        let directory =
            std::env::temp_dir().join(format!("moon-workspace-history-{}", std::process::id()));
        let path = directory.join("history.json");
        let first_journal = directory.join("session1.json");
        let second_journal = directory.join("session2.json");
        let first =
            JournalWriter::start(first_journal.clone(), Some(WorkspaceHistory::open(path.clone())))
                .unwrap();
        let second = JournalWriter::start(
            second_journal.clone(),
            Some(WorkspaceHistory::open(path.clone())),
        )
        .unwrap();

        let mut reader = checkpoint(1);
        Arc::make_mut(&mut reader.app_workspaces).insert("reader".into(), "2".into());
        let mut editor = checkpoint(1);
        Arc::make_mut(&mut editor.app_workspaces).insert("editor".into(), "7".into());
        first.submit(reader.clone()).unwrap();
        second.submit(editor).unwrap();
        first.flush().unwrap();
        second.flush().unwrap();
        Arc::make_mut(&mut reader.app_workspaces).insert("reader".into(), "4".into());
        first.submit(reader).unwrap();
        first.flush().unwrap();
        assert!(Journal::read(&first_journal).unwrap().app_workspaces.is_empty());
        drop(first);
        drop(second);
        fs::remove_file(first_journal).unwrap();
        fs::remove_file(second_journal).unwrap();

        let reopened = WorkspaceHistory::open(path);
        assert_eq!(reopened.saved.len(), 2);
        assert_eq!(reopened.saved["reader"], "4");
        assert_eq!(reopened.saved["editor"], "7");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn history_lock_allows_recovery_save_and_exit_and_pending_changes_survive_restart() {
        use std::process::{Command, Stdio};
        const LOCK_OWNER: &str = "MOON_TEST_WORKSPACE_HISTORY_LOCK_OWNER";
        const TEST_NAME: &str = "journal::tests::history_lock_allows_recovery_save_and_exit_and_pending_changes_survive_restart";
        if let Some(directory) = std::env::var_os(LOCK_OWNER) {
            let directory = PathBuf::from(directory);
            let path = directory.join("history.json");
            let lock = File::create_new(directory.join("history.lock")).unwrap();
            lock.lock().unwrap();
            let mut elsewhere = read_app_workspaces(&path).unwrap();
            File::create_new(directory.join("locked")).unwrap();
            // An exiting or panicking parent closes the pipe and releases the OS lock.
            std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
            elsewhere.insert("mail".into(), "9".into());
            save_app_workspaces(&path, &elsewhere).unwrap();
            return;
        }
        let directory = std::env::temp_dir()
            .join(format!("moon-history-contended-exit-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        let journal = directory.join("journal.json");
        let baseline = AppWorkspaces::from([("browser".into(), "1".into())]);
        save_app_workspaces(&path, &baseline).unwrap();
        let mut lock_owner = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(LOCK_OWNER, &directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !directory.join("locked").exists() {
            assert!(
                lock_owner.try_wait().unwrap().is_none(),
                "lock owner exited before acquiring the lock"
            );
            assert!(std::time::Instant::now() < deadline, "lock owner did not become ready");
            thread::sleep(Duration::from_millis(10));
        }

        let (done, finished) = mpsc::channel();
        let worker_path = path.clone();
        let worker_journal = journal.clone();
        let exiting = thread::spawn(move || {
            let history = WorkspaceHistory::open(worker_path);
            let mut state = checkpoint(1);
            state.app_workspaces = history.saved.clone();
            Arc::make_mut(&mut state.app_workspaces).insert("browser".into(), "2".into());
            let writer = JournalWriter::start(worker_journal.clone(), Some(history)).unwrap();
            writer.submit(state.clone()).unwrap();
            writer.flush().unwrap();
            state.world = serde_json::json!({"revision": 2});
            Arc::make_mut(&mut state.app_workspaces).insert("browser".into(), "1".into());
            Arc::make_mut(&mut state.app_workspaces).insert("editor".into(), "4".into());
            writer.submit(state).unwrap();
            writer.flush().unwrap();
            drop(writer);
            assert_eq!(Journal::read(&worker_journal).unwrap().world["revision"], 2);
            fs::remove_file(worker_journal).unwrap();
            done.send(()).unwrap();
        });
        let exited_while_locked = finished.recv_timeout(Duration::from_secs(5));
        if exited_while_locked.is_ok() {
            // A fresh launch while the lock is held can already route apps using the deltas.
            let reopened = WorkspaceHistory::open(path.clone());
            assert_eq!(reopened.saved["browser"], "1");
            assert_eq!(reopened.saved["editor"], "4");
        }
        drop(lock_owner.stdin.take());
        assert!(lock_owner.wait().unwrap().success());
        exiting.join().unwrap();
        exited_while_locked.expect("journal save and normal exit waited for workspace history");
        let reopened = WorkspaceHistory::open(path.clone());
        let persisted = read_app_workspaces(&path).unwrap();
        assert_eq!(persisted, *reopened.saved);
        assert_eq!(persisted["editor"], "4");
        assert_eq!(persisted["mail"], "9");
        assert_eq!(persisted["browser"], "1");
        assert!(reopened.pending.files().unwrap().is_empty());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn idle_writer_merges_deferred_history_after_unlock_without_another_checkpoint() {
        let directory = std::env::temp_dir()
            .join(format!("moon-history-contended-idle-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        let journal = directory.join("journal.json");
        let lock = File::create(directory.join("history.lock")).unwrap();
        lock.lock().unwrap();
        let desired = Arc::new(AppWorkspaces::from([("editor".into(), "4".into())]));
        let pending = path.with_extension("pending").join("0000000000000001.json");
        save_app_workspaces(&pending, &desired).unwrap();
        let reopened = WorkspaceHistory::open(path.clone());
        assert_eq!(reopened.saved, desired);
        let writer = JournalWriter::start(journal.clone(), Some(reopened)).unwrap();
        drop(lock);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while read_app_workspaces(&path).unwrap() != *desired {
            assert!(std::time::Instant::now() < deadline, "idle writer did not merge history");
            thread::sleep(Duration::from_millis(20));
        }
        drop(writer);
        assert!(!journal.exists(), "retry must not recreate a window recovery journal");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn concurrent_deltas_survive_failed_merge_and_incomplete_file_is_ignored() {
        let directory =
            std::env::temp_dir().join(format!("moon-history-replay-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        let history = WorkspaceHistory::open(path.clone());
        let first = AppWorkspaces::from([("reader".into(), "2".into())]);
        let second = AppWorkspaces::from([("editor".into(), "7".into())]);
        // A prior writer stopped during staging. Both publishers start at the same sequence.
        let pending = path.with_extension("pending");
        fs::create_dir(&pending).unwrap();
        fs::write(pending.join("0000000000000001.tmp"), b"{").unwrap();
        let mut first_writer = WorkspaceHistory::open(path.clone());
        let mut second_writer = WorkspaceHistory::open(path.clone());
        thread::scope(|scope| {
            let first = scope.spawn(|| first_writer.defer(&first));
            second_writer.defer(&second).unwrap();
            first.join().unwrap().unwrap();
        });
        let files = history.pending.files().unwrap();
        assert_eq!(files.len(), 2);
        fs::write(&path, b"invalid").unwrap();
        assert!(history.merge_pending().is_err());
        assert_eq!(history.pending.files().unwrap(), files);
        // Simulate interruption after publishing a repaired base and retiring the first
        // delta. Replaying the remainder is idempotent, including for an older-format base.
        let mut committed = first;
        committed.extend(second);
        save_app_workspaces(&path, &committed).unwrap();
        fs::remove_file(&files[0].1).unwrap();
        assert!(history.read_snapshot(&files).unwrap().is_none());
        assert_eq!(*WorkspaceHistory::open(path.clone()).saved, committed);
        assert!(history.pending.files().unwrap().is_empty());
        // A publisher whose local sequence predates the merge skips every retired slot.
        first_writer.pending.last_sequence = 0;
        first_writer.defer(&committed).unwrap();
        let next = history.pending.files().unwrap();
        assert!(next[0].0 > files[1].0);
        assert!(history.read_snapshot(&files).unwrap().is_none());
        assert_eq!(*WorkspaceHistory::open(path).saved, committed);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn history_io_errors_do_not_bypass_the_lock_or_fail_window_recovery() {
        let directory =
            std::env::temp_dir().join(format!("moon-history-error-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        let journal = directory.join("journal.json");
        fs::create_dir(path.with_extension("lock")).unwrap();
        let mut state = checkpoint(3);
        Arc::make_mut(&mut state.app_workspaces).insert("editor".into(), "4".into());
        let writer =
            JournalWriter::start(journal.clone(), Some(WorkspaceHistory::open(path.clone())))
                .unwrap();
        writer.submit(state).unwrap();
        writer.flush().unwrap();
        assert_eq!(Journal::read(&journal).unwrap().world["revision"], 3);
        assert!(!path.exists());
        assert!(!path.with_extension("pending").exists());
        fs::remove_dir(path.with_extension("lock")).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !path.exists() {
            assert!(std::time::Instant::now() < deadline, "history did not retry after I/O error");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(read_app_workspaces(&path).unwrap()["editor"], "4");
        drop(writer);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn pending_checkpoints_coalesce_while_an_older_write_is_in_flight() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let observed = writes.clone();
        let writer = JournalWriter::spawn(move |journal| {
            let revision = journal.world["revision"].as_u64().unwrap();
            if revision == 1 {
                entered_tx.send(())?;
                release_rx.recv()?;
            }
            observed.lock().unwrap().push(revision);
            Ok(())
        })
        .unwrap();
        writer.submit(checkpoint(1)).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        for revision in 2..=100 {
            writer.submit(checkpoint(revision)).unwrap();
        }
        release_tx.send(()).unwrap();
        writer.flush().unwrap();
        assert_eq!(*writes.lock().unwrap(), [1, 100]);
    }

    #[test]
    fn checkpoint_failure_reaches_barrier_health_and_future_submitters() {
        let writer = JournalWriter::spawn(|_| bail!("simulated disk full")).unwrap();
        writer.submit(checkpoint(1)).unwrap();
        for error in [
            writer.flush().unwrap_err(),
            writer.check().unwrap_err(),
            writer.submit(checkpoint(2)).unwrap_err(),
        ] {
            assert!(error.to_string().contains("simulated disk full"));
        }
    }

    #[test]
    fn checkpoint_worker_panic_wakes_the_barrier() {
        let writer = JournalWriter::spawn(|_| panic!("simulated checkpoint panic")).unwrap();
        writer.submit(checkpoint(1)).unwrap();
        assert!(writer.flush().unwrap_err().to_string().contains("worker panicked"));
    }

    #[test]
    fn dropping_writer_finishes_active_write_and_discards_pending_snapshot() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (stopped_tx, stopped_rx) = mpsc::channel();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let observed = writes.clone();
        let writer = JournalWriter::spawn(move |journal| {
            entered_tx.send(())?;
            release_rx.recv()?;
            observed.lock().unwrap().push(journal.world["revision"].as_u64().unwrap());
            Ok(())
        })
        .unwrap();
        writer.submit(checkpoint(1)).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        writer.submit(checkpoint(2)).unwrap();
        let shared = writer.state.clone();
        let dropping = thread::spawn(move || {
            drop(writer);
            stopped_tx.send(()).unwrap();
        });
        let (lock, wake) = &*shared;
        let (state, timeout) = wake
            .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(2), |s| !s.stopping)
            .unwrap();
        assert!(!timeout.timed_out());
        assert!(stopped_rx.try_recv().is_err(), "drop must wait for the active save");
        drop(state);
        release_tx.send(()).unwrap();
        stopped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        dropping.join().unwrap();
        assert_eq!(*writes.lock().unwrap(), [1]);
    }

    #[test]
    fn recovery_record_round_trips_and_rejects_future_versions() {
        let directory =
            std::env::temp_dir().join(format!("moon-journal-test-{}", std::process::id()));
        let path = directory.join("journal.json");
        let mut journal = Journal::new(42);
        journal.windows.insert(
            WindowId(3),
            OriginalWindow {
                id: WindowId(3),
                process_id: 8,
                process_birth: 12,
                rect: Rect::new(1, 2, 300, 400),
                dialog_owner: None,
                #[cfg(windows)]
                native: None,
            },
        );
        journal.save(&path).unwrap();
        let read = Journal::read(&path).unwrap();
        assert_eq!(read.windows[&WindowId(3)].rect, Rect::new(1, 2, 300, 400));
        journal.version += 1;
        journal.save(&path).unwrap();
        assert!(Journal::read(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}

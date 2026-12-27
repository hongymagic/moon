//! Live updates use the ordinary restart journal, with a read-only preflight
//! while the original owner is still processing events. No file is downloaded
//! or installed here. The updater has already published a complete pair.
use super::*;
use moon_win::installation;

const VERSION: &str = env!("MOON_VERSION");
const CHECK_INTERVAL: Duration = Duration::from_secs(5);
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_INTERVAL: Duration = Duration::from_mins(30);

#[derive(Default)]
pub(super) struct Monitor {
    next: Option<Instant>,
    trial: Option<Trial>,
}

struct Trial {
    version: String,
    child: runtime::InternalChild,
    ready: runtime::UpdateReady,
    expires: Instant,
    committed: bool,
}

impl Drop for Trial {
    fn drop(&mut self) {
        // The uncommitted child cannot acquire the desktop even if it survives
        // cancellation: its PID must also match the final durable checkpoint.
        if !self.committed {
            let _ = self.child.kill();
        }
    }
}

fn safe_to_switch(daemon: &Daemon) -> bool {
    daemon.desktop_active()
        && !runtime::shutdown_requested()
        && !daemon.quit
        && daemon.world.games.foreground.is_none()
        && !daemon.world.games.sessions.values().any(|game| game.presenting)
        && daemon.world.native_fullscreen.is_none()
        && daemon.world.fullscreen_presenters.is_empty()
        && daemon.hooks.credential_prompt_foreground().is_none()
        && !foreground_is_prompt()
        && daemon.drag.source().is_none()
        && daemon.dialog_resizes.is_empty()
        && daemon.launches.is_empty()
        && !daemon.carousel.is_active()
        && !daemon.handoff_pending()
        && !daemon.handoff_retry
        && daemon.workspace_shortcuts.wait_ms(Instant::now()).is_none()
        && (daemon.options.only.is_some() || runtime::input_idle_for(Duration::from_secs(2)))
        && (daemon.options.only.is_some() || competing_managers().is_ok_and(|apps| apps.is_empty()))
}

impl Monitor {
    /// Called at maintenance cadence, once all pending user actions (in
    /// particular Exit and emergency restore) have been dispatched.
    pub(super) fn poll(&mut self, daemon: &mut Daemon) -> bool {
        let now = Instant::now();
        if self.trial.is_none() && self.next.is_some_and(|deadline| now < deadline) {
            return false;
        }
        self.next = Some(now + CHECK_INTERVAL);
        let Some(version) = installation::pending_update(VERSION) else {
            self.trial = None;
            return false;
        };
        if !safe_to_switch(daemon) {
            self.trial = None;
            return false;
        }
        match self.advance(daemon, &version) {
            Ok(committed) => committed,
            Err(error) => {
                self.trial = None;
                reject(&version);
                daemon.report(error.context(format!("Moon {version} could not take over")));
                // Another session may have successfully adopted this build.
                // Give the installer a rollback window, then retry a transient
                // failure even when the user never restarts this daemon.
                self.next = Some(Instant::now() + RETRY_INTERVAL);
                false
            }
        }
    }

    fn advance(&mut self, daemon: &mut Daemon, version: &str) -> Result<bool> {
        let Some(trial) = &mut self.trial else {
            daemon.journal_writer.as_ref().expect("live journal writer").flush()?;
            let ready = runtime::UpdateReady::create()?;
            let child = daemon.spawn_restart(Some((&ready, version)))?;
            self.trial = Some(Trial {
                version: version.to_owned(),
                ready,
                child,
                expires: Instant::now() + PREFLIGHT_TIMEOUT,
                committed: false,
            });
            return Ok(false);
        };
        if trial.version != version {
            self.trial = None;
            return Ok(false);
        }
        if let Some(status) = trial.child.try_wait()? {
            bail!("Update preflight exited early ({status})");
        }
        if !trial.ready.signaled()? {
            if Instant::now() >= trial.expires {
                bail!("Update preflight timed out");
            }
            return Ok(false);
        }
        daemon.commit_successor(trial.child.id(), Some(version.to_owned()))?;
        trial.committed = true;
        Ok(true)
    }
}

pub(super) fn reject(version: &str) {
    if let Err(error) = installation::reject_update(version) {
        eprintln!("moon: could not report failed update: {error}");
    }
}

/// Preflight must have no desktop side effects. Only the old owner handles
/// restoration until it writes our PID and exits. Re-read that final checkpoint
/// under the session lock: the user may have rearranged windows in the meantime.
pub(super) fn preflight(options: &Options, parent_id: u32, ready: u128) -> Result<u64> {
    let parent = runtime::Process::open(parent_id)?;
    let birth = parent.birth()?;
    let journal = Journal::read(&journal::default_path())?;
    if journal.owner != parent_id || journal.owner_birth != birth || journal.successor.is_some() {
        bail!("The running Moon process no longer owns the desktop");
    }
    let old = platform::token_capabilities(parent_id)?;
    let new = platform::token_capabilities(process::id())?;
    if old.session_id != new.session_id
        || old.ui_access != new.ui_access
        || old.elevated != new.elevated
        || new.app_container
    {
        bail!("The update would change Moon's desktop permissions");
    }
    let saved = journal.restart_world()?;
    let config = effective_config(options)?;
    World::new(config.clone(), platform::monitors()?).map_err(anyhow::Error::msg)?;
    if config != saved.config {
        world::reduce(&saved, Event::ConfigChanged(Box::new(config)))
            .map_err(anyhow::Error::msg)?;
    }
    for id in saved.windows.keys() {
        let original = journal.windows.get(id).context("Missing original window record")?;
        if platform::process_id(*id) == original.process_id
            && runtime::process_matches(original.process_id, original.process_birth)?
            && !platform::can_manage_process(original.process_id)
        {
            bail!("The update cannot manage all live windows");
        }
    }
    runtime::UpdateReady::signal(ready)?;
    parent.wait();
    Ok(birth)
}

/// Rejection on unwind or startup error. A process crash is covered by the
/// watchdog using the corresponding field in the durable checkpoint.
pub(super) struct Adoption {
    pending: bool,
}

impl Adoption {
    pub(super) fn begin(parent: Option<(u32, u64)>, path: &std::path::Path) -> Result<Self> {
        if let Some((id, birth)) = parent
            && !Journal::read(path)?.is_update_successor(id, birth, process::id(), VERSION)
        {
            bail!("Moon did not commit this update handoff");
        }
        Ok(Self { pending: parent.is_some() })
    }

    pub(super) fn complete(&mut self, daemon: &mut Daemon) -> Result<()> {
        if self.pending {
            daemon.journal.adopting_update = None;
            daemon.checkpoint()?;
            self.pending = false;
        }
        // A cold start can also be the first successful launch of the build.
        // Only a matching registered trial accepts this acknowledgement.
        if let Err(error) = installation::confirm_update(VERSION) {
            eprintln!("moon: could not report successful update: {error}");
        }
        Ok(())
    }
}

impl Drop for Adoption {
    fn drop(&mut self) {
        if self.pending {
            reject(VERSION);
        }
    }
}

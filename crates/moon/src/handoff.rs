//! Workspace placement runs serially on a separate apartment. Each new intent
//! supersedes both queued and partially applied work. Only the daemon sets focus.
use anyhow::{Context, Result, anyhow, bail};
use moon_core::{
    geometry::Rect,
    ids::{MonitorId, WindowId},
    world::Placement,
};
use moon_win::{hooks::InputDesktop, platform, runtime};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub placement: Placement,
    pub pid: u32,
    pub birth: u64,
    pub monitor: MonitorId,
}

#[derive(Default)]
pub struct Applied {
    pub confirmed: Vec<WindowId>,
    pub inactive: Vec<(WindowId, u32, u64)>,
    pub resumed: Vec<(WindowId, u32, u64)>,
    pub error: Option<anyhow::Error>,
}
impl Target {
    fn owned(&self) -> bool {
        platform::process_id(self.placement.id) == self.pid
            && runtime::process_matches(self.pid, self.birth).unwrap_or(false)
            && platform::modal_owner(self.placement.id).is_none()
    }
    fn eligible(&self) -> Result<bool> {
        let id = self.placement.id;
        if platform::process_id(id) != self.pid
            || !runtime::process_matches(self.pid, self.birth)
                .with_context(|| format!("verify process for workspace window {id}"))?
            || platform::is_minimized(id)
            || platform::is_hidden_by_app(id)
            || platform::modal_owner(id).is_some()
        {
            return Ok(false);
        }
        match platform::window_on_current_virtual_desktop(id) {
            Ok(current) => Ok(current),
            Err(_) if platform::process_id(id) != self.pid => Ok(false),
            Err(error) => {
                Err(error).with_context(|| format!("verify desktop for workspace window {id}"))
            }
        }
    }
}

pub fn frames_match(actual: Rect, target: Rect) -> bool {
    actual.approx_eq(target, 1)
}

struct Job {
    generation: u64,
    desktop_generation: u64,
    targets: Vec<Target>,
    suspended: Vec<(WindowId, u32, u64)>,
}
enum Work {
    Apply(Job),
    Stop,
}
struct Shared {
    desktop: InputDesktop,
    latest: Mutex<Option<Work>>,
    generation: AtomicU64,
    running: Mutex<Option<(u32, Instant)>>,
}
struct Completion {
    generation: u64,
    result: Result<Applied>,
}
pub struct Handoff {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    done: Receiver<Completion>,
    pub pending: Option<Vec<Target>>,
    started: Instant,
    pub last_duration: Duration,
    last_cancel: Option<Instant>,
}
impl Handoff {
    pub fn start(main: u32, desktop: InputDesktop) -> Result<Self> {
        Self::spawn(main, desktop, |job, current| {
            let _apartment = platform::Apartment::new()?;
            let _cancellable = platform::CancellableCalls::enable()?;
            let mut applied = apply(&job.targets, current)?;
            for &(id, pid, birth) in &job.suspended {
                if !current() {
                    break;
                }
                if platform::process_id(id) == pid
                    && runtime::process_matches(pid, birth).unwrap_or(false)
                    && !platform::is_minimized(id)
                    && !platform::is_hidden_by_app(id)
                    && platform::window_on_current_virtual_desktop(id).unwrap_or(false)
                {
                    applied.resumed.push((id, pid, birth));
                }
            }
            Ok(applied)
        })
    }
    fn spawn(
        main: u32,
        desktop: InputDesktop,
        execute: impl Fn(&Job, &dyn Fn() -> bool) -> Result<Applied> + Send + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            desktop,
            latest: Mutex::new(None),
            generation: AtomicU64::new(0),
            running: Mutex::new(None),
        });
        let (send, done) = mpsc::channel();
        let state = shared.clone();
        let thread = thread::Builder::new().name("moon-workspace".into()).spawn(move || {
            let thread_id = runtime::message_thread();
            loop {
                let next = state.latest.lock().expect("handoff mailbox").take();
                match next {
                    Some(Work::Stop) => break,
                    Some(Work::Apply(job)) => {
                        let current = || {
                            state.generation.load(Ordering::Acquire) == job.generation
                                && state.desktop.current() == Some(job.desktop_generation)
                        };
                        // Each job owns and releases its apartment and shell proxies.
                        *state.running.lock().expect("handoff caller") =
                            Some((thread_id, Instant::now()));
                        let result = execute(&job, &current);
                        *state.running.lock().expect("handoff caller") = None;
                        if current() {
                            if send.send(Completion { generation: job.generation, result }).is_err()
                            {
                                break;
                            }
                            runtime::wake(main);
                        }
                    }
                    None => thread::park(),
                }
            }
        })?;
        Ok(Self {
            shared,
            thread: Some(thread),
            done,
            pending: None,
            started: Instant::now(),
            last_duration: Duration::ZERO,
            last_cancel: None,
        })
    }
    pub fn submit(&mut self, targets: Vec<Target>, suspended: Vec<(WindowId, u32, u64)>) {
        let Some(desktop_generation) = self.shared.desktop.current() else { return };
        if self.pending.as_ref() == Some(&targets) {
            return;
        }
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        *self.shared.latest.lock().expect("handoff mailbox") = Some(Work::Apply(Job {
            generation,
            desktop_generation,
            targets: targets.clone(),
            suspended,
        }));
        self.pending = Some(targets);
        self.started = Instant::now();
        self.thread.as_ref().expect("worker running").thread().unpark();
    }
    pub fn cancel(&mut self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.latest.lock().expect("handoff mailbox").take();
        self.pending = None;
        self.cancel_stalled_call(Duration::ZERO);
    }
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|worker| !worker.is_finished())
    }
    pub fn slow(&self) -> bool {
        self.shared
            .running
            .lock()
            .expect("handoff caller")
            .is_some_and(|(_, start)| start.elapsed() >= Duration::from_millis(32))
    }
    fn cancel_stalled_call(&mut self, budget: Duration) {
        let caller = *self.shared.running.lock().expect("handoff caller");
        if let Some((id, started)) = caller
            && started.elapsed() >= budget
            && self.last_cancel.is_none_or(|time| time.elapsed() >= Duration::from_millis(50))
        {
            platform::cancel_pending_call(id);
            self.last_cancel = Some(Instant::now());
        }
    }
    pub fn completion(&mut self) -> Option<Result<Applied>> {
        self.pending.as_ref()?;
        self.cancel_stalled_call(Duration::from_secs(2));
        let generation = self.shared.generation.load(Ordering::Acquire);
        while let Ok(done) = self.done.try_recv() {
            if done.generation == generation {
                self.last_duration = self.started.elapsed();
                return Some(done.result);
            }
        }
        if self.pending.is_some() && self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            return Some(Err(anyhow!("workspace worker stopped")));
        }
        None
    }
    fn stop(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        *self.shared.latest.lock().expect("handoff mailbox") = Some(Work::Stop);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
    pub fn shutdown(&mut self) -> Result<()> {
        self.pending = None;
        self.stop();
        let Some(worker) = self.thread.take() else { return Ok(()) };
        let deadline = Instant::now() + Duration::from_secs(1);
        while !worker.is_finished() {
            self.cancel_stalled_call(Duration::ZERO);
            if Instant::now() >= deadline {
                bail!(
                    "Explorer did not finish the workspace operation; recovery will run after Moon exits"
                );
            }
            thread::sleep(Duration::from_millis(2));
        }
        worker.join().map_err(|_| anyhow!("workspace worker panicked"))
    }
}
impl Drop for Handoff {
    fn drop(&mut self) {
        self.stop();
    }
}

// A slow client can finish its async move while the user continues issuing keys.
// On timeout leave the outgoing workspace visible; maintenance retries the latest
// intent. Never expose an incoming window at a rectangle belonging to the old page.
const SETTLE: Duration = Duration::from_millis(500);
fn wait_until(
    current: &dyn Fn() -> bool,
    budget: Duration,
    mut ready: impl FnMut() -> bool,
) -> bool {
    let deadline = Instant::now() + budget;
    while current() {
        if ready() {
            return true;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::park_timeout(Duration::from_millis(2));
    }
    false
}

#[derive(Default)]
struct Page<'a> {
    incoming: Vec<&'a Target>,
    outgoing: Vec<&'a Target>,
    position_error: Option<anyhow::Error>,
}
impl Page<'_> {
    fn unready(&self) -> Option<WindowId> {
        self.incoming.iter().find_map(|t| {
            let p = &t.placement;
            (platform::process_id(p.id) == t.pid
                && !platform::window_rect(p.id).is_ok_and(|r| frames_match(r, p.rect))
                && platform::modal_owner(p.id).is_none())
            .then_some(p.id)
        })
    }
}

fn apply(targets: &[Target], current: &dyn Fn() -> bool) -> Result<Applied> {
    let mut applied = Applied::default();
    let mut pages = BTreeMap::<_, Page>::new();
    for target in targets {
        if !current() {
            return Ok(applied);
        }
        let page = pages.entry(target.monitor).or_default();
        match target.eligible() {
            Ok(true) => {}
            Ok(false) => {
                applied.inactive.push((target.placement.id, target.pid, target.birth));
                continue;
            }
            Err(error) => {
                page.position_error = Some(error);
                continue;
            }
        }
        if !current() {
            return Ok(applied);
        }
        let p = &target.placement;
        if p.visible {
            if let Err(error) = platform::place_if(p.id, p.rect, || current() && target.owned()) {
                page.position_error = Some(anyhow!("position window {}: {error}", p.id));
            }
            page.incoming.push(target);
        } else {
            page.outgoing.push(target);
        }
    }
    let mut shell = platform::WorkspaceCloak::default();
    let deadline = Instant::now() + SETTLE;
    while !pages.is_empty() && current() {
        // Each monitor has its own outgoing cover. A client refusing a resize
        // on one display must not hold a ready workspace on another display.
        pages.retain(|_, page| {
            if let Some(error) = page.position_error.take() {
                applied.error = Some(error);
                return false;
            }
            if let Some(id) = page.unready() {
                if Instant::now() < deadline {
                    return true;
                }
                applied.error =
                    Some(anyhow!("workspace window {id} has not reached its destination"));
                return false;
            }
            match present(page, &mut shell, current) {
                Ok(ids) => {
                    applied.inactive.extend(
                        page.incoming
                            .iter()
                            .chain(&page.outgoing)
                            .filter(|t| !ids.contains(&t.placement.id))
                            .map(|t| (t.placement.id, t.pid, t.birth)),
                    );
                    applied.confirmed.extend(ids);
                }
                Err(error) => applied.error = Some(error),
            }
            false
        });
        if !pages.is_empty() {
            thread::park_timeout(Duration::from_millis(2));
        }
    }
    Ok(applied)
}
fn present(
    page: &Page<'_>,
    shell: &mut platform::WorkspaceCloak,
    current: &dyn Fn() -> bool,
) -> Result<Vec<WindowId>> {
    let mut confirmed = Vec::new();
    for (hidden, windows) in [(false, &page.incoming), (true, &page.outgoing)] {
        let mut waiting = Vec::new();
        for &t in windows {
            if !current() {
                return Ok(confirmed);
            }
            if !t.eligible()? || !current() {
                continue;
            }
            let id = t.placement.id;
            if !hidden
                && !platform::window_rect(id).is_ok_and(|r| frames_match(r, t.placement.rect))
            {
                bail!("workspace window {id} moved before it could be revealed");
            }
            if t.placement.parked_tab {
                platform::park_tab_if(id, || current() && t.owned())?;
                if !wait_until(current, SETTLE, || {
                    !t.owned()
                        || (platform::visible_uncloaked(id)
                            && platform::window_rect(id).is_ok_and(|r| {
                                r.x.abs_diff(-32000) <= 1 && r.y.abs_diff(-32000) <= 1
                            }))
                }) && current()
                {
                    bail!("tab {id} did not leave the visible desktop");
                }
                if current() && t.eligible()? {
                    confirmed.push(id);
                }
                continue;
            }
            // Reassert the latest state even if a superseded request is still
            // reaching DWM. Requests for each HWND use the same serial worker.
            let _ = shell.request_if(id, hidden, || current() && t.owned());
            waiting.push(t);
            confirmed.push(id);
        }
        let verified = |t: &&Target| {
            let id = t.placement.id;
            platform::process_id(id) == t.pid
                && !platform::cloaked(id).is_ok_and(|flags| (flags != 0) == hidden)
        };
        wait_until(current, Duration::from_millis(20), || {
            waiting.retain(verified);
            waiting.is_empty()
        });
        for t in &waiting {
            if !current() {
                return Ok(confirmed);
            }
            if t.eligible()? && current() {
                platform::fallback_visibility_if(t.placement.id, hidden, || current() && t.owned())
                    .with_context(|| format!("change visibility of window {}", t.placement.id))?;
            }
        }
        if !wait_until(current, SETTLE, || {
            waiting.retain(|t| {
                verified(t)
                    && !(hidden
                        && platform::window_rect(t.placement.id)
                            .is_ok_and(|r| r.x.abs_diff(-32000) <= 1 && r.y.abs_diff(-32000) <= 1))
            });
            waiting.is_empty()
        }) {
            if !current() {
                return Ok(confirmed);
            }
            bail!("workspace window {} has not confirmed visibility", waiting[0].placement.id);
        }
        if !hidden {
            for &target in windows {
                if !current() {
                    return Ok(confirmed);
                }
                let p = &target.placement;
                if !target.eligible()? {
                    confirmed.retain(|id| *id != p.id);
                } else if platform::cloaked(p.id)? != 0
                    || !frames_match(platform::window_rect(p.id)?, p.rect)
                {
                    bail!("workspace window {} is not visible at its destination", p.id);
                }
            }
        }
    }
    Ok(confirmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn target(id: u64) -> Target {
        Target {
            placement: Placement {
                id: WindowId(id),
                rect: Rect::new(0, 0, 10, 10),
                visible: true,
                parked_tab: false,
                floating: false,
                fullscreen: false,
            },
            pid: 0,
            birth: 0,
            monitor: MonitorId(1),
        }
    }
    #[test]
    fn retargeting_a_blocked_worker_keeps_only_the_latest_request_and_completion() -> Result<()> {
        let (enter, entered) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let worker = Handoff::spawn(
            runtime::message_thread(),
            InputDesktop::new(true),
            move |job, current| {
                let id = job.targets[0].placement.id;
                enter.send(id)?;
                if id == WindowId(1) {
                    blocked.recv_timeout(Duration::from_secs(3))?;
                    assert!(!current());
                }
                Ok(Applied { confirmed: vec![id], ..Default::default() })
            },
        )?;
        let mut worker = worker;
        worker.submit(vec![target(1)], Vec::new());
        assert_eq!(entered.recv_timeout(Duration::from_secs(3))?, WindowId(1));
        // The blocked native call cannot prevent queries or superseding submissions.
        worker.submit(vec![target(2)], Vec::new());
        worker.submit(vec![target(3)], Vec::new());
        assert!(worker.completion().is_none());
        release.send(())?;
        assert_eq!(entered.recv_timeout(Duration::from_secs(3))?, WindowId(3));
        let mut completed = None;
        assert!(wait_until(&|| true, Duration::from_secs(3), || {
            completed = worker.completion();
            completed.is_some()
        }));
        assert_eq!(completed.unwrap()?.confirmed, [WindowId(3)]);
        worker.shutdown()?;
        Ok(())
    }
    #[test]
    fn desktop_round_trip_invalidates_worker_even_before_daemon_processes_notifications()
    -> Result<()> {
        let desktop = InputDesktop::new(true);
        let (started, busy) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (observed, effect) = mpsc::channel();
        let mut worker =
            Handoff::spawn(runtime::message_thread(), desktop.clone(), move |job, current| {
                started.send(())?;
                blocked.recv_timeout(Duration::from_secs(3))?;
                observed.send((job.targets[0].placement.id, current()))?;
                Ok(Applied::default())
            })?;
        worker.submit(vec![target(1)], Vec::new());
        busy.recv_timeout(Duration::from_secs(3))?;
        let away = desktop.invalidate();
        let back = desktop.invalidate();
        assert!(!desktop.resume(away));
        assert!(desktop.resume(back));
        release.send(())?;
        assert_eq!(effect.recv_timeout(Duration::from_secs(3))?, (WindowId(1), false));
        worker.cancel();
        assert!(worker.pending.is_none());
        assert!(worker.completion().is_none());
        worker.submit(vec![target(1)], Vec::new());
        busy.recv_timeout(Duration::from_secs(3))?;
        release.send(())?;
        assert_eq!(effect.recv_timeout(Duration::from_secs(3))?, (WindowId(1), true));
        worker.shutdown()?;
        Ok(())
    }

    #[test]
    fn shutdown_cancels_before_a_delayed_native_effect() -> Result<()> {
        let (enter, entered) = mpsc::channel();
        let (effect, effects) = mpsc::channel();
        let mut worker = Handoff::spawn(
            runtime::message_thread(),
            InputDesktop::new(true),
            move |_, current| {
                enter.send(())?;
                if wait_until(current, Duration::from_secs(3), || false) || current() {
                    effect.send(())?;
                }
                Ok(Applied::default())
            },
        )?;
        worker.submit(vec![target(1)], Vec::new());
        entered.recv_timeout(Duration::from_secs(3))?;
        worker.shutdown()?;
        assert!(effects.try_recv().is_err());
        Ok(())
    }
    #[test]
    fn shell_failure_is_reported_and_a_later_request_can_complete() -> Result<()> {
        let mut worker =
            Handoff::spawn(runtime::message_thread(), InputDesktop::new(true), |job, _| {
                let id = job.targets[0].placement.id;
                if id == WindowId(1) {
                    bail!("Explorer unavailable");
                }
                Ok(Applied { confirmed: vec![id], ..Default::default() })
            })?;
        for id in [1, 2] {
            worker.submit(vec![target(id)], Vec::new());
            let mut result = None;
            assert!(wait_until(&|| true, Duration::from_secs(3), || {
                result = worker.completion();
                result.is_some()
            }));
            worker.pending.take();
            match result.unwrap() {
                Err(e) if id == 1 => assert_eq!(e.to_string(), "Explorer unavailable"),
                Ok(done) if id == 2 => assert_eq!(done.confirmed, [WindowId(2)]),
                _ => panic!("unexpected workspace result for {id}"),
            }
        }
        worker.shutdown()
    }
    #[test]
    fn cancelled_wait_never_advances_to_the_next_phase() {
        assert!(!wait_until(&|| false, SETTLE, || panic!("obsolete operation polled")));
        let mut calls = 0;
        assert!(wait_until(&|| true, SETTLE, || {
            calls += 1;
            calls == 2
        }));
        assert!(!wait_until(&|| true, Duration::ZERO, || false));
    }
}

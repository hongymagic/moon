//! The main loop owns reservations. A slow shell call never blocks input,
//! and withdrawing a reservation revokes any corresponding queued work.
use moon_core::config::{WorkspaceLaunch, launch_process};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(15);

struct Ticket {
    desktop: u64,
    deadline: Instant,
    failed: AtomicBool,
}

pub struct Job {
    pub path: String,
    ticket: Weak<Ticket>,
}

impl Job {
    pub fn active(&self, desktop: Option<u64>, now: Instant) -> bool {
        self.ticket.upgrade().is_some_and(|t| Some(t.desktop) == desktop && now < t.deadline)
    }

    fn fail(&self) {
        if let Some(t) = self.ticket.upgrade() {
            t.failed.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
pub struct Queue {
    pending: BTreeMap<String, Arc<Ticket>>,
    worker: Option<SyncSender<Job>>,
}

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Called after durable state changes. Ordinary events can withdraw work,
    /// but only an explicit workspace selection can enqueue it.
    pub fn reconcile(&mut self, pending: &BTreeSet<String>) {
        self.pending.retain(|name, _| pending.contains(name));
    }

    pub fn start(
        &mut self,
        config: &WorkspaceLaunch,
        pending: &BTreeSet<String>,
        desktop: u64,
        now: Instant,
        mut run: impl FnMut(&Job) -> bool + Send + 'static,
    ) {
        if pending.is_empty() {
            return;
        }
        if self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Job>(64);
            if thread::Builder::new()
                .name("moon-launch".into())
                .spawn(move || {
                    for job in rx {
                        if job.ticket.strong_count() != 0 && !run(&job) {
                            job.fail();
                        }
                    }
                })
                .is_ok()
            {
                self.worker = Some(tx);
            }
        }
        for path in &config.apps {
            let name = launch_process(path);
            if !pending.contains(&name) || self.pending.contains_key(&name) {
                continue;
            }
            let ticket = Arc::new(Ticket {
                desktop,
                deadline: now + TIMEOUT,
                failed: AtomicBool::new(false),
            });
            let job = Job { path: path.clone(), ticket: Arc::downgrade(&ticket) };
            self.pending.insert(name, ticket);
            let Some(worker) = &self.worker else {
                job.fail();
                continue;
            };
            match worker.try_send(job) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(job)) => job.fail(),
                Err(mpsc::TrySendError::Disconnected(job)) => {
                    job.fail();
                    self.worker = None;
                }
            }
        }
    }

    pub fn failures(&self, desktop: u64, now: Instant) -> Vec<(String, &'static str)> {
        self.pending
            .iter()
            .filter_map(|(name, t)| {
                let reason = if desktop != t.desktop {
                    "input desktop changed"
                } else if t.failed.load(Ordering::Acquire) {
                    "could not open the application"
                } else if now >= t.deadline {
                    "no matching window appeared within 15 seconds"
                } else {
                    return None;
                };
                Some((name.clone(), reason))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> WorkspaceLaunch {
        WorkspaceLaunch {
            workspace: "Work".into(),
            apps: vec![r"C:\Apps\Editor.exe".into(), r"C:\Apps\Chat.exe".into()],
        }
    }

    #[test]
    fn launch_is_ordered_and_reselection_neither_duplicates_nor_extends_deadlines() {
        let mut queue = Queue::default();
        let start = Instant::now();
        let pending = BTreeSet::from(["editor".into(), "chat".into()]);
        let (tx, rx) = mpsc::channel();
        queue.start(&apps(), &pending, 2, start, move |job| {
            assert!(job.active(Some(2), start));
            assert!(!job.active(None, start));
            assert!(!job.active(Some(4), start));
            assert!(!job.active(Some(2), start + TIMEOUT));
            tx.send(job.path.clone()).is_ok()
        });
        queue.start(&apps(), &pending, 2, start + Duration::from_secs(4), |_| panic!());
        for path in apps().apps {
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), path);
        }
        assert!(queue.failures(2, start).is_empty());
        assert_eq!(queue.failures(4, start).len(), 2);
        queue.reconcile(&BTreeSet::from(["chat".into()]));
        assert_eq!(
            queue.failures(2, start + TIMEOUT),
            [("chat".into(), "no matching window appeared within 15 seconds")]
        );
        queue.worker.take();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        queue.reconcile(&BTreeSet::new());
        assert!(queue.is_empty());
    }

    #[test]
    fn withdrawn_jobs_are_skipped_and_late_failures_cannot_cancel_a_retry() {
        let mut queue = Queue::default();
        let now = Instant::now();
        let pending = BTreeSet::from(["editor".into(), "chat".into()]);
        let (tx, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let mut first = true;
        queue.start(&apps(), &pending, 1, now, move |job| {
            tx.send(job.path.clone()).unwrap();
            if std::mem::take(&mut first) {
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(!job.active(Some(1), now));
                return false;
            }
            true
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), apps().apps[0]);
        queue.reconcile(&BTreeSet::new());
        queue.start(&apps(), &BTreeSet::from(["editor".into()]), 1, now, |_| panic!());
        release.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), apps().apps[0]);
        assert!(queue.failures(1, now).is_empty());
    }

    #[test]
    fn rejected_shell_request_releases_only_its_own_reservation_before_the_timeout() {
        let mut queue = Queue::default();
        let now = Instant::now();
        let pending = BTreeSet::from(["editor".into(), "chat".into()]);
        let (tx, rx) = mpsc::channel();
        queue.start(&apps(), &pending, 0, now, move |job| {
            job.path.ends_with("Chat.exe") && tx.send(()).is_ok()
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(queue.failures(0, now), [("editor".into(), "could not open the application")]);
    }
}

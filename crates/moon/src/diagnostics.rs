//! Deliberately separate from the recovery journal, settings and full desktop catalog.
//! Text fields in snapshots must come from fixed event names, never app metadata or errors.
use anyhow::{Context, Result, bail};
use moon_core::{desktop::WindowObservation as Observation, ids::WindowId, world::World};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, fs::File, io::Read, path::Path, time::SystemTime};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const WINDOW_LIMIT: usize = 512;

#[derive(Serialize)]
pub struct Transaction {
    pub revision: u64,
    pub event: &'static str,
    pub elapsed_us: u128,
    pub reduce_us: u128,
    pub journal_us: u128,
    pub apply_us: u128,
    pub windows: usize,
}

#[derive(Serialize)]
pub struct Failure {
    revision: u64,
    window: Option<WindowId>,
    operation: &'static str,
}

#[derive(Default)]
pub struct History {
    failures: VecDeque<Failure>,
    pub transactions: VecDeque<Transaction>,
}
impl History {
    pub fn failed(&mut self, revision: u64, window: Option<WindowId>, operation: &'static str) {
        if self.failures.len() == 64 {
            self.failures.pop_front();
        }
        self.failures.push_back(Failure { revision, window, operation });
    }
    pub fn record(&mut self, item: Transaction) {
        if self.transactions.len() == 256 {
            self.transactions.pop_front();
        }
        self.transactions.push_back(item);
    }

    pub fn snapshot(
        &self,
        world: &World,
        pending: bool,
        mut observation: impl FnMut(WindowId) -> Option<Observation>,
    ) -> Value {
        let plan = world.plan();
        let expected: std::collections::BTreeMap<_, _> =
            plan.placements.into_iter().map(|p| (p.id, p)).collect();
        let mut mismatches = 0;
        let mut unavailable = 0;
        let mut windows = Vec::with_capacity(WINDOW_LIMIT.min(world.windows.len()));
        for (&id, w) in world.windows.iter().take(WINDOW_LIMIT) {
            let observed = observation(id);
            let planned = expected.get(&id);
            let status = match (planned, observed.as_ref()) {
                (_, None) => {
                    unavailable += 1;
                    "unavailable"
                }
                (None, _) => "unmanaged-frame",
                _ if pending => "switch-in-progress",
                (Some(p), Some(o)) if p.visible != o.visible => {
                    mismatches += 1;
                    "visibility-mismatch"
                }
                (Some(p), Some(o)) if p.visible && !p.rect.approx_eq(o.rect, 1) => {
                    mismatches += 1;
                    "frame-mismatch"
                }
                _ => "matched",
            };
            windows.push(json!({"id":id, "workspace":w.workspace.index()+1, "focused":world.focused==Some(id),
                "suspended":w.suspended, "protected_by_game":world.game_protected(id),
                "dialog":w.app_dialog, "floating":w.floating, "placement":w.placement,
                "pinned":w.pinned, "scratchpad_shown":w.scratchpad.map(|s|s.shown),
                "expected":planned, "observed":observed, "status":status}));
        }
        json!({"format":1, "version":env!("MOON_VERSION"), "architecture":std::env::consts::ARCH,
            "unix_seconds":SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs(),
            "revision":world.revision,"paused":world.paused,"switch_pending":pending,
            "monitors":world.monitors.iter().map(|m|json!({"bounds":m.bounds,"work_area":m.work_area,"scale":m.scale,
                "workspace":world.active.get(&m.id).map(|i|i.index()+1)})).collect::<Vec<_>>(),
            "managed_windows":world.windows.len(),"truncated":windows.len()!=world.windows.len(),
            "mismatches":mismatches,"unavailable":unavailable,"windows":windows,
            "recent_transactions":self.transactions, "failures":self.failures})
    }
}

pub fn save(path: &Path, snapshot: &Value) -> Result<()> {
    if snapshot["format"] != 1 || !snapshot["windows"].is_array() {
        bail!("The running Moon version does not support diagnostic reports");
    }
    let bytes = serde_json::to_vec(snapshot)?;
    if bytes.len() as u64 > MAX_BYTES {
        bail!("Diagnostic report exceeds 2 MiB");
    }
    crate::journal::save_atomic(path, &bytes)
}

pub fn recent(path: &Path) -> Result<Value> {
    let mut data = Vec::new();
    File::open(path)
        .context("No readable Moon report for this session. Run moon report first")?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        bail!("Diagnostic report exceeds 2 MiB");
    }
    let v: Value = serde_json::from_slice(&data).context("Invalid diagnostic report")?;
    if v["format"] != 1 || !v["windows"].is_array() {
        bail!("Unsupported diagnostic report");
    }
    let mut summary = json!({});
    for field in [
        "unix_seconds",
        "version",
        "architecture",
        "revision",
        "paused",
        "switch_pending",
        "managed_windows",
        "mismatches",
        "unavailable",
        "truncated",
        "failures",
    ] {
        summary[field] = v[field].clone();
    }
    summary["windows_to_review"] = Value::Array(
        v["windows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| {
                matches!(
                    w["status"].as_str(),
                    Some("frame-mismatch" | "visibility-mismatch" | "unavailable")
                )
            })
            .map(|w| json!({"id":w["id"],"workspace":w["workspace"],"status":w["status"]}))
            .collect(),
    );
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::geometry::Rect;
    use moon_core::{
        config::Config,
        ids::MonitorId,
        world::{Event, Monitor, WindowInfo, reduce},
    };
    #[test]
    fn reports_compare_live_frames_without_serializing_personal_metadata() {
        let area = Rect::new(0, 0, 1920, 1080);
        let mut config = Config::load("workspaces=[{name='secret-workspace'}]").unwrap();
        config.workspaces[0].name = "secret-workspace".into();
        config.hooks.startup.push("exec secret-script".into());
        let world = World::new(
            config,
            vec![Monitor {
                id: MonitorId(1),
                name: "secret-display".into(),
                bounds: area,
                work_area: area,
                scale: 1.,
            }],
        )
        .unwrap();
        let world = reduce(
            &world,
            Event::WindowAdded(WindowInfo {
                id: WindowId(3),
                process_id: 4,
                process: "secret-app".into(),
                title: "secret-title".into(),
                class: "secret-class".into(),
                monitor: MonitorId(1),
                rect: area,
            }),
        )
        .unwrap()
        .world;
        let mut h = History::default();
        for revision in 1..300 {
            h.record(Transaction {
                revision,
                event: "test",
                elapsed_us: 1,
                reduce_us: 1,
                journal_us: 0,
                apply_us: 0,
                windows: 1,
            });
            h.failed(revision, Some(WindowId(3)), "hide");
        }
        let actual = |_| {
            Some(Observation {
                rect: area,
                visible: true,
                minimized: false,
                cloaked: false,
                hidden: false,
            })
        };
        let v = h.snapshot(&world, false, actual);
        assert!(!v.to_string().contains("secret"));
        assert_eq!(v["windows"][0]["status"], "frame-mismatch");
        assert_eq!(v["recent_transactions"].as_array().unwrap().len(), 256);
        assert_eq!(v["failures"].as_array().unwrap().len(), 64);
        assert_eq!(h.snapshot(&world, true, actual)["mismatches"], 0);
        assert_eq!(h.snapshot(&world, false, |_| None)["unavailable"], 1);
        let file =
            std::env::temp_dir().join(format!("moon-report-test-{}.json", std::process::id()));
        save(&file, &v).unwrap();
        assert_eq!(recent(&file).unwrap()["windows_to_review"][0]["id"], 3);
        assert!(save(&file, &json!({})).is_err());
        assert_eq!(recent(&file).unwrap()["mismatches"], 1);
        std::fs::remove_file(file).unwrap();
    }
}

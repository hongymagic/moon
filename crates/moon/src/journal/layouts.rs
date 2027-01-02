//! Only application stems and logical split slots survive a normal exit.
//! A pending reservation has no native identity and is never durable.
use super::{WorkspaceHistory, save_atomic};
use anyhow::{Context, Result, ensure};
use moon_core::world::SavedLayout;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
    sync::Arc,
};

pub(super) type Layouts = BTreeMap<String, SavedLayout>;
const LIMIT: u64 = 1_048_576;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    layouts: Layouts,
}

fn read_file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "workspace layout file exceeds 1 MiB");
    Ok(Some(serde_json::from_slice(&bytes).context("decode workspace layouts")?))
}

pub(super) fn read(path: &Path) -> Result<Layouts> {
    let Some(mut data) = read_file::<Store>(path)? else { return Ok(Layouts::new()) };
    ensure!(data.version == 1, "unsupported workspace layout format");
    data.layouts.retain(|name, layout| !name.trim().is_empty() && layout.valid());
    Ok(data.layouts)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    set: Layouts,
    // Undo must not remove a layout edited in a different session.
    remove_if_unchanged: Layouts,
}

impl Changes {
    fn between(old: &Layouts, new: &Layouts) -> Self {
        Self {
            set: new
                .iter()
                .filter(|(name, layout)| old.get(*name) != Some(layout))
                .map(|(name, layout)| (name.clone(), layout.clone()))
                .collect(),
            remove_if_unchanged: old
                .iter()
                .filter(|(name, _)| !new.contains_key(*name))
                .map(|(name, layout)| (name.clone(), layout.clone()))
                .collect(),
        }
    }

    fn apply(self, layouts: &mut Layouts) -> Result<()> {
        for (name, previous) in self.remove_if_unchanged {
            if layouts.get(&name) == Some(&previous) {
                layouts.remove(&name);
            }
        }
        for (name, layout) in self.set {
            ensure!(!name.trim().is_empty() && layout.valid(), "invalid workspace layout");
            layouts.insert(name, layout);
        }
        Ok(())
    }
}

impl WorkspaceHistory {
    pub(super) fn open_layouts(&mut self) -> Result<Layouts> {
        let path = self.path.with_extension("layouts.json");
        let pending = self.layout_pending.files()?;
        if pending.is_empty() {
            return read(&path);
        }
        self.retry_layouts = true;
        if let Some(_lock) = self.try_lock()? {
            return self.merge_layouts(None);
        }
        // Another session publishes the base before removing a pending file.
        // If it retires a file during the read, start at the new base.
        for _ in 0..3 {
            let files = self.layout_pending.files()?;
            if let Some(layouts) = self.layout_snapshot(&files)? {
                return Ok(layouts);
            }
        }
        read(&path)
    }

    fn layout_snapshot(&self, files: &[(u64, std::path::PathBuf)]) -> Result<Option<Layouts>> {
        let mut layouts = read(&self.path.with_extension("layouts.json"))?;
        for (_, path) in files {
            let Some(changes) = read_file::<Changes>(path)? else { return Ok(None) };
            changes.apply(&mut layouts)?;
        }
        Ok(Some(layouts))
    }

    fn merge_layouts(&mut self, changes: Option<Changes>) -> Result<Layouts> {
        let files = self.layout_pending.files()?;
        let mut layouts = self.layout_snapshot(&files)?.context("missing pending layout edit")?;
        if changes.is_some() || !files.is_empty() {
            if let Some(changes) = changes {
                changes.apply(&mut layouts)?;
            }
            let data = Store { version: 1, layouts };
            let bytes = serde_json::to_vec(&data)?;
            ensure!(bytes.len() as u64 <= LIMIT, "workspace layouts exceed 1 MiB");
            save_atomic(&self.path.with_extension("layouts.json"), &bytes)?;
            self.layout_pending.retire(files)?;
            layouts = data.layouts;
        }
        self.retry_layouts = false;
        Ok(layouts)
    }

    pub(super) fn save_layouts(&mut self, updated: &Arc<Layouts>) -> Result<bool> {
        if !self.retry_layouts && self.layouts == *updated {
            return Ok(false);
        }
        let mut changes =
            (self.layouts != *updated).then(|| Changes::between(&self.layouts, updated));
        let lock = self.try_lock()?;
        if (lock.is_none() || !self.layout_pending.files()?.is_empty())
            && let Some(edit) = changes.take()
        {
            // A restart can follow this checkpoint immediately. Publish edits
            // even if the writer will never get another chance to merge them.
            let bytes = serde_json::to_vec(&edit)?;
            ensure!(bytes.len() as u64 <= LIMIT, "pending layout edits exceed 1 MiB");
            self.layout_pending.defer(&bytes)?;
            self.retry_layouts = true;
            self.layouts = updated.clone();
        }
        if lock.is_some() {
            self.merge_layouts(changes)?;
            self.layouts = updated.clone();
        }
        Ok(self.retry_layouts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{Journal, JournalWriter};
    use moon_core::{geometry::Axis, ids::WindowId, tree::Tree};
    use std::fs;

    fn layout() -> SavedLayout {
        let mut tree = Tree::new(Axis::Vertical);
        tree.insert(WindowId(2), None);
        tree.insert(WindowId(1), None);
        SavedLayout {
            groups: Vec::new(),
            apps: vec!["editor".into(), "chat".into()],
            tree: tree.snapshot(),
        }
    }

    #[test]
    fn layouts_survive_normal_journal_cleanup_and_merge_independent_sessions() {
        let dir = std::env::temp_dir().join(format!("moon-saved-layouts-{}", std::process::id()));
        let path = dir.join("history.json");
        let first = WorkspaceHistory::open(path.clone());
        let mut second = WorkspaceHistory::open(path.clone());
        let journal = dir.join("journal.json");
        let writer = JournalWriter::start(journal.clone(), Some(first)).unwrap();
        let mut checkpoint = Journal::new(42);
        checkpoint.saved_layouts = Arc::new(Layouts::from([("Writing".into(), layout())]));
        writer.submit(checkpoint).unwrap();
        writer.flush().unwrap();
        drop(writer);
        assert!(!fs::read_to_string(&journal).unwrap().contains("editor"));
        fs::remove_file(&journal).unwrap();
        let desired = Arc::new(Layouts::from([("Reading".into(), layout())]));
        let lock = second.try_lock().unwrap().unwrap();
        assert!(second.save_layouts(&desired).unwrap());
        drop(lock);
        assert!(!second.save_layouts(&desired).unwrap());
        let reopened = WorkspaceHistory::open(path);
        assert_eq!(reopened.layouts.len(), 2);
        assert_eq!(reopened.layouts["Writing"], layout());
        assert_eq!(reopened.layouts["Reading"], layout());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exit_with_a_busy_history_lock_preserves_layout_edits_and_undo() {
        let dir = std::env::temp_dir().join(format!("moon-queued-layouts-{}", std::process::id()));
        let path = dir.join("history.json");
        let owner = WorkspaceHistory::open(path.clone());
        let lock = owner.try_lock().unwrap().unwrap();
        let checkpoint = |name: &str, layouts: Layouts| {
            let writer =
                JournalWriter::start(dir.join(name), Some(WorkspaceHistory::open(path.clone())))
                    .unwrap();
            let mut journal = Journal::new(42);
            journal.saved_layouts = Arc::new(layouts);
            writer.submit(journal).unwrap();
            writer.flush().unwrap();
        };
        let first = Layouts::from([("Work".into(), layout()), ("Play".into(), layout())]);
        checkpoint("first.json", first.clone());
        assert_eq!(*WorkspaceHistory::open(path.clone()).layouts, first);
        let second = Layouts::from([("Play".into(), layout())]);
        checkpoint("second.json", second.clone());
        drop(lock);
        let reopened = WorkspaceHistory::open(path.clone());
        assert_eq!(*reopened.layouts, second);
        assert_eq!(read(&path.with_extension("layouts.json")).unwrap(), second);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn malformed_slots_are_ignored_and_unreadable_layouts_cannot_break_recovery() {
        let dir = std::env::temp_dir().join(format!("moon-invalid-layouts-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.json");
        let sidecar = path.with_extension("layouts.json");
        let mut invalid = layout();
        invalid.apps[0] = r"C:\NotAnAppSlot.exe".into();
        let data = Store {
            version: 1,
            layouts: Layouts::from([("Bad".into(), invalid), ("Good".into(), layout())]),
        };
        fs::write(&sidecar, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(read(&sidecar).unwrap(), Layouts::from([("Good".into(), layout())]));
        File::create(&sidecar).unwrap().set_len(LIMIT + 1).unwrap();
        assert!(read(&sidecar).is_err());
        fs::write(&sidecar, b"bad").unwrap();
        let journal = dir.join("journal.json");
        let writer =
            JournalWriter::start(journal.clone(), Some(WorkspaceHistory::open(path))).unwrap();
        let mut checkpoint = Journal::new(42);
        checkpoint.saved_layouts = Arc::new(Layouts::from([("Work".into(), layout())]));
        writer.submit(checkpoint).unwrap();
        writer.flush().unwrap();
        drop(writer);
        assert_eq!(Journal::read(&journal).unwrap().owner_birth, 42);
        assert_eq!(fs::read(&sidecar).unwrap(), b"bad");
        fs::remove_dir_all(dir).unwrap();
    }
}

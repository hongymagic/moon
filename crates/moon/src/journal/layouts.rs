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

pub(super) fn read(path: &Path) -> Result<Layouts> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Layouts::new()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "workspace layout file exceeds 1 MiB");
    let mut data: Store = serde_json::from_slice(&bytes).context("decode workspace layouts")?;
    ensure!(data.version == 1, "unsupported workspace layout format");
    // A malformed slot on one workspace cannot affect other workspaces.
    data.layouts.retain(|name, layout| !name.trim().is_empty() && layout.valid());
    Ok(data.layouts)
}

impl WorkspaceHistory {
    pub(super) fn save_layouts(&mut self, updated: &Arc<Layouts>) -> Result<bool> {
        if self.layouts == *updated {
            return Ok(false);
        }
        let Some(_lock) = self.try_lock()? else { return Ok(true) };
        let path = self.path.with_extension("layouts.json");
        // Merge only this session's edits under the history lock. Another
        // session may have rearranged a different workspace since we opened it.
        let mut layouts = read(&path)?;
        for (name, old) in self.layouts.iter() {
            if !updated.contains_key(name) && layouts.get(name) == Some(old) {
                layouts.remove(name);
            }
        }
        for (name, layout) in updated.iter() {
            if self.layouts.get(name) != Some(layout) {
                ensure!(layout.valid(), "invalid workspace layout");
                layouts.insert(name.clone(), layout.clone());
            }
        }
        let bytes = serde_json::to_vec(&Store { version: 1, layouts })?;
        ensure!(bytes.len() as u64 <= LIMIT, "workspace layouts exceed 1 MiB");
        save_atomic(&path, &bytes)?;
        self.layouts = updated.clone();
        Ok(false)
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
        SavedLayout { apps: vec!["editor".into(), "chat".into()], tree: tree.snapshot() }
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

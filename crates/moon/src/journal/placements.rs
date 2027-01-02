//! A user-initiated preference edit must report an I/O error before Overview
//! confirms it. No writes occur on window close, focus or ordinary admission.
use super::{save_atomic, try_lock_state};
use anyhow::{Context, Result, ensure};
use moon_core::world::SavedPlacement;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
};

type Placements = BTreeMap<String, SavedPlacement>;
const LIMIT: u64 = 1_048_576;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    apps: Placements,
}

pub(crate) fn read(path: &Path) -> Result<Placements> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Placements::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Saved placements exceed 1 MiB");
    let data: Store = serde_json::from_slice(&bytes).context("Read saved placements")?;
    ensure!(
        data.version == 1 && data.apps.iter().all(|(app, pref)| pref.valid_for(app)),
        "Invalid saved placements"
    );
    Ok(data.apps)
}

pub(crate) fn update(path: &Path, before: &Placements, after: &Placements) -> Result<Placements> {
    let _lock =
        try_lock_state(path)?.context("Another session is saving placements. Try again.")?;
    let mut current = read(path)?;
    for app in before.keys().chain(after.keys().filter(|app| !before.contains_key(*app))) {
        if before.get(app) == after.get(app) {
            continue;
        }
        ensure!(
            before.get(app) == current.get(app) || after.get(app) == current.get(app),
            "Another session changed this placement. Restart Moon to load it."
        );
        if let Some(pref) = after.get(app) {
            ensure!(pref.valid_for(app), "Invalid saved placement");
            current.insert(app.clone(), pref.clone());
        } else {
            current.remove(app);
        }
    }
    let data = Store { version: 1, apps: current };
    let bytes = serde_json::to_vec(&data)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Saved placements exceed 1 MiB");
    save_atomic(path, &bytes).context("Save app placements")?;
    Ok(data.apps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::geometry::Direction;
    use std::fs;

    #[test]
    fn placement_files_merge_independent_edits_and_reject_stale_forget() {
        let dir = std::env::temp_dir().join(format!("moon-placement-{}", std::process::id()));
        let path = dir.join("placements.json");
        let empty = read(&path).unwrap();
        let tile =
            SavedPlacement::Tile { neighbor: "editor".into(), side: Direction::Right, share: 0.35 };
        let float = SavedPlacement::Float { width: 728, height: 510 };
        let terminal = Placements::from([("terminal".into(), tile)]);
        assert_eq!(update(&path, &empty, &terminal).unwrap(), terminal);
        let chat = Placements::from([("chat".into(), float.clone())]);
        let both = update(&path, &empty, &chat).unwrap();
        assert_eq!(read(&path).unwrap().len(), 2);
        let lock = try_lock_state(&path).unwrap().unwrap();
        let inherited = lock.0.try_clone().unwrap();
        assert!(update(&path, &terminal, &empty).is_err());
        drop(lock);
        assert!(try_lock_state(&path).unwrap().is_some());
        drop(inherited);
        let mut changed = both.clone();
        changed.insert("terminal".into(), float);
        update(&path, &both, &changed).unwrap();
        assert!(update(&path, &terminal, &empty).is_err());
        assert_eq!(read(&path).unwrap(), changed);
        update(&path, &changed, &chat).unwrap();
        assert_eq!(read(&path).unwrap(), chat);
        assert!(!fs::read_to_string(&path).unwrap().contains("terminal"));
        fs::write(&path, b"bad").unwrap();
        assert!(update(&path, &empty, &chat).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"bad");
        fs::remove_dir_all(dir).unwrap();
    }
}

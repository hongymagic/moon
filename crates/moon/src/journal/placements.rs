//! Explicit edits are infrequent. Save under a separate nonblocking lock
//! before reporting success, independent of recovery and workspace routing.
use anyhow::{Context, Result, bail, ensure};
use moon_core::world::RememberedPlacement;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::Path;

pub(crate) type Preferences = BTreeMap<String, RememberedPlacement>;

const LIMIT: u64 = 1_048_576;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    preferences: Preferences,
}

fn read_file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "app placement file exceeds 1 MiB");
    Ok(Some(serde_json::from_slice(&bytes).context("decode app placements")?))
}

pub(crate) fn read(path: &Path) -> Result<Preferences> {
    let Some(data) = read_file::<Store>(path)? else { return Ok(Preferences::new()) };
    ensure!(data.version == 1, "unsupported app placement format");
    let prefs = data.preferences;
    for (name, placement) in &prefs {
        ensure!(placement.valid(name), "invalid app placement");
    }
    Ok(prefs)
}

pub(crate) fn update(
    path: &Path,
    app: &str,
    previous: Option<&RememberedPlacement>,
    value: Option<&RememberedPlacement>,
) -> Result<Preferences> {
    std::fs::create_dir_all(path.parent().context("placement file has no parent")?)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            bail!("Another Moon session is saving placements. Try again.")
        }
        Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    let mut prefs = read(path)?;
    if prefs.get(app) != previous {
        bail!(
            "Another session changed this app's placement. Restart Moon to load the latest version."
        );
    }
    if let Some(value) = value {
        ensure!(value.valid(app), "invalid app placement");
        prefs.insert(app.to_string(), value.clone());
    } else {
        prefs.remove(app);
    }
    let store = Store { version: 1, preferences: prefs };
    let bytes = serde_json::to_vec(&store)?;
    ensure!(bytes.len() as u64 <= LIMIT, "app placements exceed 1 MiB");
    super::save_atomic(path, &bytes)?;
    Ok(store.preferences)
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::geometry::{Direction, Size};

    #[test]
    fn preferences_round_trip_merge_and_forget_without_losing_a_concurrent_edit() {
        let dir = std::env::temp_dir().join(format!("moon-placements-{}", std::process::id()));
        let path = dir.join("app-placements-v1.json");
        let tile = RememberedPlacement::Tile {
            neighbor: "editor".into(),
            side: Direction::Right,
            share: 0.375,
        };
        let float = RememberedPlacement::Float { size: Size { width: 750, height: 550 } };
        assert!(read(&path).unwrap().is_empty());
        update(&path, "terminal", None, Some(&tile)).unwrap();
        let data = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&data).unwrap(),
            serde_json::json!({"version":1,"preferences":{"terminal":{"kind":"tile","neighbor":"editor","side":"right","share":0.375}}})
        );
        let lock = File::open(path.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(update(&path, "terminal", Some(&tile), None).is_err());
        drop(lock);
        update(&path, "browser", None, Some(&float)).unwrap();
        assert!(update(&path, "terminal", None, Some(&float)).is_err());
        update(&path, "terminal", Some(&tile), Some(&float)).unwrap();
        assert!(update(&path, "terminal", Some(&tile), None).is_err());
        let reopened = read(&path).unwrap();
        assert_eq!(reopened["terminal"], float);
        update(&path, "terminal", Some(&float), None).unwrap();
        assert_eq!(read(&path).unwrap(), Preferences::from([("browser".to_string(), float)]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn do_not_overwrite_unreadable_or_invalid_preferences() {
        let dir =
            std::env::temp_dir().join(format!("moon-invalid-placements-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        for invalid in [
            r#"{"version":2,"preferences":{}}"#.to_owned(),
            r#"{"version":1,"preferences":{"app":{"kind":"float","size":{"width":0,"height":40}}}}"#.to_owned(),
            r#"{"version":1,"preferences":{"app":{"kind":"tile","neighbor":"editor","side":"right","share":0.5,"title":"private"}}}"#.to_owned(),
            " ".repeat(LIMIT as usize + 1),
        ] {
            std::fs::write(&path,&invalid).unwrap();
            assert!(read(&path).is_err());
            assert!(update(&path,"app",None,None).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(),invalid);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

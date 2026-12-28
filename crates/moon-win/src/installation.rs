//! Shared installation identity and migrated per-account configuration selection.
pub mod updates;

pub fn optional<T>(result: windows_registry::Result<T>) -> Result<Option<T>, String> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error)
            if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
                .iter()
                .any(|code| code.to_hresult().0 == error.code().0) =>
        {
            Ok(None)
        }
        Err(error) => Err(error.to_string()),
    }
}

pub fn registered_image(
    root: &windows_registry::Key,
    registration: &str,
    image_name: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    let Some(directory) =
        optional(root.open(registration).and_then(|k| k.get_string("Directory")))?
    else {
        return Ok(None);
    };
    let installed = std::path::Path::new(&directory).join(image_name);
    Ok(is_current_image(&installed)?.then_some(installed))
}

pub fn is_current_image(installed: &std::path::Path) -> Result<bool, String> {
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(installed.is_file()
        && std::fs::canonicalize(installed).map_err(|e| e.to_string())?
            == std::fs::canonicalize(current).map_err(|e| e.to_string())?)
}

pub const MACHINE_INSTALL: &str = r"Software\MoonWM\MachineInstall";
pub const PREFERENCES: &str = r"Software\MoonWM\Preferences";

pub fn selected_config(
    explicit: Option<std::path::PathBuf>,
    image_name: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    if explicit.is_some()
        || registered_image(windows_registry::LOCAL_MACHINE, MACHINE_INSTALL, image_name)?.is_none()
    {
        return Ok(explicit);
    }
    migrated_config(PREFERENCES)
}

fn migrated_config(key: &str) -> Result<Option<std::path::PathBuf>, String> {
    use std::path::{Component, PathBuf, Prefix};
    use windows_registry::{CURRENT_USER, Type};
    let Some(value) = optional(CURRENT_USER.open(key).and_then(|k| k.get_value("LaunchConfig")))?
    else {
        return Ok(None);
    };
    if value.ty() != Type::String {
        return Err("Moon's saved configuration path must be a Windows registry string.".into());
    }
    let text = String::try_from(value).map_err(|e| e.to_string())?;
    let path = PathBuf::from(&text);
    let file_path = matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(
        prefix.kind(), Prefix::Disk(_) | Prefix::UNC(_, _) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _)
    ));
    if text.contains('\0') || !file_path || !path.is_absolute() || path.file_name().is_none() {
        return Err("Moon's saved configuration path must be an absolute file path.".into());
    }
    // Retain an explicit selection even when its share or file is unavailable.
    // The editor and the daemon must continue to refer to the same document.
    Ok(Some(path))
}

const USER_INSTALL: &str = r"Software\MoonWM\UserInstall";
const UPDATE_HEALTH: &str = r"Software\MoonWM\UpdateHealth";

/// A live upgrade keeps the old image mapped until every desktop has switched.
/// Require the transaction marker and installed version to agree.
fn pending(key: &windows_registry::Key) -> Option<String> {
    let version = key.get_string("PendingUpdate").ok()?;
    if version.len() > 16
        || version.is_empty()
        || version != key.get_string("UpdateVersion").ok()?
        || key.open("LiveUpgrade").ok()?.get_string("Phase").ok()? != "pending"
    {
        return None;
    }
    Some(version)
}

fn registered_update() -> Option<(&'static str, String)> {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

    for (root, registration, name) in
        [(LOCAL_MACHINE, MACHINE_INSTALL, "Machine"), (CURRENT_USER, USER_INSTALL, "User")]
    {
        let Some(version) = root.open(registration).ok().as_ref().and_then(pending) else {
            continue;
        };
        if registered_image(root, registration, "moon.exe").ok().flatten().is_some() {
            return Some((name, version));
        }
    }
    None
}

/// Only the installed daemon can initiate a handoff. The version is data, never
/// part of a path or command. Open Settings windows keep their own drafts.
pub fn pending_update(running_version: &str) -> Option<String> {
    let (_, version) = registered_update()?;
    (version != running_version).then_some(version)
}

fn report_health(version: &str, result: &str) -> Result<(), String> {
    let Some((edition, pending)) = registered_update() else { return Ok(()) };
    if version == pending {
        windows_registry::CURRENT_USER
            .create(UPDATE_HEALTH)
            .and_then(|key| key.set_string(edition, format!("{version}:{result}")))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub fn confirm_update(version: &str) -> Result<(), String> {
    report_health(version, "confirmed")
}

pub fn reject_update(version: &str) -> Result<(), String> {
    report_health(version, "rejected")
}

pub(crate) fn previous_daemon(image: &std::path::Path, machine: bool) -> bool {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    let (root, name) =
        if machine { (LOCAL_MACHINE, MACHINE_INSTALL) } else { (CURRENT_USER, USER_INSTALL) };
    let Ok(key) = root.open(name) else { return false };
    let Ok(dir) = key.get_string("Directory") else { return false };
    crate::ipc::same_path(&std::path::PathBuf::from(dir).join("moon.exe"), image)
        && pending(&key).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_marker_requires_an_activated_pair_and_pending_transaction() {
        use windows_registry::CURRENT_USER;
        let key =
            format!(r"Software\MoonWM-Test-{}", windows::core::GUID::new().unwrap().to_u128());
        {
            let installation = CURRENT_USER.create(&key).unwrap();
            let version = "2026.12.06-65535";
            installation.set_string("PendingUpdate", version).unwrap();
            installation.set_string("UpdateVersion", version).unwrap();
            assert_eq!(pending(&installation), None);
            let state = installation.create("LiveUpgrade").unwrap();
            for phase in ["staging", "moving", "activated", "reverting", "cleaning"] {
                state.set_string("Phase", phase).unwrap();
                assert_eq!(pending(&installation), None);
            }
            state.set_string("Phase", "pending").unwrap();
            assert_eq!(pending(&installation).as_deref(), Some(version));
            installation.set_string("UpdateVersion", "2026.12.05-0").unwrap();
            assert_eq!(pending(&installation), None);
        }
        CURRENT_USER.remove_tree(key).unwrap();
    }

    #[test]
    fn registration_matches_the_running_image_not_just_a_known_directory() {
        use windows_registry::CURRENT_USER;
        let key =
            format!(r"Software\MoonWM-Test-{}", windows::core::GUID::new().unwrap().to_u128());
        let image = std::env::current_exe().unwrap();
        let name = image.file_name().unwrap().to_str().unwrap();
        assert!(registered_image(CURRENT_USER, &key, name).unwrap().is_none());
        let registration = CURRENT_USER.create(&key).unwrap();
        registration.set_string("Directory", image.parent().unwrap().to_str().unwrap()).unwrap();
        assert_eq!(registered_image(CURRENT_USER, &key, name).unwrap(), Some(image.clone()));
        assert!(registered_image(CURRENT_USER, &key, "other.exe").unwrap().is_none());
        drop(registration);
        CURRENT_USER.remove_tree(key).unwrap();
    }

    #[test]
    fn migrated_config_preserves_the_selected_file_and_requires_a_literal_absolute_path() {
        use std::path::PathBuf;
        use windows_registry::CURRENT_USER;
        let key =
            format!(r"Software\MoonWM-Test-{}", windows::core::GUID::new().unwrap().to_u128());
        assert_eq!(migrated_config(&key).unwrap(), None);
        let prefs = CURRENT_USER.create(&key).unwrap();
        for path in [r"C:\Owned test\桌面.toml", r"\\server\share\my settings.toml"] {
            prefs.set_string("LaunchConfig", path).unwrap();
            assert_eq!(migrated_config(&key).unwrap(), Some(PathBuf::from(path)));
        }
        for path in
            [r"relative.toml", r"C:relative.toml", r"\relative.toml", r"C:\", r"\\.\pipe\name"]
        {
            prefs.set_string("LaunchConfig", path).unwrap();
            assert!(migrated_config(&key).is_err(), "{path}");
        }
        prefs.set_u32("LaunchConfig", 42).unwrap();
        assert!(migrated_config(&key).is_err());
        let explicit = Some(PathBuf::from("chosen.toml"));
        assert_eq!(selected_config(explicit.clone(), "moon.exe").unwrap(), explicit);
        drop(prefs);
        CURRENT_USER.remove_tree(key).unwrap();
    }
}

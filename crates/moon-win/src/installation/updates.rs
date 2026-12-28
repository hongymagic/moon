//! Read the update record for this copy of Settings. Only the scheduled task installs releases.
use super::{MACHINE_INSTALL, USER_INSTALL, optional, registered_image};
use serde::Serialize;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

#[derive(Serialize)]
pub struct Status {
    version: String,
    machine: bool,
    architecture: String,
    state: &'static str,
    next_ms: Option<u64>,
}

fn registration() -> Result<Option<(Key, bool)>, String> {
    for (root, path, machine) in
        [(LOCAL_MACHINE, MACHINE_INSTALL, true), (CURRENT_USER, USER_INSTALL, false)]
    {
        if registered_image(root, path, "moon-settings.exe")?.is_some() {
            let key = root.open(path).map_err(|e| e.to_string())?;
            if optional(key.get_string("UpdateSequence"))?
                .is_some_and(|s| s.parse::<i32>().is_ok_and(|n| n > 0))
            {
                return Ok(Some((key, machine)));
            }
            break;
        }
    }
    Ok(None)
}

fn helper() -> Result<PathBuf, String> {
    // Never use a command or executable path supplied by the WebView or the registry.
    let path = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("MoonUpdate.exe");
    if !path.is_file() {
        return Err("The Moon updater is missing. Run the installer for this edition again.".into());
    }
    Ok(path)
}

fn next_check(ticks: &str) -> Option<u64> {
    // The updater stores UTC .NET ticks (100 ns since 0001-01-01).
    let ticks = ticks.parse::<u64>().ok()?;
    Some(ticks.checked_sub(621_355_968_000_000_000)? / 10_000)
}

fn read_status(key: &Key, machine: bool) -> Result<Status, String> {
    let version = key.get_string("UpdateVersion").map_err(|e| e.to_string())?;
    let architecture = key.get_string("UpdateArchitecture").map_err(|e| e.to_string())?;
    if !release_version(&version) || !matches!(architecture.as_str(), "x64" | "arm64") {
        return Err("Moon could not read the installed release. Run the installer again.".into());
    }
    let state = match optional(key.get_string("UpdateStatus"))?.as_deref() {
        None => "waiting",
        Some("current") => "current",
        Some("installing") => "installing",
        Some("pending") => "pending",
        Some("rejected") => "rejected",
        Some("interrupted") => "interrupted",
        Some(value) if value.starts_with("retry-") => "retry",
        _ => "unknown",
    };
    let next_ms = optional(key.get_string("UpdateNext"))?.as_deref().and_then(next_check);
    Ok(Status { version, machine, architecture, state, next_ms })
}

pub fn status() -> Result<Option<Status>, String> {
    let Some((key, machine)) = registration()? else { return Ok(None) };
    helper()?;
    read_status(&key, machine).map(Some)
}

fn release_version(text: &str) -> bool {
    (12..=16).contains(&text.len())
        && text.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'.',
            10 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// Query the signed feed without touching the installer, the schedule or its backoff.
pub fn check() -> Result<String, String> {
    if registration()?.is_none() {
        return Err("Use the release page to check this copy of Moon.".into());
    }
    let mut child = Command::new(helper()?)
        .arg("query")
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start Moon’s update helper. Run the installer again.")?;
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => {
                return Err(
                    "Could not verify the latest release. Check your connection and try again."
                        .into(),
                );
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The update check timed out. Try again.".into());
            }
        }
    }
    let mut response = String::new();
    let invalid = "The updater returned an unexpected result. Try again.";
    child
        .stdout
        .take()
        .ok_or(invalid)?
        .take(64)
        .read_to_string(&mut response)
        .map_err(|_| invalid)?;
    let result = response.trim_end();
    if result == "busy" {
        return Err("Moon is already checking or installing an update. Try again shortly.".into());
    }
    if !matches!(result, "current" | "held") && !release_version(result) {
        return Err(invalid.into());
    }
    Ok(result.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_known_update_states_and_converts_utc_ticks_before_serialization() {
        let path =
            format!(r"Software\MoonWM-Test-{}", windows::core::GUID::new().unwrap().to_u128());
        let key = CURRENT_USER.create(&path).unwrap();
        key.set_string("UpdateVersion", "2026.12.06-0").unwrap();
        key.set_string("UpdateArchitecture", "arm64").unwrap();
        assert_eq!(read_status(&key, false).unwrap().state, "waiting");
        key.set_string("UpdateNext", "638355968000000000").unwrap();
        key.set_string("UpdateStatus", "retry-WebException").unwrap();
        let status = read_status(&key, true).unwrap();
        assert_eq!(status.state, "retry");
        assert_eq!(status.next_ms, Some(1_700_000_000_000));
        key.set_string("UpdateStatus", "unexpected").unwrap();
        key.set_string("UpdateNext", "0").unwrap();
        let status = read_status(&key, true).unwrap();
        assert_eq!(status.state, "unknown");
        assert_eq!(status.next_ms, None);
        key.set_string("UpdateVersion", "malformed").unwrap();
        assert!(read_status(&key, true).is_err());
        drop(key);
        CURRENT_USER.remove_tree(path).unwrap();
    }
}

//! The registered updater owns package selection, verification and installation.
use super::{MACHINE_INSTALL, UPDATE_HEALTH, USER_INSTALL, optional, registered_image};
use serde::Serialize;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

#[cfg(test)]
mod fixture;

const BUSY: &str = "Moon is already checking or installing an update. Try again shortly.";
const TASK_UNAVAILABLE: &str = "Windows couldn’t start Moon’s update task. Check Task Scheduler or run the latest installer for all users.";
const WAITING: &str = "Moon hasn’t finished updating. It can continue in the background. Check the installed version again shortly.";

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
        Some("pending") => {
            let edition = if machine { "Machine" } else { "User" };
            if CURRENT_USER
                .open(UPDATE_HEALTH)
                .and_then(|key| key.get_string(edition))
                .is_ok_and(|value| value == format!("{version}:confirmed"))
            {
                "finishing"
            } else {
                "pending"
            }
        }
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

/// The only helper reply that represents an available release.
pub fn release_version(text: &str) -> bool {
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
    query_helper(&helper()?)
}

fn query_helper(path: &std::path::Path) -> Result<String, String> {
    let mut child = Command::new(path)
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
        return Err(BUSY.into());
    }
    if !matches!(result, "current" | "held") && !release_version(result) {
        return Err(invalid.into());
    }
    Ok(result.to_owned())
}

// The privileged task has a fixed, parameterless action. Settings can run
// it and observe the result, but cannot change it or supply a file or URL.
fn machine_install(key: &Key) -> Result<i32, String> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::Path};
    use windows::{
        Win32::System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            TaskScheduler::{
                IExecAction, ITaskService, TASK_STATE_QUEUED, TASK_STATE_READY, TASK_STATE_RUNNING,
                TaskScheduler,
            },
            Variant::VARIANT,
        },
        core::{BSTR, Interface},
    };
    let directory = PathBuf::from(key.get_string("Directory").map_err(|_| TASK_UNAVAILABLE)?);
    let _apartment = crate::platform::Apartment::new().map_err(|_| TASK_UNAVAILABLE)?;
    let task = (|| unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        service.GetFolder(&BSTR::from(r"\"))?.GetTask(&BSTR::from("MoonWM.UpdateNow.Machine"))
    })()
    .map_err(|_| TASK_UNAVAILABLE)?;
    // A task name collision or local administrative edit must not turn
    // Update now into a way to run an unrelated action.
    let matches = (|| unsafe {
        let definition = task.Definition()?;
        let actions = definition.Actions()?;
        let mut count = 0;
        actions.Count(&mut count)?;
        if count != 1 {
            return Ok::<_, windows::core::Error>(false);
        }
        let action: IExecAction = actions.get_Item(1)?.cast()?;
        let (mut file, mut args, mut work) = (BSTR::new(), BSTR::new(), BSTR::new());
        action.Path(&mut file)?;
        action.Arguments(&mut args)?;
        action.WorkingDirectory(&mut work)?;
        let same = |actual: &BSTR, expected: &Path| {
            crate::ipc::same_path(Path::new(&OsString::from_wide(actual)), expected)
        };
        Ok("install" == args
            && same(&file, &directory.join("MoonUpdate.exe"))
            && same(&work, &directory))
    })()
    .map_err(|_| TASK_UNAVAILABLE)?;
    if !matches {
        return Err(TASK_UNAVAILABLE.into());
    }
    unsafe {
        match task.State().map_err(|_| TASK_UNAVAILABLE)? {
            TASK_STATE_READY => (),
            TASK_STATE_RUNNING | TASK_STATE_QUEUED => return Err(BUSY.into()),
            _ => return Err(TASK_UNAVAILABLE.into()),
        }
        let previous = task.LastRunTime().map_err(|_| TASK_UNAVAILABLE)?;
        let _instance = task.Run(&VARIANT::default()).map_err(|_| TASK_UNAVAILABLE)?;
        let start = Instant::now();
        let mut started = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            match task.State().map_err(|_| WAITING)? {
                TASK_STATE_RUNNING | TASK_STATE_QUEUED => started = true,
                TASK_STATE_READY => {
                    // Run can succeed without starting a disabled action.
                    // Never use a previous run's result as this request's.
                    if started || task.LastRunTime().map_err(|_| WAITING)? != previous {
                        return task.LastTaskResult().map_err(|_| WAITING.into());
                    }
                    if start.elapsed() > Duration::from_secs(10) {
                        return Err(TASK_UNAVAILABLE.into());
                    }
                }
                _ => return Err(TASK_UNAVAILABLE.into()),
            }
            if start.elapsed() > Duration::from_mins(12) {
                return Err(WAITING.into());
            }
        }
    }
}

fn user_install(path: PathBuf) -> Result<i32, String> {
    let mut child = Command::new(path)
        .arg("install")
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start Moon’s update helper. Run the installer again.")?;
    let deadline = Instant::now() + Duration::from_mins(12);
    loop {
        if let Some(status) = child.try_wait().map_err(|_| WAITING)? {
            return status.code().ok_or_else(|| WAITING.into());
        }
        // Do not kill a writer or interrupt recovery if the UI times out.
        if Instant::now() >= deadline {
            return Err(WAITING.into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The helper exits before Setup replaces it. Wait for Setup's durable
/// activation marker, not just the helper's successful launch.
pub fn install() -> Result<String, String> {
    let Some((key, machine)) = registration()? else {
        return Err("This copy of Moon has no registered updater.".into());
    };
    install_registered(&key, machine, helper()?)
}

fn install_registered(key: &Key, machine: bool, path: PathBuf) -> Result<String, String> {
    let before = read_status(key, machine)?;
    if before.state == "installing" {
        return Err(BUSY.into());
    }
    let code = if machine { machine_install(key)? } else { user_install(path)? };
    // MoonUpdate.Result. Bit 29 is reserved for application-defined errors.
    // A scheduler or process error must never be interpreted as "current".
    match code {
        0 => (),
        0x2000_0001 => return Err(BUSY.into()),
        0x2000_0002 => return Err("Moon is still finishing the previous update. Leave Moon running on an unlocked, idle desktop and try again.".into()),
        0x2000_0003 => return Ok("current".into()),
        0x2000_0004 => return Ok("held".into()),
        0x2000_0005 => return Err("Wait a minute before requesting another update.".into()),
        _ => return Err("Moon couldn’t download or verify the update. Check your connection and try again.".into()),
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let now = read_status(key, machine)?;
        if now.version != before.version
            && (super::pending(key).as_ref() == Some(&now.version) || now.state == "current")
        {
            return Ok("installed".into());
        }
        if matches!(now.state, "retry" | "rejected" | "interrupted") {
            return Err(
                "The update didn’t finish. Check the installed version and try again.".into()
            );
        }
        if Instant::now() >= deadline {
            return Err(WAITING.into());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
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

//! Own the test display for the lifetime of the hosted mixed-DPI fixture.
//! Keep the PnP callback in the native image. A managed delegate thunk has
//! no backing module and SwDeviceCreate can reject it with ERROR_MOD_NOT_FOUND.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use moon_win::platform;
    use std::{env, ffi::c_void, io, sync::OnceLock, thread, time::Duration};
    use windows::{
        Win32::Devices::{
            Display::{SDC_APPLY, SDC_TOPOLOGY_EXTEND, SetDisplayConfig},
            Enumeration::Pnp::{
                HSWDEVICE, SW_DEVICE_CREATE_INFO, SWDeviceCapabilitiesDriverRequired,
                SWDeviceCapabilitiesRemovable, SWDeviceCapabilitiesSilentInstall, SwDeviceCreate,
            },
        },
        core::{HRESULT, Owned, PCWSTR, w},
    };

    static CREATED: OnceLock<(HRESULT, String)> = OnceLock::new();
    unsafe extern "system" fn created(
        _: HSWDEVICE,
        result: HRESULT,
        _: *const c_void,
        instance: PCWSTR,
    ) {
        // The instance string belongs to PnP and is valid only inside the callback.
        let id = if instance.is_null() {
            String::new()
        } else {
            unsafe { instance.to_string() }.unwrap_or_default()
        };
        let _ = CREATED.set((result, id));
    }

    if env::var("MOON_TEST_RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
        || env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || env::var("GITHUB_EVENT_NAME").as_deref() != Ok("push")
        || env::var("GITHUB_REF").as_deref() != Ok("refs/heads/main")
        || !platform::session_interactive()?
    {
        return Err("The mixed-DPI helper requires the hosted main-branch desktop".into());
    }
    platform::enable_dpi_awareness()?;
    if platform::monitors()?.len() != 1 {
        return Err("Expected one display on a fresh runner".into());
    }
    let info = SW_DEVICE_CREATE_INFO {
        cbSize: size_of::<SW_DEVICE_CREATE_INFO>() as u32,
        pszInstanceId: w!("MoonMixedDpi"),
        pszzHardwareIds: w!("MttVDD\0"), // MULTI_SZ
        CapabilityFlags: (SWDeviceCapabilitiesRemovable.0
            | SWDeviceCapabilitiesSilentInstall.0
            | SWDeviceCapabilitiesDriverRequired.0) as u32,
        pszDeviceDescription: w!("Moon mixed-DPI test display"),
        ..Default::default()
    };
    // The default handle lifetime removes the device even on process exit.
    let device = unsafe {
        Owned::new(SwDeviceCreate(
            w!("MoonDisplayTest"),
            w!(r"HTREE\ROOT\0"),
            &info,
            None,
            Some(created),
            None,
        )?)
    };
    for _ in 0..300 {
        if CREATED.get().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let (status, id) = CREATED.get().ok_or("PnP enumeration timed out")?;
    eprintln!("PnP display instance {id}, status {status:?}");
    status.ok()?;

    // PnP can complete before the first monitor arrives. Give Windows a
    // chance to auto-extend before requesting the extended topology.
    let mut result = 0;
    for tick in 1..=30 {
        thread::sleep(Duration::from_secs(1));
        let displays = platform::monitors()?;
        if displays.len() == 2 {
            eprintln!("Extended desktop: {displays:?}");
            break;
        }
        if tick % 3 == 0 {
            result = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
        }
    }
    if platform::monitors()?.len() != 2 {
        return Err(format!("Display did not extend (SetDisplayConfig={result})").into());
    }
    // Closing the parent's pipe (including on failure) ends this fixture.
    println!("ready");
    io::stdin().read_line(&mut String::new())?;
    drop(device);
    for _ in 0..150 {
        if platform::monitors()?.len() == 1 {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("Windows did not remove the temporary display".into())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("mixed_dpi requires Windows");
}

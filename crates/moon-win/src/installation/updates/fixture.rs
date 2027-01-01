//! Exercise the Settings worker against the offline, signed CI installation.
//! The hosted Windows runner is usually an administrator. A check with that
//! token would pass even if Settings couldn't run the protected update task.
use super::*;
use crate::platform::wide;
use std::fs;
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, WAIT_OBJECT_0},
        Security::{Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, *},
        System::{StationsAndDesktops::*, Threading::*},
    },
    core::{BOOL, Owned, PCWSTR, PWSTR},
};

fn hosted_fixture() -> (Key, bool, PathBuf) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("MOON_TEST_RUNNER_ENVIRONMENT").as_deref(), Ok("github-hosted"));
    let (root, registration, machine) = match std::env::var("MOON_TEST_UPDATE_SCOPE").as_deref() {
        Ok("Machine") => (LOCAL_MACHINE, MACHINE_INSTALL, true),
        Ok("User") => (CURRENT_USER, USER_INSTALL, false),
        _ => panic!("Missing disposable update fixture"),
    };
    let key = root.open(registration).unwrap();
    assert_eq!(key.get_string("UpdateVersion").unwrap(), "2026.01.01-0");
    assert_eq!(key.get_string("UpdateCommit").unwrap(), "a".repeat(40));
    assert_eq!(key.get_string("UpdateSequence").unwrap(), "1");
    let dir = PathBuf::from(key.get_string("Directory").unwrap());
    assert!(dir.join(".feed/moon-update-v1.json").is_file());
    assert!(dir.is_absolute() && dir.ends_with("Moon"));
    (key, machine, dir.join("MoonUpdate.exe"))
}

fn with_admin_sid(test: impl FnOnce(PSID, bool)) {
    let mut buffer = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
    let sid = PSID(buffer.as_mut_ptr().cast());
    let mut size = SECURITY_MAX_SID_SIZE;
    let mut member = BOOL::default();
    unsafe {
        CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(sid), &mut size).unwrap();
        CheckTokenMembership(None, sid, &mut member).unwrap();
    }
    test(sid, member.as_bool());
}

#[test]
#[ignore = "only the disposable installation in validate-live-update.ps1"]
fn settings_installs_signed_fixture() {
    let (key, _, _) = hosted_fixture();
    run_worker();
    assert_eq!(key.get_string("UpdateCommit").unwrap(), "b".repeat(40));
    assert_eq!(key.get_string("PendingUpdate").unwrap(), "2026.01.02-0");
}

#[test]
#[ignore = "requires private desktop creation rights, never invokes the updater"]
fn restricted_worker_starts() {
    assert!(std::env::var_os("MOON_TEST_UPDATE_SCOPE").is_none());
    run_worker();
}

fn run_worker() {
    with_admin_sid(|sid, _| {
        let exe = std::env::current_exe().unwrap();
        let name = wide(exe.to_str().unwrap());
        let mut line = wide(&format!(
            r#""{}" --ignored --exact installation::updates::fixture::request_with_user_rights --nocapture"#,
            exe.display()
        ));
        let label = format!("Moon.Request.{}", windows::core::GUID::new().unwrap().to_u128());
        let directory = std::env::temp_dir().join(&label);
        let work = wide(directory.to_str().unwrap());
        let mut desktop = wide(&label);
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut child = PROCESS_INFORMATION::default();
        let (_, logon) = crate::ipc::identity().unwrap();
        let access = wide(&format!("D:P(A;;GA;;;SY)(A;;GA;;;{logon})"));
        unsafe {
            // The administrator's default desktop and object ACLs can depend on
            // the very group the probe must disable. Use a private non-input
            // desktop. Never change the interactive desktop's ACL.
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(access.as_ptr()),
                1,
                &mut descriptor,
                None,
            )
            .unwrap();
            let _storage = Owned::new(HLOCAL(descriptor.0));
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let private = CreateDesktopW(
                PCWSTR(desktop.as_ptr()),
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0,
                Some(&security),
            );
            let _desktop = Owned::new(private.unwrap());
            let mut original = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
                &mut original,
            )
            .unwrap();
            let original = Owned::new(original);
            let mut limited = HANDLE::default();
            let disable = [SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 }];
            CreateRestrictedToken(
                *original,
                DISABLE_MAX_PRIVILEGE,
                Some(&disable),
                None,
                None,
                &mut limited,
            )
            .unwrap();
            let limited = Owned::new(limited);
            let mut defaults = TOKEN_DEFAULT_DACL::default();
            let mut present = BOOL::default();
            let mut defaulted = BOOL::default();
            GetSecurityDescriptorDacl(
                descriptor,
                &mut present,
                &mut defaults.DefaultDacl,
                &mut defaulted,
            )
            .unwrap();
            assert!(present.as_bool() && !defaults.DefaultDacl.is_null());
            SetTokenInformation(
                *limited,
                TokenDefaultDacl,
                (&raw const defaults).cast(),
                size_of::<TOKEN_DEFAULT_DACL>() as u32,
            )
            .unwrap();
            // A child on a private desktop has no console. Capture its
            // result independently of the test harness exit code.
            fs::create_dir(&directory).unwrap();
            CreateProcessAsUserW(
                Some(*limited),
                PCWSTR(name.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                PCWSTR(work.as_ptr()),
                &startup,
                &mut child,
            )
            .unwrap();
            let process = Owned::new(child.hProcess);
            let _thread = Owned::new(child.hThread);
            assert_eq!(WaitForSingleObject(*process, 150_000), WAIT_OBJECT_0);
            let mut code = 1;
            GetExitCodeProcess(*process, &mut code).unwrap();
            let report = directory.join("result.json");
            let result = fs::read(&report);
            if result.is_ok() {
                fs::remove_file(report).unwrap();
            }
            fs::remove_dir(&directory).unwrap();
            assert_eq!(code, 0, "Restricted Settings worker failed with 0x{code:08x}");
            serde_json::from_slice::<Result<(), String>>(&result.unwrap()).unwrap().unwrap();
        }
    });
}

#[test]
#[ignore = "only a non-administrator in the disposable update fixture"]
fn request_with_user_rights() {
    with_admin_sid(|_, admin| assert!(!admin));
    assert!(!crate::platform::input_desktop_available().unwrap());
    let dir = std::env::current_dir().unwrap();
    assert!(dir.file_name().unwrap().to_str().unwrap().starts_with("Moon.Request."));
    let report = fs::File::create_new(dir.join("result.json")).unwrap();
    let result =
        if std::env::var_os("MOON_TEST_UPDATE_SCOPE").is_some() { run_update() } else { Ok(()) };
    serde_json::to_writer(report, &result).unwrap();
}

fn run_update() -> Result<(), String> {
    let (key, machine, helper) = hosted_fixture();
    let offer = query_helper(&helper).map_err(|e| format!("Checking the fixture: {e}"))?;
    if offer != "2026.01.02-0" {
        return Err(format!("Unexpected offer {offer}"));
    }
    let installed = install_registered(&key, machine, helper)
        .map_err(|e| format!("Installing the fixture: {e}"))?;
    if installed != "installed" {
        return Err(format!("Unexpected update result {installed}"));
    }
    Ok(())
}

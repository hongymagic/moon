//! Exercise the Settings worker against the offline, signed CI installation.
//! The hosted Windows runner is usually an administrator. A check with that
//! token would pass even if Settings couldn't run the protected update task.
use super::*;
use crate::platform::wide;
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Security::*,
        System::Threading::*,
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
    with_admin_sid(|sid, admin| {
        if !admin {
            request_with_user_rights();
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let name = wide(exe.to_str().unwrap());
        let mut line = wide(&format!(
            r#""{}" --ignored --exact installation::updates::fixture::request_with_user_rights --nocapture"#,
            exe.display()
        ));
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut child = PROCESS_INFORMATION::default();
        unsafe {
            let mut original = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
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
            CreateProcessAsUserW(
                Some(*limited),
                PCWSTR(name.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                None,
                &startup,
                &mut child,
            )
            .unwrap();
            let process = Owned::new(child.hProcess);
            let _thread = Owned::new(child.hThread);
            assert_eq!(WaitForSingleObject(*process, 150_000), WAIT_OBJECT_0);
            let mut code = 1;
            GetExitCodeProcess(*process, &mut code).unwrap();
            assert_eq!(code, 0, "Settings failed to install without administrator rights");
        }
    });
    assert_eq!(key.get_string("UpdateCommit").unwrap(), "b".repeat(40));
    assert_eq!(key.get_string("PendingUpdate").unwrap(), "2026.01.02-0");
}

#[test]
#[ignore = "only a non-administrator in the disposable update fixture"]
fn request_with_user_rights() {
    let (key, machine, helper) = hosted_fixture();
    with_admin_sid(|_, admin| assert!(!admin));
    assert_eq!(query_helper(&helper).unwrap(), "2026.01.02-0");
    assert_eq!(install_registered(&key, machine, helper).unwrap(), "installed");
}

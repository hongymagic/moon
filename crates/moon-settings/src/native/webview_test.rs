//! Run the bundled UI in an invisible WebView2 controller. The test supplies
//! synthetic runtime replies and saves only to a disposable configuration.
use super::*;
use moon_win::platform::wide;
use std::{io::Write, path::Path};
use tao::platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows};
use windows::{
    Win32::{
        Foundation::WAIT_OBJECT_0,
        System::{StationsAndDesktops::*, Threading::*},
    },
    core::{Owned, PWSTR},
};

const TEST: &str = "native::webview_test::loads_bundled_settings_and_validates_draft";

#[test]
#[ignore = "requires Windows with WebView2 and desktop creation rights"]
fn loads_bundled_settings_and_validates_draft() {
    // Hosted WebView2 can reject a parent HWND on a second desktop. Both
    // disposable runners inherit their desktop. Local tests stay isolated.
    let private = match std::env::var("MOON_WEBVIEW_TEST_DESKTOP").as_deref() {
        Ok("inherited") => false,
        Ok("private") | Err(std::env::VarError::NotPresent) => true,
        _ => panic!("unknown WebView2 test desktop"),
    };
    let directory = std::env::current_dir().unwrap();
    if directory.join("webview-fixture").is_file() {
        let name = directory.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("Moon.Settings."));
        assert_eq!(
            directory.parent().unwrap().canonicalize().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        if private {
            let mut startup = STARTUPINFOW::default();
            unsafe { GetStartupInfoW(&mut startup) };
            assert!(!startup.lpDesktop.is_null());
            assert_eq!(unsafe { startup.lpDesktop.to_string() }.unwrap(), name);
            assert!(!moon_win::platform::input_desktop_available().unwrap());
        }
        assert!(std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none());
        let result = exercise_page(&directory);
        let mut file = fs::File::create_new(directory.join("result.json")).unwrap();
        file.write_all(&serde_json::to_vec(&result).unwrap()).unwrap();
        return;
    }
    // WebView2 creates helper threads. Assigning just the test thread to a
    // desktop can leave the browser and controller on different desktops.
    let name = format!("Moon.Settings.{}.{}", std::process::id(), unsafe { GetCurrentThreadId() });
    let directory = std::env::temp_dir().join(&name);
    fs::create_dir(&directory).unwrap();
    let result = run_child(&name, &directory, private);
    // The browser process releases its profile after the controller exits.
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Err(error) = fs::remove_dir_all(&directory) {
        assert!(Instant::now() < deadline, "WebView2 profile cleanup failed: {error}");
        thread::sleep(Duration::from_millis(100));
    }
    let bytes = result.expect("read WebView2 test result");
    serde_json::from_slice::<Result<(), String>>(&bytes).unwrap().unwrap();
}

fn run_child(
    name: &str,
    directory: &Path,
    private: bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    fs::File::create_new(directory.join("webview-fixture"))?;
    let mut name = wide(name);
    let exe = std::env::current_exe()?;
    let entry = wide(exe.to_str().unwrap());
    let workdir = wide(directory.to_str().unwrap());
    let mut command = wide(&format!(r#""{}" --ignored --exact {TEST}"#, exe.display()));
    let mut startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut child = PROCESS_INFORMATION::default();
    unsafe {
        let _desktop = if private {
            let desktop = Owned::new(CreateDesktopW(
                PCWSTR(name.as_ptr()),
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0,
                None,
            )?);
            startup.lpDesktop = PWSTR(name.as_mut_ptr());
            Some(desktop)
        } else {
            None
        };
        CreateProcessW(
            PCWSTR(entry.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            PCWSTR(workdir.as_ptr()),
            &startup,
            &mut child,
        )?;
        let _thread = Owned::new(child.hThread);
        let process = Owned::new(child.hProcess);
        if WaitForSingleObject(*process, 60_000) != WAIT_OBJECT_0 {
            let _ = TerminateProcess(*process, 1);
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "WebView2 test process stalled",
            )
            .into());
        }
        let mut status = 1;
        GetExitCodeProcess(*process, &mut status)?;
        if status != 0 {
            return Err(std::io::Error::other(format!(
                "WebView2 test process exited with {status}"
            ))
            .into());
        }
    }
    Ok(fs::read(directory.join("result.json"))?)
}

fn exercise_page(directory: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM};
    let _apartment = moon_win::platform::Apartment::new().map_err(|e| e.to_string())?;
    // Exercise the native picker setup without opening it or modifying Shell history.
    let picker = crate::library_files::workspace_app_dialog()?;
    let options = unsafe { picker.GetOptions() }.map_err(|e| e.to_string())?;
    let required = FOS_DONTADDTORECENT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM;
    assert_eq!(options & required, required);
    drop(picker);
    let mut events = EventLoopBuilder::<UserEvent>::with_user_event().with_any_thread(true).build();
    let window =
        WindowBuilder::new().with_visible(false).build(&events).map_err(|e| e.to_string())?;
    let store = Store::new(directory.join("fixture.toml"));
    let mut context = WebContext::new(Some(directory.join("WebView2")));
    let webview = build_interface(
        &window,
        &mut context,
        events.create_proxy(),
        &crate::startup::Page::General,
        &None,
        false,
    )?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut draft = None;
    let mut calls = Vec::new();
    events.run_return(|event, _, flow| {
        if Instant::now() >= deadline || draft.is_some() {
            *flow = ControlFlow::Exit;
            return;
        }
        *flow = ControlFlow::WaitUntil(deadline);
        let Event::UserEvent(UserEvent::Call(call)) = event else { return };
        calls.push(call.method.clone());
        if call.method.starts_with("script-error") {
            *flow = ControlFlow::Exit;
            return;
        }
        let result = match call.method.as_str() {
            "load" => data(store.load().unwrap(), Path::new("fixture.toml"),
                json!({"running":false,"message":"Test mode"})),
            "overview" => json!({"managed_windows":0,"workspaces":[],"active_workspace":null}),
            "library-list" => json!({"entries":[],"source":null}),
            "startup-status" => json!({"available":false,"enabled":false,"message":"Test mode"}),
            "update-status" => {
                // This disposable executable must not inherit the installed copy's updater.
                let status = handle(&call, &directory.join("fixture.toml"), true).unwrap();
                assert!(status.is_null());
                status
            }
            "ready" => {
                webview.evaluate_script(r#"
                    (async () => {
                        const field = key => [...document.querySelectorAll('input[data-field-path]')]
                            .find(input => JSON.parse(input.dataset.fieldPath).at(-1) === key);
                        const width = field('single-window-max-width');
                        width.value = '1024';
                        width.dispatchEvent(new Event('input'));
                        field('tile-drag').click();
                        document.querySelector('[data-page="About"]').click();
                        await Promise.resolve();
                        document.querySelector('.about-brand button').click();
                    })().catch(error => window.ipc.postMessage(JSON.stringify({id:0, method:'script-error '+error.stack})));
                "#).unwrap();
                return;
            }
            "pick-workspace-app" => json!(r"C:\Fixture\Editor.exe"),
            "save" => {
                draft = Some(call.params);
                *flow = ControlFlow::Exit;
                return;
            }
            _ => return,
        };
        let reply = json!({"id":call.id,"ok":true,"result":result});
        webview.evaluate_script(&format!("window.moonReceive({reply})")).unwrap();
        if call.method == "update-status" {
            webview.evaluate_script(r#"
                    (async () => {
                        if (!document.querySelector('.update-summary').innerText.includes('Automatic updates are unavailable') ||
                            document.querySelector('.update-summary button:not([hidden])') ||
                            document.querySelector('.savebar').hidden)
                            throw new Error('Incorrect update status or missing draft');
                        const field = key => [...document.querySelectorAll('input[data-field-path]')]
                            .find(input => JSON.parse(input.dataset.fieldPath).at(-1) === key);
                        document.querySelector('[data-page="Shortcuts"]').click();
                        await Promise.resolve();
                        field('shortcut-overlay').click();
                        document.querySelector('[data-page="Appearance"]').click();
                        await Promise.resolve();
                        field('workspace-previews').click();
                        document.querySelector('[data-page="Workspaces"]').click();
                        await Promise.resolve();
                        document.querySelector('.workspace-apps button').click();
                        await Promise.resolve();
                        document.querySelector('.launch-row button').click();
                    })().catch(error => window.ipc.postMessage(JSON.stringify({id:0, method:'script-error '+error.stack})));
                "#).unwrap();
        }
        if call.method == "pick-workspace-app" {
            webview.evaluate_script(r#"
                document.querySelector('.launch-dialog button.primary').click();
                queueMicrotask(() => document.querySelector('.savebar button.primary').click());
            "#).unwrap();
        }
    });
    let draft =
        draft.ok_or_else(|| format!("WebView2 did not submit the draft. Calls: {calls:?}"))?;
    assert!(draft["expected_source"].is_null());
    let edits: Vec<Edit> = serde_json::from_value(draft["edits"].clone()).unwrap();
    store.save(None, &edits, |_| Ok(())).map_err(|error| error.to_string())?;
    let config = store.load().map_err(|error| error.to_string())?.config;
    assert_eq!(config.single_window_max_width, 1024);
    assert!(config.tile_drag);
    assert!(config.shortcut_overlay);
    assert!(!config.bar.workspace_previews);
    assert_eq!(config.workspace_launch[0].workspace, config.workspaces[0].name);
    assert_eq!(config.workspace_launch[0].apps, [r"C:\Fixture\Editor.exe"]);
    assert!(!window.is_visible());
    Ok(())
}

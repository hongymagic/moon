use super::*;
use windows::core::w;

mod workspace_tools;

pub(super) struct TestDesktop {
    previous: HDESK,
    private: HDESK,
}

impl TestDesktop {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId())?;
            let name =
                wide(&format!("Moon.Recovery.{}.{}", std::process::id(), GetCurrentThreadId()));
            let private = CreateDesktopW(
                PCWSTR(name.as_ptr()),
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0,
                None,
            )?;
            let desktop = Self { previous, private };
            SetThreadDesktop(private)?;
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            Ok(desktop)
        }
    }
}

impl Drop for TestDesktop {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDesktop(self.previous);
            let _ = CloseDesktop(self.private);
        }
    }
}

struct TestWindow(HWND);
impl TestWindow {
    fn new() -> Result<Self> {
        unsafe {
            let window = Self(CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_OVERLAPPEDWINDOW,
                60,
                85,
                360,
                280,
                None,
                None,
                None,
                None,
            )?);
            let disabled = windows::core::BOOL(1);
            DwmSetWindowAttribute(
                window.0,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &disabled as *const _ as *const c_void,
                size_of_val(&disabled) as u32,
            )?;
            Ok(window)
        }
    }
}
impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn check_recovery(
    initial: SHOW_WINDOW_CMD,
    live: SHOW_WINDOW_CMD,
    hidden: bool,
    legacy: bool,
) -> Result<()> {
    unsafe {
        let window = TestWindow::new()?;
        let id = window_id(window.0);
        let _ = ShowWindow(window.0, initial);
        let saved = capture_placement(id)?;
        let frame = window_rect(id)?;
        // Moon takes normal ownership of a frame before the application changes
        // its own show state. All HWNDs belong to a private, non-input desktop.
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        SetWindowPos(window.0, None, 155, 185, 400, 300, SWP_NOZORDER | SWP_NOACTIVATE)?;
        let _ = ShowWindow(window.0, live);
        if hidden {
            let _ = ShowWindow(window.0, SW_HIDE);
        }
        let iconic = IsIconic(window.0).as_bool();
        let zoomed = IsZoomed(window.0).as_bool();
        if hidden && !iconic && !zoomed {
            assert_eq!(read_placement(id)?.showCmd, SW_SHOWNORMAL.0 as u32);
        }
        for _ in 0..2 {
            if legacy {
                restore(id, frame)?;
            } else {
                restore_placement(id, &saved)?;
            }
            assert_eq!(IsWindowVisible(window.0).as_bool(), !hidden);
            assert_eq!(IsIconic(window.0).as_bool(), iconic);
            let restored = read_placement(id)?;
            assert_eq!(
                rect(restored.rcNormalPosition),
                saved.normal,
                "initial={initial:?} live={live:?} hidden={hidden} legacy={legacy}"
            );
            if !iconic {
                assert_eq!(
                    IsZoomed(window.0).as_bool(),
                    if hidden { zoomed } else { initial == SW_SHOWMAXIMIZED }
                );
            }
            if iconic && initial == SW_SHOWMAXIMIZED {
                assert_ne!(restored.flags.0 & WPF_RESTORETOMAXIMIZED.0, 0);
            }
        }
        Ok(())
    }
}

#[test]
fn recovery_preserves_hidden_and_minimized_windows_and_restores_normal_geometry() -> Result<()> {
    std::thread::spawn(|| -> Result<()> {
        let _desktop = TestDesktop::new()?;
        for legacy in [false, true] {
            check_recovery(SW_SHOWNORMAL, SW_SHOWNORMAL, true, legacy)?;
            check_recovery(SW_SHOWNORMAL, SW_SHOWMINNOACTIVE, true, legacy)?;
            check_recovery(SW_SHOWNORMAL, SW_SHOWMINNOACTIVE, false, legacy)?;
            check_recovery(SW_SHOWNORMAL, SW_SHOWNORMAL, false, legacy)?;
        }
        check_recovery(SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, false, false)?;
        check_recovery(SW_SHOWMAXIMIZED, SW_SHOWNORMAL, false, false)?;
        check_recovery(SW_SHOWNORMAL, SW_SHOWMAXIMIZED, false, false)?;
        check_recovery(SW_SHOWNORMAL, SW_SHOWMAXIMIZED, true, false)?;
        Ok(())
    })
    .join()
    .expect("native window recovery test thread")
}

#[test]
fn releasing_an_owned_dialog_preserves_show_state_and_application_resizes() -> Result<()> {
    std::thread::spawn(|| -> Result<()> {
        let _desktop = TestDesktop::new()?;
        for (parked, minimized, hidden, app_resized) in [
            (false, false, true, false),
            (false, true, false, false),
            (false, true, true, false),
            (true, false, false, false),
            (true, false, false, true),
            (true, true, true, false),
            (true, true, false, true),
            (false, false, true, true),
            (false, true, false, true),
        ] {
            let window = TestWindow::new()?;
            let id = window_id(window.0);
            unsafe {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            }
            let natural = window_rect(id)?;
            let original = capture_placement(id)?;
            let tile = Rect::new(100, 105, 680, 440);
            let app = Rect::new(192, 138, 372, 240);
            let before_parking = if app_resized { app } else { tile };
            place_frame_if(id, before_parking, || true)?;
            let last_normal = capture_placement(id)?.normal;
            if parked {
                move_dialog(id, -32_000, -32_000)?;
            }
            unsafe {
                if minimized {
                    let _ = ShowWindow(window.0, SW_SHOWMINNOACTIVE);
                }
                if hidden {
                    let _ = ShowWindow(window.0, SW_HIDE);
                }
            }
            let active = unsafe { GetActiveWindow() };
            release_tiled_dialog_if(id, natural, Some(original.normal), tile, false, || true)?;
            assert_eq!(unsafe { GetActiveWindow() }, active);
            assert_eq!(unsafe { IsWindowVisible(window.0) }.as_bool(), !hidden);
            assert_eq!(is_minimized(id), minimized);
            if minimized {
                let expected = if !app_resized {
                    original.normal
                } else if parked {
                    Rect { width: last_normal.width, height: last_normal.height, ..original.normal }
                } else {
                    last_normal
                };
                assert_eq!(capture_placement(id)?.normal, expected);
            } else {
                let expected = if !app_resized {
                    natural
                } else if parked {
                    Rect { width: app.width, height: app.height, ..natural }
                } else {
                    app
                };
                assert_eq!(window_rect(id)?, expected);
            }
        }
        Ok(())
    })
    .join()
    .expect("private desktop dialog recovery")
}

#[test]
fn detects_a_parked_window_returning_on_screen_without_disturbing_its_peer() -> Result<()> {
    std::thread::spawn(|| -> Result<()> {
        let _desktop = TestDesktop::new()?;
        let monitors = monitors()?;
        let peer = TestWindow::new()?;
        let app = TestWindow::new()?;
        let id = window_id(app.0);
        let other = window_id(peer.0);
        unsafe {
            let _ = ShowWindow(peer.0, SW_SHOWNORMAL);
            let _ = ShowWindow(app.0, SW_SHOWNOACTIVATE);
        }
        let original = capture_placement(id)?;
        let frame = window_rect(id)?;
        let peer_frame = window_rect(other)?;
        let active = unsafe { GetActiveWindow() };
        assert!(visible_on_screen(id, &monitors));
        fallback_visibility(id, true)?;
        assert!(!visible_on_screen(id, &monitors));
        unsafe {
            let _ = ShowWindow(app.0, SW_HIDE);
            assert!(!visible_on_screen(id, &monitors));
            let _ = ShowWindow(app.0, SW_SHOWNOACTIVATE);
        }
        place_frame_if(id, frame, || true)?;
        assert!(visible_on_screen(id, &monitors));
        fallback_visibility(id, true)?;
        assert!(!visible_on_screen(id, &monitors));
        assert_eq!(unsafe { GetActiveWindow() }, active);
        assert_eq!(window_rect(other)?, peer_frame);
        restore_placement(id, &original)?;
        assert!(visible_on_screen(id, &monitors));
        assert_eq!(window_rect(id)?, frame);
        assert_eq!(window_rect(other)?, peer_frame);
        Ok(())
    })
    .join()
    .expect("private desktop workspace visibility test")
}

#[test]
fn only_a_hidden_window_can_recover_without_its_shell_view() -> Result<()> {
    std::thread::spawn(|| -> Result<()> {
        let _desktop = TestDesktop::new()?;
        let peer = TestWindow::new()?;
        let window = TestWindow::new()?;
        let id = window_id(window.0);
        let missing = || windows::core::Error::from_hresult(TYPE_E_ELEMENTNOTFOUND);
        unsafe {
            let _ = ShowWindow(peer.0, SW_SHOWNORMAL);
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            let active = GetActiveWindow();
            let peer_frame = window_rect(window_id(peer.0))?;
            let saved = capture_placement(id)?;
            SetWindowPos(window.0, None, 155, 185, 400, 300, SWP_NOZORDER | SWP_NOACTIVATE)?;
            let _ = ShowWindow(window.0, SW_HIDE);
            assert_eq!(recovery_cloak_error(id, missing())?, cloaked(id)?);
            let denied = windows::core::Error::from_hresult(E_ACCESSDENIED);
            assert_eq!(recovery_cloak_error(id, denied).unwrap_err().code(), E_ACCESSDENIED);
            restore_placement(id, &saved)?;
            assert!(!IsWindowVisible(window.0).as_bool());
            assert_eq!(capture_placement(id)?.normal, saved.normal);
            assert_eq!(GetActiveWindow(), active);
            assert_eq!(window_rect(window_id(peer.0))?, peer_frame);
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            assert_eq!(
                recovery_cloak_error(id, missing()).unwrap_err().code(),
                TYPE_E_ELEMENTNOTFOUND
            );
        }
        Ok(())
    })
    .join()
    .expect("hidden window recovery test thread")
}

#[test]
fn recovery_leaves_an_application_cloak_in_place() -> Result<()> {
    std::thread::spawn(|| -> Result<()> {
        let _desktop = TestDesktop::new()?;
        let window = TestWindow::new()?;
        let id = window_id(window.0);
        unsafe {
            let _ = ShowWindow(window.0, SW_SHOWNORMAL);
            let saved = capture_placement(id)?;
            let cloak = windows::core::BOOL(1);
            DwmSetWindowAttribute(
                window.0,
                DWMWA_CLOAK,
                &cloak as *const _ as *const c_void,
                size_of_val(&cloak) as u32,
            )?;
            assert_ne!(cloaked(id)? & DWM_CLOAKED_APP, 0);
            restore_placement(id, &saved)?;
            assert_ne!(cloaked(id)? & DWM_CLOAKED_APP, 0);
            assert!(IsWindowVisible(window.0).as_bool());
        }
        Ok(())
    })
    .join()
    .expect("application-cloak recovery test thread")
}

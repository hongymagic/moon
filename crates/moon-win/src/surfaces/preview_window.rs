//! Transient previews must never activate, intercept input or join the task switcher.
use super::*;
use windows::Win32::Graphics::Gdi::GetSysColorBrush;

unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_CLOSE => LRESULT(0),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, message, wp, lp) },
    }
}

pub(super) struct PreviewWindow(pub HWND);

impl PreviewWindow {
    pub fn new(name: PCWSTR, rect: Rect) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(preview_proc),
                hInstance: instance.into(),
                lpszClassName: name,
                hbrBackground: GetSysColorBrush(COLOR_HIGHLIGHT),
                ..Default::default()
            };
            // Later previews reuse this process-local class.
            RegisterClassW(&class);
            let window = Self(CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                None,
                WS_POPUP,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                None,
                None,
                Some(instance.into()),
                None,
            )?);
            let disabled = BOOL::from(true);
            DwmSetWindowAttribute(
                window.0,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&disabled as *const BOOL).cast(),
                size_of::<BOOL>() as u32,
            )?;
            Ok(window)
        }
    }
}

impl Drop for PreviewWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

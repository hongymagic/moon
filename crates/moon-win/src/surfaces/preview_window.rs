//! Transient previews must never activate, intercept input or join the task switcher.
use super::*;
use windows::{
    Win32::Graphics::Gdi::{
        CombineRgn, CreateRoundRectRgn, GetSysColorBrush, RGN_DIFF, RGN_ERROR, SetWindowRgn,
    },
    core::{Error, Owned},
};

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
    fn new(name: PCWSTR, rect: Rect, outline_alpha: Option<u8>) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let (background, extra, alpha) = match outline_alpha {
                Some(alpha) => (GetSysColorBrush(COLOR_HIGHLIGHT), WINDOW_EX_STYLE(0), alpha),
                None => (HBRUSH::default(), WS_EX_NOREDIRECTIONBITMAP, 255),
            };
            let class = WNDCLASSW {
                lpfnWndProc: Some(preview_proc),
                hInstance: instance.into(),
                lpszClassName: name,
                hbrBackground: background,
                ..Default::default()
            };
            // Later previews reuse this process-local class.
            RegisterClassW(&class);
            let window = Self(CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | extra,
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
            SetLayeredWindowAttributes(window.0, Default::default(), alpha, LWA_ALPHA)?;
            Ok(window)
        }
    }

    pub fn outline(name: PCWSTR, rect: Rect, alpha: u8) -> Result<Self> {
        Self::new(name, rect, Some(alpha))
    }

    pub fn composed(name: PCWSTR, rect: Rect) -> Result<Self> {
        Self::new(name, rect, None)
    }

    pub fn place_outline(&self, rect: Rect, dips: u32) -> Result<()> {
        self.place_region(rect, dips, true)
    }

    pub fn place_fill(&self, rect: Rect, dips: u32) -> Result<()> {
        self.place_region(rect, dips, false)
    }

    fn place_region(&self, rect: Rect, dips: u32, hollow: bool) -> Result<()> {
        let window = self.0;
        unsafe {
            // Reposition before querying DPI when the target changes monitors.
            SetWindowPos(
                window,
                Some(HWND_TOPMOST),
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )?;
            let width = ((GetDpiForWindow(window) * dips + 48) / 96).max(1) as i32;
            let region = |inset: i32| {
                let diameter = 4 * width - 2 * inset;
                Owned::new(CreateRoundRectRgn(
                    inset,
                    inset,
                    rect.width - inset + 1,
                    rect.height - inset + 1,
                    diameter,
                    diameter,
                ))
            };
            let outer = region(0);
            if outer.is_invalid() {
                return Err(Error::new(E_FAIL, "Cannot allocate tile preview outline"));
            }
            if hollow && rect.width > width * 2 && rect.height > width * 2 {
                let inner = region(width);
                if inner.is_invalid()
                    || CombineRgn(Some(*outer), Some(*outer), Some(*inner), RGN_DIFF) == RGN_ERROR
                {
                    return Err(Error::new(E_FAIL, "Cannot shape tile preview outline"));
                }
            }
            if SetWindowRgn(window, Some(*outer), true) == 0 {
                return Err(Error::new(E_FAIL, "Cannot apply tile preview outline"));
            }
            // Only a successful SetWindowRgn transfers ownership to the system.
            let _ = Owned::into_raw(outer);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            Ok(())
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

//! Short-lived native outline, independent of the bar and border settings.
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
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, message, wp, lp) },
    }
}

#[derive(Default)]
pub struct DropPreview {
    window: Option<HWND>,
    shown: Option<Rect>,
}

impl DropPreview {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hide(&mut self) {
        self.shown = None;
        if let Some(window) = self.window.take() {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
    }

    pub fn show(&mut self, rect: Rect) -> Result<()> {
        if rect.is_empty() {
            self.hide();
            return Ok(());
        }
        if self.shown == Some(rect) {
            return Ok(());
        }
        match self.draw(rect) {
            Ok(()) => {
                self.shown = Some(rect);
                Ok(())
            }
            Err(error) => {
                self.hide();
                Err(error)
            }
        }
    }

    fn draw(&mut self, rect: Rect) -> Result<()> {
        unsafe {
            let window = if let Some(window) = self.window {
                window
            } else {
                let instance = GetModuleHandleW(None)?;
                let class = WNDCLASSW {
                    lpfnWndProc: Some(preview_proc),
                    hInstance: instance.into(),
                    lpszClassName: w!("moon.drop-preview"),
                    hbrBackground: GetSysColorBrush(COLOR_HIGHLIGHT),
                    ..Default::default()
                };
                // Later drags reuse this process-local class.
                RegisterClassW(&class);
                let window = CreateWindowExW(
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
                )?;
                self.window = Some(window);
                SetLayeredWindowAttributes(window, Default::default(), 255, LWA_ALPHA)?;
                let disabled = BOOL::from(true);
                DwmSetWindowAttribute(
                    window,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    (&disabled as *const BOOL).cast(),
                    size_of::<BOOL>() as u32,
                )?;
                window
            };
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
            let width = ((GetDpiForWindow(window) + 12) / 24).max(1) as i32;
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
            if rect.width > width * 2 && rect.height > width * 2 {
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

    #[cfg(test)]
    pub(crate) fn handle(&self) -> Option<HWND> {
        self.window
    }
}

impl Drop for DropPreview {
    fn drop(&mut self) {
        self.hide();
    }
}

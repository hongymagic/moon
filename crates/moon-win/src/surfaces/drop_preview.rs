//! Short-lived native outline, independent of the bar and border settings.
use super::*;
use windows::{
    Win32::Graphics::Gdi::{CombineRgn, CreateRoundRectRgn, RGN_DIFF, RGN_ERROR, SetWindowRgn},
    core::{Error, Owned},
};

#[derive(Default)]
pub struct DropPreview {
    window: Option<PreviewWindow>,
    shown: Option<Rect>,
}

impl DropPreview {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hide(&mut self) {
        self.shown = None;
        self.window = None;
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
            if self.window.is_none() {
                let window = PreviewWindow::new(w!("moon.drop-preview"), rect)?;
                SetLayeredWindowAttributes(window.0, Default::default(), 255, LWA_ALPHA)?;
                self.window = Some(window);
            }
            let window = self.window.as_ref().expect("created preview").0;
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
        self.window.as_ref().map(|window| window.0)
    }
}

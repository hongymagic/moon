//! Short-lived native outline, independent of the bar and border settings.
use super::*;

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
        if self.window.is_none() {
            self.window = Some(PreviewWindow::outline(w!("moon.drop-preview"), rect, 255)?);
        }
        self.window.as_ref().expect("created preview").place_outline(rect, 4)
    }

    #[cfg(test)]
    pub(crate) fn handle(&self) -> Option<HWND> {
        self.window.as_ref().map(|window| window.0)
    }
}

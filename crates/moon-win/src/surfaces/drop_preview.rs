//! Native drop preview. A swap adds a translucent destination fill and
//! a separate hollow outline for the window going back to the source slot.
use super::*;
use moon_core::world::DropFrames;

#[derive(Default)]
pub struct DropPreview {
    window: Option<PreviewWindow>,
    swap: Option<(PreviewWindow, PreviewWindow)>,
    shown: Option<DropFrames>,
}

impl DropPreview {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hide(&mut self) {
        self.shown = None;
        self.window = None;
        self.swap = None;
    }

    pub fn show(&mut self, frames: DropFrames) -> Result<()> {
        if frames.rect.is_empty() || frames.return_rect.is_some_and(|r| r.is_empty()) {
            self.hide();
            return Ok(());
        }
        if self.shown == Some(frames) {
            return Ok(());
        }
        match self.draw(frames) {
            Ok(()) => {
                self.shown = Some(frames);
                Ok(())
            }
            Err(error) => {
                self.hide();
                Err(error)
            }
        }
    }

    fn draw(&mut self, frames: DropFrames) -> Result<()> {
        let rect = frames.rect;
        if let Some(back) = frames.return_rect {
            if self.swap.is_none() {
                self.swap = Some((
                    PreviewWindow::outline(w!("moon.drop-fill"), rect, 72)?,
                    PreviewWindow::outline(w!("moon.drop-return"), back, 255)?,
                ));
            }
            let (fill, outline) = self.swap.as_ref().expect("created swap preview");
            fill.place_fill(rect, 4)?;
            outline.place_outline(back, 4)?;
        } else {
            self.swap = None;
        }
        if self.window.is_none() {
            self.window = Some(PreviewWindow::outline(w!("moon.drop-preview"), rect, 255)?);
        }
        self.window.as_ref().expect("created preview").place_outline(rect, 4)
    }

    #[cfg(test)]
    pub(crate) fn swap_handles(&self) -> Option<(HWND, HWND)> {
        self.swap.as_ref().map(|(fill, outline)| (fill.0, outline.0))
    }

    #[cfg(test)]
    pub(crate) fn handle(&self) -> Option<HWND> {
        self.window.as_ref().map(|window| window.0)
    }
}

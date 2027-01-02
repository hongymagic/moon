//! Short-lived native highlights, independent of the bar and border settings.
use super::*;

#[derive(Default)]
pub struct DropPreview {
    incoming: Option<PreviewWindow>,
    returned: Option<PreviewWindow>,
    shown: Option<(Rect, Option<Rect>)>,
}

impl DropPreview {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hide(&mut self) {
        *self = Self::default();
    }

    pub fn show(&mut self, rect: Rect, returned: Option<Rect>) -> Result<()> {
        if rect.is_empty() || returned.is_some_and(|other| other.is_empty()) {
            self.hide();
            return Ok(());
        }
        if self.shown == Some((rect, returned)) {
            return Ok(());
        }
        if let Err(error) = self.draw(rect, returned) {
            self.hide();
            return Err(error);
        }
        self.shown = Some((rect, returned));
        Ok(())
    }

    fn draw(&mut self, rect: Rect, returned: Option<Rect>) -> Result<()> {
        // Replace a filled highlight with a hollow one when switching to a split.
        if self.incoming.is_none() || self.returned.is_some() != returned.is_some() {
            let alpha = if returned.is_some() { 88 } else { 255 };
            self.incoming = Some(PreviewWindow::outline(w!("moon.drop-preview"), rect, alpha)?);
        }
        let incoming = self.incoming.as_ref().expect("created preview");
        if let Some(other) = returned {
            incoming.place_fill(rect)?;
            if self.returned.is_none() {
                self.returned = Some(PreviewWindow::outline(w!("moon.drop-return"), other, 255)?);
            }
            self.returned.as_ref().expect("created return preview").place_outline(other, 4)
        } else {
            self.returned = None;
            incoming.place_outline(rect, 4)
        }
    }

    #[cfg(test)]
    pub(crate) fn handles(&self) -> (Option<HWND>, Option<HWND>) {
        (self.incoming.as_ref().map(|w| w.0), self.returned.as_ref().map(|w| w.0))
    }
}

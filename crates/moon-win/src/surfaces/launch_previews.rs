//! Keep one passive outline per unfilled slot. Window arrivals only retire
//! their own outlines when the remaining layout is unchanged.
use super::*;
use std::collections::{HashMap, hash_map::Entry};

#[derive(Default)]
pub(crate) struct LaunchPreviews {
    windows: HashMap<Rect, PreviewWindow>,
    last: Option<(u64, bool)>,
}

impl LaunchPreviews {
    pub(crate) fn update(&mut self, world: &World, translucent: bool) {
        let key = (world.revision, translucent);
        if self.last == Some(key) {
            return;
        }
        if self.last.is_some_and(|(_, old)| old != translucent) {
            self.windows.clear();
        }
        self.last = Some(key);
        // Core suppresses slots on inactive workspaces, during pause, and on
        // monitors covered by a game or a fullscreen presenter.
        let slots = world.launch_previews();
        self.windows.retain(|rect, _| slots.contains(rect));
        for rect in slots {
            if !rect.is_empty()
                && let Entry::Vacant(slot) = self.windows.entry(rect)
            {
                let alpha = if translucent { 153 } else { 255 };
                // An unavailable GDI resource must not interrupt launches or
                // restart the bar. Retry missing outlines on the next revision.
                if let Ok(window) = PreviewWindow::outline(w!("moon.launch-preview"), rect, alpha)
                    && window.place_outline(rect, 2).is_ok()
                {
                    slot.insert(window);
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn handles(&self) -> HashMap<Rect, HWND> {
        self.windows.iter().map(|(&rect, window)| (rect, window.0)).collect()
    }
}

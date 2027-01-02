use super::*;
use crate::frame_fit::{Decision, supports};

impl Daemon {
    /// Return true when the current plan has been replaced. Never repair
    /// other windows against geometry from before that change.
    pub(super) fn reconcile_tile(&mut self, placement: &Placement) -> Result<bool> {
        let id = placement.id;
        let target = placement.rect;
        let Ok(actual) = platform::window_rect(id) else {
            self.refusals.remove(&id);
            return Ok(false);
        };
        let minimum = self.world.windows[&id].minimum;
        let matches = frames_match(actual, target);
        if matches && minimum.is_none() {
            self.refusals.remove(&id);
            self.placement_started.remove(&id);
            return Ok(false);
        }
        // Placement posts to another thread. This also covers user move/size
        // loops while Moon's optional title-bar drag gesture is disabled.
        if self
            .placement_started
            .get(&id)
            .is_some_and(|start| start.elapsed() < Duration::from_millis(100))
        {
            return Ok(false);
        }
        if platform::moving_or_sizing(id)
            || self.handoff_pending()
            || self.handoff_retry
            || placement.fullscreen
        {
            self.refusals.remove(&id);
            return Ok(false);
        }
        if let Some(limit) = minimum {
            // Require a confirmed fit before using a later spontaneous
            // shrink as evidence. A refused trial is a fallback, not a reset.
            let smaller = !limit.reported
                && !self.placement_started.contains_key(&id)
                && !actual.is_empty()
                && !supports(
                    limit.size,
                    moon_core::geometry::Size { width: actual.width, height: actual.height },
                );
            let relaxed = matches
                && limit.reported
                && platform::minimum_frame(id)
                    .is_some_and(|reported| !supports(limit.size, reported));
            if (smaller || relaxed) && self.desktop_active() && self.owns_native_window(id) {
                self.refusals.remove(&id);
                self.commit(Event::MinimumReleased(id), "minimum-released")?;
                return Ok(true);
            }
        }
        if matches {
            self.refusals.remove(&id);
            self.placement_started.remove(&id);
            return Ok(false);
        }
        let decision = self.refusals.entry(id).or_default().observe(target, actual);
        let event = match decision {
            Decision::Ignore => return Ok(false),
            Decision::Retry => {
                platform::place_if(id, target, || {
                    self.desktop_active() && self.owns_native_window(id)
                })?;
                self.placement_started.insert(id, Instant::now());
                return Ok(false);
            }
            Decision::Fit(size) if self.world.can_drop(id) => {
                let reported =
                    platform::minimum_frame(id).is_some_and(|value| supports(size, value));
                Event::TileSizeRefused { id, minimum: world::TileMinimum { size, reported } }
            }
            _ => Event::PlacementRejected(id),
        };
        self.refusals.remove(&id);
        if !self.desktop_active() || !self.owns_native_window(id) {
            return Ok(false);
        }
        self.commit(event, "placement-refused")?;
        if self.world.windows.get(&id).is_some_and(|w| w.floating) {
            self.diagnostics.failed(self.world.revision, Some(id), "frame-refused");
        }
        Ok(true)
    }
}

//! Drag previews are speculative. No live tree, native placement or undo checkpoint
//! changes until release. The regular command path validates both window identities.
use super::*;
use moon_core::{geometry::Point, protocol::WindowTarget, world::DropZone};
use moon_win::surfaces::DropPreview;

struct Active {
    id: WindowId,
    gesture: platform::TileDrag,
    destinations: Vec<Placement>,
    last: Option<(WindowId, DropZone)>,
}
pub(super) struct Drag {
    active: Option<Active>,
    preview: DropPreview,
}
impl Drag {
    pub(super) fn new() -> Self {
        Self { active: None, preview: DropPreview::new() }
    }
    pub(super) fn source(&self) -> Option<WindowId> {
        self.active.as_ref().map(|drag| drag.id)
    }
    pub(super) fn cancel(&mut self) {
        self.active = None;
        self.preview.hide();
    }
    pub(super) fn expired(&self) -> bool {
        self.active.as_ref().is_some_and(|drag| !drag.gesture.active())
    }
}
fn destination(
    destinations: &[Placement],
    point: Point,
    monitors: &[world::Monitor],
) -> Option<(WindowId, DropZone)> {
    destinations.iter().find_map(|p| {
        let zone = DropZone::at(p.rect, point)?;
        let actual = platform::TileDrag::target_frame(p.id, point, monitors)?;
        frames_match(actual, p.rect).then_some((p.id, zone))
    })
}

impl Daemon {
    fn drag_identity(&self, id: WindowId) -> Result<WindowTarget> {
        let original = self.journal.windows.get(&id).context("The dragged window has closed")?;
        Ok(WindowTarget {
            id: id.0.to_string(),
            process_id: original.process_id.to_string(),
            process_birth: original.process_birth.to_string(),
        })
    }

    pub(super) fn tile_drop(
        &mut self,
        source: &WindowTarget,
        destination: &WindowTarget,
        zone: DropZone,
        preview: bool,
    ) -> Result<world::DropFrames> {
        self.check_interactive_action()?;
        if self.handoff_pending() || self.handoff_retry || self.drag.source().is_some() {
            bail!("Wait for the current move to finish and try again");
        }
        let id = self.check_target(source)?;
        let target = self.check_target(destination)?;
        let started = Instant::now();
        let mut transition = world::reduce(&self.world, Event::TileDrop { id, target, zone })
            .map_err(anyhow::Error::msg)?;
        let frames = transition
            .plan
            .drop_frames(id, target, zone)
            .context("A tile is no longer available")?;
        if !preview {
            self.check_interactive_action()?;
            let label = if zone == DropZone::Center { "Swap tiles" } else { "Split tile" };
            // Keep keyboard focus on the Overview controls. A native drag already
            // has the source in the foreground, even when crossing displays.
            transition.plan.focus = None;
            self.applied.remove(&id);
            self.commit_edit(transition, "tile-drop", started, Some(label), None)?;
        }
        Ok(frames)
    }

    /// Return true only when this event belongs to a managed pointer gesture.
    pub(super) fn drag_event(&mut self, id: WindowId, kind: u32) -> Result<bool> {
        const MOVE_START: u32 = 0x000a;
        const MOVE_END: u32 = 0x000b;
        const LOCATION: u32 = 0x800b;
        if kind == MOVE_START
            && self.world.config.tile_drag
            && self.surfaces.is_some()
            && self.drag.active.is_none()
            && !self.handoff_pending()
            && !self.handoff_retry
            && !self.carousel.is_active()
            && self.world.can_drop(id)
            && self.world.workspace_visible(self.world.windows[&id].workspace)
            && let Some(gesture) = platform::TileDrag::start(id)
        {
            let plan = self.world.plan();
            // The plan can retain ordinary tiles under a fullscreen presenter.
            // Never advertise a drop over a tile the user cannot see.
            let covered: BTreeSet<_> = plan
                .placements
                .iter()
                .filter(|p| p.visible && p.fullscreen)
                .map(|p| self.world.windows[&p.id].workspace)
                .collect();
            let destinations = plan
                .placements
                .into_iter()
                .filter(|p| {
                    let workspace = self.world.windows[&p.id].workspace;
                    p.visible
                        && p.id != id
                        && self.world.can_drop(p.id)
                        && !covered.contains(&workspace)
                        && !self
                            .world
                            .presenting_on(self.world.workspaces[workspace.index()].monitor)
                })
                .collect::<Vec<_>>();
            if !destinations.is_empty() {
                self.drag.active = Some(Active { id, gesture, destinations, last: None });
                return Ok(true);
            }
        }
        if self.drag.source() != Some(id) {
            return Ok(false);
        }
        match kind {
            LOCATION => {
                let active = self.drag.active.as_mut().expect("source checked");
                let point = active.gesture.update();
                // The last LOCATION can be queued behind the button release.
                // Keep the last displayed pair until MOVE_END rechecks it.
                if point.is_none() && !active.gesture.active() {
                    return Ok(true);
                }
                let next = point.and_then(|point| {
                    destination(&active.destinations, point, &self.world.monitors)
                });
                if active.last != next {
                    if let Some((target, zone)) = next
                        && let Ok(transition) =
                            world::reduce(&self.world, Event::TileDrop { id, target, zone })
                        && let Some(frames) = transition.plan.drop_frames(id, target, zone)
                    {
                        if let Err(error) = self.drag.preview.show(frames) {
                            self.drag.cancel();
                            return Err(error.into());
                        }
                        active.last = next;
                    } else {
                        active.last = None;
                        self.drag.preview.hide();
                    }
                }
                Ok(true)
            }
            MOVE_END => {
                self.drag.preview.hide();
                let active = self.drag.active.take().expect("source checked");
                let Some(point) = active.gesture.finish() else {
                    return Ok(false);
                };
                let Some((target, zone)) =
                    destination(&active.destinations, point, &self.world.monitors)
                else {
                    return Ok(false);
                };
                if zone == DropZone::Center && active.last != Some((target, zone)) {
                    // A quick edge-to-center release must not exchange two
                    // windows without the preview. Let normal tiling reclaim it.
                    return Ok(false);
                }
                let result = self.tile_drop(
                    &self.drag_identity(id)?,
                    &self.drag_identity(target)?,
                    zone,
                    false,
                );
                if result.is_err() {
                    self.applied.remove(&id);
                    self.reapply_without_focus()?;
                }
                result.map(|_| true)
            }
            _ => Ok(false),
        }
    }
}

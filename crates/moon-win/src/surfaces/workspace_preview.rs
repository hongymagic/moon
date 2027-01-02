//! Show the committed layout without captures, window titles, paths or messages to other apps.
mod paint;
#[cfg(test)]
mod tests;

use super::*;
use moon_core::{
    command::Command,
    geometry::Size,
    ids::WorkspaceId,
    world::{Monitor, Placement},
};
use panel::Panel;
#[cfg(test)]
pub(crate) use tests::check_workspace_hover;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Request {
    monitor: MonitorId,
    workspace: WorkspaceId,
    anchor: Rect,
    revision: u64,
    system_light: bool,
}

impl WindowData {
    fn workspace_command(&self, button: Rect) -> Option<&str> {
        if !self.workspace_previews || self.pressed.is_some() {
            return None;
        }
        self.hit_regions
            .iter()
            .find(|(rect, command)| *rect == button && command.starts_with("workspace "))
            .map(|(_, command)| command.as_str())
    }

    // Keep the previous map across the narrow gutter between workspace buttons.
    // The gap itself must never act as a button, including for clicks or cursor feedback.
    fn workspace_gap(&self, previous: Rect, point: Point) -> bool {
        if point.y < previous.y || point.y >= previous.bottom() {
            return false;
        }
        self.hit_regions.iter().any(|(other, command)| {
            let left = previous.right().min(other.right());
            let right = previous.x.max(other.x);
            other.y == previous.y
                && other.height == previous.height
                && left <= point.x
                && point.x < right
                && right - left <= previous.height / 2
                && command.starts_with("workspace ")
        })
    }

    /// Request the system hover delay only for the first button in a visit.
    pub(super) fn pointer_moved(&mut self, point: Point) -> bool {
        let hit = self.hit_regions.iter().find(|(r, _)| r.contains(point)).map(|(r, _)| *r);
        let moved = self.hovered != hit;
        self.hovered = hit;
        self.interaction_dirty |= moved;
        if !moved && hit.is_some() {
            return false;
        }
        self.preview = match (&self.preview, hit) {
            (PreviewHover::Ready(old), None) if self.workspace_gap(*old, point) => return false,
            (state, Some(button)) if self.workspace_command(button).is_some() => {
                if matches!(state, PreviewHover::Ready(_)) {
                    PreviewHover::Ready(button)
                } else {
                    PreviewHover::Waiting
                }
            }
            _ => PreviewHover::Idle,
        };
        self.preview == PreviewHover::Waiting
    }

    pub(super) fn complete_hover(&mut self, point: Point) {
        // A queued hover can outlive a click, a settings change or a bar hide.
        if self.preview == PreviewHover::Waiting
            && let Some(button) = self.hovered
            && button.contains(point)
            && self.workspace_command(button).is_some()
        {
            self.preview = PreviewHover::Ready(button);
        }
    }

    pub(super) fn preview_request(
        &self,
        world: &World,
        monitor: MonitorId,
        bar: Rect,
        system_theme: Option<&str>,
    ) -> Option<Request> {
        let PreviewHover::Ready(rect) = self.preview else { return None };
        if world.paused || world.presenting_on(monitor) {
            return None;
        }
        let Command::Workspace(name) = self.workspace_command(rect)?.parse().ok()? else {
            return None;
        };
        let workspace = world.workspace_named(&name).ok()?;
        if world.presenting_on(world.workspaces[workspace.index()].monitor) {
            return None;
        }
        let anchor = Rect::new(bar.x + rect.x, bar.y, rect.width, bar.height);
        let system_light = world.config.theme == "system" && system_theme == Some("light");
        Some(Request { monitor, workspace, anchor, revision: world.revision, system_light })
    }
}

struct Flyout {
    window: PreviewWindow,
    panel: Panel,
    frame: Rect,
}

#[derive(Default)]
pub(super) struct WorkspacePreview {
    flyout: Option<Flyout>,
    request: Option<Request>,
}

impl WorkspacePreview {
    pub(super) fn pixels(&self) -> u64 {
        self.flyout.as_ref().map_or(0, |f| f.frame.width as u64 * f.frame.height as u64)
    }

    /// Returns whether the caller needs to commit new composition content.
    pub(super) fn update(
        &mut self,
        world: &World,
        request: Option<Request>,
        g: &Graphics,
        prefs: &Preferences,
    ) -> bool {
        if self.request == request {
            return false;
        }
        self.request = request;
        // Keep preview failures local. Retry on the next hover or world change,
        // never tear down the bar or repeatedly allocate on the message loop.
        if let Some(request) = request
            && let Some(layout) = Layout::new(world, request, prefs)
            && self.draw(g, prefs, world, &layout).is_ok()
        {
            return true;
        }
        self.flyout = None;
        false
    }

    fn draw(
        &mut self,
        g: &Graphics,
        prefs: &Preferences,
        world: &World,
        layout: &Layout,
    ) -> Result<()> {
        let frame = layout.frame;
        let flyout = match &mut self.flyout {
            Some(existing) => existing,
            None => {
                let window = PreviewWindow::composed(w!("moon.workspace-preview"), frame)?;
                let panel = Panel::new(g, window.0)?;
                if world.config.workspace_animation && prefs.animations && !prefs.contrast {
                    unsafe { panel.opacity.SetOpacity(&transition(g, 0.80, 1., 0.100)?)? };
                }
                self.flyout.insert(Flyout { window, panel, frame: Rect::default() })
            }
        };
        flyout
            .panel
            .draw(g, frame, DrawKind::WorkspacePreview, || layout.paint(g, prefs, world))?;
        if flyout.frame != frame {
            unsafe {
                SetWindowPos(
                    flyout.window.0,
                    Some(HWND_TOPMOST),
                    frame.x,
                    frame.y,
                    frame.width,
                    frame.height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                )?;
            }
            flyout.frame = frame;
        }
        Ok(())
    }
}

// All local rectangles and the window frame are in physical pixels. Only the
// workspace's own monitor determines the aspect ratio and the positions of tiles.
struct Layout {
    request: Request,
    frame: Rect,
    card: Rect,
    header: Rect,
    map: Rect,
    tiles: Vec<Placement>,
    scale: f32,
}

impl Layout {
    fn new(world: &World, request: Request, prefs: &Preferences) -> Option<Self> {
        let monitor = world.monitor(request.monitor)?;
        let workspace = &world.workspaces[request.workspace.index()];
        let source_monitor = world.monitor(workspace.monitor)?;
        if source_monitor.bounds.is_empty() {
            return None;
        }
        let mut tiles = world.plan().placements;
        tiles.retain(|p| {
            let window = &world.windows[&p.id];
            world.displayed_workspace(window) == workspace.id
                && !world.inactive_tab(p.id)
                && !window.pinned
                && window.scratchpad.is_none()
        });
        let focus = if world.current_workspace() == workspace.id {
            world.focused
        } else {
            workspace.focused
        };
        tiles.sort_by_key(|p| (p.fullscreen, p.floating, Some(p.id) == focus));
        // Crop the reserved bar and taskbar margins, preserving empty tiling
        // slots and the outer extents of any floating or fullscreen window.
        let source = tiles.iter().fold(world.tiling_area(workspace.id), |area, tile| {
            Rect::from_edges(
                area.x.min(tile.rect.x),
                area.y.min(tile.rect.y),
                area.right().max(tile.rect.right()),
                area.bottom().max(tile.rect.bottom()),
            )
        });
        let mut layout = Self::place(monitor, source, request, prefs, tiles.is_empty())?;
        for tile in &mut tiles {
            tile.rect = tile.rect.remapped(&source, &layout.map);
        }
        // Keep shared edges aligned. Dense splits already include the user's
        // mapped window gaps, so preserve the remaining pixels for labels.
        let compact = (20. * layout.scale).round() as i32;
        if tiles.iter().all(|tile| tile.rect.width.min(tile.rect.height) > compact) {
            let gutter = (layout.scale.round() as i32).max(1);
            for tile in &mut tiles {
                tile.rect = tile.rect.outset(-gutter);
            }
        }
        layout.tiles = tiles;
        Some(layout)
    }

    fn place(
        monitor: &Monitor,
        source: Rect,
        request: Request,
        prefs: &Preferences,
        empty: bool,
    ) -> Option<Self> {
        if source.is_empty() {
            return None;
        }
        let scale = monitor.scale as f32;
        let px = |n: i32| (n as f32 * scale).round() as i32;
        let shadow = if prefs.transparency && !prefs.contrast { px(8) } else { 0 };
        let anchor = request.anchor;
        let work = monitor.work_area;
        let top = (anchor.bottom() + px(8) - shadow).max(work.y);
        let pad = px(12);
        let head = px(46);
        let available = work.bottom() - top - 2 * shadow - head;
        let max_width = (work.width - 2 * shadow).min(px(320));
        if max_width < px(150) || available < 0 || (!empty && available < pad + px(28)) {
            return None;
        }
        let factor = (f64::from(max_width - 2 * pad) / f64::from(source.width))
            .min(f64::from((available - pad).clamp(1, px(212))) / f64::from(source.height));
        let size = Size {
            width: (f64::from(source.width) * factor).round().max(1.) as i32,
            height: (f64::from(source.height) * factor).round().max(1.) as i32,
        };
        let width = (size.width + 2 * pad).max(px(244)).min(max_width);
        let height = if empty { head } else { head + size.height + pad };
        let frame = Rect::new(
            anchor.center().x - width / 2 - shadow,
            top,
            width + 2 * shadow,
            height + 2 * shadow,
        )
        .clamped_within(&work);
        if frame.intersects(&anchor) {
            return None;
        }
        let card = Rect::new(shadow, shadow, width, height);
        let header = Rect::new(card.x, card.y, width, head);
        let map = if empty {
            Rect::default()
        } else {
            Rect::new(card.x + pad, header.bottom(), width - 2 * pad, size.height).centered(size)
        };
        Some(Self { request, frame, card, header, map, tiles: Vec::new(), scale })
    }
}

// Keep each app's identity together in the largest unobscured part of its tile.
// Only a floating or fullscreen placement can cover the underlying layout.
fn label_area(mut area: Rect, above: &[Placement]) -> Rect {
    for layer in above.iter().rev().take_while(|p| p.floating || p.fullscreen) {
        let Some(overlap) = clipped_rect(layer.rect, area) else { continue };
        area = [
            Rect::from_edges(area.x, area.y, overlap.x, area.bottom()),
            Rect::from_edges(overlap.right(), area.y, area.right(), area.bottom()),
            Rect::from_edges(area.x, area.y, area.right(), overlap.y),
            Rect::from_edges(area.x, overlap.bottom(), area.right(), area.bottom()),
        ]
        .into_iter()
        .max_by_key(|r| r.width * r.height)
        .unwrap();
        if area.is_empty() {
            break;
        }
    }
    area
}

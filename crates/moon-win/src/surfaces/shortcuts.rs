//! Shortcut feedback and a movable live reference. Neither is a managed tile.
//! Only the most recent committed shortcut can be visible. DirectComposition
//! drives the fade, with one deadline for retiring the actual window.
mod paint;
#[cfg(test)]
pub(super) mod tests;
mod window;

use super::*;
use moon_core::{config::KeyChord, geometry::Size, help::ShortcutGuide, world::Monitor};
use paint::{FlashLayout, GuideLayout};
use std::time::Duration;
use window::Popup;

const HOLD: Duration = Duration::from_millis(950);
const FADE: Duration = Duration::from_millis(167);

#[derive(Default)]
pub(super) struct ShortcutPanels {
    guide: Option<Guide>,
    pending: Option<(MonitorId, KeyChord, String)>,
    flash: Option<Flash>,
}

struct Flash {
    monitor: MonitorId,
    popup: Popup,
    expires: Instant,
}

struct Guide {
    monitor: MonitorId,
    hook_enabled: bool,
    model: Option<ShortcutGuide>,
    popup: Option<Popup>,
    display: Option<(Rect, f64)>,
    position: Option<Point>,
    page: usize,
}

impl Guide {
    fn new(monitor: MonitorId, hook_enabled: bool) -> Self {
        Self {
            monitor,
            hook_enabled,
            model: None,
            popup: None,
            display: None,
            position: None,
            page: 0,
        }
    }

    fn closed(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.input().close.get())
    }

    fn update(&mut self, world: &World, g: &Graphics, prefs: &Preferences) -> Result<()> {
        let mut redraw = self.popup.is_none() || self.model.is_none();
        let mut moved = false;
        if let Some(popup) = &self.popup {
            let input = popup.input();
            let pages = input.pages.take();
            redraw |= input.dirty.take() || pages != 0;
            self.page = self.page.saturating_add_signed(pages);
            if let Some((point, offset)) = input.drag.take() {
                moved = true;
                if let Some(monitor) = world.monitors.iter().find(|m| m.bounds.contains(point)) {
                    self.monitor = monitor.id;
                }
                self.position = Some(Point::new(point.x - offset.x, point.y - offset.y));
            }
        }
        if world.monitor(self.monitor).is_none() {
            self.monitor = world.active_monitor;
            self.position = None;
            moved = true;
        }
        let Some(monitor) = world.monitor(self.monitor) else {
            self.popup = None;
            return Ok(());
        };
        if world.games.covers(monitor.id) {
            self.popup = None;
            return Ok(());
        }
        let mut area = monitor.work_area;
        if world.config.bar_enabled_on(&monitor.name) {
            let top = monitor.bounds.y
                + (f64::from(world.config.bar_height_on(&monitor.name)) * monitor.scale).round()
                    as i32;
            area = Rect::from_edges(area.x, area.y.max(top), area.right(), area.bottom());
        }
        if area.is_empty() {
            self.popup = None;
            return Ok(());
        }
        let display = (area, monitor.scale);
        redraw |= self.display != Some(display);
        self.display = Some(display);
        let popup = match &mut self.popup {
            Some(p) => p,
            None => self.popup.insert(Popup::new(g, true)?),
        };
        if !redraw && !moved {
            return Ok(());
        }
        let model =
            self.model.get_or_insert_with(|| ShortcutGuide::current(world, self.hook_enabled));
        let layout = GuideLayout::new(model, area, monitor.scale as f32, self.page);
        self.page = layout.page;
        let margin = (16. * monitor.scale).round() as i32;
        let position = self
            .position
            .unwrap_or(Point::new(area.right() - layout.size.width - margin, area.y + margin));
        let frame = Rect::new(position.x, position.y, layout.size.width, layout.size.height)
            .clamped_within(&area);
        if redraw {
            popup.paint(g, frame, |input| layout.draw(g, prefs, input.expect("guide input")))?;
        } else if frame != popup.rect {
            popup.position(frame)?;
        }
        Ok(())
    }
}

impl ShortcutPanels {
    pub(super) fn pixels(&self) -> u64 {
        let pixels = |p: &Popup| p.rect.width as u64 * p.rect.height as u64;
        self.guide.as_ref().and_then(|guide| guide.popup.as_ref()).map_or(0, pixels)
            + self.flash.as_ref().map_or(0, |flash| pixels(&flash.popup))
    }

    pub(super) fn suspend(&mut self) {
        self.pending = None;
        self.flash = None;
        if let Some(guide) = &mut self.guide {
            guide.popup = None;
        }
    }

    fn update(
        &mut self,
        world: &World,
        g: &Graphics,
        prefs: &Preferences,
        blocked: bool,
        now: Instant,
    ) -> Result<()> {
        if self.guide.as_ref().is_some_and(Guide::closed) {
            self.guide = None;
        }
        if blocked || world.games.foreground.is_some() {
            self.suspend();
            return Ok(());
        }
        if let Some(guide) = &mut self.guide
            && let Err(error) = guide.update(world, g, prefs)
        {
            self.guide = None;
            return Err(error);
        }
        if !world.config.shortcut_overlay {
            self.pending = None;
            self.flash = None;
            return Ok(());
        }
        if let Some((id, chord, caption)) = self.pending.take() {
            let previous = self.flash.take();
            let Some(monitor) = world.monitor(id).filter(|_| !world.games.covers(id)) else {
                return Ok(());
            };
            let layout = FlashLayout::new(g, monitor, &chord.keycaps(), &caption)?;
            let mut popup = match previous {
                Some(flash) => flash.popup,
                None => Popup::new(g, false)?,
            };
            let frame = monitor.bounds.centered(layout.size);
            popup.fade(g, prefs.animations)?;
            popup.paint(g, frame, |_| layout.draw(g, prefs, &caption))?;
            let expires = now + HOLD + if prefs.animations { FADE } else { Duration::ZERO };
            self.flash = Some(Flash { monitor: id, popup, expires });
        } else if self.flash.as_ref().is_some_and(|flash| {
            flash.expires <= now
                || world.games.covers(flash.monitor)
                || world.monitor(flash.monitor).is_none_or(|m| {
                    let frame = flash.popup.rect;
                    frame != m.bounds.centered(Size { width: frame.width, height: frame.height })
                })
        }) {
            self.flash = None;
        }
        Ok(())
    }
}

impl Surfaces {
    pub fn shortcut_guide_open(&self) -> bool {
        self.shortcuts.guide.is_some()
    }

    pub fn toggle_shortcut_guide(&mut self, monitor: MonitorId, hook_enabled: bool) {
        if self.shortcuts.guide.take().is_none() {
            self.shortcuts.guide = Some(Guide::new(monitor, hook_enabled));
        }
    }

    pub fn bindings_changed(&mut self) {
        if let Some(guide) = &mut self.shortcuts.guide {
            guide.model = None;
            guide.page = 0;
        }
    }

    pub fn flash_shortcut(&mut self, monitor: MonitorId, chord: KeyChord, caption: String) {
        self.shortcuts.pending = Some((monitor, chord, caption));
    }

    pub fn shortcut_deadline(&self) -> Option<Instant> {
        self.shortcuts.flash.as_ref().map(|f| f.expires)
    }

    pub fn update_shortcuts(&mut self, world: &World, blocked: bool) -> Result<()> {
        self.shortcuts.update(world, &self.graphics, &self.preferences, blocked, Instant::now())
    }
}

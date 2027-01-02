//! Pinned and scratchpad windows share normal floating geometry and a single
//! workspace membership. Neither needs a second tree or a copy of its layout.

use super::{ModeChange, Scratchpad, Size, WindowId, WorkspaceId, World};

impl World {
    pub(super) fn choose_floating(&mut self, id: WindowId, floating: bool) {
        if !floating {
            self.minimums.remove(&id);
        }
        let window = &self.windows[&id];
        if window.floating != floating || window.explicit_floating != Some(floating) {
            let placement = &mut self.windows.get_mut(&id).unwrap().placement;
            placement.mode_change = Some(ModeChange::Manual);
            placement.size_conflict = None;
        }
        self.set_floating(id, floating);
        let window = self.windows.get_mut(&id).unwrap();
        window.explicit_floating = Some(floating);
        window.native_dialog_geometry = false;
    }

    pub(super) fn set_pinned(&mut self, id: WindowId, pinned: bool) -> Result<(), String> {
        if !self.can_pin(id) {
            return Err("This window cannot be pinned or unpinned right now".into());
        }
        if pinned {
            self.choose_floating(id, true);
            self.windows.get_mut(&id).unwrap().pinned = true;
        } else if self.windows[&id].pinned {
            self.leave_overlay(id);
        }
        Ok(())
    }

    /// Transfer a float without selecting a workspace or recording an app preference.
    fn place_overlay(&mut self, id: WindowId, target: WorkspaceId) {
        let old = self.windows[&id].workspace;
        if old != target {
            if self.workspaces[old.index()].focused == Some(id) {
                self.workspaces[old.index()].focused = None;
            }
            self.relocate_window(id, target);
            if self.focused == Some(id) {
                self.workspaces[target.index()].focused = Some(id);
            }
        }
    }

    /// An explicit mode change returns the window to the page visible on its
    /// display, even when the pin's original workspace has since been hidden.
    pub(super) fn leave_overlay(&mut self, id: WindowId) -> bool {
        let window = &self.windows[&id];
        if !window.pinned && window.scratchpad.is_none() {
            return false;
        }
        let monitor = self.workspaces[window.workspace.index()].monitor;
        self.place_overlay(id, self.active[&monitor]);
        let window = self.windows.get_mut(&id).unwrap();
        window.pinned = false;
        window.scratchpad = None;
        window.scratch_name = None;
        true
    }

    pub(super) fn stash(&mut self, id: WindowId) -> Result<(), String> {
        if !self.can_stash(id) {
            return Err("This window cannot be stashed right now".into());
        }
        self.choose_floating(id, true);
        self.windows.get_mut(&id).unwrap().scratchpad =
            Some(Scratchpad { shown: false, last_used: self.revision });
        self.clear_scratchpad_focus(id);
        Ok(())
    }

    fn clear_scratchpad_focus(&mut self, id: WindowId) {
        let workspace = &mut self.workspaces[self.windows[&id].workspace.index()];
        if workspace.focused == Some(id) {
            workspace.focused = None;
        }
        if self.focused == Some(id) {
            self.set_focus(self.fallback_focus(self.current_workspace()));
        }
    }

    pub(super) fn shown_scratchpad(&self) -> Option<WindowId> {
        self.windows.iter().find_map(|(&id, w)| w.scratchpad.is_some_and(|s| s.shown).then_some(id))
    }

    pub(super) fn dismiss_inactive_scratchpad(&mut self) {
        if let Some(id) = self.shown_scratchpad()
            && !self.workspace_visible(self.windows[&id].workspace)
        {
            self.dismiss(id);
        }
    }

    fn dismiss(&mut self, id: WindowId) {
        self.windows.get_mut(&id).unwrap().scratchpad.as_mut().unwrap().shown = false;
        self.clear_scratchpad_focus(id);
    }

    pub(super) fn name_scratchpad(&mut self, id: WindowId, input: &str) -> Result<(), String> {
        self.check_scratchpad(id)?;
        let name =
            if input.is_empty() {
                None
            } else {
                let key = crate::command::scratch_name(input)?;
                if self.windows.iter().any(|(&other, window)| {
                    other != id && window.scratch_name.as_ref() == Some(&key)
                }) {
                    return Err(format!("Scratchpad name {key} is already in use"));
                }
                Some(key)
            };
        self.windows.get_mut(&id).unwrap().scratch_name = name;
        Ok(())
    }

    pub fn named_scratchpad(&self, name: &str) -> Result<WindowId, String> {
        let key = crate::command::scratch_name(name)?;
        self.windows
            .iter()
            .find_map(|(&id, window)| {
                (window.scratch_name.as_ref() == Some(&key)
                    && window.scratchpad.is_some()
                    && self.can_stash(id))
                .then_some(id)
            })
            .ok_or_else(|| format!("Scratchpad name {key} is unavailable"))
    }

    fn check_scratchpad(&self, id: WindowId) -> Result<(), String> {
        if !self.can_stash(id) || self.windows[&id].scratchpad.is_none() {
            return Err("This scratchpad window is unavailable".into());
        }
        Ok(())
    }

    pub(super) fn hide_scratchpad(&mut self, target: Option<WindowId>) -> Result<(), String> {
        if let Some(id) = target.or_else(|| self.shown_scratchpad()) {
            self.check_scratchpad(id)?;
            self.dismiss(id);
        }
        Ok(())
    }

    pub(super) fn show_scratchpad(&mut self, target: Option<WindowId>) -> Result<(), String> {
        // A revision stamp gives deterministic rotation without maintaining a
        // second collection of window identities across close, restore and Undo.
        let Some(id) = target.or_else(|| {
            self.windows
                .iter()
                .filter_map(|(&id, w)| {
                    let scratchpad = w.scratchpad?;
                    // A newly stashed window can be more recent than the one
                    // still on screen. Always rotate to a hidden window first.
                    self.can_stash(id).then_some((scratchpad.shown, scratchpad.last_used, id))
                })
                .min()
                .map(|(_, _, id)| id)
        }) else {
            return Ok(());
        };
        self.check_scratchpad(id)?;
        if self.games.covers(self.active_monitor) {
            return Err("End game mode before showing a scratchpad window here".into());
        }
        if let Some(previous) = self.shown_scratchpad().filter(|&previous| previous != id) {
            self.check_scratchpad(previous)?;
            self.dismiss(previous);
        }
        self.place_overlay(id, self.current_workspace());
        let area = self.monitor(self.active_monitor).unwrap().work_area;
        let window = self.windows.get_mut(&id).unwrap();
        let rect = window.floating_rect;
        window.floating_rect = area.centered(Size { width: rect.width, height: rect.height });
        if let Some(scratchpad) = &mut window.scratchpad
            && !scratchpad.shown
        {
            scratchpad.shown = true;
            scratchpad.last_used = self.revision;
        }
        self.set_focus(Some(id));
        Ok(())
    }

    pub(super) fn release_scratchpad(&mut self, target: Option<WindowId>) -> Result<(), String> {
        if let Some(id) = target.or_else(|| self.shown_scratchpad()) {
            self.check_scratchpad(id)?;
            if self.games.covers(self.active_monitor) {
                return Err("End game mode before releasing a scratchpad window here".into());
            }
            self.place_overlay(id, self.current_workspace());
            let window = self.windows.get_mut(&id).unwrap();
            window.scratchpad = None;
            window.scratch_name = None;
            self.choose_floating(id, false);
        }
        Ok(())
    }
}

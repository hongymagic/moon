//! Exercise production plans against real HWNDs on a disposable non-input desktop.
//! No input injection, foreground requests, global hooks or daemon IPC.
use super::*;
use moon_core::{
    config::Config,
    desktop::LayoutUndo,
    world::{Event, Transition, World, reduce},
};

struct Fixture {
    world: World,
    ids: [WindowId; 3],
    peer: WindowId,
    peer_frame: Rect,
}

impl Fixture {
    fn apply(&mut self, transition: Transition) -> Result<()> {
        transition.world.check().unwrap();
        for p in &transition.plan.placements {
            assert!(self.ids.contains(&p.id));
            if p.visible {
                place(p.id, p.rect)?;
                assert_eq!(window_rect(p.id)?, p.rect);
            } else {
                fallback_visibility(p.id, true)?;
            }
            assert_eq!(visible_on_screen(p.id, &transition.world.monitors), p.visible);
        }
        assert_eq!(window_rect(self.peer)?, self.peer_frame);
        self.world = transition.world;
        Ok(())
    }

    fn event(&mut self, event: Event) -> Result<()> {
        self.apply(reduce(&self.world, event).unwrap())
    }

    fn command(&mut self, command: &str) -> Result<()> {
        self.event(Event::Command(command.parse().unwrap()))
    }

    fn add(&mut self, id: WindowId) -> Result<()> {
        self.event(Event::WindowAdded(window_info(id)?))
    }
}

fn on_private_desktop(test: fn(&mut Fixture) -> Result<()>) -> Result<()> {
    std::thread::spawn(move || {
        let _desktop = TestDesktop::new()?;
        assert!(!input_desktop_available()?);
        let windows =
            [TestWindow::new()?, TestWindow::new()?, TestWindow::new()?, TestWindow::new()?];
        let mut originals = Vec::new();
        for window in &windows {
            unsafe {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            }
            let id = window_id(window.0);
            originals.push((id, window_rect(id)?, capture_placement(id)?));
        }
        let [a, b, c, peer] = windows.each_ref().map(|w| window_id(w.0));
        let monitor = window_info(a)?.monitor;
        let screen = monitors()?.into_iter().find(|m| m.id == monitor).unwrap();
        let config = Config::load("single-window-max-width=400").unwrap();
        let mut fixture = Fixture {
            world: World::new(config, vec![screen]).unwrap(),
            ids: [a, b, c],
            peer,
            peer_frame: window_rect(peer)?,
        };
        let active = unsafe { GetActiveWindow() };
        test(&mut fixture)?;
        for (id, frame, placement) in originals {
            if id != peer {
                restore_placement(id, &placement)?;
            }
            assert_eq!(window_rect(id)?, frame);
            assert!(visible_on_screen(id, &fixture.world.monitors));
        }
        assert_eq!(unsafe { GetActiveWindow() }, active);
        Ok(())
    })
    .join()
    .expect("private desktop workspace tools test")
}

#[test]
fn centered_tile_reflows_and_balance_can_be_undone_after_cycling() -> Result<()> {
    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        f.add(a)?;
        let area = f.world.tiling_area(f.world.current_workspace());
        let single = window_rect(a)?;
        let width = (400.0 * f.world.monitors[0].scale).round() as i32;
        assert_eq!(single.width, width.min(area.width));
        assert!(single.center().x.abs_diff(area.center().x) <= 1);
        assert_eq!(single.height, area.height);
        f.add(b)?;
        assert_eq!(window_rect(a)?.x, area.x);
        assert_eq!(window_rect(b)?.right(), area.right());
        f.add(c)?;
        f.command("move-to-workspace 2")?;
        assert!(!visible_on_screen(c, &f.world.monitors));
        f.event(Event::WindowFocused(b))?;
        f.command("resize width +10%")?;
        let unequal = (window_rect(a)?, window_rect(b)?);
        assert!(unequal.1.width > unequal.0.width);
        let before = f.world.clone();
        f.command("balance")?;
        let mut undo = LayoutUndo::default();
        assert!(undo.record(&before, &f.world, "Balance layout"));
        let equal = (window_rect(a)?, window_rect(b)?);
        assert!(equal.0.width.abs_diff(equal.1.width) <= 1);
        for (command, focus) in [("focus next", a), ("focus previous", b)] {
            f.command(command)?;
            assert_eq!(f.world.focused, Some(focus));
            assert_eq!((window_rect(a)?, window_rect(b)?), equal);
            assert!(!visible_on_screen(c, &f.world.monitors));
        }
        f.apply(undo.transition(&f.world).unwrap())?;
        assert_eq!((window_rect(a)?, window_rect(b)?), unequal);
        f.command("workspace 2")?;
        assert_eq!(window_rect(c)?, single);
        assert!(!visible_on_screen(a, &f.world.monitors));
        assert!(!visible_on_screen(b, &f.world.monitors));
        Ok(())
    })
}

#[test]
fn observations_distinguish_invisible_states_without_exposing_window_metadata() -> Result<()> {
    on_private_desktop(|f| {
        let id = f.ids[0];
        let monitors = &f.world.monitors;
        let frame = window_rect(id)?;
        let check = |visible, minimized, cloaked, hidden| -> Result<()> {
            let observation = inspect_window(id, monitors)?;
            assert_eq!(observation.visible, visible_on_screen(id, monitors));
            assert_eq!(
                serde_json::to_value(observation).unwrap(),
                serde_json::json!({
                    "rect": window_rect(id)?,
                    "visible": visible,
                    "minimized": minimized,
                    "cloaked": cloaked,
                    "hidden": hidden,
                })
            );
            Ok(())
        };
        unsafe { SetWindowTextW(hwnd(id), w!("Private document title"))? };
        check(true, false, false, false)?;
        fallback_visibility(id, true)?;
        check(false, false, false, false)?;
        place(id, frame)?;
        for enabled in [true, false] {
            let cloak = windows::core::BOOL::from(enabled);
            unsafe {
                DwmSetWindowAttribute(
                    hwnd(id),
                    DWMWA_CLOAK,
                    &cloak as *const _ as *const c_void,
                    size_of_val(&cloak) as u32,
                )?;
            }
            check(!enabled, false, enabled, false)?;
        }
        unsafe {
            let _ = ShowWindow(hwnd(id), SW_HIDE);
            check(false, false, false, true)?;
            let _ = ShowWindow(hwnd(id), SW_SHOWMINNOACTIVE);
            check(false, true, false, false)?;
            let _ = ShowWindow(hwnd(id), SW_SHOWNOACTIVATE);
        }
        check(true, false, false, false)?;
        assert!(inspect_window(WindowId(0), monitors).is_err());
        Ok(())
    })
}

#[test]
fn tile_drop_outline_is_hollow_and_leaves_real_windows_in_place_until_commit() -> Result<()> {
    use crate::surfaces::DropPreview;
    use moon_core::world::DropZone;
    use windows::core::Owned;

    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        let original = (window_rect(a)?, window_rect(b)?, window_rect(c)?);
        let mut preview = DropPreview::new();
        assert!(TileDrag::start(a).is_none());
        for zone in [DropZone::Center, DropZone::Bottom] {
            let transition = reduce(&f.world, Event::TileDrop { id: c, target: a, zone }).unwrap();
            let landing = transition.plan.placements.iter().find(|p| p.id == c).unwrap().rect;
            let before = f.world.clone();
            let active = unsafe { GetActiveWindow() };
            preview.show(landing)?;
            let outline = preview.handle().unwrap();
            preview.show(landing)?;
            assert_eq!(preview.handle(), Some(outline));
            assert_eq!(window_rect(window_id(outline))?, landing);
            unsafe {
                let style = GetWindowLongPtrW(outline, GWL_EXSTYLE) as u32;
                let required = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST;
                assert_eq!(style & required.0, required.0);
                let rgn = Owned::new(CreateRectRgn(0, 0, 0, 0));
                assert_ne!(GetWindowRgn(outline, *rgn), RGN_ERROR);
                assert!(PtInRegion(*rgn, 1, landing.height / 2).as_bool());
                assert!(!PtInRegion(*rgn, landing.width / 2, landing.height / 2).as_bool());
                assert_eq!(GetActiveWindow(), active);
            }
            preview.hide();
            assert!(!is_window(window_id(outline)));
            assert_eq!((window_rect(a)?, window_rect(b)?, window_rect(c)?), original);
            f.apply(transition)?;
            assert_eq!(window_rect(c)?, landing);
            if zone == DropZone::Center {
                assert_eq!(landing, original.0);
                assert_eq!(window_rect(a)?, original.2);
                assert_eq!(window_rect(b)?, original.1);
            } else {
                assert!(window_rect(a)?.bottom() < landing.y);
                assert_eq!(window_rect(a)?.width, landing.width);
            }
            let mut undo = LayoutUndo::default();
            assert!(undo.record(&before, &f.world, "Tile drop"));
            f.apply(undo.transition(&f.world).unwrap())?;
            assert_eq!((window_rect(a)?, window_rect(b)?, window_rect(c)?), original);
        }
        Ok(())
    })
}

#[test]
fn workspace_hover_is_nonactivating_and_does_not_reveal_hidden_windows() -> Result<()> {
    on_private_desktop(|f| {
        let [a, b, _] = f.ids;
        unsafe { SetWindowTextW(hwnd(a), w!("Private document title"))? };
        f.add(a)?;
        f.add(b)?;
        f.command("workspace 2")?;
        crate::surfaces::check_workspace_hover(&f.world)?;
        assert!(!visible_on_screen(a, &f.world.monitors));
        assert!(!visible_on_screen(b, &f.world.monitors));
        Ok(())
    })
}

#[test]
fn pin_and_scratchpad_follow_workspace_changes_without_stealing_activation() -> Result<()> {
    on_private_desktop(|f| {
        let [a, scratch, pin] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        f.command("pin")?;
        let pinned = window_rect(pin)?;
        f.event(Event::WindowFocused(scratch))?;
        f.command("scratchpad stash")?;
        assert!(!visible_on_screen(scratch, &f.world.monitors));
        f.command("workspace 2")?;
        assert!(!visible_on_screen(a, &f.world.monitors));
        let active = unsafe { GetActiveWindow() };
        raise_without_activation(pin)?;
        assert_eq!(unsafe { GetActiveWindow() }, active);
        let style = unsafe { GetWindowLongPtrW(hwnd(pin), GWL_EXSTYLE) } as u32;
        assert_eq!(style & WS_EX_TOPMOST.0, 0);
        assert_eq!(window_rect(pin)?, pinned);
        f.command("scratchpad show")?;
        assert!(visible_on_screen(scratch, &f.world.monitors));
        let center = f.world.monitors[0].work_area.center();
        let shown = window_rect(scratch)?.center();
        assert!(center.x.abs_diff(shown.x) <= 1 && center.y.abs_diff(shown.y) <= 1);
        f.command("workspace 1")?;
        assert!(visible_on_screen(a, &f.world.monitors));
        assert!(!visible_on_screen(scratch, &f.world.monitors));
        assert_eq!(window_rect(pin)?, pinned);
        f.command("scratchpad toggle")?;
        f.command("scratchpad release")?;
        assert!(!window_rect(a)?.intersects(&window_rect(scratch)?));
        f.event(Event::WindowFocused(pin))?;
        f.command("unpin")?;
        f.command("workspace 2")?;
        assert!(!visible_on_screen(pin, &f.world.monitors));
        assert!(!visible_on_screen(scratch, &f.world.monitors));
        Ok(())
    })
}

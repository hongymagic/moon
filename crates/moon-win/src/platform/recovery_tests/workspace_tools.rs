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
            } else if p.parked_tab {
                park_tab_if(p.id, || true)?;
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
fn borrowed_tile_returns_without_disturbing_its_neighbor_or_an_unmanaged_peer() -> Result<()> {
    use moon_core::command::WindowAction;
    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        for id in [b, c] {
            f.event(Event::WindowAction {
                id,
                action: WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
            })?;
        }
        let single = window_rect(a)?;
        f.command("workspace 2")?;
        let home = (window_rect(b)?, window_rect(c)?);
        f.command("workspace 1")?;
        let borrow = Event::WindowAction { id: b, action: WindowAction::BorrowHere };
        f.event(borrow.clone())?;
        f.event(Event::WindowFocused(b))?;
        assert_eq!(f.world.current_workspace(), f.world.workspace_named("1").unwrap());
        assert!(!window_rect(a)?.intersects(&window_rect(b)?));
        f.event(Event::WindowAction { id: b, action: WindowAction::ReturnBorrowed })?;
        assert_eq!(window_rect(a)?, single);
        f.event(borrow)?;
        f.command("workspace 2")?;
        assert_eq!((window_rect(b)?, window_rect(c)?), home);
        // Restore the original native placements while a loan is still active.
        f.command("workspace 1")?;
        f.event(Event::WindowAction { id: b, action: WindowAction::BorrowHere })
    })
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

fn set_app_cloak(id: WindowId, enabled: bool) -> Result<()> {
    let cloak = windows::core::BOOL::from(enabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd(id),
            DWMWA_CLOAK,
            (&raw const cloak).cast(),
            size_of_val(&cloak) as u32,
        )
    }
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
            set_app_cloak(id, enabled)?;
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

fn check_outline(outline: HWND, frame: Rect, translucent: bool) -> Result<()> {
    check_preview_region(outline, frame, translucent, false)
}

fn check_preview_region(outline: HWND, frame: Rect, translucent: bool, filled: bool) -> Result<()> {
    use windows::core::Owned;

    assert_eq!(window_rect(window_id(outline))?, frame);
    unsafe {
        assert!(IsWindowVisible(outline).as_bool());
        let style = GetWindowLongPtrW(outline, GWL_EXSTYLE) as u32;
        let required =
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        assert_eq!(style & required.0, required.0);
        let mut alpha = 0;
        GetLayeredWindowAttributes(outline, None, Some(&mut alpha), None)?;
        assert_ne!(alpha, 0);
        assert_eq!(alpha < 255, translucent);
        let rgn = Owned::new(CreateRectRgn(0, 0, 0, 0));
        assert_ne!(GetWindowRgn(outline, *rgn), RGN_ERROR);
        assert!(PtInRegion(*rgn, 1, frame.height / 2).as_bool());
        assert_eq!(PtInRegion(*rgn, frame.width / 2, frame.height / 2).as_bool(), filled);
    }
    Ok(())
}

#[test]
fn drag_destination_must_still_be_visible_under_the_pointer() -> Result<()> {
    on_private_desktop(|f| {
        let [a, b, _] = f.ids;
        f.add(a)?;
        f.add(b)?;
        let monitors = &f.world.monitors;
        let target = window_rect(a)?;
        let at_pointer = || TileDrag::target_frame(a, target.center(), monitors);
        assert_eq!(at_pointer(), Some(target));
        place(a, window_rect(b)?)?;
        assert_eq!(at_pointer(), None);
        place(a, target)?;
        unsafe {
            let _ = ShowWindow(hwnd(a), SW_HIDE);
        }
        assert_eq!(at_pointer(), None);
        unsafe {
            let _ = ShowWindow(hwnd(a), SW_SHOWNOACTIVATE);
        }
        assert_eq!(at_pointer(), Some(target));
        set_app_cloak(a, true)?;
        assert_eq!(at_pointer(), None);
        set_app_cloak(a, false)?;
        assert_eq!(at_pointer(), Some(target));
        Ok(())
    })
}

#[test]
fn tile_drop_outline_is_hollow_and_leaves_real_windows_in_place_until_commit() -> Result<()> {
    use crate::surfaces::DropPreview;
    use moon_core::world::DropZone;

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
            let frames = transition.plan.drop_frames(c, a, zone).unwrap();
            let landing = frames.rect;
            let before = f.world.clone();
            let active = unsafe { GetActiveWindow() };
            preview.show(frames)?;
            let outline = preview.handle().unwrap();
            preview.show(frames)?;
            assert_eq!(preview.handle(), Some(outline));
            check_outline(outline, landing, false)?;
            let swap = preview.swap_handles();
            if zone == DropZone::Center {
                let (fill, back) = swap.unwrap();
                check_preview_region(fill, landing, true, true)?;
                check_outline(back, original.2, false)?;
                assert_eq!(frames.return_rect, Some(original.2));
            } else {
                assert!(swap.is_none());
            }
            assert_eq!(unsafe { GetActiveWindow() }, active);
            assert_eq!(window_rect(f.peer)?, f.peer_frame);
            preview.hide();
            if let Some((fill, back)) = swap {
                assert!(!is_window(window_id(fill)) && !is_window(window_id(back)));
            }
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
fn shortcut_windows_float_across_workspaces_without_moving_peers_or_taking_focus() -> Result<()> {
    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        f.command("move-to-workspace 2")?;
        let frames = (window_rect(a)?, window_rect(b)?);
        f.world.config.shortcut_overlay = true;
        crate::surfaces::check_shortcut_windows(&f.world.clone(), |workspace| {
            f.command(workspace)?;
            Ok(f.world.clone())
        })?;
        assert_eq!((window_rect(a)?, window_rect(b)?), frames);
        assert!(!visible_on_screen(c, &f.world.monitors));
        assert_eq!(window_rect(f.peer)?, f.peer_frame);
        Ok(())
    })
}

#[test]
fn workspace_indicator_tracks_switches_without_changing_tiles_or_focus() -> Result<()> {
    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        f.command("move-to-workspace 10")?;
        let frames = (window_rect(a)?, window_rect(b)?);
        f.world.config.borders.enabled = false;
        crate::surfaces::check_workspace_indicator(&f.world.clone(), |command| {
            f.command(command)?;
            Ok(f.world.clone())
        })?;
        assert_eq!((window_rect(a)?, window_rect(b)?), frames);
        assert!(!visible_on_screen(c, &f.world.monitors));
        assert_eq!(window_rect(f.peer)?, f.peer_frame);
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

#[test]
fn capture_reads_a_live_local_image_and_rejects_stale_window_owners() -> Result<()> {
    use crate::runtime::{process_birth, workspace_app_available, workspace_app_path};
    on_private_desktop(|f| {
        let id = f.ids[0];
        let pid = process_id(id);
        let birth = process_birth(pid)?;
        let path = workspace_app_path(id, pid, birth).expect("live local fixture");
        assert!(workspace_app_available(&path));
        assert_eq!(moon_core::config::launch_process(&path), process_name(pid)?.to_lowercase());
        assert!(workspace_app_path(id, pid, birth + 1).is_none());
        assert!(workspace_app_path(id, 0, birth).is_none());
        assert!(workspace_app_path(WindowId(0), pid, birth).is_none());
        assert!(!workspace_app_available(r"\\server\tools\editor.exe"));
        Ok(())
    })
}

#[test]
fn scratchpad_identity_tracks_one_native_window_and_cleans_up_without_changing_peers() -> Result<()>
{
    on_private_desktop(|f| {
        let id = f.ids[0];
        let original = ScratchpadIdentity::attach(id)?;
        assert!(original.current());
        let key = original.key.clone();
        assert_eq!(process_id(id), process_id(f.peer));
        assert!(unsafe { GetPropW(hwnd(f.peer), PCWSTR(key.as_ptr())).is_invalid() });
        drop(original);
        assert!(unsafe { GetPropW(hwnd(id), PCWSTR(key.as_ptr())).is_invalid() });
        let stale = ScratchpadIdentity::attach(id)?;
        // A replacement at the same numerical HWND has no property from its predecessor.
        unsafe {
            RemovePropW(hwnd(id), PCWSTR(stale.key.as_ptr()))?;
        }
        let replacement = ScratchpadIdentity::attach(id)?;
        assert!(!stale.current());
        drop(stale);
        assert!(replacement.current());
        let transient = TestWindow::new()?;
        let closed = ScratchpadIdentity::attach(window_id(transient.0))?;
        drop(transient);
        assert!(!closed.current());
        Ok(())
    })
}

#[test]
fn launch_slots_follow_arrivals_and_release_the_last_reservation_on_timeout() -> Result<()> {
    use crate::surfaces::LaunchPreviews;
    use moon_core::{
        config::WorkspaceLaunch,
        gaming::{Game, GameSource, Games},
    };

    on_private_desktop(|f| {
        // Only replay admission events. No executable is opened by this fixture.
        let mut config = f.world.config.clone();
        config.workspace_launch = vec![WorkspaceLaunch {
            workspace: "1".into(),
            apps: vec![
                r"C:\Apps\Alpha.exe".into(),
                r"C:\Apps\Bravo.exe".into(),
                r"C:\Apps\Charlie.exe".into(),
            ],
        }];
        f.event(Event::ConfigChanged(Box::new(config)))?;
        f.event(Event::LaunchWorkspace("1".into()))?;
        let [a, _, c] = f.ids;
        let slots = f.world.launch_previews();
        assert_eq!(slots.len(), 3);
        let active = unsafe { GetActiveWindow() };
        let mut previews = LaunchPreviews::default();
        previews.update(&f.world, false);
        for &slot in &slots {
            check_outline(previews.handles()[&slot], slot, false)?;
        }
        let monitor = f.world.active_monitor;
        let game = Game {
            process: "fixture".into(),
            process_id: std::process::id(),
            process_birth: 0,
            monitor,
            presenting: true,
            source: GameSource::Manual,
            windows_attribution: None,
        };
        for event in [
            Event::Command("pause".parse().unwrap()),
            Event::Command("workspace 2".parse().unwrap()),
            Event::GamesChanged(Games {
                sessions: [(f.peer, game)].into(),
                foreground: Some(f.peer),
            }),
            Event::NativeFullscreen {
                foreground: Some((f.peer, monitor)),
                presenters: [(monitor, f.peer)].into(),
                games: Default::default(),
            },
        ] {
            let blocked = reduce(&f.world, event).unwrap().world;
            let previous = previews.handles();
            previews.update(&blocked, true);
            assert!(previews.handles().is_empty());
            assert!(previous.values().all(|&window| !is_window(window_id(window))));
            previews.update(&f.world, true);
            assert_eq!(previews.handles().len(), 3);
        }
        let initial = previews.handles();
        previews.update(&f.world, true);
        assert_eq!(previews.handles(), initial);
        for &slot in &slots {
            check_outline(initial[&slot], slot, true)?;
        }
        for (id, name, slot) in [(c, "CHARLIE", slots[2]), (a, "Alpha", slots[0])] {
            let mut info = window_info(id)?;
            info.process = name.into();
            f.event(Event::WindowAdded(info))?;
            previews.update(&f.world, true);
            assert_eq!(window_rect(id)?, slot);
            assert!(!is_window(window_id(initial[&slot])));
            for &remaining in &f.world.launch_previews() {
                assert_eq!(previews.handles()[&remaining], initial[&remaining]);
            }
        }
        assert_eq!(previews.handles().len(), 1);
        assert_eq!(window_rect(c)?, slots[2]);
        // Same reducer event as the daemon deadline. The two live tiles reflow.
        f.event(Event::LaunchFailed("bravo".into()))?;
        previews.update(&f.world, true);
        assert!(previews.handles().is_empty());
        assert!(!is_window(window_id(initial[&slots[1]])));
        assert!(window_rect(a)?.width > slots[0].width);
        assert!(window_rect(c)?.width > slots[2].width);
        assert_eq!(unsafe { GetActiveWindow() }, active);
        Ok(())
    })
}

#[test]
fn remembered_split_reopens_on_a_fresh_handle_beside_the_same_neighbor() -> Result<()> {
    use moon_core::command::WindowAction;
    on_private_desktop(|f| {
        let [editor, terminal, reopened] = f.ids;
        // These private HWNDs share a test process. Supply distinct process
        // names while using real visible frames, work area and monitor data.
        let app = |id, name: &str| -> Result<Event> {
            let mut info = window_info(id)?;
            info.process = name.to_owned();
            Ok(Event::WindowAdded(info))
        };
        f.event(app(editor, "editor")?)?;
        f.event(app(terminal, "terminal")?)?;
        f.command("resize width -10%")?;
        f.event(Event::WindowAction { id: terminal, action: WindowAction::RememberPlacement })?;
        let expected = (window_rect(editor)?, window_rect(terminal)?);
        assert!(expected.0.width > expected.1.width);
        f.event(Event::WindowRemoved(terminal))?;
        fallback_visibility(terminal, true)?;
        f.event(app(reopened, "terminal")?)?;
        assert_eq!((window_rect(editor)?, window_rect(reopened)?), expected);
        assert!(!visible_on_screen(terminal, &f.world.monitors));
        Ok(())
    })
}

#[test]
fn both_swap_previews_survive_a_loan_and_a_history_round_trip() -> Result<()> {
    use moon_core::{
        command::{Command, WindowAction},
        desktop::HistoryStep,
        geometry::Axis,
        world::DropZone,
    };

    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        f.event(Event::WindowAction {
            id: c,
            action: WindowAction::MoveToWorkspace { workspace: "2".into(), follow: false },
        })?;
        f.event(Event::WindowFocused(a))?;
        f.event(Event::Command(Command::CycleShare(Axis::Horizontal)))?;
        let original = (window_rect(a)?, window_rect(b)?);
        let usable = f64::from(original.0.width + original.1.width);
        assert!(original.0.width.abs_diff((usable * (2.0 / 3.0)).round() as i32) <= 1);
        assert!(!visible_on_screen(c, &f.world.monitors));
        let before = f.world.clone();
        let swap = Event::TileDrop { id: a, target: b, zone: DropZone::Center };
        let preview = reduce(&before, swap.clone())
            .unwrap()
            .plan
            .drop_frames(a, b, DropZone::Center)
            .unwrap();
        let predicted = (preview.rect, preview.return_rect.unwrap());
        assert_eq!(predicted, (original.1, original.0));
        f.event(swap)?;
        assert_eq!((window_rect(a)?, window_rect(b)?), predicted);

        let mut history = LayoutUndo::default();
        assert!(history.record(&before, &f.world, "Swap"));
        f.event(Event::WindowAction { id: c, action: WindowAction::BorrowHere })?;
        assert!(visible_on_screen(c, &f.world.monitors));
        assert!(!history.status(&f.world, false).available);
        assert!(history.step(&f.world, HistoryStep::Undo).is_err());
        f.event(Event::WindowAction { id: c, action: WindowAction::ReturnBorrowed })?;
        assert_eq!((window_rect(a)?, window_rect(b)?), predicted);
        for (step, expected) in [(HistoryStep::Undo, original), (HistoryStep::Redo, predicted)] {
            f.apply(history.step(&f.world, step).unwrap())?;
            history.committed(step);
            assert_eq!((window_rect(a)?, window_rect(b)?), expected);
            assert!(!visible_on_screen(c, &f.world.monitors));
        }
        Ok(())
    })
}

#[test]
fn releasing_the_parked_tabs_minimum_returns_space_without_switching_tabs() -> Result<()> {
    use moon_core::geometry::Size;
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

    unsafe extern "system" fn minimum(
        handle: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        width: usize,
    ) -> LRESULT {
        let result = unsafe { DefSubclassProc(handle, message, wparam, lparam) };
        if message == WM_GETMINMAXINFO && lparam.0 != 0 {
            // Windows supplies this writable structure for the message.
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize.x = width as i32;
        }
        result
    }

    on_private_desktop(|f| {
        let [a, b, c] = f.ids;
        for id in f.ids {
            f.add(id)?;
        }
        f.event(Event::GroupTabs { source: a, target: b })?;
        let target = window_rect(a)?;
        let other = window_rect(c)?;
        let mut outer = RECT::default();
        // This fixture owns the window and its message thread.
        unsafe {
            GetWindowRect(hwnd(a), &mut outer)?;
            let width = (outer.right - outer.left + 32) as usize;
            SetWindowSubclass(hwnd(a), Some(minimum), 1, width).ok()?;
        }
        let measured = minimum_frame_size(a).expect("active minimum");
        assert_eq!(measured.width, target.width + 32);
        let actual = Size { width: measured.width, height: target.height };
        f.event(Event::SizeRefused { id: a, target, actual })?;
        let adjusted = window_rect(a)?;
        assert_eq!(adjusted.width, actual.width);
        f.command("tab next")?;
        assert_eq!(window_rect(b)?, adjusted);
        assert_eq!(window_rect(c)?.width, other.width - 32);
        assert!(parked_offscreen(a));
        assert_eq!(minimum_frame_size(a).expect("parked minimum").width, actual.width);
        unsafe {
            RemoveWindowSubclass(hwnd(a), Some(minimum), 1).ok()?;
        }
        assert!(minimum_frame_size(a).expect("relaxed minimum").width + 1 < actual.width);
        f.event(Event::MinimumReleased(a))?;
        assert!(parked_offscreen(a));
        assert_eq!(f.world.focused, Some(b));
        assert_eq!((window_rect(b)?, window_rect(c)?), (target, other));
        Ok(())
    })
}

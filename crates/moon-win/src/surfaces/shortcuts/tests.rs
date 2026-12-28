use super::*;
use crate::platform::{self, window_id};
use moon_core::config::parse_chord;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

fn assert_tool(popup: &Popup, overlay: bool) -> Result<HWND> {
    let window = popup.handle();
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    let required = WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    assert_eq!(style & required.0, required.0);
    assert_eq!(style & WS_EX_TRANSPARENT.0 != 0, overlay);
    assert_eq!(style & WS_EX_LAYERED.0 != 0, overlay);
    assert!(unsafe { IsWindowVisible(window).as_bool() });
    assert!(!platform::is_manageable(window_id(window)));
    assert_eq!(platform::window_rect(window_id(window))?, popup.rect);
    assert_eq!(
        unsafe { SendMessageW(window, WM_MOUSEACTIVATE, None, None) }.0,
        MA_NOACTIVATE as isize
    );
    Ok(window)
}

fn guide(panels: &ShortcutPanels) -> &Popup {
    panels.guide.as_ref().unwrap().popup.as_ref().unwrap()
}

// Exercise the popup's own procedure without injecting global input or
// reading the cursor position on the interactive desktop.
fn pointer(hwnd: HWND, message: u32, point: Point) {
    let down = message != WM_LBUTTONUP;
    let coords = ((point.y as isize) << 16) | point.x as u16 as isize;
    unsafe {
        SendMessageW(hwnd, message, Some(WPARAM(usize::from(down))), Some(LPARAM(coords)));
    }
}

// Called by the four-window restoration fixture on a disposable desktop.
pub(crate) fn check_shortcut_windows(
    initial: &World,
    mut switch: impl FnMut(&str) -> Result<World>,
) -> Result<()> {
    let _apartment = platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let mut prefs = Preferences::read();
    prefs.animations = true;
    let monitor = initial.monitor(initial.active_monitor).unwrap();
    let active = unsafe { GetActiveWindow() };
    let now = Instant::now();
    let mut panels = ShortcutPanels {
        guide: Some(Guide::new(initial.active_monitor, true)),
        pending: Some((
            monitor.id,
            parse_chord("alt+shift+right").unwrap(),
            "Moved window right".into(),
        )),
        ..Default::default()
    };
    panels.update(initial, &g, &prefs, false, now)?;
    let reference = assert_tool(guide(&panels), false)?;
    let reference_rect = guide(&panels).rect;
    assert_eq!(reference_rect, reference_rect.clamped_within(&monitor.work_area));
    let flash = &panels.flash.as_ref().unwrap().popup;
    let overlay = assert_tool(flash, true)?;
    assert_eq!(
        unsafe { SendMessageW(overlay, WM_NCHITTEST, None, None) }.0,
        HTTRANSPARENT as isize
    );
    assert!(flash.rect.center().x.abs_diff(monitor.bounds.center().x) <= 1);
    assert!(flash.rect.center().y.abs_diff(monitor.bounds.center().y) <= 1);
    assert_eq!(active, unsafe { GetActiveWindow() });

    let grab = Point::new(60, 12);
    let dx = -(reference_rect.x - monitor.work_area.x).min(48);
    let dy = (monitor.work_area.bottom() - reference_rect.bottom()).min(64);
    let moved = reference_rect.translated(dx, dy);
    pointer(reference, WM_LBUTTONDOWN, grab);
    pointer(reference, WM_MOUSEMOVE, Point::new(grab.x + dx, grab.y + dy));
    panels.update(initial, &g, &prefs, false, now)?;
    pointer(reference, WM_LBUTTONUP, grab);
    assert_eq!(guide(&panels).rect, moved);
    assert_eq!(active, unsafe { GetActiveWindow() });

    let next = switch("workspace 2")?;
    panels.pending =
        Some((monitor.id, parse_chord("alt+2").unwrap(), "Switched to workspace 2".into()));
    panels.update(&next, &g, &prefs, false, now + HOLD)?;
    assert_eq!(assert_tool(&panels.flash.as_ref().unwrap().popup, true)?, overlay);
    assert_eq!(assert_tool(guide(&panels), false)?, reference);
    assert_eq!(guide(&panels).rect, moved);
    let draws = g.diagnostics.borrow().shortcut.begin_draw_calls;
    let back = switch("workspace 1")?;
    panels.update(&back, &g, &prefs, false, now + HOLD + FADE)?;
    assert!(panels.flash.is_some());
    panels.update(&back, &g, &prefs, false, now + HOLD + HOLD + FADE)?;
    assert!(panels.flash.is_none() && !platform::is_window(window_id(overlay)));
    assert_eq!(assert_tool(guide(&panels), false)?, reference);
    assert_eq!(g.diagnostics.borrow().shortcut.begin_draw_calls, draws);

    // A blocked desktop retires both windows. Only the guide may come back.
    panels.pending = Some((monitor.id, parse_chord("alt+1").unwrap(), "Workspace 1".into()));
    panels.update(&back, &g, &prefs, true, now)?;
    assert_eq!(panels.pixels(), 0);
    assert!(!platform::is_window(window_id(reference)));
    panels.update(&back, &g, &prefs, false, now)?;
    assert!(panels.flash.is_none());
    assert_eq!(guide(&panels).rect, moved);
    let reference = assert_tool(guide(&panels), false)?;
    let center = guide(&panels).input().buttons.get().close.center();
    pointer(reference, WM_LBUTTONDOWN, center);
    pointer(reference, WM_LBUTTONUP, Point::new(2, 2));
    panels.update(&back, &g, &prefs, false, now)?;
    assert_eq!(assert_tool(guide(&panels), false)?, reference);
    pointer(reference, WM_LBUTTONDOWN, center);
    pointer(reference, WM_LBUTTONUP, center);
    panels.update(&back, &g, &prefs, false, now)?;
    assert!(panels.guide.is_none() && !platform::is_window(window_id(reference)));
    assert_eq!(panels.pixels(), 0);
    check_small_screen(&back, &g, prefs)?;
    assert_eq!(active, unsafe { GetActiveWindow() });
    Ok(())
}

fn check_small_screen(initial: &World, g: &Graphics, mut prefs: Preferences) -> Result<()> {
    let mut world = initial.clone();
    let monitor = &mut world.monitors[0];
    monitor.bounds = Rect::new(0, 0, 430, 590);
    monitor.work_area = monitor.bounds;
    monitor.scale = 1.;
    prefs.animations = false;
    prefs.transparency = false;
    prefs.contrast = true;
    let now = Instant::now();
    let mut panels = ShortcutPanels {
        guide: Some(Guide::new(monitor.id, true)),
        pending: Some((
            monitor.id,
            parse_chord("alt+shift+right").unwrap(),
            "Moved window right".into(),
        )),
        ..Default::default()
    };
    panels.update(&world, g, &prefs, false, now)?;
    let reference = assert_tool(guide(&panels), false)?;
    let frame = guide(&panels).rect;
    let next = guide(&panels).input().buttons.get().next;
    assert!(!next.is_empty());
    pointer(reference, WM_LBUTTONDOWN, next.center());
    pointer(reference, WM_LBUTTONUP, next.center());
    panels.update(&world, g, &prefs, false, now + HOLD)?;
    assert!(panels.flash.is_none(), "reduced motion skips the fade");
    let buttons = guide(&panels).input().buttons.get();
    assert!(buttons.next.is_empty() && !buttons.previous.is_empty());
    assert_eq!(guide(&panels).rect, frame);
    for page in [1, 0] {
        let half = WPARAM(((WHEEL_DELTA / 2) as usize) << 16);
        unsafe { SendMessageW(reference, WM_MOUSEWHEEL, Some(half), None) };
        panels.update(&world, g, &prefs, false, now + HOLD)?;
        assert_eq!(panels.guide.as_ref().unwrap().page, page);
    }
    world.games.foreground = world.focused;
    assert!(world.games.foreground.is_some());
    panels.update(&world, g, &prefs, false, now + HOLD)?;
    assert_eq!(panels.pixels(), 0);
    Ok(())
}

fn pixels(g: &Graphics, size: Size, draw: impl FnOnce() -> Result<()>) -> Result<Vec<[u8; 4]>> {
    let size = D2D_SIZE_U { width: size.width as u32, height: size.height as u32 };
    render_pixels(&g.context, size, draw)
}

#[test]
fn opaque_reference_and_centered_keycaps_at_common_display_scales() -> Result<()> {
    let _apartment = platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let prefs = Preferences { contrast: false, transparency: true, ..Preferences::read() };
    let mut monitor = Monitor {
        id: MonitorId(1),
        name: "fixture".into(),
        bounds: Rect::new(-1920, 0, 1920, 1080),
        work_area: Rect::new(-1920, 0, 1920, 1032),
        scale: 1.,
    };
    let world = World::new(Default::default(), vec![monitor.clone()]).unwrap();
    let guide = ShortcutGuide::current(&world, true);
    let caps = parse_chord("alt+shift+right").unwrap().keycaps();
    for scale in [1., 1.25, 1.5, 2.] {
        monitor.scale = scale;
        let layout = GuideLayout::new(&guide, monitor.work_area, scale as f32, 0);
        let input = window::Input::default();
        let image = pixels(&g, layout.size, || layout.draw(&g, &prefs, &input))?;
        let width = layout.size.width as usize;
        assert!(input.buttons.get().next.is_empty(), "default keymap should fit on one page");
        assert_eq!(image[0][3], 0);
        let inset = (scale * 15.) as usize;
        for row in image.chunks_exact(width) {
            assert!(row[inset..width - inset].iter().all(|pixel| pixel[3] == 255));
        }
        let action = "Moved window right";
        let flash = FlashLayout::new(&g, &prefs, &monitor, &caps, action)?;
        let image = pixels(&g, flash.size, || flash.draw(&g, &prefs, action))?;
        let width = flash.size.width as usize;
        assert_eq!(image[0][3], 0);
        // A visible peach keycap and centered, solid caption ink.
        let mut left = width;
        let mut right = 0;
        let mut accent = 0;
        for (y, row) in image.chunks_exact(width).enumerate() {
            for (x, &[b, green, r, a]) in row.iter().enumerate() {
                if r > 215 && green < 190 && b < 150 && a == 255 {
                    accent += 1;
                }
                if y > (100. * scale) as usize && b > 180 && green > 180 && r > 180 {
                    left = left.min(x);
                    right = right.max(x + 1);
                }
            }
        }
        assert!(accent > 2000 && left < right);
        assert!(left.abs_diff(width - right) <= 2);
    }
    Ok(())
}

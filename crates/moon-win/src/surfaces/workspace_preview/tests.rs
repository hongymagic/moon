use super::*;
use moon_core::{
    config::Config,
    world::{Event, WindowInfo, reduce},
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

/// Use the production bar, pointer handlers and composition transaction on
/// the private desktop without registering an AppBar or injecting input.
pub(crate) fn check_workspace_hover(world: &World) -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let active = unsafe { GetActiveWindow() };
    let mut surfaces = Surfaces::new()?;
    let monitor = &world.monitors[0];
    let values = BTreeMap::new();
    let bar = scene::derive(world, &values, None).bars[0].rect;
    let mut canvas = Canvas::new(&surfaces.graphics, bar, false, surfaces.commands.clone())?;
    let hwnd = canvas.hwnd;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    canvas.visible = true;
    canvas.data.borrow_mut().appbar_dirty = false;
    surfaces.bars.insert(monitor.id, canvas);
    surfaces.render(world, &values, None)?;
    let initial_bytes = surfaces.surface_pixel_bytes();
    let regions = surfaces.bars[&monitor.id].data.borrow().hit_regions.clone();
    let button = |command: &str| regions.iter().find(|(_, c)| c == command).unwrap().0;
    let first = button("workspace 1");
    let second = button("workspace 2");
    let outside = regions
        .iter()
        .find(|(_, c)| !c.starts_with("workspace "))
        .map_or(Point::new(-1, 0), |(rect, _)| rect.center());
    let send = |message, point: Point| unsafe {
        let coords = (point.y as isize) << 16 | point.x as u16 as isize;
        SendMessageW(hwnd, message, None, Some(LPARAM(coords)));
    };
    let popup = |s: &Surfaces| s.workspace_preview.flyout.as_ref().map(|f| f.window.0);
    let frame = |hwnd| crate::platform::window_rect(crate::platform::window_id(hwnd));

    send(WM_MOUSEMOVE, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_none());
    let commits = surfaces.diagnostics().commits;
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert_eq!(surfaces.diagnostics().commits, commits + 1);
    let handle = popup(&surfaces).expect("visible preview");
    unsafe {
        let style = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        let required =
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        assert_eq!(style & required.0, required.0);
        assert_eq!(GetWindowTextLengthW(handle), 0);
        assert_eq!(SendMessageW(handle, WM_NCHITTEST, None, None).0, HTTRANSPARENT as isize);
        assert_eq!(SendMessageW(handle, WM_MOUSEACTIVATE, None, None).0, MA_NOACTIVATE as isize);
        assert_eq!(GetActiveWindow(), active);
        assert!(IsWindowVisible(handle).as_bool());
    }
    let full = frame(handle)?;
    assert!(!bar.intersects(&full));
    assert_eq!(full, full.clamped_within(&monitor.work_area));
    assert_eq!(
        surfaces.surface_pixel_bytes() - initial_bytes,
        (full.width * full.height * 4) as u64
    );
    surfaces.render(world, &values, None)?;
    assert_eq!(surfaces.diagnostics().commits, commits + 1);

    // Cross the gutter and inspect a compact empty workspace on the same HWND.
    if first.right() < second.x {
        send(WM_MOUSEMOVE, Point::new(first.right(), first.center().y));
        surfaces.render(world, &values, None)?;
        assert_eq!(popup(&surfaces), Some(handle));
        assert_eq!(surfaces.diagnostics().workspace_preview.begin_draw_calls, 1);
    }
    send(WM_MOUSEMOVE, second.center());
    surfaces.render(world, &values, None)?;
    assert_eq!(popup(&surfaces), Some(handle));
    assert!(frame(handle)?.height < full.height);
    send(WM_MOUSEMOVE, first.center());
    surfaces.render(world, &values, None)?;
    assert_eq!(frame(handle)?, full);
    assert_eq!(surfaces.diagnostics().workspace_preview.begin_draw_calls, 3);
    assert_eq!(unsafe { GetActiveWindow() }, active);
    send(WM_MOUSEMOVE, outside);
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert!(!unsafe { IsWindow(Some(handle)) }.as_bool());
    assert_eq!(surfaces.surface_pixel_bytes(), initial_bytes);

    send(WM_MOUSEMOVE, first.center());
    send(WM_MOUSEHOVER, second.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_none(), "late hover targeted the wrong button");
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_some());
    send(WM_LBUTTONDOWN, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_none());
    send(WM_LBUTTONUP, first.center());
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert_eq!(surfaces.drain_commands(), ["workspace 1"]);
    assert!(popup(&surfaces).is_none(), "queued hover reopened a clicked workspace");

    send(WM_MOUSELEAVE, first.center());
    send(WM_MOUSEMOVE, first.center());
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_some());
    send(WM_MOUSELEAVE, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_none());
    send(WM_MOUSEMOVE, first.center());
    send(WM_MOUSEHOVER, first.center());
    surfaces.render(world, &values, None)?;
    assert!(popup(&surfaces).is_some());
    let mut disabled = world.clone();
    disabled.config.bar.workspace_previews = false;
    surfaces.render(&disabled, &values, None)?;
    assert!(popup(&surfaces).is_none());
    send(WM_MOUSEMOVE, second.center());
    send(WM_MOUSEHOVER, second.center());
    surfaces.render(&disabled, &values, None)?;
    assert!(popup(&surfaces).is_none());
    assert_eq!(unsafe { GetActiveWindow() }, active);
    Ok(())
}

fn fixture(scale: f64, names: &[&str]) -> (World, Request) {
    let monitor = Monitor {
        id: MonitorId(1),
        name: "fixture".into(),
        bounds: Rect::new(-1920, -100, 1920, 1080),
        work_area: Rect::new(-1920, -100, 1920, 1040),
        scale,
    };
    let mut config = Config::default();
    config.rules.clear();
    let mut world = World::new(config, vec![monitor.clone()]).unwrap();
    for (i, name) in names.iter().enumerate() {
        if i == 2 {
            world = reduce(&world, Event::Command("direction vertical".parse().unwrap()))
                .unwrap()
                .world;
        }
        let info = WindowInfo {
            id: WindowId(i as u64 + 1),
            process_id: 0,
            process: name.to_string(),
            class: "fixture".to_owned(),
            title: "Private document".to_owned(),
            rect: Rect::new(-1700, 50, 750, 460),
            monitor: monitor.id,
        };
        world = reduce(&world, Event::WindowAdded(info)).unwrap().world;
    }
    let request = Request {
        monitor: monitor.id,
        workspace: world.current_workspace(),
        anchor: Rect::new(-48, monitor.bounds.y, 36, (40. * scale) as i32),
        revision: world.revision,
        system_light: false,
    };
    (world, request)
}

fn pixels(
    g: &Graphics,
    world: &World,
    layout: &Layout,
    prefs: &Preferences,
) -> Result<Vec<[u8; 4]>> {
    let size = D2D_SIZE_U { width: layout.frame.width as u32, height: layout.frame.height as u32 };
    render_pixels(&g.context, size, || layout.paint(g, prefs, world))
}

fn has_ink(image: &[[u8; 4]], stride: usize, area: Rect) -> bool {
    (area.y..area.bottom()).any(|y| {
        let row = y as usize * stride;
        image[row + area.x as usize..row + area.right() as usize]
            .iter()
            .any(|&[b, g, r, a]| b > 155 && g > 155 && r > 155 && a == 255)
    })
}

fn preferences() -> Preferences {
    Preferences {
        animations: false,
        contrast: false,
        transparency: true,
        window: "#000000".into(),
        text: "#ffffff".into(),
        highlight: "#ffff00".into(),
        highlight_text: "#000000".into(),
        button: "#000000".into(),
        button_text: "#ffffff".into(),
    }
}

#[test]
fn first_hover_waits_and_gutters_do_not_extend_the_click_target() {
    let (mut world, req) = fixture(1., &[]);
    world.config.theme = "system".into();
    let left = Rect::new(10, 5, 34, 28);
    let right = left.translated(40, 0);
    let mut data = WindowData {
        workspace_previews: true,
        hit_regions: vec![(left, "workspace 1".into()), (right, "workspace 2".into())],
        ..Default::default()
    };
    let request = |state: &WindowData, w: &World| {
        state.preview_request(w, req.monitor, req.anchor, Some("light"))
    };
    let gap = Point::new(46, 10);
    assert!(!data.pointer_moved(gap));
    assert!(data.pointer_moved(left.center()));
    assert!(!data.pointer_moved(left.center()));
    assert!(request(&data, &world).is_none());
    data.complete_hover(left.center());
    assert!(request(&data, &world).unwrap().system_light);
    assert!(!data.pointer_moved(right.center()));
    assert_eq!(request(&data, &world).unwrap().workspace, WorkspaceId(1));
    assert!(!data.pointer_moved(gap));
    assert!(data.hovered.is_none());
    assert!(request(&data, &world).is_some());
    assert!(!data.pointer_moved(Point::new(gap.x, 0)));
    assert!(request(&data, &world).is_none());
    assert!(data.pointer_moved(left.center()));
    data.complete_hover(left.center());
    data.pointer_moved(gap);
    data.press(gap);
    assert!(request(&data, &world).is_none());
    assert!(data.release(gap).is_none());
    assert!(data.pointer_moved(left.center()));
    data.complete_hover(left.center());
    assert!(request(&data, &world).is_some());
    world.paused = true;
    assert!(request(&data, &world).is_none());
    world.paused = false;
    world.fullscreen_presenters.insert(req.monitor, WindowId(99));
    assert!(request(&data, &world).is_none());
}

#[test]
fn miniature_uses_source_geometry_and_fits_the_bar_monitors_work_area() {
    let (mut world, mut req) = fixture(1., &["Notes", "Browser"]);
    let host = Monitor {
        id: MonitorId(2),
        name: "host".into(),
        bounds: Rect::new(0, 0, 1440, 900),
        work_area: Rect::new(60, 0, 1380, 850),
        scale: 1.5,
    };
    world.monitors.push(host.clone());
    req.monitor = host.id;
    let prefs = preferences();
    for (width, height) in [(1080, 1920), (5120, 1440), (1920, 1080)] {
        let source = Rect::new(-width, -100, width, height);
        world.monitors[0].bounds = source;
        world.monitors[0].work_area = source;
        let expected = world.tiling_area(req.workspace);
        for x in [60, 700, 1400] {
            req.anchor = Rect::new(x, 0, 40, 60);
            let layout = Layout::new(&world, req, &prefs).unwrap();
            assert_eq!(layout.frame, layout.frame.clamped_within(&host.work_area));
            assert!(!req.anchor.intersects(&layout.frame));
            assert_eq!(layout.header.height, 69);
            assert!(
                (layout.map.width * expected.height - layout.map.height * expected.width).abs()
                    <= expected.width.max(expected.height)
            );
            for tile in &layout.tiles {
                assert_eq!(tile.rect, tile.rect.clamped_within(&layout.map));
            }
            assert!(!layout.tiles[0].rect.intersects(&layout.tiles[1].rect));
        }
    }
    world.monitors[1].work_area.height = 64;
    assert!(Layout::new(&world, req, &prefs).is_none());
}

#[test]
fn floating_windows_leave_labels_clear_and_hidden_overlays_stay_out_of_the_map() {
    let (mut world, req) = fixture(1., &["Notes", "Browser", "Editor", "Mail"]);
    world = reduce(&world, Event::Command(Command::ToggleFloating)).unwrap().world;
    let preview = Layout::new(&world, req, &preferences()).unwrap();
    let (front, behind) = preview.tiles.split_last().unwrap();
    assert!(front.floating);
    assert!(behind.iter().any(|p| p.rect.intersects(&front.rect)));
    for tile in behind {
        let label = label_area(tile.rect, std::slice::from_ref(front));
        assert!(!label.is_empty());
        assert!(!label.intersects(&front.rect));
    }
    world = reduce(&world, Event::Command(Command::Pin)).unwrap().world;
    world = reduce(&world, Event::WindowFocused(WindowId(3))).unwrap().world;
    world = reduce(&world, Event::Command(Command::ScratchpadStash)).unwrap().world;
    world =
        reduce(&world, Event::WindowSuspended { id: WindowId(2), suspended: true }).unwrap().world;
    world = reduce(&world, Event::Command(Command::Workspace("2".into()))).unwrap().world;
    let filtered = Layout::new(&world, req, &preferences()).unwrap();
    assert_eq!(filtered.tiles.iter().map(|p| p.id).collect::<Vec<_>>(), [WindowId(1)]);
}

#[test]
fn preview_pixels_follow_dpi_theme_and_focus_without_showing_private_text() -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let prefs = preferences();
    for scale in [1., 1.25, 1.5, 2.] {
        let (mut world, mut req) = fixture(scale, &["Notes", "Browser", "Editor"]);
        world.config.theme = "system".into();
        world.config.workspaces[0].color = Some("#7ad5c0".into());
        let layout = Layout::new(&world, req, &prefs).unwrap();
        let image = pixels(&g, &world, &layout, &prefs)?;
        let stride = layout.frame.width as usize;
        let at = |x: i32, y: i32| y as usize * stride + x as usize;
        let head = layout.header;
        let background = at(head.center().x, head.y + 4);
        assert_eq!(image[0][3], 0);
        assert_eq!(image[background], [0x17, 0x14, 0x14, 255]);
        let shadow = at(head.center().x, layout.card.bottom() + 1);
        assert!((1..255).contains(&image[shadow][3]));
        let accent = [0xc0, 0xd5, 0x7a, 255];
        for tile in &layout.tiles {
            let rect = tile.rect;
            let edge = at(rect.x + 1, rect.center().y);
            assert_eq!(image[edge] == accent, Some(tile.id) == world.focused);
            // Every example tile fits a label and must have some ink near its centre.
            assert!(has_ink(&image, stride, rect.outset(-4)));
        }

        let info = &mut world.windows.get_mut(&WindowId(1)).unwrap().info;
        info.title = "An entirely different document".into();
        info.process = r"C:\Private folder\Notes.EXE".into();
        assert!(image == pixels(&g, &world, &layout, &prefs)?);

        // A custom name is allowed to elide, but must never displace the count.
        world.active.insert(req.monitor, WorkspaceId(1));
        let original = pixels(&g, &world, &layout, &prefs)?;
        world.workspaces[0].name = "A very long workspace name with spaces ".repeat(10);
        let renamed = pixels(&g, &world, &layout, &prefs)?;
        assert!(original != renamed);
        for y in head.y..head.bottom() {
            let count = at(head.right() - (65. * scale) as i32, y)..at(head.right(), y);
            assert_eq!(original[count.clone()], renamed[count]);
        }
        req.system_light = true;
        let light = Layout::new(&world, req, &prefs).unwrap();
        let image = pixels(&g, &world, &light, &prefs)?;
        assert_eq!(image[background], [0xe5, 0xed, 0xf1, 255]);

        let contrast = Preferences { contrast: true, transparency: false, ..preferences() };
        let layout = Layout::new(&world, req, &contrast).unwrap();
        let image = pixels(&g, &world, &layout, &contrast)?;
        assert_eq!(layout.card.x, 0);
        assert!(image.contains(&[0, 255, 255, 255]));
        assert!(image.contains(&[255; 4]));
        assert!(image.iter().all(|&[b, g, r, _]| g == r && b <= g));
    }
    Ok(())
}

#[test]
fn native_icon_is_used_only_for_the_expected_window_owner() -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let prefs = preferences();
    let (world, req) = fixture(1., &[]);
    // This hidden HWND has its own class, so no other window's icon changes.
    let icon = unsafe { windows::core::Owned::new(load_brand_icon(101, 192)?) };
    let window = PreviewWindow::composed(w!("moon.test.preview-icon"), req.anchor)?;
    let id = crate::platform::window_id(window.0);
    let mut info = crate::platform::window_info(id)?;
    info.process = "Moon".into();
    info.monitor = req.monitor;
    let mut world = reduce(&world, Event::WindowAdded(info)).unwrap().world;
    let layout = Layout::new(&world, req, &prefs).unwrap();
    let fallback = pixels(&g, &world, &layout, &prefs)?;
    unsafe { SetClassLongPtrW(window.0, GCLP_HICON, icon.0 as isize) };
    let native = pixels(&g, &world, &layout, &prefs)?;
    world.windows.get_mut(&id).unwrap().info.process_id = u32::MAX;
    let stale = pixels(&g, &world, &layout, &prefs)?;
    unsafe { SetClassLongPtrW(window.0, GCLP_HICON, 0) };
    assert!(native != fallback, "the class icon was not drawn");
    assert!(stale == fallback, "a reused handle must keep the safe fallback");
    Ok(())
}

#[test]
fn empty_and_dense_previews_fit_without_blank_rows() -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let prefs = Preferences { transparency: false, ..preferences() };
    let (mut empty, req) = fixture(1., &[]);
    empty.monitors[0].work_area = Rect::new(-155, -100, 155, 600);
    let card = Layout::new(&empty, req, &prefs).unwrap();
    assert_eq!(card.card, card.header);
    assert_eq!(card.card.width, card.frame.width);
    assert!(card.map.is_empty());
    let image = pixels(&g, &empty, &card, &prefs)?;
    // The narrow header keeps both the name and the empty status.
    for y in [6, 26] {
        assert!(has_ink(&image, card.frame.width as usize, Rect::new(44, y, 96, 14)));
    }

    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let (world, req) =
            fixture(scale, &["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight"]);
        let layout = Layout::new(&world, req, &prefs).unwrap();
        let image = pixels(&g, &world, &layout, &prefs)?;
        let width = layout.frame.width as usize;
        for tile in &layout.tiles {
            assert!(has_ink(&image, width, tile.rect.outset(-3)), "blank tile at {scale}x");
        }
    }
    Ok(())
}

use super::*;
use moon_core::{config::Config, geometry::Axis, world::Monitor};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

#[test]
fn start_time_tracks_the_refresh_rate_and_bounds_bad_frame_predictions() {
    let now = 100_000_000;
    let frequency = 7_200_000;
    let mut frame = DCOMPOSITION_FRAME_STATISTICS {
        currentTime: now,
        timeFrequency: frequency,
        ..Default::default()
    };
    for (hz, divisor) in [(60_000, 1_001), (60, 1), (120, 1), (144, 1), (240, 1)] {
        frame.currentCompositionRate = DXGI_RATIONAL { Numerator: hz, Denominator: divisor };
        let interval = frequency * i64::from(divisor) / i64::from(hz);
        frame.nextEstimatedFrameTime = now + interval * 7 / 4;
        let (origin, ticks) = frame_origin(frame).unwrap();
        assert_eq!(ticks, frequency);
        assert_eq!(frame.nextEstimatedFrameTime - origin, interval / 2);
        frame.nextEstimatedFrameTime = i64::MAX;
        assert_eq!(frame_origin(frame).unwrap().0 - now, (interval * 3 / 2).min(frequency / 40));
        frame.nextEstimatedFrameTime = now - interval;
        assert_eq!(frame_origin(frame), Some((now, frequency)));
    }
    frame.currentCompositionRate = DXGI_RATIONAL::default();
    frame.nextEstimatedFrameTime = i64::MAX;
    assert_eq!(frame_origin(frame), Some((now, frequency)));
    frame.timeFrequency = 0;
    assert_eq!(frame_origin(frame), None);
}

// The caller owns four real windows on a disposable, non-input desktop.
pub(crate) fn check_workspace_indicator(
    initial: &World,
    mut switch: impl FnMut(&str) -> Result<World>,
) -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let active = unsafe { GetActiveWindow() };
    let mut surfaces = Surfaces::new()?;
    surfaces.preferences.animations = true;
    surfaces.preferences.contrast = false;
    let monitor = initial.active_monitor;
    let mut values = BTreeMap::from([("clock".to_string(), "12:34".to_string())]);
    let rect = scene::derive(initial, &values, None).bars[0].rect;
    let mut canvas = Canvas::new(&surfaces.graphics, rect, false, surfaces.commands.clone())?;
    // Supply negotiated bounds without reserving space with Explorer.
    unsafe {
        let _ = ShowWindow(canvas.hwnd, SW_SHOWNOACTIVATE);
    }
    canvas.visible = true;
    canvas.data.borrow_mut().appbar_dirty = false;
    surfaces.bars.insert(monitor, canvas);
    surfaces.render(initial, &values, None)?;
    assert!(surfaces.bars[&monitor].indicator.is_none());
    let hits = surfaces.bars[&monitor].data.borrow().hit_regions.clone();
    let first = hits.iter().find(|(_, command)| command == "workspace 1").unwrap().0;
    let ten = switch("workspace 10")?;
    surfaces.render(&ten, &values, None)?;
    let indicator = surfaces.bars[&monitor].indicator.as_ref().unwrap();
    let atlas = indicator.surface.as_raw();
    let bytes = surfaces.surface_pixel_bytes();
    let started = indicator.slide.started;
    let before = surfaces.diagnostics();
    surfaces.render(&ten, &values, None)?;
    assert_eq!(surfaces.diagnostics().commits, before.commits);
    values.insert("clock".into(), "12:35".into());
    surfaces.render(&ten, &values, None)?;
    assert_eq!(surfaces.diagnostics().indicator.begin_draw_calls, 1);
    let canvas = &surfaces.bars[&monitor];
    assert_eq!(canvas.indicator.as_ref().unwrap().slide.started, started);
    let command = {
        let mut data = canvas.data.borrow_mut();
        assert_eq!(data.hit_regions, hits);
        data.press(first.center());
        data.release(first.center()).unwrap()
    };
    assert_eq!(command, "workspace 1");
    let mut one = switch(&command)?;
    surfaces.render(&one, &values, None)?;
    let indicator = surfaces.bars[&monitor].indicator.as_ref().unwrap();
    let bar = &surfaces.previous.as_ref().unwrap().bars[0];
    let scale = unsafe { GetDpiForWindow(surfaces.bars[&monitor].hwnd) }.max(96) as f32 / 96.0;
    let strip = Strip::new(bar, scale).unwrap();
    assert_eq!(indicator.slide.motion.target, Span::from(strip.target()));
    assert_eq!(indicator.surface.as_raw(), atlas);
    assert_eq!(surfaces.surface_pixel_bytes(), bytes);
    assert_eq!(surfaces.diagnostics().indicator.begin_draw_calls, 2);
    assert_eq!(surfaces.diagnostics().indicator_fallbacks, 0);
    assert_eq!(surfaces.diagnostics().devices_created, 1);
    assert_eq!(surfaces.diagnostics().device_recreation_attempts, 0);

    // The scene itself has not changed. A settings-only update still has to
    // detach both animations and paint the exact static selection immediately.
    one.config.workspace_animation = false;
    surfaces.render(&one, &values, None)?;
    assert!(surfaces.bars[&monitor].indicator.is_none());
    assert!(surfaces.surface_pixel_bytes() < bytes);
    surfaces.preferences.animations = false;
    surfaces.render(&switch("workspace 10")?, &values, None)?;
    assert!(surfaces.bars[&monitor].indicator.is_none());
    surfaces.preferences.animations = true;
    surfaces.render(&switch("workspace 1")?, &values, None)?;
    assert!(surfaces.bars[&monitor].indicator.is_some());
    surfaces.preferences.contrast = true;
    surfaces.render(initial, &values, None)?;
    assert!(surfaces.bars[&monitor].indicator.is_none());
    assert_eq!(active, unsafe { GetActiveWindow() });
    Ok(())
}

#[test]
fn workspace_atlas_uses_the_real_glyphs_and_only_the_endpoint_accents() -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let graphics = Graphics::new(Rc::default())?;
    let mut config = Config::default();
    config.bar.widgets.retain(|w| w.id == "workspaces");
    config.workspaces[9].icon = None;
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let bounds = Rect::new(-3840, -240, 3840, 2160);
        let monitor =
            Monitor { id: MonitorId(1), name: "fixture".into(), bounds, work_area: bounds, scale };
        let mut world = World::new(config.clone(), vec![monitor]).unwrap();
        let bar = |world: &World| scene::derive(world, &BTreeMap::new(), None).bars.remove(0);
        let one = bar(&world);
        world.active.insert(world.active_monitor, WorkspaceId(9));
        let ten = bar(&world);
        let old = Strip::new(&ten, scale as f32).unwrap();
        let new = Strip::new(&one, scale as f32).unwrap();
        assert!(old.compatible(&new));
        assert!(old.target().width > new.target().width);
        let slide = Slide::start(&graphics.composition, &old, &new, None)?;
        let indicator = WorkspaceIndicator::new(&graphics, &new, slide)?;
        let mut layouts = TextLayouts::default();
        layouts.prepare(one.items.len(), true);
        let size = D2D_SIZE_U {
            width: indicator.atlas.width as u32,
            height: indicator.atlas.height as u32,
        };
        let pixels = render_pixels(&graphics.context, size, || {
            indicator.paint_rows(&graphics, &new, &mut None, &mut layouts)
        })?;
        let row = new.bounds.height as usize;
        let width = size.width as usize;
        for (top, bgra) in [(0, [60, 68, 193, 255]), (row, [224, 235, 240, 255])] {
            assert_eq!(pixels[top * width], bgra);
            for button in &one.items {
                let start = (button.rect.x - new.bounds.x) as usize;
                let end = start + button.rect.width as usize;
                assert!(
                    (top..top + row).any(|y| pixels[y * width + start..y * width + end]
                        .iter()
                        .any(|p| p[2] < 100 && p[3] == 255)),
                    "missing glyph at {scale}x"
                );
            }
        }
        let marker = &pixels[2 * row * width..];
        assert!(marker.iter().any(|p| p[3] > 128));
        assert!(
            marker
                .chunks_exact(width)
                .all(|line| line[indicator.underline.width as usize..].iter().all(|p| p[3] == 0))
        );
    }
    Ok(())
}

#[test]
fn crowded_row_reflows_and_retargets_without_replaying_or_retaining_old_slides() -> Result<()> {
    let _apartment = crate::platform::Apartment::new()?;
    let g = Graphics::new(Rc::default())?;
    let bounds = Rect::new(-1920, -120, 1920, 1080);
    let monitor = Monitor {
        id: MonitorId(1),
        name: "fixture".into(),
        bounds,
        work_area: bounds,
        scale: 1.25,
    };
    let mut world = World::new(Config::default(), vec![monitor]).unwrap();
    let bar = |w: &World| scene::derive(w, &BTreeMap::new(), None).bars.remove(0);
    let one = bar(&world);
    world.active.insert(world.active_monitor, WorkspaceId(9));
    let ten = bar(&world);
    world.workspaces[9].tree.set_direction(None, Axis::Vertical);
    let vertical = bar(&world);
    let mut canvas = Canvas::new(&g, one.rect, false, Default::default())?;
    canvas.text_layouts.prepare(one.items.len(), true);
    let scale = 1.25;
    let target = |bar: &BarScene| Strip::new(bar, scale).unwrap().target();
    assert_ne!(target(&ten), target(&vertical));
    let draw = |canvas: &mut Canvas, old: &BarScene, next: &BarScene| -> Result<()> {
        let inactive = canvas.update_indicator(&g, next, Some(old), scale)?;
        assert!(inactive.is_some());
        let indicator = canvas.indicator.as_ref().unwrap();
        assert_eq!(indicator.slide.motion.target, Span::from(target(next)));
        unsafe {
            g.composition.Commit()?;
            g.composition.WaitForCommitCompletion()
        }
    };
    draw(&mut canvas, &one, &ten)?;
    let start = canvas.indicator.as_ref().unwrap().slide.started;
    draw(&mut canvas, &ten, &vertical)?;
    assert_eq!(canvas.indicator.as_ref().unwrap().slide.started, start);
    draw(&mut canvas, &vertical, &one)?;
    let atlas = canvas.indicator.as_ref().unwrap().surface.as_raw();
    let layouts = g.diagnostics.borrow().text_layouts_created;
    for _ in 0..32 {
        draw(&mut canvas, &one, &ten)?;
        draw(&mut canvas, &ten, &one)?;
        assert_eq!(canvas.indicator.as_ref().unwrap().surface.as_raw(), atlas);
    }
    assert_eq!(g.diagnostics.borrow().indicator_fallbacks, 0);
    assert_eq!(g.diagnostics.borrow().indicator.begin_draw_calls, 67);
    assert_eq!(g.diagnostics.borrow().text_layouts_created, layouts);
    assert_eq!(canvas.text_layouts.0.iter().flatten().count(), 10);
    let mut resized = ten.clone();
    resized.rect.width += 1;
    assert!(canvas.update_indicator(&g, &resized, Some(&one), scale)?.is_none());
    assert!(canvas.indicator.is_none());
    Ok(())
}

//! Observe the system move loop. Never capture the pointer, inject input, or
//! send synchronous messages into the window being moved.
use super::*;
use moon_core::geometry::Point;

#[derive(Clone, Copy)]
struct Sample {
    outer: Rect,
    point: Point,
    dpi: u32,
}

impl Sample {
    fn read(id: WindowId) -> Option<Self> {
        let handle = hwnd(id);
        let dpi = unsafe { GetDpiForWindow(handle) };
        if dpi == 0 || is_minimized(id) || unsafe { IsZoomed(handle).as_bool() } {
            return None;
        }
        // Windows scales the outer rectangle during a native move. Invisible
        // resize borders round independently, so the visible DWM frame can
        // grow by a different ratio even when the user never resized it.
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(handle, &mut bounds) }.ok()?;
        let outer = rect(bounds);
        let point = cursor_position().ok()?;
        (!outer.is_empty()).then_some(Self { outer, point, dpi })
    }

    fn moved_from(self, start: Self, releasing: bool) -> bool {
        if self.outer.x == start.outer.x && self.outer.y == start.outer.y {
            // Escape and right-click cancellation put the original rectangle back.
            return false;
        }
        // Moving between displays can retain physical size or rescale the
        // entire window. Never mistake a partial resize for a tile drag.
        let unchanged =
            self.outer.width == start.outer.width && self.outer.height == start.outer.height;
        let scale = if unchanged {
            1.0
        } else {
            if self.dpi == start.dpi {
                return false;
            }
            let scale = f64::from(self.dpi) / f64::from(start.dpi);
            let scaled =
                |from: i32, to: i32| (f64::from(from) * scale - f64::from(to)).abs() <= 2.0;
            if !scaled(start.outer.width, self.outer.width)
                || !scaled(start.outer.height, self.outer.height)
            {
                return false;
            }
            scale
        };
        if !releasing {
            return true;
        }
        // A location event can lag the pointer while moving. At release the
        // original grab point must still coincide with the window.
        let tolerance = 12.0 * f64::from(self.dpi) / 96.0;
        let aligned = |p: i32, origin: i32, initial_p: i32, initial_origin: i32| {
            let at_start = f64::from(initial_p) - f64::from(initial_origin);
            ((f64::from(p) - f64::from(origin)) - at_start * scale).abs() <= tolerance
        };
        aligned(self.point.x, self.outer.x, start.point.x, start.outer.x)
            && aligned(self.point.y, self.outer.y, start.point.y, start.outer.y)
    }
}

pub fn moving_or_sizing(id: WindowId) -> bool {
    let thread = unsafe { GetWindowThreadProcessId(hwnd(id), None) };
    thread != 0 && in_move_loop(thread, id)
}

fn in_move_loop(thread: u32, id: WindowId) -> bool {
    let mut info =
        GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok()
        && info.flags.contains(GUI_INMOVESIZE)
        && info.hwndMoveSize == hwnd(id)
}

#[derive(PartialEq)]
enum Pointer {
    Held,
    Released,
    Cancelled,
}

fn pointer() -> Pointer {
    // GetAsyncKeyState reports physical buttons. Only the high bit describes
    // the current state, independent of other applications reading it.
    let (primary, secondary) = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        (VK_LBUTTON, VK_RBUTTON)
    } else {
        (VK_RBUTTON, VK_LBUTTON)
    };
    let down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 };
    if down(secondary) || down(VK_ESCAPE) {
        Pointer::Cancelled
    } else if down(primary) {
        Pointer::Held
    } else {
        Pointer::Released
    }
}

fn in_drop_area(point: Point, monitors: &[Monitor]) -> bool {
    // Snap belongs to the pointer's monitor. The moving window can still be
    // on the source display or report a fixed DPI for its entire lifetime.
    let Some(monitor) = monitors.iter().find(|m| m.bounds.contains(point)) else {
        return false;
    };
    let bounds = monitor.work_area;
    let edge = (16.0 * monitor.scale).ceil().max(1.0) as i32;
    point.x >= bounds.x + edge
        && point.x < bounds.right() - edge
        && point.y >= bounds.y + 3 * edge
        && point.y < bounds.bottom() - edge
}

pub struct TileDrag {
    id: WindowId,
    thread: u32,
    initial: Sample,
    cancelled: bool,
}

impl TileDrag {
    /// Call only for a managed tile receiving EVENT_SYSTEM_MOVESIZESTART.
    pub fn start(id: WindowId) -> Option<Self> {
        let thread = unsafe { GetWindowThreadProcessId(hwnd(id), None) };
        if thread == 0
            || !input_desktop_available().ok()?
            || foreground() != Some(id)
            || pointer() != Pointer::Held
            || !in_move_loop(thread, id)
        {
            return None;
        }
        let initial = Sample::read(id)?;
        // Keep invisible resize handles out of the initial hit test.
        if !window_rect(id).ok()?.contains(initial.point) {
            return None;
        }
        Some(Self { id, thread, initial, cancelled: false })
    }

    fn same_window(&self) -> bool {
        foreground() == Some(self.id)
            && unsafe { GetWindowThreadProcessId(hwnd(self.id), None) } == self.thread
    }

    /// Allows maintenance to recover if Windows drops a move-end event.
    pub fn active(&self) -> bool {
        !self.cancelled
            && self.same_window()
            && pointer() == Pointer::Held
            && in_move_loop(self.thread, self.id)
    }

    pub fn update(&mut self) -> Option<Point> {
        let state = pointer();
        // A queued location can arrive after the button goes up. Only an actual
        // cancellation or lost identity should invalidate the following end event.
        self.cancelled |= state == Pointer::Cancelled || !self.same_window();
        if self.cancelled || state != Pointer::Held || !in_move_loop(self.thread, self.id) {
            return None;
        }
        self.sample(false)
    }

    pub fn finish(self) -> Option<Point> {
        if self.cancelled
            || !self.same_window()
            || pointer() != Pointer::Released
            || !input_desktop_available().ok()?
        {
            return None;
        }
        self.sample(true)
    }

    fn sample(&self, releasing: bool) -> Option<Point> {
        let sample = Sample::read(self.id)?;
        sample.moved_from(self.initial, releasing).then_some(sample.point)
    }

    /// Revalidate the one candidate under the pointer for both preview and
    /// release. Its last committed plan can predate a hide or a native move.
    pub fn target_frame(id: WindowId, point: Point, monitors: &[Monitor]) -> Option<Rect> {
        in_drop_area(point, monitors).then_some(())?;
        let target = inspect_window(id, monitors).ok()?;
        (target.visible && target.rect.contains(point)).then_some(target.rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_snap_edges_and_top_snap_layouts_to_windows_at_scaled_coordinates() {
        let bounds = Rect::new(-1920, 40, 1920, 1080);
        let monitor = |x, scale| Monitor {
            id: MonitorId(if x < 0 { 1 } else { 2 }),
            name: "fixture".into(),
            bounds: Rect::new(x, 0, 1920, 1120),
            work_area: Rect::new(x, 40, 1920, 1080),
            scale,
        };
        let monitors = [monitor(-1920, 1.5), monitor(0, 1.0)];
        for point in [
            Point::new(-1900, 540),
            Point::new(-1, 540),
            Point::new(-1100, 105),
            Point::new(-1100, 1100),
        ] {
            assert!(!in_drop_area(point, &monitors));
        }
        assert!(in_drop_area(Point::new(-1896, 112), &monitors));
        assert!(in_drop_area(bounds.center(), &monitors));
        assert!(!in_drop_area(Point::new(-20, 540), &monitors));
        assert!(in_drop_area(Point::new(20, 540), &monitors));
        assert!(!in_drop_area(Point::new(1950, 540), &monitors));
    }

    #[test]
    fn native_dpi_crossing_uses_the_outer_size_and_retains_the_grab_in_both_directions() {
        // Observed on an extended 96/144 DPI desktop. The visible widths
        // were 468 and 705, although the outer width scaled exactly by 1.5.
        let low = Sample { outer: Rect::new(25, 32, 482, 663), point: Point::new(88, 47), dpi: 96 };
        let high = Sample {
            outer: Rect::new(2354, 481, 723, 995),
            point: Point::new(2449, 504),
            dpi: 144,
        };
        for releasing in [false, true] {
            assert!(high.moved_from(low, releasing));
            assert!(low.moved_from(high, releasing));
            let resized = Sample { outer: Rect::new(2354, 481, 726, 995), ..high };
            assert!(!resized.moved_from(low, releasing));
        }
        assert!(!Sample { point: Point::new(2490, 504), ..high }.moved_from(low, true));
    }

    #[test]
    fn release_requires_translation_without_resize_snap_or_lost_grab() {
        let start =
            Sample { outer: Rect::new(0, 20, 800, 600), point: Point::new(100, 32), dpi: 96 };
        let moved =
            Sample { outer: Rect::new(-900, 25, 800, 600), point: Point::new(-800, 37), ..start };
        assert!(moved.moved_from(start, true));
        assert!(!Sample { point: moved.point, ..start }.moved_from(start, true));
        assert!(!Sample { point: start.point, ..moved }.moved_from(start, true));
        assert!(!Sample { outer: Rect::new(-900, 25, 799, 600), ..moved }.moved_from(start, true));
        let scaled =
            Sample { outer: Rect::new(-900, 25, 1200, 900), point: Point::new(-750, 43), dpi: 144 };
        assert!(scaled.moved_from(start, true));
        assert!(
            !Sample { outer: Rect::new(-900, 25, 1200, 870), ..scaled }.moved_from(start, true)
        );
    }
}

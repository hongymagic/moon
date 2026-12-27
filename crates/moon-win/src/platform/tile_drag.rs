//! Observe the system move loop. Never capture the pointer, inject input, or
//! send synchronous messages into the window being moved.
use super::*;
use moon_core::geometry::Point;

#[derive(Clone, Copy)]
struct Sample {
    frame: Rect,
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
        let frame = window_rect(id).ok()?;
        let point = cursor_position().ok()?;
        (!frame.is_empty()).then_some(Self { frame, point, dpi })
    }

    fn moved_from(self, start: Self, releasing: bool) -> bool {
        if self.frame.x == start.frame.x && self.frame.y == start.frame.y {
            // Escape and right-click cancellation put the original rectangle back.
            return false;
        }
        // Moving between displays can retain physical size or rescale the
        // entire window. Never mistake a partial resize for a tile drag.
        let unchanged =
            self.frame.width == start.frame.width && self.frame.height == start.frame.height;
        let scale = if unchanged {
            1.0
        } else {
            if self.dpi == start.dpi {
                return false;
            }
            let scale = f64::from(self.dpi) / f64::from(start.dpi);
            let scaled =
                |from: i32, to: i32| (f64::from(from) * scale - f64::from(to)).abs() <= 2.0;
            if !scaled(start.frame.width, self.frame.width)
                || !scaled(start.frame.height, self.frame.height)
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
        aligned(self.point.x, self.frame.x, start.point.x, start.frame.x)
            && aligned(self.point.y, self.frame.y, start.point.y, start.frame.y)
    }
}

fn in_move_loop(thread: u32, id: WindowId) -> bool {
    let mut info =
        GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok()
        && info.flags.contains(GUI_INMOVESIZE)
        && info.hwndMoveSize == hwnd(id)
}

fn pointer_matches(held: bool) -> bool {
    // GetAsyncKeyState reports physical buttons. Only the high bit describes
    // the current state, independent of other applications reading it.
    let (primary, secondary) = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        (VK_LBUTTON, VK_RBUTTON)
    } else {
        (VK_RBUTTON, VK_LBUTTON)
    };
    let down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 };
    down(primary) == held && !down(secondary) && !down(VK_ESCAPE)
}

fn outside_snap_edges(point: Point, dpi: u32) -> bool {
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let handle =
        unsafe { MonitorFromPoint(POINT { x: point.x, y: point.y }, MONITOR_DEFAULTTONULL) };
    if handle.is_invalid() || !unsafe { GetMonitorInfoW(handle, &mut monitor).as_bool() } {
        return false;
    }
    in_drop_area(point, rect(monitor.rcWork), dpi)
}

fn in_drop_area(point: Point, bounds: Rect, dpi: u32) -> bool {
    // Leave the perimeter and top Snap Layouts affordance to Windows.
    let edge = dpi.div_ceil(6).max(1) as i32;
    point.x >= bounds.x + edge
        && point.x < bounds.right() - edge
        && point.y >= bounds.y + 3 * edge
        && point.y < bounds.bottom() - edge
}

pub struct TileDrag {
    id: WindowId,
    thread: u32,
    initial: Sample,
}

impl TileDrag {
    /// Call only for a managed tile receiving EVENT_SYSTEM_MOVESIZESTART.
    pub fn start(id: WindowId) -> Option<Self> {
        let thread = unsafe { GetWindowThreadProcessId(hwnd(id), None) };
        if thread == 0
            || !input_desktop_available().ok()?
            || foreground() != Some(id)
            || !pointer_matches(true)
            || !in_move_loop(thread, id)
        {
            return None;
        }
        let initial = Sample::read(id)?;
        if !initial.frame.contains(initial.point) {
            return None;
        }
        Some(Self { id, thread, initial })
    }

    fn same_window(&self) -> bool {
        foreground() == Some(self.id)
            && unsafe { GetWindowThreadProcessId(hwnd(self.id), None) } == self.thread
    }

    /// Allows maintenance to recover if Windows drops a move-end event.
    pub fn active(&self) -> bool {
        self.same_window() && pointer_matches(true) && in_move_loop(self.thread, self.id)
    }

    pub fn update(&mut self) -> Option<Point> {
        self.active().then_some(())?;
        self.sample(false)
    }

    pub fn finish(self) -> Option<Point> {
        if !self.same_window() || !pointer_matches(false) || !input_desktop_available().ok()? {
            return None;
        }
        self.sample(true)
    }

    fn sample(&self, releasing: bool) -> Option<Point> {
        let sample = Sample::read(self.id)?;
        (sample.moved_from(self.initial, releasing) && outside_snap_edges(sample.point, sample.dpi))
            .then_some(sample.point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_snap_edges_and_top_snap_layouts_to_windows_at_scaled_coordinates() {
        let bounds = Rect::new(-1920, 40, 1920, 1080);
        for point in [
            Point::new(-1900, 540),
            Point::new(-1, 540),
            Point::new(-1100, 105),
            Point::new(-1100, 1100),
        ] {
            assert!(!in_drop_area(point, bounds, 144));
        }
        assert!(in_drop_area(Point::new(-1896, 112), bounds, 144));
        assert!(in_drop_area(bounds.center(), bounds, 144));
    }

    #[test]
    fn release_requires_translation_without_resize_snap_or_lost_grab() {
        let start =
            Sample { frame: Rect::new(0, 20, 800, 600), point: Point::new(100, 32), dpi: 96 };
        let moved =
            Sample { frame: Rect::new(-900, 25, 800, 600), point: Point::new(-800, 37), ..start };
        assert!(moved.moved_from(start, true));
        assert!(!Sample { point: moved.point, ..start }.moved_from(start, true));
        assert!(!Sample { point: start.point, ..moved }.moved_from(start, true));
        assert!(!Sample { frame: Rect::new(-900, 25, 799, 600), ..moved }.moved_from(start, true));
        let scaled =
            Sample { frame: Rect::new(-900, 25, 1200, 900), point: Point::new(-750, 43), dpi: 144 };
        assert!(scaled.moved_from(start, true));
        assert!(
            !Sample { frame: Rect::new(-900, 25, 1200, 870), ..scaled }.moved_from(start, true)
        );
    }
}

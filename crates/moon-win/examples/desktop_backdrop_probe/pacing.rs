use moon_core::{
    geometry::Rect,
    ids::{WindowId, WorkspaceId},
};
use moon_win::{
    carousel::{Carousel, PageWindow, Transition, WindowRef, active_display_rates},
    platform, runtime,
};
use serde_json::json;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

type ProbeResult<T> = Result<T, Box<dyn std::error::Error>>;
const WIDTH: i32 = 260;
const HEIGHT: i32 = 28;

fn marker(x: i32, phase: u32) -> u32 {
    let tag = x as u32 & 255;
    tag | (tag ^ 0xa7) << 8 | phase << 16
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn paint(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message != WM_PAINT {
        return unsafe { DefWindowProcW(window, message, wp, lp) };
    }
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(window, &mut paint);
        let phase = GetWindowLongPtrW(window, GWLP_USERDATA) as u32;
        for x in 0..WIDTH + 4 {
            let brush = CreateSolidBrush(COLORREF(marker(x, phase)));
            FillRect(dc, &RECT { left: x, top: 0, right: x + 1, bottom: HEIGHT }, brush);
            let _ = DeleteObject(brush.into());
        }
        let _ = EndPaint(window, &paint);
    }
    LRESULT(0)
}

fn fixture(rect: Rect, phase: u8) -> windows::core::Result<Window> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(paint),
        hInstance: instance.into(),
        lpszClassName: w!("MoonOwnedPacingFixture"),
        ..Default::default()
    };
    unsafe {
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(windows::core::Error::from_thread());
        }
        let window = Window(CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
            class.lpszClassName,
            w!("Moon pacing fixture"),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            None,
            None,
            Some(instance.into()),
            None,
        )?);
        SetWindowLongPtrW(window.0, GWLP_USERDATA, isize::from(phase));
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(window.0);
        Ok(window)
    }
}

#[derive(Default)]
struct Observations {
    samples: usize,
    unrecognized: usize,
    interrupted: bool,
    changes: Vec<(u128, u128)>,
}
#[derive(Default)]
struct ObservationState {
    stop: AtomicBool,
    final_submitted: AtomicBool,
    final_seen: AtomicBool,
}

// Read one composited pixel only while the process-owned carousel popup covers
// that point. The opaque page rectangles overlap by four pixels and cover the
// entire sampling row. Discard ownership races and unrecognized colours.
fn observe(
    handle: usize,
    point: POINT,
    start: Instant,
    state: &ObservationState,
    final_marker: u32,
    ready: mpsc::Sender<()>,
) -> Observations {
    let window = HWND(handle as _);
    let mut output = Observations::default();
    let mut previous = None;
    let _ = ready.send(());
    while !state.stop.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(3) {
        if platform::process_id(WindowId(handle as u64)) != std::process::id()
            || unsafe { WindowFromPoint(point) } != window
        {
            output.interrupted = true;
            break;
        }
        let checking_final = state.final_submitted.load(Ordering::Acquire);
        let begin = start.elapsed().as_micros();
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            output.interrupted = true;
            break;
        }
        let color = unsafe { GetPixel(dc, point.x, point.y) };
        unsafe {
            ReleaseDC(None, dc);
        }
        let end = start.elapsed().as_micros();
        if unsafe { WindowFromPoint(point) } != window
            || platform::process_id(WindowId(handle as u64)) != std::process::id()
        {
            output.interrupted = true;
            break;
        }
        output.samples += 1;
        let value = color.0;
        if matches!(value >> 16, 0x75 | 0xc3) && (value & 255) ^ 0xa7 == (value >> 8) & 255 {
            if checking_final && value == final_marker {
                state.final_seen.store(true, Ordering::Release);
            }
            if previous != Some(value) {
                output.changes.push((begin, end));
                previous = Some(value);
            }
        } else {
            output.unrecognized += 1;
        }
        // Screen readback can wait on composition. It must never block the
        // carousel thread or force the compositor to present.
        thread::sleep(Duration::from_millis(1));
    }
    output
}

pub fn run(output: &Path) -> ProbeResult<()> {
    let monitor = platform::monitors()?.into_iter().next().ok_or("no active monitor")?;
    let rates = active_display_rates();
    let device_rate = rates.iter().find(|rate| rate.device == monitor.name).map(|r| r.hz());
    let mut cursor = POINT::default();
    unsafe {
        GetCursorPos(&mut cursor)?;
    }
    let foreground = unsafe { GetForegroundWindow() };
    let area = monitor.work_area;
    if area.width < WIDTH + 64 || area.height < HEIGHT + 64 {
        return Err("monitor too small for owned fixture".into());
    }
    let mut xs = [area.x + 32, area.right() - WIDTH - 32];
    let mut ys = [area.y + 32, area.bottom() - HEIGHT - 32];
    if cursor.x < area.x + area.width / 2 {
        xs.reverse();
    }
    if cursor.y < area.y + area.height / 2 {
        ys.reverse();
    }
    // A shell flyout can hold the topmost position. Pick an unobstructed
    // corner away from the pointer before showing any fixture windows.
    let (left, top) = [(xs[0], ys[0]), (xs[0], ys[1]), (xs[1], ys[0])]
        .into_iter()
        .find(|&(x, y)| {
            let point = POINT { x: x + WIDTH / 2, y: y + HEIGHT / 2 };
            unsafe {
                let root = GetAncestor(WindowFromPoint(point), GA_ROOT);
                GetWindowLongPtrW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
            }
        })
        .ok_or("available fixture corners are covered by topmost windows")?;
    let viewport = Rect::new(left, top, WIDTH, HEIGHT);
    let rect = Rect::new(left - 2, top, WIDTH + 4, HEIGHT);
    let point = POINT { x: left + WIDTH / 2, y: top + HEIGHT / 2 };
    let sources = [fixture(rect, 0x75)?, fixture(rect, 0xc3)?];
    unsafe {
        DwmFlush()?;
    }
    let page = |i: usize| {
        vec![PageWindow {
            window: WindowRef {
                id: WindowId(sources[i].0.0 as u64),
                process_id: std::process::id(),
            },
            rect,
        }]
    };
    let mut carousel = Carousel::new()?;
    let timer = runtime::FrameTimer::new();
    let mut trials = Vec::new();
    let mut intervals = Vec::new();
    let mut all_complete = true;
    for n in 0..5 {
        let from = n % 2;
        let to = 1 - from;
        let spec = Transition {
            from_workspace: WorkspaceId(from as u32),
            to_workspace: WorkspaceId(to as u32),
            from: page(from),
            to: page(to),
            viewport,
            direction: if from == 0 { 1 } else { -1 },
        };
        if !carousel.prepare(&[spec])? {
            return Err("production carousel declined the owned fixture".into());
        }
        let overlay = unsafe { WindowFromPoint(point) };
        let mut class = [0u16; 64];
        let nclass = unsafe { GetClassNameW(overlay, &mut class) };
        if platform::process_id(WindowId(overlay.0 as u64)) != std::process::id()
            || String::from_utf16_lossy(&class[..nclass.max(0) as usize]) != "moon.carousel"
        {
            return Err("owned overlay did not cover the sampling point".into());
        }
        let state = ObservationState::default();
        let expected = marker(WIDTH / 2 + 2, [0x75, 0xc3][to]);
        let start = Instant::now();
        let (data, active_to_end) = thread::scope(|scope| -> ProbeResult<_> {
            let (tx, rx) = mpsc::channel();
            let handle = overlay.0 as usize;
            let signals = &state;
            let reader = scope.spawn(move || observe(handle, point, start, signals, expected, tx));
            rx.recv()?;
            let motion = (|| -> windows::core::Result<bool> {
                carousel.animate()?;
                while carousel.is_active() && carousel.next_frame_deadline().is_some() {
                    timer.pump(1000, carousel.next_frame_deadline());
                    carousel.tick_handoff(true)?;
                }
                state.final_submitted.store(true, Ordering::Release);
                let until = Instant::now() + Duration::from_millis(250);
                while carousel.is_active()
                    && !state.final_seen.load(Ordering::Acquire)
                    && Instant::now() < until
                {
                    timer.pump(8, None);
                    carousel.tick_handoff(true)?;
                }
                Ok(carousel.is_active())
            })();
            state.stop.store(true, Ordering::Release);
            let data = reader.join().map_err(|_| "observer failed")?;
            Ok((data, motion?))
        })?;
        carousel.cancel();
        let observed = data.changes.windows(2).map(|p| p[1].1 - p[0].1).collect::<Vec<_>>();
        let destination_observed = state.final_seen.load(Ordering::Acquire);
        let complete = active_to_end
            && destination_observed
            && !data.interrupted
            && data.changes.len() >= 3
            && data.unrecognized == 0;
        all_complete &= complete;
        if complete {
            intervals.extend_from_slice(&observed);
        }
        // Store timestamps and read durations only. Colour values are used to
        // discriminate the synthetic pattern and never leave this process.
        trials.push(json!({
            "samples": data.samples, "unrecognized": data.unrecognized,
            "interrupted": data.interrupted, "distinct_positions": data.changes.len(),
            "read_windows_us": data.changes, "change_intervals_us": observed,
            "motion_completed": active_to_end, "reached_destination": destination_observed, "complete": complete,
        }));
    }
    drop(sources);
    let foreground_unchanged = foreground == unsafe { GetForegroundWindow() };
    intervals.sort_unstable();
    let percentile =
        |p: usize| intervals.get((intervals.len() * p).div_ceil(100).saturating_sub(1)).copied();
    let report = json!({
        "monitor": monitor.name, "effective_refresh_hz": device_rate,
        "active_display_rates": rates, "viewport": viewport,
        "scope": "One marker pixel in the owned DWM popup. Intervals between completed reads include readback and scheduling.",
        "trials": trials, "observed_intervals": intervals.len(),
        "median_us": percentile(50), "p95_us": percentile(95), "max_us": intervals.last(),
        "foreground_unchanged": foreground_unchanged, "passed": all_complete && foreground_unchanged,
    });
    std::fs::write(output.join("frame-pacing.json"), serde_json::to_vec_pretty(&report)?)?;
    println!("{}", serde_json::to_string(&report)?);
    if !all_complete || !foreground_unchanged {
        return Err("owned frame observation was incomplete; see frame-pacing.json".into());
    }
    Ok(())
}

//! Short-lived, clipped DWM presentation for workspace canvases.
//! No foreign styles, regions, parenting, capture or input injection are used.
use crate::platform;
mod refresh;
use moon_core::{
    geometry::{Point, Rect},
    ids::{WindowId, WorkspaceId},
    motion::WorkspaceMotion,
};
pub use refresh::{DisplayRate, active_display_rates};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::*,
            Gdi::{
                DEVMODEW, DM_DISPLAYFREQUENCY, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
                GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFOEXW, MonitorFromWindow,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, Result, w},
};

const WAKE: u32 = WM_APP + 59;
const DURATION: Duration = Duration::from_millis(200);

/// Each overlay follows its own monitor's nominal mode. Deadlines stay on the
/// original timeline even if the pump wakes early or a previous frame was late.
struct FrameCadence {
    period: Duration,
    presented: Duration,
    next: Option<Duration>,
}
impl FrameCadence {
    fn new(hz: impl Into<f64>) -> Self {
        // Windows uses 0/1 for an unspecified mode. Reject implausible driver
        // values as well, so a bad report cannot spin the message loop.
        let hz = hz.into();
        let hz = if (2.0..=1000.0).contains(&hz) { hz } else { 60.0 };
        let period = Duration::from_secs_f64(1.0 / hz);
        Self { period, presented: Duration::ZERO, next: Some(period.min(DURATION)) }
    }
    fn for_window(window: HWND, rates: &[DisplayRate]) -> Self {
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if monitor.is_invalid()
            || !unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool()
        {
            return Self::new(60);
        }
        let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
        let device = String::from_utf16_lossy(&info.szDevice[..end]);
        if let Some(rate) = rates.iter().find(|rate| rate.device == device) {
            return Self::new(rate.hz());
        }
        let hz = if unsafe {
            EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
        }
        .as_bool()
            && mode.dmFields.contains(DM_DISPLAYFREQUENCY)
        {
            mode.dmDisplayFrequency
        } else {
            0
        };
        Self::new(hz)
    }
    fn record(&mut self, elapsed: Duration) {
        self.presented = elapsed.min(DURATION);
        self.next = if elapsed >= DURATION {
            None
        } else {
            let next_period = (elapsed.as_nanos() / self.period.as_nanos() + 1) as u32;
            Some((self.period * next_period).min(DURATION))
        };
    }
    fn progress(&self) -> f64 {
        self.presented.as_secs_f64() / DURATION.as_secs_f64()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRef {
    pub id: WindowId,
    pub process_id: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageWindow {
    pub window: WindowRef,
    pub rect: Rect,
}
#[derive(Clone, Debug)]
pub struct Transition {
    pub from_workspace: WorkspaceId,
    pub to_workspace: WorkspaceId,
    /// Back-to-front order within each workspace; an empty workspace is valid.
    pub from: Vec<PageWindow>,
    pub to: Vec<PageWindow>,
    pub viewport: Rect,
    /// Positive means the new page enters from the right.
    pub direction: i32,
}

#[derive(Default)]
struct Input {
    wake: Cell<HWND>,
    showing: Cell<bool>,
    cancelled: Cell<bool>,
    swallowed: Cell<u8>,
    origin: Cell<POINT>,
    viewports: RefCell<Vec<Rect>>,
    windows: RefCell<Vec<HWND>>,
    participants: RefCell<Vec<WindowRef>>,
}
thread_local! { static INPUT: RefCell<Weak<Input>> = const { RefCell::new(Weak::new()) }; }
impl Input {
    fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.wake.get()), WAKE, WPARAM(0), LPARAM(0));
        }
    }
    fn cancel(&self) {
        if !self.cancelled.replace(true) {
            self.wake();
        }
    }
    fn contains(&self, point: POINT) -> bool {
        self.viewports.borrow().iter().any(|rect| rect.contains(Point::new(point.x, point.y)))
    }
    // WinEvent delivery can lag a real foreground change. Retire the hit-test
    // surfaces *before* Windows delivers this input to a newly opened dialog.
    // The low-level hook only reads HWND/PID; it never opens another process.
    fn yield_to_external_foreground(&self) -> bool {
        if !self.showing.get() {
            return false;
        }
        self.yield_to_foreground(crate::platform::foreground())
    }
    fn yield_to_foreground(&self, foreground: Option<WindowId>) -> bool {
        let permitted = foreground.is_some_and(|id| {
            crate::platform::is_desktop_window(id)
                || self
                    .participants
                    .borrow()
                    .iter()
                    .any(|w| w.id == id && crate::platform::process_id(id) == w.process_id)
                    && unsafe {
                        // A participant HWND can be reused by its process before
                        // a WinEvent arrives. Yield to owned or panel-style UI.
                        let h = platform::hwnd(id);
                        GetWindow(h, GW_OWNER).is_err()
                            && (GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
                                || GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0)
                    }
        });
        if permitted {
            return false;
        }
        self.showing.set(false);
        for &window in self.windows.borrow().iter() {
            unsafe {
                let _ = ShowWindow(window, SW_HIDE);
            }
        }
        self.cancel();
        true
    }
}

fn button(message: u32, data: u32) -> Option<(u8, bool)> {
    match message {
        WM_LBUTTONDOWN => Some((1, true)),
        WM_LBUTTONUP => Some((1, false)),
        WM_RBUTTONDOWN => Some((2, true)),
        WM_RBUTTONUP => Some((2, false)),
        WM_MBUTTONDOWN => Some((4, true)),
        WM_MBUTTONUP => Some((4, false)),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            Some((if data >> 16 == 1 { 8 } else { 16 }, message == WM_XBUTTONDOWN))
        }
        _ => None,
    }
}
unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let consumed = code >= 0
        && INPUT.with(|slot| {
            let Some(input) = slot.borrow().upgrade() else {
                return false;
            };
            let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let message = wparam.0 as u32;
            if let Some((bit, down)) = button(message, event.mouseData) {
                if !down && input.swallowed.get() & bit != 0 {
                    input.swallowed.set(input.swallowed.get() & !bit);
                    input.wake();
                    return true;
                }
                if down && input.showing.get() && input.contains(event.pt) {
                    if input.yield_to_external_foreground() {
                        return false;
                    }
                    input.swallowed.set(input.swallowed.get() | bit);
                    input.cancel();
                    return true;
                }
            }
            if input.showing.get() {
                if message == WM_MOUSEMOVE && event.pt != input.origin.get() {
                    input.cancel();
                }
                if matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) && input.contains(event.pt) {
                    if input.yield_to_external_foreground() {
                        return false;
                    }
                    input.cancel();
                    return true;
                }
            }
            false
        });
    if consumed { LRESULT(1) } else { unsafe { CallNextHookEx(None, code, wparam, lparam) } }
}

struct WindowData {
    input: Rc<Input>,
}
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *mut WindowData;
    if message == WM_NCDESTROY {
        if !pointer.is_null() {
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(pointer));
            }
        }
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    if !pointer.is_null() {
        let data = unsafe { &*pointer };
        match message {
            WM_NCHITTEST if data.input.yield_to_external_foreground() => {
                return LRESULT(HTTRANSPARENT as isize);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let mut point = POINT::default();
                if unsafe { GetCursorPos(&mut point) }.is_ok() && point != data.input.origin.get() {
                    data.input.cancel();
                }
                return LRESULT(0);
            }
            // The overlay owns these messages; it never replays them to an app.
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL | WM_POINTERDOWN | WM_POINTERUPDATE => {
                data.input.cancel();
                return LRESULT(0);
            }
            WM_POINTERUP => return LRESULT(0),
            WAKE => return LRESULT(0),
            _ => {}
        }
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

struct OwnedWindow(HWND);
impl Drop for OwnedWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
fn create_window(input: &Rc<Input>, rect: Option<Rect>) -> Result<OwnedWindow> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let bounds = rect.unwrap_or(Rect::new(0, 0, 0, 0));
    let handle = unsafe {
        CreateWindowExW(
            if rect.is_some() {
                // The desktop and each app are already compositor visuals. A GDI
                // backing bitmap can flash through as those visuals attach or retire.
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP
            } else {
                WINDOW_EX_STYLE(0)
            },
            w!("moon.carousel"),
            w!("Moon workspace transition"),
            WS_POPUP,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            if rect.is_none() { Some(HWND_MESSAGE) } else { None },
            None,
            Some(instance.into()),
            None,
        )?
    };
    let window = OwnedWindow(handle);
    if rect.is_some() {
        // Moon animates the pages. A second Windows show/hide animation on their
        // destination exposes the native page underneath during the handoff.
        let disable = BOOL::from(true);
        unsafe {
            DwmSetWindowAttribute(
                handle,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&disable as *const BOOL).cast(),
                size_of::<BOOL>() as u32,
            )?;
        }
    }
    let data = Box::into_raw(Box::new(WindowData { input: input.clone() }));
    unsafe {
        SetWindowLongPtrW(handle, GWLP_USERDATA, data as isize);
    }
    Ok(window)
}

fn valid(window: WindowRef) -> bool {
    source_valid(window, true)
}
fn source_valid(window: WindowRef, verify_desktop: bool) -> bool {
    if platform::process_id(window.id) != window.process_id
        || !platform::is_window(window.id)
        || verify_desktop
            && !platform::window_on_current_virtual_desktop(window.id).unwrap_or(false)
    {
        return false;
    }
    let mut affinity = 0;
    // Query is documented to succeed only for layered windows. DWM remains the
    // authority for other windows; protected/black content has no capture fallback.
    !(unsafe { GetWindowDisplayAffinity(platform::hwnd(window.id), &mut affinity) }.is_ok()
        && affinity != 0)
}
fn motion_allowed() -> bool {
    unsafe {
        let mut animate = BOOL(0);
        let mut contrast =
            HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut animate as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
            && animate.as_bool()
            && (contrast.dwFlags & HCF_HIGHCONTRASTON).0 == 0
    }
}
fn mouse_button_held() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

struct Thumbnail {
    handle: isize,
    source: WindowRef,
}
impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.handle);
        }
    }
}
impl Thumbnail {
    fn new(destination: HWND, source: WindowRef) -> Result<Self> {
        if !valid(source) {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        Self::register(destination, source)
    }
    fn register(destination: HWND, source: WindowRef) -> Result<Self> {
        if platform::native_prompt(source.id).is_some() {
            return Err(windows::core::Error::from_hresult(E_ACCESSDENIED));
        }
        Ok(Self {
            handle: unsafe { DwmRegisterThumbnail(destination, platform::hwnd(source.id))? },
            source,
        })
    }
    fn draw(&self, destination: Rect, viewport: Rect) -> Result<()> {
        let dimensions = unsafe { DwmQueryThumbnailSourceSize(self.handle)? };
        if dimensions.cx <= 0 || dimensions.cy <= 0 {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        let mut outer = RECT::default();
        unsafe {
            GetWindowRect(platform::hwnd(self.source.id), &mut outer)?;
        }
        let frame = platform::window_rect(self.source.id)?;
        let width = outer.right - outer.left;
        let height = outer.bottom - outer.top;
        if width <= 0 || height <= 0 {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        let source = Rect::from_edges(
            ((i64::from(frame.x - outer.left) * i64::from(dimensions.cx)) / i64::from(width))
                as i32,
            ((i64::from(frame.y - outer.top) * i64::from(dimensions.cy)) / i64::from(height))
                as i32,
            ((i64::from(frame.right() - outer.left) * i64::from(dimensions.cx)) / i64::from(width))
                as i32,
            ((i64::from(frame.bottom() - outer.top) * i64::from(dimensions.cy)) / i64::from(height))
                as i32,
        );
        let mut properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE,
            fVisible: false.into(),
            ..Default::default()
        };
        if let Some((destination, source)) = clip(destination, source, viewport) {
            properties.dwFlags |= DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY;
            properties.rcDestination = RECT {
                left: destination.x - viewport.x,
                top: destination.y - viewport.y,
                right: destination.right() - viewport.x,
                bottom: destination.bottom() - viewport.y,
            };
            properties.rcSource = RECT {
                left: source.x,
                top: source.y,
                right: source.right(),
                bottom: source.bottom(),
            };
            properties.opacity = 255;
            properties.fVisible = true.into();
            properties.fSourceClientAreaOnly = false.into();
        }
        unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) }
    }
}

/// A stationary live desktop beneath the moving application thumbnails. The
/// shell desktop is a documented DWM source; no screen bitmap or shell mutation
/// is needed. Register it first so later application thumbnails cover it.
struct DesktopBackground {
    thumbnail: Thumbnail,
    bounds: Rect,
    crop: Cell<Option<RECT>>,
    #[cfg(test)]
    fixture: Option<OwnedWindow>,
}
impl DesktopBackground {
    fn new(destination: HWND, viewport: Rect) -> Result<Self> {
        let window = unsafe { GetShellWindow() };
        if window.is_invalid() || !unsafe { IsWindowVisible(window) }.as_bool() {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        let source = WindowRef {
            id: WindowId(window.0 as u64),
            process_id: platform::process_id(WindowId(window.0 as u64)),
        };
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(window, &mut bounds)? };
        let background = Self {
            thumbnail: Thumbnail::register(destination, source)?,
            bounds: Rect::from_edges(bounds.left, bounds.top, bounds.right, bounds.bottom),
            crop: Cell::new(None),
            #[cfg(test)]
            fixture: None,
        };
        background.draw(viewport)?;
        Ok(background)
    }
    fn valid(&self) -> bool {
        let source = self.thumbnail.source;
        #[cfg(test)]
        if self.fixture.is_some() {
            return platform::is_window(source.id)
                && platform::process_id(source.id) == source.process_id;
        }
        (unsafe { GetShellWindow() }) == platform::hwnd(source.id)
            && platform::process_id(source.id) == source.process_id
            && unsafe { IsWindowVisible(platform::hwnd(source.id)) }.as_bool()
    }
    fn draw(&self, viewport: Rect) -> Result<()> {
        if !self.valid() {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        // The lifecycle unit owns an unshown source and a real DWM relationship.
        // Pixel presentation is exercised separately by the interactive probe.
        #[cfg(test)]
        if self.fixture.is_some() {
            return Ok(());
        }
        let mut current = RECT::default();
        unsafe { GetWindowRect(platform::hwnd(self.thumbnail.source.id), &mut current)? };
        if self.bounds != Rect::from_edges(current.left, current.top, current.right, current.bottom)
        {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        let dimensions = unsafe { DwmQueryThumbnailSourceSize(self.thumbnail.handle)? };
        let source = desktop_crop(self.bounds, dimensions, viewport)
            .ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?;
        self.submit_crop(viewport, source).map(|_| ())
    }
    fn submit_crop(&self, viewport: Rect, source: RECT) -> Result<bool> {
        // DWM keeps a registered thumbnail live. Its wallpaper can change
        // without resubmitting identical source and destination rectangles.
        if self.crop.get() == Some(source) {
            return Ok(false);
        }
        unsafe {
            DwmUpdateThumbnailProperties(
                self.thumbnail.handle,
                &DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION
                        | DWM_TNP_RECTSOURCE
                        | DWM_TNP_OPACITY
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: RECT {
                        left: 0,
                        top: 0,
                        right: viewport.width,
                        bottom: viewport.height,
                    },
                    rcSource: source,
                    opacity: 255,
                    fVisible: true.into(),
                    fSourceClientAreaOnly: false.into(),
                },
            )?;
        }
        self.crop.set(Some(source));
        Ok(true)
    }
}

fn desktop_crop(bounds: Rect, dimensions: SIZE, viewport: Rect) -> Option<RECT> {
    if bounds.is_empty() || viewport.is_empty() || dimensions.cx <= 0 || dimensions.cy <= 0 {
        return None;
    }
    let left = i64::from(viewport.x) - i64::from(bounds.x);
    let top = i64::from(viewport.y) - i64::from(bounds.y);
    let right = left + i64::from(viewport.width);
    let bottom = top + i64::from(viewport.height);
    if left < 0 || top < 0 || right > i64::from(bounds.width) || bottom > i64::from(bounds.height) {
        return None;
    }
    let scale = |value, pixels, length| (value * i64::from(pixels) / i64::from(length)) as i32;
    let crop = RECT {
        left: scale(left, dimensions.cx, bounds.width),
        top: scale(top, dimensions.cy, bounds.height),
        right: scale(right, dimensions.cx, bounds.width),
        bottom: scale(bottom, dimensions.cy, bounds.height),
    };
    (crop.right > crop.left && crop.bottom > crop.top).then_some(crop)
}

fn clip(destination: Rect, source: Rect, viewport: Rect) -> Option<(Rect, Rect)> {
    if destination.width <= 0 || destination.height <= 0 || source.width <= 0 || source.height <= 0
    {
        return None;
    }
    let shown = Rect::from_edges(
        destination.x.max(viewport.x),
        destination.y.max(viewport.y),
        destination.right().min(viewport.right()),
        destination.bottom().min(viewport.bottom()),
    );
    if shown.width <= 0 || shown.height <= 0 {
        return None;
    }
    let scale = |offset: i32, source: i32, destination: i32| {
        ((i64::from(offset) * i64::from(source)) / i64::from(destination)) as i32
    };
    let cropped = Rect::from_edges(
        source.x + scale(shown.x - destination.x, source.width, destination.width),
        source.y + scale(shown.y - destination.y, source.height, destination.height),
        source.x + scale(shown.right() - destination.x, source.width, destination.width),
        source.y + scale(shown.bottom() - destination.y, source.height, destination.height),
    );
    Some((shown, cropped))
}

struct PresentedPage {
    workspace: WorkspaceId,
    thumbnails: Vec<Thumbnail>,
    windows: Vec<PageWindow>,
}
impl PresentedPage {
    fn new(destination: HWND, workspace: WorkspaceId, windows: Vec<PageWindow>) -> Result<Self> {
        let thumbnails = windows
            .iter()
            .map(|page| Thumbnail::new(destination, page.window))
            .collect::<Result<_>>()?;
        Ok(Self { workspace, thumbnails, windows })
    }
}

struct Overlay {
    // Thumbnail relationships are released before their destination window.
    pages: Vec<PresentedPage>,
    background: DesktopBackground,
    window: OwnedWindow,
    spec: Transition,
    motion: WorkspaceMotion,
    cadence: FrameCadence,
}
impl Overlay {
    fn new(input: &Rc<Input>, spec: Transition, rates: &[DisplayRate]) -> Result<Self> {
        let window = create_window(input, Some(spec.viewport))?;
        // Do not show a solid-colour substitute if the desktop cannot cover this
        // viewport. prepare() then leaves the native workspace switch immediate.
        let background = DesktopBackground::new(window.0, spec.viewport)?;
        let pages = vec![
            PresentedPage::new(window.0, spec.from_workspace, spec.from.clone())?,
            PresentedPage::new(window.0, spec.to_workspace, spec.to.clone())?,
        ];
        let motion = WorkspaceMotion::new(spec.from_workspace, spec.to_workspace, spec.direction);
        let cadence = FrameCadence::for_window(window.0, rates);
        Ok(Self { pages, background, window, spec, motion, cadence })
    }
    fn can_retarget(&self, spec: &Transition) -> bool {
        self.spec.viewport == spec.viewport
            && self.motion.target == spec.from_workspace
            && self
                .pages
                .iter()
                .find(|page| page.workspace == spec.from_workspace)
                .is_some_and(|page| page.windows == spec.from)
            && self
                .pages
                .iter()
                .find(|page| page.workspace == spec.to_workspace)
                .is_none_or(|page| page.windows == spec.to)
            && self.sources_valid(true)
    }
    fn retarget(&mut self, spec: Transition, progress: f64) -> Result<()> {
        let motion = self.motion.retarget(spec.to_workspace, spec.direction, progress);
        let count: usize = motion
            .pages
            .iter()
            .map(|page| {
                self.pages
                    .iter()
                    .find(|old| old.workspace == page.workspace)
                    .map_or(spec.to.len(), |old| old.windows.len())
            })
            .sum();
        if count > 512 {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        let mut previous = std::mem::take(&mut self.pages);
        previous.retain(|old| motion.pages.iter().any(|page| page.workspace == old.workspace));
        for page in &motion.pages {
            if let Some(index) = previous.iter().position(|old| old.workspace == page.workspace) {
                let retained = previous.remove(index);
                if page.workspace == spec.to_workspace && retained.windows != spec.to {
                    return Err(windows::core::Error::from_hresult(E_INVALIDARG));
                }
                self.pages.push(retained);
            } else {
                self.pages.push(PresentedPage::new(
                    self.window.0,
                    page.workspace,
                    spec.to.clone(),
                )?);
            }
        }
        self.spec = spec;
        self.motion = motion;
        Ok(())
    }
    fn draw(&self, progress: f64) -> Result<()> {
        self.background.draw(self.spec.viewport)?;
        for page in &self.pages {
            let Some(position) =
                self.motion.pages.iter().find(|position| position.workspace == page.workspace)
            else {
                return Err(windows::core::Error::from_hresult(E_UNEXPECTED));
            };
            let shift =
                (f64::from(self.spec.viewport.width) * position.position(progress)).round() as i32;
            for (thumbnail, window) in page.thumbnails.iter().zip(&page.windows) {
                let mut rect = window.rect;
                rect.x = rect.x.saturating_add(shift);
                thumbnail.draw(rect, self.spec.viewport)?;
            }
        }
        Ok(())
    }
    fn sources_valid(&self, verify_desktop: bool) -> bool {
        self.background.valid()
            && self
                .pages
                .iter()
                .flat_map(|page| &page.windows)
                .all(|page| source_valid(page.window, verify_desktop))
    }
    fn withdraw(&self) {
        unsafe {
            // Hide the destination before unregistering any live thumbnails. Hiding
            // this owned popup is synchronous and must leave application focus alone.
            let _ = SetWindowPos(
                self.window.0,
                None,
                0,
                0,
                0,
                0,
                SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        self.withdraw();
    }
}

pub struct Carousel {
    input: Rc<Input>,
    _wake: OwnedWindow,
    hook: Option<HHOOK>,
    overlays: Vec<Overlay>,
    started: Option<Instant>,
    display_rates: Option<Vec<DisplayRate>>,
    next_held_check: Option<Instant>,
}
impl Carousel {
    pub fn new() -> Result<Self> {
        if INPUT.with(|slot| slot.borrow().strong_count() != 0) {
            return Err(windows::core::Error::from_hresult(E_UNEXPECTED));
        }
        let instance = unsafe { GetModuleHandleW(None)? };
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("moon.carousel"),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0
            && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(windows::core::Error::from_thread());
        }
        let input = Rc::new(Input::default());
        let wake = create_window(&input, None)?;
        input.wake.set(wake.0);
        INPUT.with(|slot| *slot.borrow_mut() = Rc::downgrade(&input));
        Ok(Self {
            input,
            _wake: wake,
            hook: None,
            overlays: Vec::new(),
            started: None,
            display_rates: None,
            next_held_check: None,
        })
    }
    pub fn is_active(&self) -> bool {
        !self.overlays.is_empty()
    }
    fn update_input_surfaces(&self) {
        *self.input.viewports.borrow_mut() =
            self.overlays.iter().map(|o| o.spec.viewport).collect();
        *self.input.windows.borrow_mut() = self.overlays.iter().map(|o| o.window.0).collect();
        *self.input.participants.borrow_mut() = self
            .overlays
            .iter()
            .flat_map(|o| o.spec.from.iter().chain(&o.spec.to))
            .map(|p| p.window)
            .collect();
    }
    pub fn cancel_on(&mut self, bounds: Rect) {
        self.overlays.retain(|overlay| !overlay.spec.viewport.intersects(&bounds));
        self.update_input_surfaces();
        if self.overlays.is_empty() {
            self.cancel();
        }
    }
    pub fn invalidate_display_rates(&mut self) {
        self.display_rates = None;
    }
    fn retire_hook(&mut self) {
        if !self.is_active()
            && self.input.swallowed.get() == 0
            && let Some(hook) = self.hook.take()
        {
            unsafe {
                let _ = UnhookWindowsHookEx(hook);
            }
        }
    }
    pub fn cancel(&mut self) {
        self.input.showing.set(false);
        self.input.windows.borrow_mut().clear();
        self.input.participants.borrow_mut().clear();
        self.overlays.clear();
        self.started = None;
        self.next_held_check = None;
        self.input.viewports.borrow_mut().clear();
        self.input.cancelled.set(false);
        self.retire_hook();
    }
    /// A secure-desktop/session boundary ends the old desktop's input sequence.
    /// Unlike ordinary cancellation, no matching release can be relied on here.
    pub fn suspend(&mut self) {
        self.input.swallowed.set(0);
        self.cancel();
    }
    pub fn prepare(&mut self, specs: &[Transition]) -> Result<bool> {
        self.retire_hook();
        if self.input.swallowed.get() != 0
            || specs.is_empty()
            || platform::foreground().is_some_and(|id| platform::native_prompt(id).is_some())
            || !motion_allowed()
            || mouse_button_held()
            || self.input.cancelled.get()
        {
            self.cancel();
            return Ok(false);
        }
        if specs.len() > 32
            || specs.iter().enumerate().any(|(index, spec)| {
                specs[..index].iter().any(|previous| previous.viewport == spec.viewport)
            })
            || specs.iter().any(|spec| {
                spec.from_workspace == spec.to_workspace
                    || spec.viewport.width <= 0
                    || spec.viewport.height <= 0
                    || spec.from.len() + spec.to.len() > 512
                    || spec.from.is_empty() && spec.to.is_empty()
                    || spec.from.iter().chain(&spec.to).any(|page| !valid(page.window))
            })
        {
            self.cancel();
            return Ok(false);
        }
        if self.is_active() {
            let compatible = specs.len() == self.overlays.len()
                && specs
                    .iter()
                    .all(|spec| self.overlays.iter().any(|overlay| overlay.can_retarget(spec)));
            if compatible {
                let result = (|| {
                    for spec in specs {
                        let overlay = self
                            .overlays
                            .iter_mut()
                            .find(|overlay| overlay.spec.viewport == spec.viewport)
                            .expect("compatible overlay was checked");
                        // A mixed-refresh monitor can still be showing its
                        // previous frame. Retarget from its submitted position.
                        overlay.retarget(spec.clone(), overlay.cadence.progress())?;
                        overlay.draw(0.0)?;
                        overlay.cadence.record(Duration::ZERO);
                    }
                    // Retain the already visible popups and mouse ownership. Only
                    // their thumbnail positions and bounded page set change.
                    unsafe {
                        DwmFlush()?;
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    self.cancel();
                    return Err(error);
                }
                self.update_input_surfaces();
                self.started = None;
                return Ok(true);
            }
        }
        let mut origin = POINT::default();
        unsafe {
            GetCursorPos(&mut origin)?;
        }
        self.input.origin.set(origin);
        let rates = self.display_rates.get_or_insert_with(active_display_rates);
        let built: Result<Vec<_>> =
            specs.iter().map(|spec| Overlay::new(&self.input, spec.clone(), rates)).collect();
        let Ok(overlays) = built else {
            self.cancel();
            return Ok(false);
        };
        // A different monitor set or page layout needs new relationships. Keep the
        // old visuals intact until the replacement has been shown and composed.
        let previous = std::mem::replace(&mut self.overlays, overlays);
        let result = (|| {
            for overlay in &self.overlays {
                overlay.draw(0.0)?;
            }
            if self.hook.is_none() {
                let instance = unsafe { GetModuleHandleW(None)? };
                self.hook = Some(unsafe {
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(instance.into()), 0)?
                });
            }
            // A down delivered before these overlays belong to its application.
            // Check again after preparation so its release cannot hit our popup.
            if mouse_button_held() || self.input.cancelled.get() {
                return Ok(false);
            }
            self.update_input_surfaces();
            self.input.showing.set(true);
            for overlay in &self.overlays {
                unsafe {
                    SetWindowPos(
                        overlay.window.0,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    )?;
                }
            }
            // The old page must be composed before native final rectangles change.
            unsafe {
                DwmFlush()?;
            }
            Ok(true)
        })();
        drop(previous);
        match result {
            Ok(true) => Ok(true),
            Ok(false) => {
                self.cancel();
                Ok(false)
            }
            Err(error) => {
                self.cancel();
                Err(error)
            }
        }
    }
    pub fn next_frame_deadline(&self) -> Option<Instant> {
        let started = self.started?;
        self.overlays
            .iter()
            .filter_map(|overlay| overlay.cadence.next)
            .min()
            .map(|next| started + next)
    }
    pub fn animate(&mut self) -> Result<()> {
        if self.is_active() {
            self.started = Some(Instant::now());
            self.next_held_check = None;
            self.tick()?;
        }
        Ok(())
    }
    pub fn tick(&mut self) -> Result<()> {
        self.tick_handoff(false)
    }
    /// Retain the final composed destination while its native windows settle.
    /// Input, accessibility preferences and stale sources can still cancel it.
    pub fn tick_handoff(&mut self, pending: bool) -> Result<()> {
        let allowed = !self.is_active() || motion_allowed();
        self.tick_at(Instant::now(), allowed, pending)
    }
    fn tick_at(&mut self, now: Instant, motion_allowed: bool, pending: bool) -> Result<()> {
        if !self.is_active() {
            self.retire_hook();
            return Ok(());
        }
        let elapsed =
            self.started.map_or(Duration::ZERO, |start| now.saturating_duration_since(start));
        let check_held = self.next_held_check.is_none_or(|deadline| now >= deadline);
        if self.input.cancelled.get()
            || !motion_allowed
            || (elapsed >= DURATION && !pending)
            || self.overlays.iter().any(|overlay| {
                // Early wakes still check HWND, process and capture protection.
                // Query Explorer membership before submitting each frame.
                let due = overlay.cadence.next.map_or(check_held, |next| elapsed >= next);
                !overlay.sources_valid(due)
            })
        {
            self.cancel();
            return Ok(());
        }
        if self.started.is_none() {
            return Ok(());
        }
        if elapsed >= DURATION && check_held {
            // A waiting destination stays static. Spurious pump wakes still
            // verify lifetime and capture affinity without flooding Explorer.
            self.next_held_check = Some(now + Duration::from_millis(16));
        }
        for overlay in &mut self.overlays {
            if !overlay.cadence.next.is_some_and(|next| elapsed >= next) {
                continue;
            }
            let progress = elapsed.min(DURATION).as_secs_f64() / DURATION.as_secs_f64();
            if let Err(error) = overlay.draw(progress) {
                self.cancel();
                return Err(error);
            }
            overlay.cadence.record(elapsed);
        }
        Ok(())
    }
}
impl Drop for Carousel {
    fn drop(&mut self) {
        self.cancel();
        if let Some(hook) = self.hook.take() {
            unsafe {
                let _ = UnhookWindowsHookEx(hook);
            }
        }
        INPUT.with(|slot| *slot.borrow_mut() = Weak::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_foreground_window_releases_the_first_button_before_the_daemon_pump() -> Result<()> {
        let carousel = Carousel::new()?;
        let panel = create_window(&carousel.input, Some(Rect::new(-32000, -32000, 20, 20)))?;
        let id = platform::window_id(panel.0);
        carousel
            .input
            .participants
            .borrow_mut()
            .push(WindowRef { id, process_id: std::process::id() });
        carousel.input.showing.set(true);
        assert!(carousel.input.yield_to_foreground(Some(id))); // reused topmost, fixed-size HWND
        assert!(carousel.input.cancelled.get());
        assert!(!carousel.input.showing.get());
        assert_eq!(carousel.input.swallowed.get(), 0);
        Ok(())
    }

    fn hidden_overlay(input: &Rc<Input>, spec: Transition) -> Result<Overlay> {
        let window = create_window(input, Some(spec.viewport))?;
        let source = create_window(input, Some(spec.viewport))?;
        let id = WindowId(source.0.0 as u64);
        let background = DesktopBackground {
            thumbnail: Thumbnail::register(
                window.0,
                WindowRef { id, process_id: std::process::id() },
            )?,
            bounds: spec.viewport,
            crop: Cell::new(None),
            fixture: Some(source),
        };
        let pages = vec![
            PresentedPage::new(window.0, spec.from_workspace, spec.from.clone())?,
            PresentedPage::new(window.0, spec.to_workspace, spec.to.clone())?,
        ];
        let motion = WorkspaceMotion::new(spec.from_workspace, spec.to_workspace, spec.direction);
        Ok(Overlay { pages, background, window, spec, motion, cadence: FrameCadence::new(60) })
    }

    #[test]
    fn withdraw_hides_the_popup_with_its_desktop_thumbnail_still_attached() -> Result<()> {
        let carousel = Carousel::new()?;
        let overlay = hidden_overlay(
            &carousel.input,
            Transition {
                from_workspace: WorkspaceId(0),
                to_workspace: WorkspaceId(1),
                from: Vec::new(),
                to: Vec::new(),
                viewport: Rect::new(-32000, -32000, 32, 32),
                direction: 1,
            },
        )?;
        let handle = overlay.window.0;
        let style = unsafe { GetWindowLongPtrW(handle, GWL_EXSTYLE) } as u32;
        assert_ne!(style & WS_EX_NOREDIRECTIONBITMAP.0, 0);
        assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
        unsafe {
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            assert!(IsWindowVisible(handle).as_bool());
        }
        overlay.withdraw();
        unsafe {
            assert!(!IsWindowVisible(handle).as_bool());
            DwmQueryThumbnailSourceSize(overlay.background.thumbnail.handle)?;
        }
        Ok(())
    }

    #[test]
    fn hidden_owned_overlays_retire_after_cancel_preference_change_expiry_or_stale_source() {
        for reason in [
            "cancel",
            "monitor-removed",
            "reduced-motion",
            "expiry",
            "stale-source",
            "shell-replaced",
        ] {
            let mut carousel = Carousel::new().unwrap();
            let spec = Transition {
                from_workspace: WorkspaceId(0),
                to_workspace: WorkspaceId(1),
                from: Vec::new(),
                to: Vec::new(),
                viewport: Rect::new(0, 0, 40, 40),
                direction: 1,
            };
            // Hidden owned popups only: no input hooks, display changes or foreign windows.
            let overlay = hidden_overlay(&carousel.input, spec.clone()).unwrap();
            let handle = overlay.window.0;
            let background_handle = overlay.background.fixture.as_ref().unwrap().0;
            carousel.overlays.push(overlay);
            carousel.started = Some(Instant::now());
            match reason {
                "cancel" => {
                    carousel.input.cancelled.set(true);
                    carousel.cancel();
                }
                "reduced-motion" => carousel.tick_at(Instant::now(), false, true).unwrap(),
                "monitor-removed" => assert!(!carousel.prepare(&[]).unwrap()),
                "expiry" => {
                    carousel.started = Some(Instant::now() - DURATION);
                    carousel.tick_at(Instant::now(), true, false).unwrap();
                }
                "shell-replaced" => {
                    carousel.overlays[0].background.thumbnail.source.process_id = u32::MAX;
                    carousel.tick_at(Instant::now(), true, true).unwrap();
                }
                _ => {
                    carousel.overlays[0].pages[0].windows.push(PageWindow {
                        window: WindowRef { id: WindowId(0), process_id: u32::MAX },
                        rect: spec.viewport,
                    });
                    carousel.tick_at(Instant::now(), true, true).unwrap();
                }
            }
            assert!(!carousel.is_active(), "{reason}");
            assert!(!unsafe { IsWindow(Some(handle)) }.as_bool(), "{reason}");
            assert!(!unsafe { IsWindow(Some(background_handle)) }.as_bool(), "{reason}");
            assert!(carousel.started.is_none());
            assert!(!carousel.input.cancelled.get());
            assert!(carousel.input.viewports.borrow().is_empty());
            // Cancellation must not poison the next presentation.
            let next = hidden_overlay(&carousel.input, spec).unwrap();
            let next_handle = next.window.0;
            carousel.overlays.push(next);
            carousel.started = Some(Instant::now());
            carousel.tick_at(Instant::now(), true, false).unwrap();
            assert!(carousel.is_active());
            drop(carousel);
            assert!(!unsafe { IsWindow(Some(next_handle)) }.as_bool());
            assert!(INPUT.with(|slot| slot.borrow().upgrade().is_none()));
        }
    }

    #[test]
    fn frames_follow_each_monitor_without_catch_up_or_extra_early_submissions() {
        let mut carousel = Carousel::new().unwrap();
        let start = Instant::now();
        carousel.started = Some(start);
        for hz in [60, 120, 144] {
            let spec = Transition {
                from_workspace: WorkspaceId(0),
                to_workspace: WorkspaceId(1),
                from: vec![],
                to: vec![],
                viewport: Rect::new(0, 0, 40, 40),
                direction: 1,
            };
            let mut overlay = hidden_overlay(&carousel.input, spec).unwrap();
            overlay.cadence = FrameCadence::new(hz);
            carousel.overlays.push(overlay);
        }
        // A burst of messages before the fastest display's deadline cannot
        // advance any viewport. At 7 ms only the 144 Hz output is due.
        for ms in [1, 2, 3, 4, 5, 6, 7] {
            carousel.tick_at(start + Duration::from_millis(ms), true, true).unwrap();
        }
        let presented = |carousel: &Carousel| {
            carousel.overlays.iter().map(|o| o.cadence.presented.as_millis()).collect::<Vec<_>>()
        };
        assert_eq!(presented(&carousel), [0, 0, 7]);
        assert_eq!(carousel.next_frame_deadline(), Some(start + FrameCadence::new(120).period));
        carousel.tick_at(start + Duration::from_millis(9), true, true).unwrap();
        assert_eq!(presented(&carousel), [0, 9, 7]);
        // A delayed pump tick skips the missed refreshes. Its next frame still
        // falls on the original time grid, rather than 173 ms + one period.
        carousel.tick_at(start + Duration::from_millis(173), true, true).unwrap();
        assert_eq!(presented(&carousel), [173, 173, 173]);
        for overlay in &carousel.overlays {
            let next = overlay.cadence.next.unwrap();
            assert!(next > Duration::from_millis(173));
            assert_eq!(next.as_nanos() % overlay.cadence.period.as_nanos(), 0);
        }
        carousel.tick_at(start + DURATION, true, true).unwrap();
        assert_eq!(presented(&carousel), [200, 200, 200]);
        assert_eq!(carousel.next_frame_deadline(), None);
        carousel.tick_at(start + DURATION * 2, true, false).unwrap();
        assert!(!carousel.is_active());
    }

    #[test]
    fn fallback_uses_60_hz_and_retarget_resets_only_the_new_animation_timeline() {
        for hz in [0, 1, u32::MAX] {
            assert_eq!(FrameCadence::new(hz).period, FrameCadence::new(60).period);
        }
        let mut cadence = FrameCadence::new(144);
        cadence.record(Duration::from_millis(50));
        let original = WorkspaceMotion::new(WorkspaceId(0), WorkspaceId(1), 1);
        let reverse = original.retarget(WorkspaceId(0), -1, cadence.progress());
        for page in &reverse.pages {
            let old = original.pages.iter().find(|old| old.workspace == page.workspace).unwrap();
            assert_eq!(page.position(0.0), old.position(0.25));
        }
        cadence.record(Duration::ZERO);
        assert_eq!(cadence.next, Some(FrameCadence::new(144).period));
        assert_eq!(cadence.progress(), 0.0);
    }

    #[test]
    fn live_background_submits_only_changed_thumbnail_crops() -> Result<()> {
        let carousel = Carousel::new()?;
        let viewport = Rect::new(0, 0, 40, 40);
        let overlay = hidden_overlay(
            &carousel.input,
            Transition {
                from_workspace: WorkspaceId(0),
                to_workspace: WorkspaceId(1),
                from: vec![],
                to: vec![],
                viewport,
                direction: 1,
            },
        )?;
        let full = RECT { left: 0, top: 0, right: 40, bottom: 40 };
        assert!(overlay.background.submit_crop(viewport, full)?);
        assert!(!overlay.background.submit_crop(viewport, full)?);
        assert!(overlay.background.submit_crop(viewport, RECT { right: 39, ..full })?);
        Ok(())
    }

    #[test]
    fn desktop_background_crops_each_monitor_without_moving_its_wallpaper() {
        let desktop = Rect::new(-1920, -200, 5760, 2360);
        let size = SIZE { cx: 5760, cy: 2360 };
        let left = desktop_crop(desktop, size, Rect::new(-1920, -160, 1920, 1000)).unwrap();
        assert_eq!(left, RECT { left: 0, top: 40, right: 1920, bottom: 1040 });
        let primary = desktop_crop(desktop, size, Rect::new(0, 50, 3840, 2110)).unwrap();
        assert_eq!(primary, RECT { left: 1920, top: 250, right: 5760, bottom: 2360 });
        // Thumbnail dimensions, not a DPI assumption, define source pixels.
        let scaled = desktop_crop(
            Rect::new(-100, -100, 800, 600),
            SIZE { cx: 400, cy: 300 },
            Rect::new(0, 0, 400, 400),
        )
        .unwrap();
        assert_eq!(scaled, RECT { left: 50, top: 50, right: 250, bottom: 250 });
    }

    #[test]
    fn desktop_background_refuses_missing_or_partial_coverage() {
        let desktop = Rect::new(0, 0, 1920, 1080);
        let size = SIZE { cx: 1920, cy: 1080 };
        for viewport in [
            Rect::new(-1, 0, 1920, 1080),
            Rect::new(0, -1, 1920, 1080),
            Rect::new(0, 0, 1921, 1080),
            Rect::new(0, 0, 1920, 1081),
            Rect::new(0, 0, 0, 1080),
            Rect::new(i32::MAX, 0, i32::MAX, 1080),
        ] {
            assert!(desktop_crop(desktop, size, viewport).is_none(), "{viewport:?}");
        }
        assert!(desktop_crop(desktop, SIZE { cx: 0, cy: 1080 }, desktop).is_none());
        assert!(desktop_crop(Rect::default(), size, desktop).is_none());
    }

    #[test]
    fn translated_page_is_clipped_without_scaling_visible_content() {
        let viewport = Rect::new(-1920, 40, 1920, 1040);
        let destination = Rect::new(-2200, 60, 1800, 1000);
        let source = Rect::new(8, 8, 1800, 1000);
        let (shown, crop) = clip(destination, source, viewport).unwrap();
        assert_eq!(shown, Rect::new(-1920, 60, 1520, 1000));
        assert_eq!(crop, Rect::new(288, 8, 1520, 1000));
        assert!(clip(Rect::new(0, 0, 1920, 1000), source, viewport).is_none());
    }
}

//! Checked Win32 effects. Coordinates describe the visible DWM frame in pixels.

pub use moon_core::desktop::WindowObservation;
mod tile_drag;
use moon_core::{
    geometry::Rect,
    ids::{MonitorId, WindowId},
    world::{Monitor, WindowInfo},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::c_void,
    marker::PhantomData,
    mem::{size_of, size_of_val},
    rc::Rc,
};
pub use tile_drag::{TileDrag, moving_or_sizing};
use windows::{
    UI::ViewManagement::UISettings,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, RemoteDesktop::*, StationsAndDesktops::*, Threading::*},
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{IVirtualDesktopManager, VirtualDesktopManager},
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Result},
};

pub fn hwnd(id: WindowId) -> HWND {
    HWND(id.0 as usize as *mut c_void)
}
pub fn window_id(handle: HWND) -> WindowId {
    WindowId(handle.0 as usize as u64)
}
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// PID and creation time cannot distinguish two windows of the same process
/// that reuse a handle. A property belongs to one native window lifetime.
pub struct ScratchpadIdentity {
    id: WindowId,
    key: Vec<u16>,
}

impl ScratchpadIdentity {
    pub fn attach(id: WindowId) -> Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let key = wide(&format!(
            "Moon.Scratchpad.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // A nonzero sentinel keeps both the name and process memory private.
        unsafe {
            SetPropW(hwnd(id), PCWSTR(key.as_ptr()), Some(HANDLE(std::ptr::dangling_mut())))?;
        }
        Ok(Self { id, key })
    }

    pub fn current(&self) -> bool {
        unsafe { GetPropW(hwnd(self.id), PCWSTR(self.key.as_ptr())).0 == std::ptr::dangling_mut() }
    }
}

impl Drop for ScratchpadIdentity {
    fn drop(&mut self) {
        if self.current() {
            unsafe {
                let _ = RemovePropW(hwnd(self.id), PCWSTR(self.key.as_ptr()));
            }
        }
    }
}

/// A process-wide cached activation factory can outlive the last apartment
/// and point into an unloaded DLL when a later desktop starts. Acquire a
/// scoped factory and let callers retain only their own settings instance.
pub(crate) fn ui_settings() -> Result<UISettings> {
    let factory =
        windows::core::factory::<UISettings, windows::Win32::System::WinRT::IActivationFactory>()?;
    unsafe { factory.ActivateInstance()?.cast() }
}

fn rect(value: RECT) -> Rect {
    Rect::from_edges(value.left, value.top, value.right, value.bottom)
}

thread_local! {
    static APARTMENT_DEPTH: Cell<usize> = const { Cell::new(0) };
    static DESKTOP_MANAGER: RefCell<Option<IVirtualDesktopManager>> = const { RefCell::new(None) };
}

/// A balanced STA initialization that cannot move to another thread.
pub struct Apartment {
    _thread: PhantomData<Rc<()>>,
}

/// Scope synchronous COM call cancellation to the workspace worker's apartment.
pub struct CancellableCalls(PhantomData<Rc<()>>);
impl CancellableCalls {
    pub fn enable() -> Result<Self> {
        unsafe { CoEnableCallCancellation(None)? };
        Ok(Self(PhantomData))
    }
}
impl Drop for CancellableCalls {
    fn drop(&mut self) {
        unsafe {
            let _ = CoDisableCallCancellation(None);
        }
    }
}
pub fn cancel_pending_call(thread: u32) {
    unsafe {
        let _ = CoCancelCall(thread, 0);
    }
}
impl Apartment {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        APARTMENT_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Ok(Self { _thread: PhantomData })
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        let final_guard = APARTMENT_DEPTH.with(|depth| {
            let remaining = depth.get() - 1;
            depth.set(remaining);
            remaining == 0
        });
        if final_guard {
            // Release the proxy while COM is still initialized on its owner thread.
            invalidate_virtual_desktop_manager();
        }
        unsafe {
            CoUninitialize();
        }
    }
}

pub fn enable_dpi_awareness() -> Result<()> {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct SessionState {
    pub session_id: u32,
    pub locked: bool,
    /// A logged-on user is actively connected (WTSActive), not merely reconnecting.
    pub connected: bool,
}

/// Read the current logon session, including startup before lock notifications arrive.
pub fn session_state() -> Result<SessionState> {
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    unsafe {
        WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )?;
    }
    let result = (|| {
        if buffer.is_null() || bytes < size_of::<WTSINFOEXW>() as u32 {
            return Err(windows::core::Error::new(
                E_UNEXPECTED,
                "Incomplete WTS session information",
            ));
        }
        let info = unsafe { buffer.0.cast::<WTSINFOEXW>().read_unaligned() };
        if info.Level != 1 {
            return Err(windows::core::Error::new(
                E_UNEXPECTED,
                "Unsupported WTS session information level",
            ));
        }
        let state = unsafe { info.Data.WTSInfoExLevel1 };
        // Only Windows 7/Server 2008 R2 reversed these documented flag meanings.
        let locked = match state.SessionFlags as u32 {
            WTS_SESSIONSTATE_LOCK => true,
            WTS_SESSIONSTATE_UNLOCK => false,
            _ => {
                return Err(windows::core::Error::new(
                    E_UNEXPECTED,
                    "Windows session lock state is unknown",
                ));
            }
        };
        Ok(SessionState {
            session_id: state.SessionId,
            locked,
            connected: state.SessionState == WTSActive,
        })
    })();
    if !buffer.is_null() {
        unsafe { WTSFreeMemory(buffer.0.cast()) };
    }
    result
}

pub fn session_locked() -> Result<bool> {
    session_state().map(|state| state.locked)
}

fn desktop_name(desktop: HDESK) -> Result<String> {
    let mut name = [0u16; 256];
    let mut bytes = 0;
    unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            Some(&mut bytes),
        )?;
    }
    if bytes < 2 || bytes as usize > size_of_val(&name) || !bytes.is_multiple_of(2) {
        return Err(windows::core::Error::new(E_UNEXPECTED, "Invalid desktop name information"));
    }
    let units = bytes as usize / 2;
    if name[units - 1] != 0 {
        return Err(windows::core::Error::new(E_UNEXPECTED, "Desktop name is not terminated"));
    }
    Ok(String::from_utf16_lossy(&name[..units - 1]))
}

/// True only when this thread's ordinary desktop is the desktop receiving input.
/// Access denied on the secure desktop is an expected unavailable result. This
/// does not establish RDP connectivity: OpenInputDesktop also works disconnected.
pub fn input_desktop_available() -> Result<bool> {
    let input =
        match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
            Ok(desktop) => desktop,
            Err(error) if error.code() == E_ACCESSDENIED => return Ok(false),
            Err(error) => return Err(error),
        };
    let result: Result<bool> = (|| {
        let input_name = desktop_name(input)?;
        if !input_name.eq_ignore_ascii_case("Default") {
            return Ok(false);
        }
        // GetThreadDesktop returns a borrowed handle; only the opened input
        // desktop belongs to this function and must be closed.
        let own = unsafe { GetThreadDesktop(GetCurrentThreadId())? };
        Ok(desktop_name(own)?.eq_ignore_ascii_case(&input_name))
    })();
    let closed = unsafe { CloseDesktop(input) };
    let available = result?;
    closed?;
    Ok(available)
}

/// Call at startup and on session/desktop transitions; errors mean unavailable.
pub fn session_interactive() -> Result<bool> {
    let state = session_state()?;
    if state.locked || !state.connected {
        return Ok(false);
    }
    input_desktop_available()
}

fn monitor_id(name: &[u16]) -> MonitorId {
    MonitorId(
        name.iter()
            .take_while(|&&c| c != 0)
            .fold(2166136261u32, |h, c| (h ^ u32::from(*c)).wrapping_mul(16777619)),
    )
}

pub fn monitors() -> Result<Vec<Monitor>> {
    unsafe extern "system" fn callback(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) }.as_bool() {
            let mut dpi_x = 96;
            let mut dpi_y = 96;
            let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            let name = String::from_utf16_lossy(
                &info.szDevice
                    [..info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len())],
            );
            unsafe { &mut *(data.0 as *mut Vec<Monitor>) }.push(Monitor {
                id: monitor_id(&info.szDevice),
                name,
                bounds: rect(info.monitorInfo.rcMonitor),
                work_area: rect(info.monitorInfo.rcWork),
                scale: f64::from(dpi_x) / 96.0,
            });
        }
        true.into()
    }
    let mut result: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(None, None, Some(callback), LPARAM(&mut result as *mut _ as isize))
            .ok()?;
    }
    result.sort_by_key(|m| (m.bounds.x, m.bounds.y));
    Ok(result)
}

pub fn process_name(pid: u32) -> Result<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let read_name = |buffer: &mut [u16]| -> Result<String> {
            let mut length = buffer.len() as u32;
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )?;
            let leaf = buffer[..length as usize]
                .rsplit(|&unit| unit == u16::from(b'\\') || unit == u16::from(b'/'))
                .next()
                .unwrap_or_default();
            let mut name = String::from_utf16_lossy(leaf);
            name.truncate(moon_core::config::executable_stem(&name).len());
            Ok(name)
        };
        let result = match read_name(&mut [0; MAX_PATH as usize]) {
            Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                read_name(&mut vec![0; 32768])
            }
            other => other,
        };
        let _ = CloseHandle(handle);
        result
    }
}

pub fn process_id(id: WindowId) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd(id), Some(&mut pid));
    }
    pid
}

/// These top-level windows belong to the application's native modal interaction.
/// Identify them before obtaining text, running rules, or registering thumbnails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativePrompt {
    System,
    PasswordPanel,
    OwnedDialog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogFrame {
    Explicit,
    FixedCaption,
    Other,
}

fn dialog_frame(class: &str, style: u32, extended: u32) -> DialogFrame {
    if style & (WS_CHILD.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) != 0
        || extended & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
    {
        return DialogFrame::Other;
    }
    let frame = style & WS_CAPTION.0;
    // WS_CAPTION includes WS_DLGFRAME. Only the latter on its own signals
    // a dialog border; an ordinary document's caption is not sufficient.
    if matches!(class, "#32770" | "SunAwtDialog")
        || extended & WS_EX_DLGMODALFRAME.0 != 0
        || frame == WS_DLGFRAME.0
    {
        return DialogFrame::Explicit;
    }
    // WinUI's dialog presenter has a border and title bar, with sizing,
    // minimize and maximize disabled. A fixed overlapped *main* window can
    // use those same styles, so require evidence of a separate document.
    if frame == WS_CAPTION.0
        && style & WS_THICKFRAME.0 == 0
        && extended & (WS_EX_TOPMOST.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) == 0
    {
        DialogFrame::FixedCaption
    } else {
        DialogFrame::Other
    }
}

fn has_document_peer(id: WindowId, require_disabled: bool) -> bool {
    struct Search {
        candidate: WindowId,
        pid: u32,
        require_disabled: bool,
        found: bool,
    }
    unsafe extern "system" fn check(handle: HWND, data: LPARAM) -> windows::core::BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let other = window_id(handle);
        if other != search.candidate && process_id(other) == search.pid {
            unsafe {
                let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
                let extended = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
                search.found = style & (WS_VISIBLE.0 | WS_CHILD.0 | WS_CAPTION.0)
                    == WS_VISIBLE.0 | WS_CAPTION.0
                    && style & (WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) != 0
                    && extended & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
                    && (!search.require_disabled || !IsWindowEnabled(handle).as_bool())
                    && window_owner(other).is_none();
            }
        }
        (!search.found).into()
    }
    let mut search = Search { candidate: id, pid: process_id(id), require_disabled, found: false };
    // A document in an inactive Moon workspace may be shell-cloaked while
    // still owning a visible HWND. It remains a peer of its application.
    unsafe {
        let _ = EnumWindows(Some(check), LPARAM(&raw mut search as isize));
    }
    search.found
}

fn fixed_winui_dialog(class: &str, style: u32, extended: u32) -> bool {
    let fixed_frame = WS_CAPTION.0 | WS_SYSMENU.0;
    let document_controls = WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
    let overlay = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0;
    class == "WinUIDesktopWin32WindowClass"
        && style & (fixed_frame | document_controls | WS_CHILD.0 | WS_POPUP.0 | WS_DISABLED.0)
            == fixed_frame
        && extended & overlay == 0
        && extended & (WS_EX_WINDOWEDGE.0 | WS_EX_LAYERED.0) != 0
}

/// An independently presented dialog keeps its application's requested size.
/// Ambiguous fixed windows need a same-process peer; a plain borderless popup
/// also needs a disabled document, as it has no native dialog affordance.
pub fn application_dialog(id: WindowId) -> bool {
    if window_owner(id).is_some() {
        return false;
    }
    unsafe {
        let class = window_class(id);
        let style = GetWindowLongPtrW(hwnd(id), GWL_STYLE) as u32;
        let extended = GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) as u32;
        let popup = style & WS_POPUP.0 != 0;
        match dialog_frame(&class, style, extended) {
            DialogFrame::Explicit => return true,
            DialogFrame::FixedCaption => {
                return (popup || has_document_peer(id, false)) && smaller_than_monitor(id);
            }
            DialogFrame::Other => {}
        }
        // Dia's topmost WinUI quit dialog keeps WS_CAPTION even with its title
        // bar suppressed. Its displayed HWND can drop WS_EX_LAYERED and leave
        // its document enabled. Other layered toolkits need a disabled peer.
        let layered = extended & WS_EX_LAYERED.0 != 0;
        let layered_dialog = layered && (popup || style & WS_CAPTION.0 == WS_CAPTION.0);
        let ordinary_popup = popup && extended & (WS_EX_LAYERED.0 | WS_EX_TOPMOST.0) == 0;
        let winui_popup =
            extended & WS_EX_TOPMOST.0 != 0 && fixed_winui_dialog(&class, style, extended);
        if !(winui_popup || layered_dialog || ordinary_popup)
            || style
                & (WS_CHILD.0
                    | WS_DISABLED.0
                    | WS_THICKFRAME.0
                    | WS_MINIMIZEBOX.0
                    | WS_MAXIMIZEBOX.0)
                != 0
            || extended & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0
            || matches!(class.as_str(), "#32768" | "ComboLBox" | "tooltips_class32" | "SysShadow")
            || !has_document_peer(id, !winui_popup && (layered || style & WS_SYSMENU.0 == 0))
        {
            return false;
        }
        smaller_than_monitor(id)
    }
}

fn smaller_than_monitor(id: WindowId) -> bool {
    unsafe {
        let mut monitor =
            MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd(id), MONITOR_DEFAULTTONEAREST), &mut monitor)
            .as_bool()
        {
            return false;
        }
        // DWM can inset the visible frame of a screen-sized WinUI HWND even
        // with its title bar suppressed. Compare its full native extent.
        let bounds = rect(monitor.rcMonitor);
        let mut outer = RECT::default();
        if GetWindowRect(hwnd(id), &mut outer).is_err() {
            return false;
        }
        let extent = rect(outer);
        !extent.is_empty() && (extent.width < bounds.width - 1 || extent.height < bounds.height - 1)
    }
}

fn classify_prompt(
    process: &str,
    class: &str,
    style: u32,
    extended: u32,
    owned: bool,
    owner_disabled: bool,
) -> Option<NativePrompt> {
    if ["CredentialUIBroker", "consent", "LogonUI"]
        .iter()
        .any(|broker| process.eq_ignore_ascii_case(broker))
    {
        return Some(NativePrompt::System);
    }
    // The 1Password 8 Windows panel (Quick Access, unlock and passkey) is an
    // always-on-top, non-resizable Electron window. Its title also names the
    // main vault, which is resizable. Ignore localized titles and dimensions.
    if process.eq_ignore_ascii_case("1Password")
        && class.starts_with("Chrome_WidgetWin_")
        && extended & WS_EX_TOPMOST.0 != 0
        && style & WS_THICKFRAME.0 == 0
    {
        return Some(NativePrompt::PasswordPanel);
    }
    (owned
        && (owner_disabled
            || matches!(class, "#32770" | "SunAwtDialog")
            || fixed_winui_dialog(class, style, extended)
            || dialog_frame(class, style, extended) != DialogFrame::Other))
        .then_some(NativePrompt::OwnedDialog)
}

fn prompt_for_process(id: WindowId, process: &str, class: &str) -> Option<NativePrompt> {
    unsafe {
        let handle = hwnd(id);
        let owner = GetWindow(handle, GW_OWNER).ok().filter(|h| !h.is_invalid());
        classify_prompt(
            process,
            class,
            GetWindowLongPtrW(handle, GWL_STYLE) as u32,
            GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32,
            owner.is_some(),
            owner.is_some_and(|h| !IsWindowEnabled(h).as_bool()),
        )
    }
}

fn window_class(id: WindowId) -> String {
    let mut class = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd(id), &mut class) };
    String::from_utf16_lossy(&class[..len as usize])
}

fn query_prompt(id: WindowId) -> Result<Option<NativePrompt>> {
    let process = process_name(process_id(id))?;
    let class = window_class(id);
    if class.is_empty() {
        return Err(windows::core::Error::from_thread());
    }
    Ok(prompt_for_process(id, &process, &class))
}

pub fn native_prompt(id: WindowId) -> Option<NativePrompt> {
    query_prompt(id).ok().flatten()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ForegroundKeys {
    #[default]
    Bindings,
    CredentialPrompt,
    Unavailable,
}

pub fn foreground_keys(id: WindowId) -> ForegroundKeys {
    match query_prompt(id) {
        Ok(Some(NativePrompt::System | NativePrompt::PasswordPanel)) => {
            ForegroundKeys::CredentialPrompt
        }
        Ok(_) => ForegroundKeys::Bindings,
        Err(_) => ForegroundKeys::Unavailable,
    }
}

/// Owned-window discovery does not open a process or read a caption unless
/// there is an actual native owner (the common top-level window has none).
pub fn modal_owner(id: WindowId) -> Option<WindowId> {
    let owner = window_owner(id)?;
    (native_prompt(id) == Some(NativePrompt::OwnedDialog)).then_some(owner)
}

pub fn window_owner(id: WindowId) -> Option<WindowId> {
    unsafe { GetWindow(hwnd(id), GW_OWNER).ok() }.filter(|h| !h.is_invalid()).map(window_id)
}

pub fn window_enabled(id: WindowId) -> bool {
    unsafe { IsWindowEnabled(hwnd(id)).as_bool() }
}

/// Move only the origin of a native dialog. Its application owns size, stacking,
/// activation, and visibility. Convert between visible and outer frame origins.
pub fn move_dialog(id: WindowId, x: i32, y: i32) -> Result<()> {
    let handle = hwnd(id);
    let frame = window_rect(id)?;
    let mut outer = RECT::default();
    unsafe {
        GetWindowRect(handle, &mut outer)?;
        SetWindowPos(
            handle,
            None,
            x + outer.left - frame.x,
            y + outer.top - frame.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    }
}

#[cfg(test)]
mod native_prompt_tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn native_prompt_roles_preserve_vault_and_unowned_dialogs() {
        let panel = |process, style, ex| {
            classify_prompt(process, "Chrome_WidgetWin_1", style, ex, false, false)
        };
        assert_eq!(panel("1password", 0, WS_EX_TOPMOST.0), Some(NativePrompt::PasswordPanel));
        assert_eq!(panel("1Password", WS_THICKFRAME.0, WS_EX_TOPMOST.0), None);
        assert_eq!(panel("1Password", 0, 0), None);
        assert_eq!(panel("other", 0, WS_EX_TOPMOST.0), None);
        assert_eq!(panel("CredentialUIBroker", 0, 0), Some(NativePrompt::System));
        assert_eq!(classify_prompt("editor", "#32770", 0, 0, false, false), None);
        assert_eq!(
            classify_prompt("editor", "#32770", 0, 0, true, false),
            Some(NativePrompt::OwnedDialog)
        );
    }

    #[test]
    fn dialog_styles_distinguish_documents_and_borderless_surfaces() {
        let fixed = WS_CAPTION | WS_SYSMENU;
        for class in ["#32770", "SunAwtDialog"] {
            assert_eq!(dialog_frame(class, fixed.0 | WS_THICKFRAME.0, 0), DialogFrame::Explicit);
            assert_eq!(
                classify_prompt(
                    "editor",
                    class,
                    WS_OVERLAPPEDWINDOW.0,
                    WS_EX_TOOLWINDOW.0,
                    true,
                    false
                ),
                Some(NativePrompt::OwnedDialog)
            );
        }
        assert_eq!(dialog_frame("Custom", WS_DLGFRAME.0, 0), DialogFrame::Explicit);
        assert_eq!(dialog_frame("Custom", fixed.0, WS_EX_DLGMODALFRAME.0), DialogFrame::Explicit);
        assert_eq!(
            dialog_frame("Custom", fixed.0 | WS_POPUP.0, WS_EX_APPWINDOW.0),
            DialogFrame::FixedCaption
        );
        assert_eq!(
            dialog_frame("WinUIDesktopWin32WindowClass", fixed.0, 0),
            DialogFrame::FixedCaption
        );
        for (style, extended) in [
            // Dia 1.10's normal WinUI browser window.
            (0x14cf_0000, 0x100),
            (WS_POPUP.0, WS_EX_TOPMOST.0),
            (WS_OVERLAPPEDWINDOW.0, WS_EX_APPWINDOW.0),
            (fixed.0 | WS_THICKFRAME.0, 0),
            (fixed.0 | WS_MINIMIZEBOX.0, 0),
            (fixed.0 | WS_MAXIMIZEBOX.0, 0),
            (fixed.0 | WS_CHILD.0, 0),
            (fixed.0, WS_EX_TOOLWINDOW.0),
            (fixed.0, WS_EX_NOACTIVATE.0),
            (fixed.0, WS_EX_TOPMOST.0),
            (fixed.0, WS_EX_LAYERED.0),
            (fixed.0, WS_EX_TRANSPARENT.0),
        ] {
            assert_eq!(dialog_frame("Custom", style, extended), DialogFrame::Other);
        }
        assert_eq!(
            classify_prompt("editor", "Custom", fixed.0, WS_EX_APPWINDOW.0, true, false),
            Some(NativePrompt::OwnedDialog)
        );
        assert_eq!(
            classify_prompt(
                "editor",
                "Custom",
                WS_OVERLAPPEDWINDOW.0,
                WS_EX_APPWINDOW.0,
                true,
                false
            ),
            None
        );
    }

    #[test]
    fn fixed_window_requires_an_independent_document_on_its_desktop() -> Result<()> {
        std::thread::spawn(|| -> Result<()> {
            let _desktop = super::recovery_tests::TestDesktop::new()?;
            struct Window(HWND);
            impl Drop for Window {
                fn drop(&mut self) {
                    unsafe {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
            let create = |style, owner| unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW,
                    w!("STATIC"),
                    None,
                    style,
                    40,
                    50,
                    180,
                    100,
                    owner,
                    None,
                    None,
                    None,
                )
                .map(Window)
            };
            unsafe extern "system" fn window_proc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            let fixed = create(WS_CAPTION | WS_SYSMENU, None)?;
            let candidate = window_id(fixed.0);
            assert!(!application_dialog(candidate));
            let owned = create(WS_OVERLAPPEDWINDOW | WS_VISIBLE, Some(fixed.0))?;
            assert!(!application_dialog(candidate));
            assert_eq!(modal_owner(window_id(owned.0)), None);
            let doc = create(WS_OVERLAPPEDWINDOW, None)?;
            assert!(!application_dialog(candidate));
            unsafe {
                let _ = ShowWindow(doc.0, SW_SHOWNOACTIVATE);
            }
            assert!(application_dialog(candidate));
            assert!(!application_dialog(window_id(doc.0)));
            let companion = create(WS_CAPTION | WS_SYSMENU, Some(doc.0))?;
            assert!(window_enabled(window_id(doc.0)));
            assert_eq!(modal_owner(window_id(companion.0)), Some(window_id(doc.0)));
            assert!(!application_dialog(window_id(companion.0)));
            let borderless = create(WS_POPUP, None)?;
            let popup = window_id(borderless.0);
            assert!(!application_dialog(popup));
            let menu_frame = create(WS_POPUP | WS_SYSMENU, None)?;
            assert!(application_dialog(window_id(menu_frame.0)));
            unsafe {
                // Measured after WinAppSDK CreateForDialog, IsAlwaysOnTop = true,
                // SetBorderAndTitleBar(true, false), and Dia's layered style.
                let extended = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_WINDOWEDGE;
                let fixed_frame = WS_CLIPSIBLINGS | WS_CAPTION | WS_SYSMENU;
                let instance =
                    windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?.into();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance,
                    lpszClassName: w!("WinUIDesktopWin32WindowClass"),
                    ..Default::default()
                };
                assert_ne!(RegisterClassW(&class), 0);
                let window = |name, style, ex| {
                    CreateWindowExW(
                        ex,
                        name,
                        None,
                        style,
                        40,
                        50,
                        180,
                        100,
                        None,
                        None,
                        Some(instance),
                        None,
                    )
                    .map(Window)
                };
                let cover_monitor = |handle| -> Result<()> {
                    let mut monitor = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    GetMonitorInfoW(
                        MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST),
                        &mut monitor,
                    )
                    .ok()?;
                    let bounds = rect(monitor.rcMonitor);
                    SetWindowPos(
                        handle,
                        None,
                        bounds.x,
                        bounds.y,
                        bounds.width,
                        bounds.height,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    )
                };
                {
                    for style in [WS_CAPTION | WS_SYSMENU, WS_POPUP | WS_CAPTION | WS_SYSMENU] {
                        let generic = window(w!("STATIC"), style, WS_EX_APPWINDOW)?;
                        assert!(application_dialog(window_id(generic.0)));
                        cover_monitor(generic.0)?;
                        assert!(!application_dialog(window_id(generic.0)));
                    }
                    // The live Dia quit confirmation used 14C80000 / 00000108
                    // with its normal 14CF0000 / 00000100 document still enabled.
                    let main = window(
                        class.lpszClassName,
                        WS_CLIPSIBLINGS | WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        WS_EX_WINDOWEDGE,
                    )?;
                    assert_eq!(GetWindowLongPtrW(main.0, GWL_STYLE) as u32, 0x14cf_0000);
                    assert_eq!(GetWindowLongPtrW(main.0, GWL_EXSTYLE) as u32, 0x100);
                    assert!(!application_dialog(window_id(main.0)));
                    for ex in [WS_EX_WINDOWEDGE | WS_EX_TOPMOST, extended] {
                        let winui = window(class.lpszClassName, fixed_frame | WS_VISIBLE, ex)?;
                        assert_eq!(GetWindowLongPtrW(winui.0, GWL_STYLE) as u32, 0x14c8_0000);
                        assert_eq!(GetWindowLongPtrW(winui.0, GWL_EXSTYLE) as u32, ex.0);
                        assert!(window_enabled(window_id(main.0)));
                        assert!(application_dialog(window_id(winui.0)));
                        cover_monitor(winui.0)?;
                        assert!(!application_dialog(window_id(winui.0)));
                        for style in [WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT] {
                            let overlay = window(class.lpszClassName, fixed_frame, ex | style)?;
                            assert!(!application_dialog(window_id(overlay.0)));
                        }
                        let resizable = window(class.lpszClassName, WS_OVERLAPPEDWINDOW, ex)?;
                        assert!(!application_dialog(window_id(resizable.0)));
                    }
                }
                UnregisterClassW(class.lpszClassName, Some(instance))?;
                let layered = window(w!("STATIC"), fixed_frame, extended)?;
                let border = window(w!("STATIC"), WS_BORDER | WS_POPUP, extended)?;
                assert!(!application_dialog(window_id(border.0)));
                assert!(!application_dialog(window_id(layered.0)));
                let _ = EnableWindow(doc.0, false);
                assert!(application_dialog(window_id(border.0)));
                assert!(application_dialog(window_id(layered.0)));
                assert!(application_dialog(popup));
                cover_monitor(borderless.0)?;
                assert!(!application_dialog(popup));
            }
            Ok(())
        })
        .join()
        .expect("private desktop dialog test")
    }

    #[test]
    fn a_native_modal_keeps_its_owner_and_size_across_parking() -> Result<()> {
        // The daemon runs per-monitor DPI aware. The test harness otherwise
        // virtualizes SetWindowPos coordinates while DWM reports physical pixels.
        struct TestDpi(DPI_AWARENESS_CONTEXT);
        impl Drop for TestDpi {
            fn drop(&mut self) {
                unsafe {
                    let _ = SetThreadDpiAwarenessContext(self.0);
                }
            }
        }
        let _dpi = TestDpi(unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        });
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let make_window = |owner| unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_POPUP,
                40,
                60,
                180,
                90,
                owner,
                None,
                None,
                None,
            )
            .map(TestWindow)
        };
        // These two hidden HWNDs never become visible or receive input.
        let parent = make_window(None)?;
        let dialog = make_window(Some(parent.0))?;
        unsafe {
            let _ = EnableWindow(parent.0, false);
        }
        let (parent_id, id) = (window_id(parent.0), window_id(dialog.0));
        assert_eq!(modal_owner(id), Some(parent_id));
        assert!(window_info(id).is_err());
        let natural = window_rect(id)?;
        fallback_visibility(parent_id, true)?;
        for (x, y) in [(-32_000, -32_000), (natural.x, natural.y)] {
            move_dialog(id, x, y)?;
            assert_eq!(window_rect(id)?, Rect::new(x, y, natural.width, natural.height));
            assert_eq!(modal_owner(id), Some(parent_id));
            assert!(is_hidden_by_app(id));
        }
        Ok(())
    }
}

/// Only translate the foreground password panel when the keyboard user's
/// display differs from the panel's native choice (usually the pointer's).
pub fn align_password_panel(id: WindowId, monitor: &Monitor) -> Result<()> {
    // A foreground, visible panel is on the input desktop. Taskbar-excluded
    // native panels need not have a Shell virtual-desktop application view.
    if window_monitor(id) == Some(monitor.id) || foreground() != Some(id) || is_hidden_by_app(id) {
        return Ok(());
    }
    center_dialog(id, monitor, || {
        foreground() == Some(id)
            && native_prompt(id) == Some(NativePrompt::PasswordPanel)
            && input_desktop_available().unwrap_or(false)
    })
}

pub fn center_dialog(
    id: WindowId,
    monitor: &Monitor,
    still_allowed: impl FnOnce() -> bool,
) -> Result<()> {
    let frame = window_rect(id)?;
    let area = monitor.work_area;
    if area.is_empty() || frame.is_empty() {
        return Ok(());
    }
    let x = area.x + (area.width - frame.width).max(0) / 2;
    let y = area.y + (area.height - frame.height).max(0) / 2;
    if still_allowed() {
        move_dialog(id, x, y)?;
    }
    Ok(())
}

pub fn window_info(id: WindowId) -> Result<WindowInfo> {
    unsafe {
        let handle = hwnd(id);
        let mut pid = 0;
        GetWindowThreadProcessId(handle, Some(&mut pid));
        let process = process_name(pid)?;
        let class = window_class(id);
        if prompt_for_process(id, &process, &class).is_some() {
            return Err(windows::core::Error::new(E_ACCESSDENIED, "Windows owns this dialog"));
        }
        let mut title = vec![0u16; 4096];
        let len = GetWindowTextW(handle, &mut title);
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, &mut info.monitorInfo).ok()?;
        Ok(WindowInfo {
            id,
            process_id: pid,
            process,
            class,
            title: String::from_utf16_lossy(&title[..len.max(0) as usize]),
            rect: window_rect(id)?,
            monitor: monitor_id(&info.szDevice),
        })
    }
}

pub fn is_manageable(id: WindowId) -> bool {
    unsafe {
        let handle = hwnd(id);
        if !IsWindow(Some(handle)).as_bool()
            || !IsWindowVisible(handle).as_bool()
            || IsIconic(handle).as_bool()
        {
            return false;
        }
        if process_id(id) == GetCurrentProcessId() {
            return false;
        }
        let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        if style & WS_CHILD.0 != 0 || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        let mut class = [0u16; 256];
        let count = GetClassNameW(handle, &mut class);
        let class = String::from_utf16_lossy(&class[..count.max(0) as usize]);
        // Owned windows keep their native presentation. An explicitly separate
        // taskbar window is still eligible, subject to the modal check in window_info.
        if GetWindow(handle, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
            && ex & WS_EX_APPWINDOW.0 == 0
        {
            return false;
        }
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
        ) {
            return false;
        }
        window_rect(id).is_ok_and(|r| r.width > 0 && r.height > 0)
    }
}

pub fn enumerate_window_ids() -> Result<Vec<WindowId>> {
    unsafe extern "system" fn callback(handle: HWND, data: LPARAM) -> windows::core::BOOL {
        unsafe { &mut *(data.0 as *mut Vec<WindowId>) }.push(window_id(handle));
        true.into()
    }
    let mut result = Vec::new();
    unsafe {
        EnumWindows(Some(callback), LPARAM(&mut result as *mut _ as isize))?;
    }
    Ok(result)
}

pub fn enumerate_windows() -> Result<Vec<WindowInfo>> {
    Ok(enumerate_window_ids()?
        .into_iter()
        .filter(|&id| is_manageable(id))
        .filter_map(|id| window_info(id).ok())
        .collect())
}

pub fn window_rect(id: WindowId) -> Result<Rect> {
    unsafe {
        let mut frame = RECT::default();
        if DwmGetWindowAttribute(
            hwnd(id),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut _ as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(hwnd(id), &mut frame)?;
        }
        Ok(rect(frame))
    }
}

/// Recheck an already observed minimum. A missing or slow reply carries
/// no information. WM_GETMINMAXINFO describes the outer tracking rectangle.
pub fn minimum_frame_size(id: WindowId) -> Option<moon_core::geometry::Size> {
    unsafe {
        let handle = hwnd(id);
        let frame = window_rect(id).ok()?;
        let mut outer = RECT::default();
        GetWindowRect(handle, &mut outer).ok()?;
        let dpi = GetDpiForWindow(handle);
        if dpi == 0 {
            return None;
        }
        let mut info = MINMAXINFO {
            ptMinTrackSize: POINT {
                x: GetSystemMetricsForDpi(SM_CXMINTRACK, dpi),
                y: GetSystemMetricsForDpi(SM_CYMINTRACK, dpi),
            },
            ptMaxTrackSize: POINT {
                x: GetSystemMetricsForDpi(SM_CXMAXTRACK, dpi),
                y: GetSystemMetricsForDpi(SM_CYMAXTRACK, dpi),
            },
            ..Default::default()
        };
        // Windows marshals this system message across processes. Never wait
        // for an unresponsive client on the input hook or dispatch callbacks.
        let sent = SendMessageTimeoutW(
            handle,
            WM_GETMINMAXINFO,
            WPARAM(0),
            LPARAM(std::ptr::from_mut(&mut info) as isize),
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            20,
            None,
        );
        if sent.0 == 0 || info.ptMinTrackSize.x < 1 || info.ptMinTrackSize.y < 1 {
            return None;
        }
        Some(moon_core::geometry::Size {
            width: info
                .ptMinTrackSize
                .x
                .saturating_sub((outer.right - outer.left - frame.width).max(0))
                .max(1),
            height: info
                .ptMinTrackSize
                .y
                .saturating_sub((outer.bottom - outer.top - frame.height).max(0))
                .max(1),
        })
    }
}

pub fn place(id: WindowId, target: Rect) -> Result<()> {
    place_if(id, target, || true)
}

pub fn place_if(id: WindowId, target: Rect, still_owned: impl Fn() -> bool) -> Result<()> {
    unsafe {
        let handle = hwnd(id);
        if IsZoomed(handle).as_bool() && still_owned() {
            let _ = ShowWindowAsync(handle, SW_RESTORE);
        }
    }
    place_frame_if(id, target, still_owned)
}

/// Set visible frame bounds without activating the window or changing its show state.
pub fn place_frame_if(id: WindowId, target: Rect, still_owned: impl Fn() -> bool) -> Result<()> {
    unsafe {
        let outer = outer_for_frame(id, target)?;
        if !still_owned() {
            return Ok(());
        }
        SetWindowPos(
            hwnd(id),
            None,
            outer.left,
            outer.top,
            outer.right - outer.left,
            outer.bottom - outer.top,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    }
}

fn outer_for_frame(id: WindowId, target: Rect) -> Result<RECT> {
    let frame = window_rect(id)?;
    let mut outer = RECT::default();
    unsafe { GetWindowRect(hwnd(id), &mut outer)? };
    Ok(RECT {
        left: target.x + (outer.left - frame.x),
        top: target.y + (outer.top - frame.y),
        right: target.right() + (outer.right - frame.right()),
        bottom: target.bottom() + (outer.bottom - frame.bottom()),
    })
}

pub fn foreground() -> Option<WindowId> {
    let h = unsafe { GetForegroundWindow() };
    (!h.is_invalid()).then(|| window_id(h))
}

pub fn cursor_position() -> Result<moon_core::geometry::Point> {
    let mut position = POINT::default();
    unsafe {
        GetCursorPos(&mut position)?;
    }
    Ok(moon_core::geometry::Point::new(position.x, position.y))
}

pub fn cursor_jump(position: moon_core::geometry::Point) -> Result<()> {
    unsafe { SetCursorPos(position.x, position.y) }
}

pub fn window_at_point(position: moon_core::geometry::Point) -> Option<WindowId> {
    unsafe {
        let child = WindowFromPoint(POINT { x: position.x, y: position.y });
        if child.is_invalid() {
            return None;
        }
        let root = GetAncestor(child, GA_ROOT);
        (!root.is_invalid()).then(|| window_id(root))
    }
}

pub fn native_fullscreen() -> Result<Option<(WindowId, MonitorId)>> {
    fullscreen_at(foreground())
}

pub fn fullscreen_at(foreground: Option<WindowId>) -> Result<Option<(WindowId, MonitorId)>> {
    let Some(id) = foreground else {
        return Ok(None);
    };
    Ok(fullscreen_monitor(id)?.map(|monitor| (id, monitor)))
}

/// Sample the current interactive desktop. This never enumerates application
/// processes or probes a background HWND remembered from another desktop.
pub fn fullscreen_presenters(
    monitors: &[Monitor],
    foreground: Option<WindowId>,
    native: Option<(WindowId, MonitorId)>,
) -> BTreeMap<MonitorId, WindowId> {
    let front_monitor = foreground.and_then(window_monitor);
    let front_owner = foreground.map(root_owner);
    monitors
        .iter()
        .filter_map(|monitor| {
            // The foreground geometry has already been checked. An ordinary,
            // unowned foreground rules out a presenter on its own monitor.
            if front_monitor == Some(monitor.id) && foreground == front_owner && native.is_none() {
                return None;
            }
            let hit = window_at_point(monitor.bounds.center())?;
            let hit_owner = root_owner(hit);
            let candidate = presenter_at(
                foreground.filter(|_| front_monitor == Some(monitor.id)),
                front_owner,
                hit,
                hit_owner,
                |id| {
                    if Some(id) == foreground {
                        return native == Some((id, monitor.id));
                    }
                    fullscreen_monitor(id).ok().flatten() == Some(monitor.id)
                },
            )?;
            Some((monitor.id, candidate))
        })
        .collect()
}

fn presenter_at(
    foreground_here: Option<WindowId>,
    front_owner: Option<WindowId>,
    hit: WindowId,
    hit_owner: WindowId,
    fullscreen: impl Fn(WindowId) -> bool,
) -> Option<WindowId> {
    // A small unrelated foreground on this monitor occludes presentation even
    // when the window is far from its centre. Owned dialogs keep their parent.
    [hit, hit_owner].into_iter().enumerate().find_map(|(index, candidate)| {
        if index == 1 && candidate == hit {
            return None;
        }
        let owns_focus = foreground_here.is_none()
            || foreground_here == Some(candidate)
            || front_owner == Some(candidate);
        (owns_focus && fullscreen(candidate)).then_some(candidate)
    })
}

#[cfg(test)]
#[test]
fn background_presentation_requires_a_visible_fullscreen_owner_and_no_occluding_foreground() {
    let app = WindowId(1);
    let dialog = WindowId(2);
    let other = WindowId(3);
    let full = |id| id == app;
    assert_eq!(presenter_at(None, Some(other), app, app, full), Some(app));
    assert_eq!(presenter_at(Some(dialog), Some(app), dialog, app, full), Some(app));
    assert_eq!(presenter_at(Some(other), Some(other), app, app, full), None);
    assert_eq!(presenter_at(None, None, other, other, full), None);
    assert_eq!(presenter_at(None, None, app, app, |_| false), None);
}

pub fn window_monitor(id: WindowId) -> Option<MonitorId> {
    unsafe {
        let monitor = MonitorFromWindow(hwnd(id), MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, &mut info.monitorInfo)
            .as_bool()
            .then(|| monitor_id(&info.szDevice))
    }
}
pub fn root_owner(id: WindowId) -> WindowId {
    window_id(unsafe { GetAncestor(hwnd(id), GA_ROOTOWNER) })
}

pub fn is_desktop_window(id: WindowId) -> bool {
    let handle = hwnd(id);
    unsafe { handle == GetShellWindow() || handle == GetDesktopWindow() }
}

pub fn fullscreen_monitor(id: WindowId) -> Result<Option<MonitorId>> {
    unsafe {
        let handle = hwnd(id);
        // Explorer can foreground its new desktop during a shell restart. Its
        // borderless monitor-sized surface is not a fullscreen application.
        if is_desktop_window(id) {
            return Ok(None);
        }
        if GetWindowLongPtrW(handle, GWL_STYLE) as u32 & WS_CAPTION.0 != 0
            || IsIconic(handle).as_bool()
            || !IsWindowVisible(handle).as_bool()
            || process_id(id) == GetCurrentProcessId()
        {
            return Ok(None);
        }
        let frame = window_rect(id)?;
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, &mut info.monitorInfo).ok()?;
        let bounds = rect(info.monitorInfo.rcMonitor);
        let matches = (frame.x - bounds.x).abs() <= 1
            && (frame.y - bounds.y).abs() <= 1
            && (frame.right() - bounds.right()).abs() <= 1
            && (frame.bottom() - bounds.bottom()).abs() <= 1;
        if !matches || !cloaked(id).is_ok_and(|flags| flags == 0) {
            return Ok(None);
        }
        // Wallpaper can be hosted by a monitor-sized Explorer WorkerW separate
        // from GetShellWindow, especially after a display or Explorer restart.
        let shell_surface = matches!(
            window_class(id).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        );
        Ok((!shell_surface).then_some(monitor_id(&info.szDevice)))
    }
}

pub fn window_on_current_virtual_desktop(id: WindowId) -> Result<bool> {
    let manager = virtual_desktop_manager()?;
    match unsafe { manager.IsWindowOnCurrentVirtualDesktop(hwnd(id)) } {
        Ok(current) => Ok(current.as_bool()),
        Err(error) if disconnected_shell(error.code()) => {
            drop(manager);
            invalidate_virtual_desktop_manager();
            // Explorer can replace the shell endpoint. Rebind once; ordinary
            // invalid-window errors do not discard a healthy cached interface.
            let manager = virtual_desktop_manager()?;
            unsafe {
                manager.IsWindowOnCurrentVirtualDesktop(hwnd(id)).map(|current| current.as_bool())
            }
        }
        Err(error) => Err(error),
    }
}

/// Call on the daemon's apartment after Explorer's TaskbarCreated notification.
pub fn invalidate_virtual_desktop_manager() {
    // Drop outside the RefCell borrow: releasing a COM proxy can dispatch messages.
    let previous = DESKTOP_MANAGER.with(RefCell::take);
    drop(previous);
}

fn virtual_desktop_manager() -> Result<IVirtualDesktopManager> {
    let cache = APARTMENT_DEPTH.with(|depth| depth.get() != 0);
    if cache && let Some(manager) = DESKTOP_MANAGER.with(|slot| slot.borrow().clone()) {
        return Ok(manager);
    }
    let manager: IVirtualDesktopManager =
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER)? };
    if cache {
        let previous = DESKTOP_MANAGER.with(|slot| slot.replace(Some(manager.clone())));
        drop(previous);
    }
    // External COM initializers retain the previous, uncached behavior because
    // this module cannot know when their apartment will be uninitialized.
    Ok(manager)
}

fn disconnected_shell(code: HRESULT) -> bool {
    matches!(
        code,
        RPC_E_DISCONNECTED
            | RPC_E_SERVER_DIED
            | RPC_E_SERVER_DIED_DNE
            | CO_E_OBJNOTCONNECTED
            | CO_E_SERVER_STOPPING
    ) || code == HRESULT(0x800706ba_u32 as i32) // HRESULT_FROM_WIN32(RPC_S_SERVER_UNAVAILABLE)
}

#[cfg(test)]
mod apartment_tests {
    use super::*;

    #[test]
    fn desktop_manager_reuses_its_apartment_and_drops_with_the_final_guard() {
        let outer = Apartment::new().unwrap();
        let first = virtual_desktop_manager().unwrap();
        let address = Interface::as_raw(&first);
        drop(first);
        let inner = Apartment::new().unwrap();
        let second = virtual_desktop_manager().unwrap();
        assert_eq!(Interface::as_raw(&second), address);
        drop(second);
        drop(inner);
        assert!(DESKTOP_MANAGER.with(|slot| slot.borrow().is_some()));
        drop(outer);
        assert!(DESKTOP_MANAGER.with(|slot| slot.borrow().is_none()));

        let restarted = Apartment::new().unwrap();
        drop(virtual_desktop_manager().unwrap());
        invalidate_virtual_desktop_manager();
        assert!(DESKTOP_MANAGER.with(|slot| slot.borrow().is_none()));
        drop(virtual_desktop_manager().unwrap());
        drop(restarted);
        assert!(DESKTOP_MANAGER.with(|slot| slot.borrow().is_none()));
    }
}

fn await_foreground(handle: HWND) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(10);
    loop {
        if unsafe { GetForegroundWindow() } == handle {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::yield_now();
    }
}

/// Keep the current foreground and the client's existing topmost status.
pub fn raise_without_activation(id: WindowId) -> Result<()> {
    unsafe {
        SetWindowPos(
            hwnd(id),
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    }
}

pub fn focus(id: WindowId) -> Result<()> {
    focus_if(id, || true)?;
    if foreground() == Some(id) {
        Ok(())
    } else {
        Err(windows::core::Error::new(E_ACCESSDENIED, "Windows foreground changed during focus"))
    }
}

pub fn focus_if(id: WindowId, still_allowed: impl Fn() -> bool) -> Result<()> {
    unsafe {
        if !still_allowed() {
            return Ok(());
        }
        let original = GetForegroundWindow();
        let can_retry =
            || !original.is_invalid() && GetForegroundWindow() == original && still_allowed();
        let handle = hwnd(id);
        if IsIconic(handle).as_bool() {
            let _ = ShowWindowAsync(handle, SW_RESTORE);
        }
        if (SetForegroundWindow(handle).as_bool() && await_foreground(handle))
            || GetForegroundWindow() == handle
        {
            return Ok(());
        }
        if !can_retry() {
            return Ok(());
        }
        // A zero-motion input establishes a foreground interaction without typing.
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() },
            },
        };
        SendInput(&[input], size_of::<INPUT>() as i32);
        if !can_retry() {
            return Ok(());
        }
        if (SetForegroundWindow(handle).as_bool() && await_foreground(handle))
            || GetForegroundWindow() == handle
        {
            return Ok(());
        }
        let current = GetCurrentThreadId();
        if !can_retry() {
            return Ok(());
        }
        let target = GetWindowThreadProcessId(original, None);
        if target != 0
            && target != current
            && !IsHungAppWindow(GetForegroundWindow()).as_bool()
            && AttachThreadInput(current, target, true).as_bool()
        {
            let applied = can_retry() && SetForegroundWindow(handle).as_bool();
            let _ = AttachThreadInput(current, target, false);
            if (applied && await_foreground(handle)) || GetForegroundWindow() == handle {
                return Ok(());
            }
        }
        Err(windows::core::Error::new(E_ACCESSDENIED, "Windows refused the foreground change"))
    }
}

pub fn close(id: WindowId) -> Result<()> {
    unsafe { PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) }
}
pub fn is_window(id: WindowId) -> bool {
    unsafe { IsWindow(Some(hwnd(id))).as_bool() }
}

pub fn is_minimized(id: WindowId) -> bool {
    unsafe { IsIconic(hwnd(id)).as_bool() }
}

/// Apps can hide their top-level window or cloak it while they finish closing.
/// Moon's workspace cloak is set by the shell and leaves WS_VISIBLE intact.
pub fn is_hidden_by_app(id: WindowId) -> bool {
    let visible = unsafe { IsWindowVisible(hwnd(id)).as_bool() };
    !visible || cloaked(id).is_ok_and(|flags| flags & DWM_CLOAKED_APP != 0)
}

pub fn visible_uncloaked(id: WindowId) -> bool {
    (unsafe { IsWindowVisible(hwnd(id)).as_bool() }) && cloaked(id).is_ok_and(|flags| flags == 0)
}

/// Windows still reports a parked window as visible and uncloaked.
pub fn visible_on_screen(id: WindowId, monitors: &[Monitor]) -> bool {
    visible_uncloaked(id)
        && !is_minimized(id)
        && window_rect(id).is_ok_and(|frame| intersects_screen(frame, monitors))
}

fn intersects_screen(frame: Rect, monitors: &[Monitor]) -> bool {
    !frame.is_empty() && monitors.iter().any(|m| frame.intersects(&m.bounds))
}

/// Sample a managed top-level HWND once per property. An unreadable window is
/// an error, not evidence that the application hid it.
pub fn inspect_window(id: WindowId, monitors: &[Monitor]) -> Result<WindowObservation> {
    let mut info = WINDOWINFO { cbSize: size_of::<WINDOWINFO>() as u32, ..Default::default() };
    unsafe { GetWindowInfo(hwnd(id), &mut info)? };
    let hidden = info.dwStyle.0 & WS_VISIBLE.0 == 0;
    let minimized = info.dwStyle.0 & WS_MINIMIZE.0 != 0;
    let cloaked = cloaked(id)? != 0;
    let rect = window_rect(id)?;
    let visible = !hidden && !minimized && !cloaked && intersects_screen(rect, monitors);
    Ok(WindowObservation { rect, visible, minimized, cloaked, hidden })
}

pub fn cloaked(id: WindowId) -> Result<u32> {
    let mut value = 0u32;
    unsafe {
        DwmGetWindowAttribute(hwnd(id), DWMWA_CLOAKED, &mut value as *mut _ as *mut c_void, 4)?;
    }
    Ok(value)
}

#[cfg(test)]
mod visibility_tests {
    use super::*;
    use windows::core::{BOOL, w};

    #[test]
    fn detects_hide_before_destroy_and_recovers_on_show_or_uncloak() -> Result<()> {
        unsafe {
            let handle = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Moon visibility test"),
                WS_POPUP,
                -32000,
                -32000,
                32,
                32,
                None,
                None,
                None,
                None,
            )?;
            let id = window_id(handle);
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            assert!(!is_hidden_by_app(id));
            let _ = ShowWindow(handle, SW_HIDE);
            assert!(is_window(id) && is_hidden_by_app(id));
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            assert!(!is_hidden_by_app(id));
            for hidden in [true, false] {
                let cloak = BOOL::from(hidden);
                DwmSetWindowAttribute(
                    handle,
                    DWMWA_CLOAK,
                    (&cloak as *const BOOL).cast(),
                    size_of::<BOOL>() as u32,
                )?;
                DwmFlush()?;
                assert_eq!(is_hidden_by_app(id), hidden);
            }
            DestroyWindow(handle)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HideMethod {
    ShellCloak,
    Parked,
}

// Undocumented shell ABI is isolated here. QueryService requests the exact interface,
// and every effect is verified using the documented DWM attribute before use.
fn shell_collection() -> Result<IUnknown> {
    const SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
    const COLLECTION: GUID = GUID::from_u128(0x1841c6d7_4f9d_42c0_af41_8747538f10e5);
    unsafe {
        let service: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER)?;
        let mut collection = std::ptr::null_mut();
        (Interface::vtable(&service).QueryService)(
            Interface::as_raw(&service),
            &COLLECTION,
            &COLLECTION,
            &mut collection,
        )
        .ok()?;
        if collection.is_null() {
            return Err(windows::core::Error::new(E_POINTER, "Shell returned no collection"));
        }
        Ok(IUnknown::from_raw(collection))
    }
}

/// One shell endpoint per workspace handoff, on its creating COM apartment.
/// A new handoff binds again after Explorer restarts.
#[derive(Default)]
pub struct WorkspaceCloak {
    collection: Option<IUnknown>,
}
impl WorkspaceCloak {
    pub fn request(&mut self, id: WindowId, hidden: bool) -> Result<()> {
        self.request_if(id, hidden, || true)
    }
    pub fn request_if(
        &mut self,
        id: WindowId,
        hidden: bool,
        still_owned: impl FnOnce() -> bool,
    ) -> Result<()> {
        if self.collection.is_none() {
            self.collection = Some(shell_collection()?);
        }
        let collection = self.collection.as_ref().expect("shell collection initialized");
        unsafe {
            let table = *(Interface::as_raw(collection) as *const *const *const c_void);
            let get_view: unsafe extern "system" fn(
                *mut c_void,
                HWND,
                *mut *mut c_void,
            ) -> HRESULT = std::mem::transmute(*table.add(6));
            let mut view = std::ptr::null_mut();
            get_view(Interface::as_raw(collection), hwnd(id), &mut view).ok()?;
            if view.is_null() {
                return Err(windows::core::Error::new(E_POINTER, "Shell returned no view"));
            }
            let view = IUnknown::from_raw(view);
            if !still_owned() {
                return Ok(());
            }
            let table = *(Interface::as_raw(&view) as *const *const *const c_void);
            let set_cloak: unsafe extern "system" fn(*mut c_void, u32, i32) -> HRESULT =
                std::mem::transmute(*table.add(12));
            set_cloak(Interface::as_raw(&view), 1, if hidden { 2 } else { 0 }).ok()
        }
    }
}

pub fn set_hidden(id: WindowId, hidden: bool) -> Result<HideMethod> {
    set_hidden_if(id, hidden, || true)
}
pub fn set_hidden_if(id: WindowId, hidden: bool, current: impl Fn() -> bool) -> Result<HideMethod> {
    if WorkspaceCloak::default().request_if(id, hidden, &current).is_ok() {
        for _ in 0..10 {
            if !current() {
                break;
            }
            if cloaked(id).is_ok_and(|state| (state != 0) == hidden) {
                return Ok(HideMethod::ShellCloak);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    fallback_visibility_if(id, hidden, current)
}

/// Inactive tabs on the visible workspace stay ordinary top-level windows
/// in the Windows task switcher. Park before lifting any previous shell cloak.
pub fn park_tab_if(id: WindowId, current: impl Fn() -> bool) -> Result<()> {
    fallback_visibility_if(id, true, &current)?;
    if current() && cloaked(id)? != 0 {
        // SWP_ASYNCWINDOWPOS may still be queued on the app's thread. Never
        // reveal the old on-screen position, even on a slow or hung target.
        for _ in 0..10 {
            if !current() {
                return Ok(());
            }
            if parked_offscreen(id) && current() {
                return set_hidden_if(id, false, &current).map(|_| ());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        return Err(windows::core::Error::new(E_FAIL, "Tab did not move off screen before reveal"));
    }
    Ok(())
}

pub fn parked_offscreen(id: WindowId) -> bool {
    window_rect(id).is_ok_and(|rect| rect.x.abs_diff(-32000) <= 1 && rect.y.abs_diff(-32000) <= 1)
}

pub fn fallback_visibility(id: WindowId, hidden: bool) -> Result<HideMethod> {
    fallback_visibility_if(id, hidden, || true)
}
pub fn fallback_visibility_if(
    id: WindowId,
    hidden: bool,
    still_owned: impl Fn() -> bool,
) -> Result<HideMethod> {
    if hidden {
        let current = window_rect(id)?;
        place_if(id, Rect::new(-32000, -32000, current.width, current.height), still_owned)?;
    } else if cloaked(id).is_ok_and(|state| state != 0) {
        return Err(windows::core::Error::new(
            E_FAIL,
            "Unable to uncloak window; Explorer may need to restart",
        ));
    }
    Ok(HideMethod::Parked)
}

pub fn restore(id: WindowId, original: Rect) -> Result<()> {
    if !is_window(id) {
        return Ok(());
    }
    let mut placement = read_placement(id)?;
    placement.rcNormalPosition = normal_for_frame(id, original)?;
    placement.showCmd = SW_SHOWNORMAL.0 as u32;
    restore_show_state(id, placement)
}

// WINDOWPLACEMENT uses the outer window in work-area coordinates except for
// tool windows. A saved DWM frame is in physical screen coordinates.
fn normal_for_frame(id: WindowId, original: Rect) -> Result<RECT> {
    let mut normal = outer_for_frame(id, original)?;
    if is_minimized(id) {
        // An iconic frame omits the normal window's lower sizing border. For a
        // system-drawn resize frame, its invisible part is the nonclient border
        // less the visible DWM outline (both are measured at the window's DPI).
        let mut info = WINDOWINFO { cbSize: size_of::<WINDOWINFO>() as u32, ..Default::default() };
        let mut outline = 0u32;
        if unsafe { GetWindowInfo(hwnd(id), &mut info) }.is_ok()
            && info.dwStyle.0 & WS_THICKFRAME.0 != 0
            && unsafe {
                DwmGetWindowAttribute(
                    hwnd(id),
                    DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
                    &mut outline as *mut _ as *mut c_void,
                    size_of::<u32>() as u32,
                )
            }
            .is_ok()
            && original.x - normal.left == info.cxWindowBorders.saturating_sub(outline) as i32
        {
            normal.bottom = original.bottom() + info.cyWindowBorders.saturating_sub(outline) as i32;
        }
    }
    if unsafe { GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 == 0 {
        let mut monitor =
            MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            GetMonitorInfoW(MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST), &mut monitor)
                .ok()?
        };
        let dx = monitor.rcMonitor.left - monitor.rcWork.left;
        let dy = monitor.rcMonitor.top - monitor.rcWork.top;
        normal.left += dx;
        normal.right += dx;
        normal.top += dy;
        normal.bottom += dy;
    }
    Ok(normal)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OriginalPlacement {
    pub flags: u32,
    pub show_command: u32,
    pub minimum: (i32, i32),
    pub maximum: (i32, i32),
    pub normal: Rect,
    pub border_color: Option<u32>,
}

fn read_placement(id: WindowId) -> Result<WINDOWPLACEMENT> {
    let mut placement =
        WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd(id), &mut placement)? };
    Ok(placement)
}

pub fn capture_placement(id: WindowId) -> Result<OriginalPlacement> {
    unsafe {
        let placement = read_placement(id)?;
        let mut color = 0u32;
        let border_color = DwmGetWindowAttribute(
            hwnd(id),
            DWMWA_BORDER_COLOR,
            &mut color as *mut _ as *mut c_void,
            4,
        )
        .ok()
        .map(|()| color);
        Ok(OriginalPlacement {
            flags: placement.flags.0,
            show_command: placement.showCmd,
            minimum: (placement.ptMinPosition.x, placement.ptMinPosition.y),
            maximum: (placement.ptMaxPosition.x, placement.ptMaxPosition.y),
            normal: rect(placement.rcNormalPosition),
            border_color,
        })
    }
}

pub fn restore_placement(id: WindowId, original: &OriginalPlacement) -> Result<()> {
    if !is_window(id) {
        return Ok(());
    }
    let normal = original.normal;
    let placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        flags: WINDOWPLACEMENT_FLAGS(original.flags),
        showCmd: original.show_command,
        ptMinPosition: POINT { x: original.minimum.0, y: original.minimum.1 },
        ptMaxPosition: POINT { x: original.maximum.0, y: original.maximum.1 },
        rcNormalPosition: RECT {
            left: normal.x,
            top: normal.y,
            right: normal.right(),
            bottom: normal.bottom(),
        },
    };
    restore_show_state(id, placement)?;
    // BORDER_COLOR is documented for setting, not querying. When Windows does
    // not expose the original, clear moon's tint back to the documented default.
    set_border_color(id, original.border_color)?;
    Ok(())
}

pub fn release_recovery_cloak(id: WindowId) -> Result<u32> {
    // A shell cloak may also belong to another Windows virtual desktop. Only
    // release Moon's workspace cloak on a confirmed current native desktop.
    let mut cloak = cloaked(id)?;
    if cloak & DWM_CLOAKED_SHELL != 0 && window_on_current_virtual_desktop(id)? {
        if let Err(error) = WorkspaceCloak::default()
            .request_if(id, false, || window_on_current_virtual_desktop(id).unwrap_or(false))
        {
            return recovery_cloak_error(id, error);
        }
        for _ in 0..10 {
            cloak = cloaked(id)?;
            if cloak & DWM_CLOAKED_SHELL == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if cloak & DWM_CLOAKED_SHELL != 0 && window_on_current_virtual_desktop(id)? {
            return Err(windows::core::Error::new(
                E_FAIL,
                "Explorer has not released the window's workspace cloak",
            ));
        }
    }
    Ok(cloak)
}

fn recovery_cloak_error(id: WindowId, error: windows::core::Error) -> Result<u32> {
    // An app can hide its HWND while Moon has it cloaked. Explorer then drops
    // the view even though DWM still reports a shell cloak. Restore the saved
    // placement with SW_HIDE. A visible window still needs its view released.
    if error.code() != TYPE_E_ELEMENTNOTFOUND {
        return Err(error);
    }
    let mut info = WINDOWINFO { cbSize: size_of::<WINDOWINFO>() as u32, ..Default::default() };
    unsafe { GetWindowInfo(hwnd(id), &mut info)? };
    if info.dwStyle.0 & WS_VISIBLE.0 != 0 {
        return Err(error);
    }
    cloaked(id)
}

fn restore_show_state(id: WindowId, mut placement: WINDOWPLACEMENT) -> Result<()> {
    let cloak = release_recovery_cloak(id)?;
    // GetWindowPlacement reports SW_SHOWNORMAL even for a hidden normal HWND.
    // Read live style after shell IPC, immediately before changing placement.
    let live = read_placement(id)?;
    let style = unsafe { GetWindowLongPtrW(hwnd(id), GWL_STYLE) } as u32;
    if style & WS_MINIMIZE.0 != 0 {
        if placement.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || live.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0
        {
            placement.flags.0 |= WPF_RESTORETOMAXIMIZED.0;
        }
        placement.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
    } else if cloak != 0 {
        // Windows or the application still owns visibility. SW_SHOWNA keeps the
        // live maximize/restore mode and does not activate a different desktop.
        placement.showCmd = SW_SHOWNA.0 as u32;
    } else if placement.showCmd == SW_SHOWNORMAL.0 as u32 {
        placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
    }
    if style & WS_VISIBLE.0 == 0 {
        // SW_HIDE updates the saved normal rectangle of a hidden HWND without
        // displaying it, including a hidden window that is also minimized.
        placement.showCmd = SW_HIDE.0 as u32;
    }
    unsafe { SetWindowPlacement(hwnd(id), &placement) }
}

fn released_dialog_frame(actual: Rect, tile: Rect, original: Rect, pending: bool) -> Option<Rect> {
    if actual.is_empty() || original.is_empty() {
        return None;
    }
    let parked = actual.x <= -30_000 && actual.y <= -30_000;
    let tile_size =
        actual.width.abs_diff(tile.width) <= 1 && actual.height.abs_diff(tile.height) <= 1;
    let tile_origin = actual.x.abs_diff(tile.x) <= 1 && actual.y.abs_diff(tile.y) <= 1;
    if tile_size && (parked || tile_origin) {
        Some(original)
    } else if parked {
        // The application selected this size while parked. Only Moon's
        // offscreen origin needs undoing.
        Some(Rect { x: original.x, y: original.y, ..actual })
    } else {
        // A preceding async resize may already be queued. Reassert the
        // application's current frame after it, even if it has not moved yet.
        pending.then_some(actual)
    }
}

/// Return a formerly tiled native dialog to its own geometry while preserving
/// a later application move, resize, hide, minimize or maximize.
pub fn release_tiled_dialog_if(
    id: WindowId,
    original: Rect,
    original_normal: Option<Rect>,
    tile: Rect,
    pending: bool,
    still_owned: impl Fn() -> bool,
) -> Result<()> {
    if is_minimized(id) {
        let mut placement = read_placement(id)?;
        let original_normal = match original_normal {
            Some(normal) => normal,
            None => rect(normal_for_frame(id, original)?),
        };
        let tile = rect(normal_for_frame(id, tile)?);
        // A minimized HWND's actual frame is its icon. Compare and update
        // normal placement in the native coordinate system instead.
        if let Some(target) =
            released_dialog_frame(rect(placement.rcNormalPosition), tile, original_normal, pending)
            && still_owned()
            && is_minimized(id)
        {
            placement.rcNormalPosition = RECT {
                left: target.x,
                top: target.y,
                right: target.right(),
                bottom: target.bottom(),
            };
            placement.showCmd = if unsafe { IsWindowVisible(hwnd(id)) }.as_bool() {
                SW_SHOWMINNOACTIVE
            } else {
                SW_HIDE
            }
            .0 as u32;
            unsafe { SetWindowPlacement(hwnd(id), &placement)? };
        }
    } else if !unsafe { IsZoomed(hwnd(id)) }.as_bool()
        && let Some(target) = released_dialog_frame(window_rect(id)?, tile, original, pending)
    {
        // SWP_NOACTIVATE with neither SWP_SHOWWINDOW nor SWP_HIDEWINDOW
        // also corrects a hidden dialog's next opening frame.
        place_frame_if(id, target, || {
            still_owned() && !is_minimized(id) && !unsafe { IsZoomed(hwnd(id)) }.as_bool()
        })?;
    }
    Ok(())
}

pub fn restore_minimized_dialog(id: WindowId, normal: Rect) -> Result<()> {
    unsafe {
        let mut placement = read_placement(id)?;
        let rect = &mut placement.rcNormalPosition;
        if rect.left <= -30_000 && rect.top <= -30_000 && IsIconic(hwnd(id)).as_bool() {
            rect.right = normal.x + (rect.right - rect.left);
            rect.bottom = normal.y + (rect.bottom - rect.top);
            rect.left = normal.x;
            rect.top = normal.y;
            placement.showCmd =
                if IsWindowVisible(hwnd(id)).as_bool() { SW_SHOWMINNOACTIVE } else { SW_HIDE }.0
                    as u32;
            SetWindowPlacement(hwnd(id), &placement)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod recovery_tests;

pub fn process_alive(pid: u32) -> bool {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let alive = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(handle);
        alive
    }
}

pub fn process_session(pid: u32) -> Result<u32> {
    let mut session = 0;
    unsafe {
        windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut session)?;
    }
    Ok(session)
}

pub fn running_processes() -> Result<Vec<(u32, String)>> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry =
            PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut values = Vec::new();
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end =
                    entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                values
                    .push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end])));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        Ok(values)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenCapabilities {
    pub process_id: u32,
    pub session_id: u32,
    pub integrity_rid: u32,
    pub integrity: String,
    pub ui_access: bool,
    pub elevated: bool,
    pub app_container: bool,
}

impl TokenCapabilities {
    pub fn can_manage(&self, target: &Self) -> bool {
        const SYSTEM_INTEGRITY_RID: u32 = 0x4000;
        self.session_id == target.session_id
            && target.integrity_rid < SYSTEM_INTEGRITY_RID
            && (self.ui_access || target.integrity_rid <= self.integrity_rid)
    }
}

/// Check before adopting a window, so ordinary builds never record effects they
/// cannot safely reverse across an integrity boundary. Unknown tokens stay out.
pub fn can_manage_process(pid: u32) -> bool {
    let Ok(caller) = token_capabilities(std::process::id()) else { return false };
    let Ok(target) = token_capabilities(pid) else { return false };
    caller.can_manage(&target)
}

#[cfg(test)]
mod process_management_tests {
    use super::*;

    // Well-known integrity SID RIDs from Windows' SECURITY_MANDATORY_* values.
    const LOW: u32 = 0x1000;
    const MEDIUM: u32 = 0x2000;
    const MEDIUM_PLUS: u32 = 0x2100;
    const HIGH: u32 = 0x3000;
    const SYSTEM: u32 = 0x4000;

    fn token(integrity_rid: u32) -> TokenCapabilities {
        TokenCapabilities {
            process_id: 1,
            session_id: 1,
            integrity_rid,
            integrity: String::new(),
            ui_access: false,
            elevated: false,
            app_container: false,
        }
    }

    #[test]
    fn admission_respects_actual_integrity_and_uiaccess() {
        let mut ordinary = token(MEDIUM);
        let low = token(LOW);
        let medium_plus = token(MEDIUM_PLUS);
        let high = token(HIGH);
        assert!(ordinary.can_manage(&ordinary));
        assert!(ordinary.can_manage(&low));
        assert!(!ordinary.can_manage(&medium_plus));
        assert!(!ordinary.can_manage(&high));
        // An elevation flag or administrative account is not a substitute for
        // the actual integrity label used by Windows access checks.
        ordinary.elevated = true;
        assert!(!ordinary.can_manage(&high));
        ordinary.ui_access = true;
        assert!(ordinary.can_manage(&high));
        assert!(!ordinary.can_manage(&token(SYSTEM)));
        let mut other_session = token(LOW);
        other_session.session_id += 1;
        assert!(!ordinary.can_manage(&other_session));
        assert!(high.can_manage(&high));
    }

    #[test]
    fn native_admission_accepts_self_and_fails_closed_for_unqueryable_processes() {
        assert!(can_manage_process(std::process::id()));
        assert!(!can_manage_process(0));
        assert!(!can_manage_process(u32::MAX));
        let caller = token_capabilities(std::process::id()).unwrap();
        // Read an already running elevated app when this host has one. This
        // opens query-only handles and never creates or changes a window.
        for (pid, name) in running_processes().unwrap() {
            if name.eq_ignore_ascii_case("PowerToys.exe")
                && let Ok(target) = token_capabilities(pid)
                && target.integrity_rid > caller.integrity_rid
                && !caller.ui_access
            {
                assert!(!can_manage_process(pid));
                eprintln!(
                    "read-only elevated process exclusion: pid={pid}, caller_rid={}, target_rid={}",
                    caller.integrity_rid, target.integrity_rid
                );
            }
        }
    }
}

pub fn token_capabilities(pid: u32) -> Result<TokenCapabilities> {
    use windows::Win32::Security::*;
    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    unsafe {
        let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        let mut token = HANDLE::default();
        OpenProcessToken(process.0, TOKEN_QUERY, &mut token)?;
        let token = Owned(token);
        fn word(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Result<u32> {
            let mut value = 0u32;
            let mut length = 0;
            unsafe {
                GetTokenInformation(
                    token,
                    class,
                    Some(&mut value as *mut _ as *mut c_void),
                    4,
                    &mut length,
                )?;
            }
            Ok(value)
        }
        let mut length = 0;
        let _ = GetTokenInformation(token.0, TokenIntegrityLevel, None, 0, &mut length);
        let mut data = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(data.as_mut_ptr().cast()),
            length,
            &mut length,
        )?;
        let label = &*(data.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        if count == 0 {
            return Err(windows::core::Error::new(E_FAIL, "Token has an empty integrity SID"));
        }
        let integrity_rid = *GetSidSubAuthority(label.Label.Sid, u32::from(count - 1));
        let integrity = match integrity_rid {
            0..4096 => "untrusted",
            4096..8192 => "low",
            8192..8448 => "medium",
            8448..12288 => "medium-plus",
            12288..16384 => "high",
            16384.. => "system",
        }
        .to_owned();
        Ok(TokenCapabilities {
            process_id: pid,
            session_id: word(token.0, TokenSessionId)?,
            integrity_rid,
            integrity,
            ui_access: word(token.0, TokenUIAccess)? != 0,
            elevated: word(token.0, TokenElevation)? != 0,
            app_container: word(token.0, TokenIsAppContainer)? != 0,
        })
    }
}

pub fn pump_messages() -> bool {
    unsafe {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    true
}

pub fn set_border_color(id: WindowId, rgb: Option<u32>) -> Result<()> {
    let color = rgb.unwrap_or(0xffffffff);
    unsafe {
        DwmSetWindowAttribute(hwnd(id), DWMWA_BORDER_COLOR, &color as *const _ as *const c_void, 4)
    }
}

/// Owned test-window diagnostic properties: sequence, post-default QPC/rectangle,
/// then callback-entry QPC/rectangle. V2 pairs both samples from one callback.
/// Coordinates use their u32 bit pattern plus one, so NULL always means missing.
pub const TESTWIN_PLACEMENT_PROPERTIES: [PCWSTR; 11] = [
    windows::core::w!("Moon.TestPlacement.v2.Sequence"),
    windows::core::w!("Moon.TestPlacement.v2.Qpc"),
    windows::core::w!("Moon.TestPlacement.v2.Left"),
    windows::core::w!("Moon.TestPlacement.v2.Top"),
    windows::core::w!("Moon.TestPlacement.v2.Right"),
    windows::core::w!("Moon.TestPlacement.v2.Bottom"),
    windows::core::w!("Moon.TestPlacement.v2.EntryQpc"),
    windows::core::w!("Moon.TestPlacement.v2.EntryLeft"),
    windows::core::w!("Moon.TestPlacement.v2.EntryTop"),
    windows::core::w!("Moon.TestPlacement.v2.EntryRight"),
    windows::core::w!("Moon.TestPlacement.v2.EntryBottom"),
];

pub fn run_test_windows(count: usize) -> Result<()> {
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
    static WINDOWS: AtomicUsize = AtomicUsize::new(0);
    static KEY_DOWNS: AtomicU32 = AtomicU32::new(0);
    static KEY_UPS: AtomicU32 = AtomicU32::new(0);
    static CHARACTER_EVENTS: AtomicU32 = AtomicU32::new(0);
    static MOUSE_UPS: AtomicU32 = AtomicU32::new(0);
    static PLACEMENT_TIMING: AtomicBool = AtomicBool::new(false);
    const KEY_COUNTS_MESSAGE: u32 = WM_APP + 93;
    const CHARACTER_COUNT_MESSAGE: u32 = WM_APP + 94;
    const MOUSE_UP_COUNT_MESSAGE: u32 = WM_APP + 95;
    const ACTIVATE_MESSAGE: u32 = WM_APP + 96;
    const GRANT_FOREGROUND_MESSAGE: u32 = WM_APP + 97;
    const STALL_HANDOFF_FIXTURE: u32 = WM_APP + 98;
    const PROMPT_FIXTURE: u32 = WM_APP + 99;
    const SHUTDOWN_VISIBILITY_FIXTURE: u32 = WM_APP + 100;
    const CREATE_APP_WINDOW_FIXTURE: u32 = WM_APP + 101;
    const MINIMUM_FIXTURE: u32 = WM_APP + 102;
    const MINIMUM_WIDTH: PCWSTR = windows::core::w!("MoonTest.MinimumWidth");
    fn enable_confirmation_documents(dialog: HWND, enabled: bool) {
        unsafe {
            for name in [
                windows::core::w!("MoonTest.ConfirmDocument"),
                windows::core::w!("MoonTest.ConfirmSibling"),
            ] {
                let document = HWND(GetPropW(dialog, name).0);
                let run = windows::core::w!("MoonTest.PromptRun");
                if !document.is_invalid() && GetPropW(document, run) == GetPropW(dialog, run) {
                    let _ = EnableWindow(document, enabled);
                }
            }
        }
    }
    fn activate_test_window(handle: HWND, allow_click: bool) -> bool {
        unsafe {
            if GetForegroundWindow() == handle || SetForegroundWindow(handle).as_bool() {
                return true;
            }
            if !allow_click {
                return false;
            }
            // A fresh desktop may require input before it grants foreground rights.
            // Send one click only if the fixture still owns the client-area point.
            let mut area = RECT::default();
            if GetClientRect(handle, &mut area).is_err() {
                return false;
            }
            let mut target = POINT { x: area.right / 2, y: area.bottom / 2 };
            let mut previous = POINT::default();
            if !ClientToScreen(handle, &mut target).as_bool()
                || GetAncestor(WindowFromPoint(target), GA_ROOT) != handle
                || GetCursorPos(&mut previous).is_err()
                || [
                    VK_LBUTTON,
                    VK_RBUTTON,
                    VK_MBUTTON,
                    VK_XBUTTON1,
                    VK_XBUTTON2,
                    VK_SHIFT,
                    VK_CONTROL,
                    VK_MENU,
                ]
                .iter()
                .any(|key| GetAsyncKeyState(i32::from(key.0)) < 0)
            {
                return false;
            }
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if width < 2 || height < 2 {
                return false;
            }
            let movement = |point: POINT| MOUSEINPUT {
                dx: ((i64::from(point.x) - i64::from(left)) * 65535 / i64::from(width - 1))
                    .clamp(0, 65535) as i32,
                dy: ((i64::from(point.y) - i64::from(top)) * 65535 / i64::from(height - 1))
                    .clamp(0, 65535) as i32,
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                ..Default::default()
            };
            let input = [
                movement(target),
                MOUSEINPUT { dwFlags: MOUSEEVENTF_LEFTDOWN, ..Default::default() },
                MOUSEINPUT { dwFlags: MOUSEEVENTF_LEFTUP, ..Default::default() },
                movement(previous),
            ]
            .map(|mi| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } });
            let size = size_of::<INPUT>() as i32;
            let sent = SendInput(&input, size);
            if sent == 2 {
                SendInput(&input[2..], size);
            } else if sent == 1 || sent == 3 {
                SendInput(&input[3..], size);
            }
            sent == input.len() as u32
        }
    }
    unsafe fn placement_entry(handle: HWND) -> Result<(i64, RECT)> {
        unsafe {
            let mut counter = 0;
            windows::Win32::System::Performance::QueryPerformanceCounter(&mut counter)?;
            let mut outer = RECT::default();
            GetWindowRect(handle, &mut outer)?;
            Ok((counter, outer))
        }
    }
    unsafe fn publish_placement(handle: HWND, entry: (i64, RECT)) -> Result<()> {
        unsafe {
            let mut outer = RECT::default();
            GetWindowRect(handle, &mut outer)?;
            let mut counter = 0;
            windows::Win32::System::Performance::QueryPerformanceCounter(&mut counter)?;
            let previous = GetPropW(handle, TESTWIN_PLACEMENT_PROPERTIES[0]).0 as usize;
            let sequence = (previous | 1).checked_add(1).ok_or_else(|| {
                windows::core::Error::new(E_FAIL, "test-window placement sequence overflow")
            })?;
            SetPropW(handle, TESTWIN_PLACEMENT_PROPERTIES[0], Some(HANDLE((sequence - 1) as _)))?;
            let values = [
                counter as usize,
                outer.left as u32 as usize + 1,
                outer.top as u32 as usize + 1,
                outer.right as u32 as usize + 1,
                outer.bottom as u32 as usize + 1,
                entry.0 as usize,
                entry.1.left as u32 as usize + 1,
                entry.1.top as u32 as usize + 1,
                entry.1.right as u32 as usize + 1,
                entry.1.bottom as u32 as usize + 1,
            ];
            for (name, value) in TESTWIN_PLACEMENT_PROPERTIES[1..].iter().zip(values) {
                SetPropW(handle, *name, Some(HANDLE(value as _)))?;
            }
            SetPropW(handle, TESTWIN_PLACEMENT_PROPERTIES[0], Some(HANDLE(sequence as _)))
        }
    }
    unsafe extern "system" fn procedure(
        handle: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            MINIMUM_FIXTURE if std::env::var_os("MOON_TESTWIN_TILE_MINIMUM").is_some() => unsafe {
                if wparam.0 == 0 {
                    let _ = RemovePropW(handle, MINIMUM_WIDTH);
                    return LRESULT(1);
                }
                let mut outer = RECT::default();
                let Ok(frame) = window_rect(window_id(handle)) else { return LRESULT(0) };
                if GetWindowRect(handle, &mut outer).is_err() || wparam.0 > 16384 {
                    return LRESULT(0);
                }
                let width = wparam.0 as i32 + (outer.right - outer.left - frame.width);
                if width <= 0
                    || SetPropW(handle, MINIMUM_WIDTH, Some(HANDLE(width as usize as _))).is_err()
                {
                    return LRESULT(0);
                }
                LRESULT(isize::from(
                    SetWindowPos(
                        handle,
                        None,
                        0,
                        0,
                        width,
                        outer.bottom - outer.top,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
                    )
                    .is_ok(),
                ))
            },
            WM_GETMINMAXINFO => unsafe {
                let result = DefWindowProcW(handle, message, wparam, lparam);
                let minimum = GetPropW(handle, MINIMUM_WIDTH).0 as usize as i32;
                if minimum > 0 && lparam.0 != 0 {
                    let info = &mut *(lparam.0 as *mut MINMAXINFO);
                    info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(minimum);
                }
                result
            },
            WM_WINDOWPOSCHANGED if PLACEMENT_TIMING.load(Ordering::Relaxed) => {
                // The entry timestamp precedes its rectangle read; the existing
                // post-default timestamp follows its read. This bracket includes
                // both reads, normal WM_SIZE/WM_MOVE handling and scheduling.
                // Geometry is observed at each read, not at the QPC instant.
                let entry = unsafe { placement_entry(handle) };
                let result = unsafe { DefWindowProcW(handle, message, wparam, lparam) };
                if entry.and_then(|sample| unsafe { publish_placement(handle, sample) }).is_err() {
                    // Never leave an old complete sample after publication fails.
                    let _ = unsafe { RemovePropW(handle, TESTWIN_PLACEMENT_PROPERTIES[0]) };
                }
                result
            }
            WM_NCDESTROY if PLACEMENT_TIMING.load(Ordering::Relaxed) => {
                for name in TESTWIN_PLACEMENT_PROPERTIES {
                    let _ = unsafe { RemovePropW(handle, name) };
                }
                unsafe { DefWindowProcW(handle, message, wparam, lparam) }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                if wparam.0 == usize::from(VK_OEM_MINUS.0)
                    || (wparam.0 == usize::from(VK_F24.0)
                        && !unsafe {
                            GetPropW(handle, windows::core::w!("MoonTest.PromptRun"))
                        }
                        .is_invalid()) =>
            {
                if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    KEY_DOWNS.fetch_add(1, Ordering::Relaxed);
                } else {
                    KEY_UPS.fetch_add(1, Ordering::Relaxed);
                }
                unsafe { DefWindowProcW(handle, message, wparam, lparam) }
            }
            PROMPT_FIXTURE => unsafe {
                let run = windows::core::w!("MoonTest.PromptRun");
                let caller = windows::core::w!("MoonTest.PromptCaller");
                let token = GetPropW(handle, run);
                if token.is_invalid() {
                    return LRESULT(0);
                }
                let parent = GetWindow(handle, GW_OWNER).unwrap_or_default();
                if wparam.0 == 1 {
                    let foreground = GetForegroundWindow();
                    if !foreground.is_invalid()
                        && foreground != handle
                        && GetPropW(foreground, run) == token
                    {
                        let _ = SetPropW(handle, caller, Some(HANDLE(foreground.0)));
                    }
                    if !parent.is_invalid() {
                        let _ = EnableWindow(parent, false);
                    }
                    enable_confirmation_documents(handle, false);
                    let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
                    let _ = SetForegroundWindow(handle);
                } else if matches!(wparam.0, 2 | 3) {
                    // Both outcomes dismiss this synthetic interaction; the caller
                    // restores its UI and returns native focus to its invoker.
                    let active = GetForegroundWindow() == handle;
                    let previous = HWND(RemovePropW(handle, caller).unwrap_or_default().0);
                    if !parent.is_invalid() {
                        let _ = EnableWindow(parent, true);
                    }
                    enable_confirmation_documents(handle, true);
                    if active && !previous.is_invalid() && GetPropW(previous, run) == token {
                        let _ = SetForegroundWindow(previous);
                    }
                    let _ = ShowWindow(handle, SW_HIDE);
                } else if wparam.0 == 4
                    && GetPropW(handle, windows::core::w!("MoonTest.QuitConfirmation")) == token
                {
                    let mut rect = RECT::default();
                    if SetWindowPos(
                        handle,
                        None,
                        0,
                        0,
                        304,
                        191,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
                    )
                    .is_err()
                        || GetWindowRect(handle, &mut rect).is_err()
                    {
                        return LRESULT(0);
                    }
                    // Return the outer size observed inside the application's own
                    // request, before the message loop can service a posted move.
                    let width = (rect.right - rect.left) as u32;
                    let height = (rect.bottom - rect.top) as u32;
                    return LRESULT(((u64::from(width) << 32) | u64::from(height)) as isize);
                } else {
                    return LRESULT(0);
                }
                LRESULT(1)
            },
            CREATE_APP_WINDOW_FIXTURE
                if std::env::var("MOON_TESTWIN_PROMPT_ROLE").as_deref() == Ok("documents") =>
            {
                let run = windows::core::w!("MoonTest.PromptRun");
                let token = unsafe { GetPropW(handle, run) };
                if token.is_invalid() {
                    return LRESULT(0);
                }
                let (title, style, extended) = match wparam.0 {
                    1 => (
                        windows::core::w!("moon test window 3"),
                        WS_POPUP | WS_CAPTION | WS_SYSMENU,
                        WS_EX_DLGMODALFRAME | WS_EX_APPWINDOW,
                    ),
                    2 => (
                        windows::core::w!("moon test window 2"),
                        WS_OVERLAPPEDWINDOW,
                        WS_EX_WINDOWEDGE,
                    ),
                    3 => (
                        windows::core::w!("moon test window 3"),
                        WS_CAPTION | WS_SYSMENU,
                        WS_EX_WINDOWEDGE,
                    ),
                    4 | 5 => (
                        windows::core::w!("moon test window 3"),
                        WS_CLIPSIBLINGS | WS_CAPTION | WS_SYSMENU,
                        WS_EX_LAYERED
                            | WS_EX_WINDOWEDGE
                            | if wparam.0 == 4 { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) },
                    ),
                    6 => (
                        windows::core::w!("moon test window 3"),
                        WS_CLIPSIBLINGS | WS_CAPTION | WS_SYSMENU,
                        WS_EX_WINDOWEDGE | WS_EX_TOPMOST,
                    ),
                    _ => return LRESULT(0),
                };
                let Ok(instance) =
                    (unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) })
                else {
                    return LRESULT(0);
                };
                let window = unsafe {
                    CreateWindowExW(
                        extended,
                        windows::core::w!("WinUIDesktopWin32WindowClass"),
                        title,
                        style,
                        60,
                        80,
                        396,
                        249,
                        (wparam.0 == 5).then_some(handle),
                        None,
                        Some(instance.into()),
                        None,
                    )
                };
                let Ok(window) = window else { return LRESULT(0) };
                WINDOWS.fetch_add(1, Ordering::SeqCst);
                let setup = || -> Result<()> {
                    unsafe {
                        SetPropW(window, run, Some(token))?;
                        let sibling = windows::core::w!("MoonTest.SecondDocument");
                        if wparam.0 == 2 {
                            SetPropW(handle, sibling, Some(HANDLE(window.0)))?;
                        } else if wparam.0 == 6 {
                            SetPropW(
                                window,
                                windows::core::w!("MoonTest.QuitConfirmation"),
                                Some(token),
                            )?;
                        } else if matches!(wparam.0, 4 | 5) {
                            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
                            if wparam.0 == 4 {
                                SetPropW(
                                    window,
                                    windows::core::w!("MoonTest.ConfirmDocument"),
                                    Some(HANDLE(handle.0)),
                                )?;
                                let other = GetPropW(handle, sibling);
                                if other.is_invalid() {
                                    return Err(windows::core::Error::new(
                                        E_INVALIDARG,
                                        "Second document missing",
                                    ));
                                }
                                SetPropW(
                                    window,
                                    windows::core::w!("MoonTest.ConfirmSibling"),
                                    Some(other),
                                )?;
                            }
                        }
                    }
                    Ok(())
                };
                if setup().is_err() {
                    let _ = unsafe { DestroyWindow(window) };
                    return LRESULT(0);
                }
                // The dialog stays hidden until the observer records its original frame.
                if wparam.0 == 2 {
                    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
                }
                LRESULT(1)
            }
            SHUTDOWN_VISIBILITY_FIXTURE
                if std::env::var_os("MOON_TESTWIN_SHUTDOWN_VISIBILITY").is_some() =>
            {
                let command = match wparam.0 {
                    0 => SW_HIDE,
                    7 => SW_SHOWMINNOACTIVE,
                    _ => return LRESULT(0),
                };
                let _ = unsafe { ShowWindow(handle, command) };
                LRESULT(1)
            }
            STALL_HANDOFF_FIXTURE if std::env::var_os("MOON_TESTWIN_HANDOFF_STALL").is_some() => {
                // Only the integration runner opts this process in. Hold its actual GUI
                // thread until the observer releases it, with a failsafe if the test exits.
                let busy = windows::core::w!("MoonTest.HandoffBusy");
                if unsafe { SetPropW(handle, busy, Some(HANDLE(std::ptr::dangling_mut()))) }.is_ok()
                {
                    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
                    while std::time::Instant::now() < end
                        && !unsafe { GetPropW(handle, busy) }.is_invalid()
                    {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    let _ = unsafe { RemovePropW(handle, busy) };
                }
                LRESULT(0)
            }
            KEY_COUNTS_MESSAGE => LRESULT(
                (u64::from(KEY_DOWNS.load(Ordering::Relaxed))
                    | (u64::from(KEY_UPS.load(Ordering::Relaxed)) << 32)) as isize,
            ),
            WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR | WM_UNICHAR => {
                CHARACTER_EVENTS.fetch_add(1, Ordering::Relaxed);
                unsafe { DefWindowProcW(handle, message, wparam, lparam) }
            }
            CHARACTER_COUNT_MESSAGE => LRESULT(CHARACTER_EVENTS.load(Ordering::Relaxed) as isize),
            MOUSE_UP_COUNT_MESSAGE => LRESULT(MOUSE_UPS.load(Ordering::Relaxed) as isize),
            ACTIVATE_MESSAGE => LRESULT(activate_test_window(handle, wparam.0 == 0) as isize),
            GRANT_FOREGROUND_MESSAGE => {
                let granted = u32::try_from(wparam.0).is_ok_and(|pid| {
                    pid != 0
                        && pid != u32::MAX
                        && unsafe {
                            GetWindowThreadProcessId(GetForegroundWindow(), None)
                                == GetCurrentThreadId()
                                && AllowSetForegroundWindow(pid).is_ok()
                        }
                });
                LRESULT(granted as isize)
            }
            WM_LBUTTONUP => {
                MOUSE_UPS.fetch_add(1, Ordering::Relaxed);
                unsafe { DefWindowProcW(handle, message, wparam, lparam) }
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    SetWindowLongPtrW(
                        handle,
                        GWLP_USERDATA,
                        GetWindowLongPtrW(handle, GWLP_USERDATA) + 1,
                    );
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                if WINDOWS.fetch_sub(1, Ordering::SeqCst) == 1 {
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
                LRESULT(0)
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = unsafe { BeginPaint(handle, &mut paint) };
                let text = wide("moon integration window — move, focus, resize and close me");
                unsafe {
                    let _ = TextOutW(dc, 24, 24, &text[..text.len() - 1]);
                    let _ = EndPaint(handle, &paint);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(handle, message, wparam, lparam) },
        }
    }
    if !(1..=128).contains(&count) {
        return Err(windows::core::Error::new(
            E_INVALIDARG,
            "testwin count must be between 1 and 128",
        ));
    }
    KEY_DOWNS.store(0, Ordering::Relaxed);
    KEY_UPS.store(0, Ordering::Relaxed);
    CHARACTER_EVENTS.store(0, Ordering::Relaxed);
    MOUSE_UPS.store(0, Ordering::Relaxed);
    PLACEMENT_TIMING.store(
        std::env::var("MOON_TESTWIN_PLACEMENT_TIMING").is_ok_and(|value| value == "1"),
        Ordering::Relaxed,
    );
    let _ = enable_dpi_awareness();
    unsafe {
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let role = std::env::var("MOON_TESTWIN_PROMPT_ROLE").unwrap_or_default();
        let token = std::env::var("MOON_TESTWIN_PROMPT_RUN")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);
        let name = wide(match role.as_str() {
            "vault" => "Chrome_WidgetWin_1",
            "documents" => "WinUIDesktopWin32WindowClass",
            _ => "MoonTestWindow",
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut c_void),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let title_prefix = if std::env::var_os("MOON_TESTWIN_HANDOFF_STALL").is_some() {
            "moon handoff fixture"
        } else {
            "moon test window"
        };
        let mut main_window = None;
        for index in 0..count {
            let title = wide(&format!("{title_prefix} {}", index + 1));
            let panel = role == "vault" && index == 1;
            let modal = role == "browser" && index == 1;
            let prompt = panel || modal || role == "broker";
            let handle = CreateWindowExW(
                if panel || role == "broker" {
                    WS_EX_TOPMOST
                } else if role == "documents" {
                    WS_EX_WINDOWEDGE
                } else {
                    WS_EX_APPWINDOW
                },
                PCWSTR(name.as_ptr()),
                PCWSTR(title.as_ptr()),
                if prompt { WS_POPUP | WS_CAPTION | WS_SYSMENU } else { WS_OVERLAPPEDWINDOW },
                100 + (index as i32 % 8) * 60,
                100 + (index as i32 % 8) * 40,
                640,
                480,
                if modal { main_window } else { None },
                None,
                Some(instance.into()),
                None,
            )?;
            WINDOWS.fetch_add(1, Ordering::SeqCst);
            if token != 0 {
                SetPropW(
                    handle,
                    windows::core::w!("MoonTest.PromptRun"),
                    Some(HANDLE(token as usize as _)),
                )?;
            }
            if !prompt {
                let _ = ShowWindow(handle, SW_SHOW);
            }
            if index == 0 {
                main_window = Some(handle);
            }
        }
        let mut message = MSG::default();
        loop {
            let result = GetMessageW(&mut message, None, 0, 0);
            if result.0 == -1 {
                return Err(windows::core::Error::from_thread());
            }
            if result.0 == 0 {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

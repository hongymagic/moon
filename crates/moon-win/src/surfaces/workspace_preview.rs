//! A schematic from the committed plan. No captures, titles, paths, or cross-process messages.
use super::*;
use moon_core::{command::Command, geometry::Size, ids::WorkspaceId};
use windows::{
    Win32::{
        Foundation::{COLORREF, POINT, RECT, SIZE},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            CreateFontIndirectW, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
            DeleteDC, DrawTextW, FillRect, FrameRect, GetSysColorBrush, HDC, SelectObject,
            SetBkMode, SetTextColor, TRANSPARENT,
        },
        UI::HiDpi::SystemParametersInfoForDpi,
    },
    core::{Error, Owned},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Request {
    monitor: MonitorId,
    workspace: WorkspaceId,
    anchor: Rect,
    revision: u64,
}

impl WindowData {
    pub(super) fn hovered_workspace(&self) -> Option<(Rect, &str)> {
        if !self.workspace_previews || self.pressed.is_some() {
            return None;
        }
        let hovered = self.hovered?;
        self.hit_regions
            .iter()
            .find(|(rect, command)| *rect == hovered && command.starts_with("workspace "))
            .map(|(_, command)| (hovered, command.as_str()))
    }

    pub(super) fn preview_request(
        &self,
        world: &World,
        monitor: MonitorId,
        bar: Rect,
    ) -> Option<Request> {
        if self.preview != PreviewHover::Ready || world.paused || world.presenting_on(monitor) {
            return None;
        }
        let (rect, command) = self.hovered_workspace()?;
        let Command::Workspace(name) = command.parse().ok()? else { return None };
        let workspace = world.workspace_named(&name).ok()?;
        if world.presenting_on(world.workspaces[workspace.index()].monitor) {
            return None;
        }
        let anchor = Rect::new(bar.x + rect.x, bar.y, rect.width, bar.height);
        Some(Request { monitor, workspace, anchor, revision: world.revision })
    }
}

#[derive(Default)]
pub(super) struct WorkspacePreview {
    window: Option<PreviewWindow>,
    request: Option<Request>,
}

impl WorkspacePreview {
    pub(super) fn update(&mut self, world: &World, request: Option<Request>) {
        if self.request == request {
            return;
        }
        self.request = request;
        // Keep preview failures local. Retry on the next hover or world change,
        // never tear down the bar or repeatedly allocate on the message loop.
        if request.is_none_or(|r| self.draw(world, r).is_err()) {
            self.window = None;
        }
    }

    fn draw(&mut self, world: &World, request: Request) -> Result<()> {
        let monitor = world.monitor(request.monitor).expect("bar monitor");
        let workspace = &world.workspaces[request.workspace.index()];
        let source = world.monitor(workspace.monitor).expect("workspace monitor").bounds;
        let px = |dip: i32| (f64::from(dip) * monitor.scale).round() as i32;
        let mut tiles = world.plan().placements;
        tiles.retain(|p| {
            let window = &world.windows[&p.id];
            window.workspace == workspace.id && !window.pinned && window.scratchpad.is_none()
        });
        tiles.sort_by_key(|p| (p.fullscreen, p.floating, Some(p.id) == workspace.focused));
        let padding = px(10);
        let header = px(32);
        let width = px(284);
        let height = if tiles.is_empty() { header } else { header + px(148) + padding };
        let popup = Rect::new(
            request.anchor.center().x - width / 2,
            request.anchor.bottom() + px(5),
            width,
            height,
        )
        .clamped_within(&monitor.bounds);
        if popup.intersects(&request.anchor) || source.is_empty() {
            self.window = None;
            return Ok(());
        }
        let canvas = Rect::new(0, 0, popup.width, popup.height);
        let body =
            Rect::from_edges(padding, header, canvas.width - padding, canvas.height - padding);
        let scale = (f64::from(body.width) / f64::from(source.width))
            .min(f64::from(body.height) / f64::from(source.height));
        let map = body.centered(Size {
            width: (f64::from(source.width) * scale).round() as i32,
            height: (f64::from(source.height) * scale).round() as i32,
        });
        let count = match tiles.len() {
            0 => "Empty".to_owned(),
            1 => "1 window".to_owned(),
            n => format!("{n} windows"),
        };
        let label = format!("Workspace {}  ·  {count}", workspace.id.index() + 1);
        if self.window.is_none() {
            self.window = Some(PreviewWindow::new(w!("moon.workspace-preview"), popup)?);
        }
        let window = self.window.as_ref().expect("created preview").0;
        unsafe {
            let bitmap = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: popup.width,
                    biHeight: -popup.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let image =
                Owned::new(CreateDIBSection(None, &bitmap, DIB_RGB_COLORS, &mut bits, None, 0)?);
            let size = size_of::<NONCLIENTMETRICSW>() as u32;
            let mut metrics = NONCLIENTMETRICSW { cbSize: size, ..Default::default() };
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                size,
                Some((&raw mut metrics).cast()),
                0,
                px(96) as u32,
            )?;
            let font = Owned::new(CreateFontIndirectW(&metrics.lfMessageFont));
            // The DC must be released before either selected object is freed.
            let memory = MemoryDc(CreateCompatibleDC(None));
            let dc = memory.0;
            if dc.is_invalid() || SelectObject(dc, (*image).into()).is_invalid() {
                return Err(Error::new(E_FAIL, "Cannot create workspace preview surface"));
            }
            SelectObject(dc, (*font).into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
            FillRect(dc, &bounds(canvas), GetSysColorBrush(COLOR_WINDOW));
            FrameRect(dc, &bounds(canvas), GetSysColorBrush(COLOR_HIGHLIGHT));
            DrawTextW(
                dc,
                &mut label.encode_utf16().collect::<Vec<_>>(),
                &mut bounds(Rect::new(0, 0, popup.width, header)),
                DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
            );
            for tile in tiles {
                let mut rect = tile.rect.remapped(&source, &map);
                if rect.width > 4 && rect.height > 4 {
                    rect = rect.outset(-1);
                }
                let color = if Some(tile.id) == workspace.focused {
                    COLOR_HIGHLIGHT
                } else {
                    COLOR_WINDOWTEXT
                };
                FillRect(dc, &bounds(rect), GetSysColorBrush(COLOR_BTNFACE));
                FrameRect(dc, &bounds(rect), GetSysColorBrush(color));
                let side = px(24).min(rect.width.min(rect.height) - px(6));
                if side >= px(12) {
                    let icon = class_icon(tile.id, world.windows[&tile.id].info.process_id);
                    let icon =
                        icon.as_deref().copied().or_else(|| LoadIconW(None, IDI_APPLICATION).ok());
                    if let Some(icon) = icon {
                        let center = rect.center();
                        let _ = DrawIconEx(
                            dc,
                            center.x - side / 2,
                            center.y - side / 2,
                            icon,
                            side,
                            side,
                            0,
                            None,
                            DI_NORMAL,
                        );
                    }
                }
            }
            UpdateLayeredWindow(
                window,
                None,
                Some(&POINT { x: popup.x, y: popup.y }),
                Some(&SIZE { cx: popup.width, cy: popup.height }),
                Some(dc),
                Some(&POINT::default()),
                COLORREF::default(),
                None,
                ULW_OPAQUE,
            )?;
            SetWindowPos(
                window,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSIZE | SWP_NOMOVE | SWP_SHOWWINDOW,
            )
        }
    }
}

fn bounds(rect: Rect) -> RECT {
    RECT { left: rect.x, top: rect.y, right: rect.right(), bottom: rect.bottom() }
}

fn class_icon(id: WindowId, process_id: u32) -> Option<Owned<HICON>> {
    if process_id == 0 || crate::platform::process_id(id) != process_id {
        return None;
    }
    // Never send WM_GETICON to an unresponsive application from the daemon.
    [GCLP_HICON, GCLP_HICONSM].into_iter().find_map(|index| unsafe {
        let handle = GetClassLongPtrW(crate::platform::hwnd(id), index);
        if handle == 0 {
            return None;
        }
        Some(Owned::new(CopyIcon(HICON(handle as _)).ok()?))
    })
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

/// Exercise the bar's real window procedure on the fixture's private desktop,
/// without registering an AppBar, injecting input, or reserving screen space.
#[cfg(test)]
pub(crate) fn check_workspace_hover(world: &World) -> Result<()> {
    let monitor = &world.monitors[0];
    let bar = Rect::new(monitor.bounds.x, monitor.bounds.y, monitor.bounds.width, 32);
    let state = RefCell::new(WindowData {
        appbar: true,
        workspace_previews: true,
        hit_regions: vec![
            (Rect::new(0, 0, 32, 32), "workspace 1".to_owned()),
            (Rect::new(35, 0, 32, 32), "settings".to_owned()),
        ],
        ..Default::default()
    });
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("moon.test.hover"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let owner = PreviewWindow(CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            None,
            WS_POPUP,
            bar.x,
            bar.y,
            bar.width,
            bar.height,
            None,
            None,
            Some(instance.into()),
            Some((&raw const state).cast()),
        )?);
        let send = |message, x: isize| {
            SendMessageW(owner.0, message, None, Some(LPARAM((15 << 16) | x)));
        };
        let mut preview = WorkspacePreview::default();
        let request = || state.borrow().preview_request(world, monitor.id, bar);
        send(WM_MOUSEMOVE, 12);
        assert!(request().is_none());
        send(WM_MOUSEHOVER, 12);
        let target = request().expect("hovered workspace");
        preview.update(world, Some(target));
        let popup = preview.window.as_ref().expect("visible preview").0;
        let style = GetWindowLongPtrW(popup, GWL_EXSTYLE) as u32;
        let required = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST;
        assert_eq!(style & required.0, required.0);
        assert_eq!(GetWindowTextLengthW(popup), 0);
        assert!(IsWindowVisible(popup).as_bool());
        let frame = crate::platform::window_rect(crate::platform::window_id(popup))?;
        assert!(!bar.intersects(&frame));
        assert_eq!(frame, frame.clamped_within(&monitor.bounds));
        preview.update(world, request());
        assert_eq!(preview.window.as_ref().unwrap().0, popup);
        send(WM_MOUSEMOVE, 40);
        send(WM_MOUSEHOVER, 40);
        assert!(request().is_none());
        preview.update(world, request());
        assert!(!IsWindow(Some(popup)).as_bool());
        send(WM_MOUSEMOVE, 12);
        send(WM_MOUSEHOVER, 12);
        assert!(request().is_some());
        state.borrow_mut().press(Point::new(12, 15));
        assert!(request().is_none());
        assert!(state.borrow_mut().release(Point::new(12, 15)).is_some());
        send(WM_MOUSELEAVE, 0);
        assert!(request().is_none());
        // A click can finish while a hover notification is already queued.
        send(WM_MOUSEMOVE, 12);
        state.borrow_mut().press(Point::new(12, 15));
        assert_eq!(state.borrow_mut().release(Point::new(12, 15)).as_deref(), Some("workspace 1"));
        send(WM_MOUSEHOVER, 12);
        assert!(request().is_none(), "queued hover reopened the clicked workspace");
        send(WM_MOUSELEAVE, 0);
        send(WM_MOUSEMOVE, 12);
        send(WM_MOUSEHOVER, 12);
        assert!(request().is_some());
        send(WM_MOUSELEAVE, 0);
        state.borrow_mut().workspace_previews = false;
        send(WM_MOUSEMOVE, 12);
        send(WM_MOUSEHOVER, 12);
        assert!(request().is_none());
    }
    Ok(())
}

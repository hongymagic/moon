//! A pair of tool windows owned by the daemon's message thread. The guide
//! never activates or enters the modal Win32 move loop. A key flash is
//! transparent to the mouse even when a different process owns the target.
use super::*;
use std::cell::Cell;
use windows::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};

const MK_LBUTTON: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Drag,
    Previous,
    Next,
    Close,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Buttons {
    pub header: Rect,
    pub previous: Rect,
    pub next: Rect,
    pub close: Rect,
}

impl Buttons {
    fn hit(&self, point: Point) -> Option<Hit> {
        [
            (self.close, Hit::Close),
            (self.previous, Hit::Previous),
            (self.next, Hit::Next),
            (self.header, Hit::Drag),
        ]
        .into_iter()
        .find_map(|(rect, hit)| rect.contains(point).then_some(hit))
    }
}

#[derive(Default)]
pub(super) struct Input {
    pub buttons: Cell<Buttons>,
    pub hover: Cell<Option<Hit>>,
    pub pressed: Cell<Option<(Hit, Point)>>,
    pub close: Cell<bool>,
    pub pages: Cell<isize>,
    wheel: Cell<i32>,
    pub drag: Cell<Option<(Point, Point)>>,
    pub dirty: Cell<bool>,
}

impl Input {
    fn hover(&self, over: Option<Hit>) {
        if self.hover.replace(over) != over {
            self.dirty.set(true);
        }
    }
}

unsafe extern "system" fn popup_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Input;
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        match message {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST if ptr.is_null() => return LRESULT(HTTRANSPARENT as isize),
            WM_CLOSE => {
                if let Some(input) = ptr.as_ref() {
                    input.close.set(true);
                }
                return LRESULT(0);
            }
            _ => {}
        }
        // Only a guide has input. The allocation is stable through DestroyWindow.
        // Never hold a mutable borrow across a re-entrant USER32 call.
        if let Some(input) = ptr.as_ref() {
            let point = mouse_point(lp);
            let over = input.buttons.get().hit(point);
            match message {
                WM_LBUTTONDOWN => {
                    if let Some(hit) = over {
                        input.pressed.set(Some((hit, point)));
                        input.dirty.set(true);
                        SetCapture(hwnd);
                    }
                    return LRESULT(0);
                }
                WM_MOUSEMOVE => {
                    if let Some((Hit::Drag, offset)) = input.pressed.get() {
                        let mut cursor = POINT { x: point.x, y: point.y };
                        if wp.0 & MK_LBUTTON == 0 {
                            input.pressed.set(None);
                            let _ = ReleaseCapture();
                        } else if ClientToScreen(hwnd, &mut cursor).as_bool() {
                            input.drag.set(Some((Point::new(cursor.x, cursor.y), offset)));
                        }
                    } else if input.hover.get() != over {
                        input.hover(over);
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            ..Default::default()
                        });
                    }
                    return LRESULT(0);
                }
                WM_MOUSELEAVE => input.hover(None),
                WM_LBUTTONUP => {
                    if let Some((hit, _)) = input.pressed.take() {
                        if Some(hit) == over {
                            match hit {
                                Hit::Close => input.close.set(true),
                                Hit::Previous => input.pages.set(-1),
                                Hit::Next => input.pages.set(1),
                                Hit::Drag => {}
                            }
                        }
                        input.dirty.set(true);
                        let _ = ReleaseCapture();
                    }
                    return LRESULT(0);
                }
                WM_CAPTURECHANGED | WM_CANCELMODE => {
                    input.pressed.set(None);
                    input.dirty.set(true);
                }
                WM_MOUSEWHEEL => {
                    // Precision wheels may deliver a fraction of a notch.
                    let delta = input.wheel.get() + i32::from((wp.0 >> 16) as i16);
                    input.wheel.set(delta % WHEEL_DELTA as i32);
                    let pages = delta / WHEEL_DELTA as i32;
                    input.pages.set(input.pages.get().saturating_sub(pages as isize));
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, message, wp, lp)
    }
}

struct ToolWindow {
    hwnd: HWND,
    input: Option<Box<Input>>,
}
impl Drop for ToolWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(super) struct Popup {
    window: ToolWindow,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    opacity: IDCompositionEffectGroup,
    surface: Option<IDCompositionSurface>,
    pub rect: Rect,
}

impl Popup {
    pub fn new(graphics: &Graphics, guide: bool) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(popup_proc),
                hInstance: instance.into(),
                lpszClassName: if guide {
                    w!("moon.shortcut-guide")
                } else {
                    w!("moon.shortcut-overlay")
                },
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            let input = guide.then(Box::<Input>::default);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOREDIRECTIONBITMAP
                    | if guide { WINDOW_EX_STYLE(0) } else { WS_EX_TRANSPARENT | WS_EX_LAYERED },
                class.lpszClassName,
                if guide { w!("Moon shortcuts") } else { w!("Moon shortcut") },
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                input.as_deref().map(|i| std::ptr::from_ref(i).cast()),
            )?;
            let window = ToolWindow { hwnd, input };
            let disabled = BOOL::from(true);
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const disabled).cast(),
                size_of::<BOOL>() as u32,
            )?;
            if !guide {
                SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA)?;
            }
            let target = graphics.composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = graphics.composition.CreateVisual()?;
            let opacity = graphics.composition.CreateEffectGroup()?;
            visual.SetEffect(&opacity)?;
            target.SetRoot(&visual)?;
            Ok(Self {
                window,
                _target: target,
                visual,
                opacity,
                surface: None,
                rect: Rect::default(),
            })
        }
    }

    pub fn input(&self) -> &Input {
        self.window.input.as_deref().expect("only shortcut guides accept input")
    }

    pub fn paint(
        &mut self,
        graphics: &Graphics,
        rect: Rect,
        draw: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        unsafe {
            if self.rect.width != rect.width || self.rect.height != rect.height {
                let surface = graphics.border_surfaces.CreateSurface(
                    rect.width as u32,
                    rect.height as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                self.visual.SetContent(&surface)?;
                self.surface = Some(surface);
            }
            let region = Rect::new(0, 0, rect.width, rect.height);
            let drawing = Drawing::begin(
                graphics,
                self.surface.as_ref().expect("non-empty popup"),
                region,
                DrawKind::Shortcut,
            )?;
            graphics.context.Clear(None);
            draw(self)?;
            drawing.finish()?;
            graphics.composition.Commit()?;
            let mut counters = graphics.diagnostics.borrow_mut();
            counters.commits = counters.commits.saturating_add(1);
        }
        // A hover repaint must not raise the guide above a fresh key flash.
        if self.window.input.is_none() || rect != self.rect {
            self.position(rect)?;
        }
        Ok(())
    }

    pub fn position(&mut self, rect: Rect) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.window.hwnd,
                Some(HWND_TOPMOST),
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
        }
        self.rect = rect;
        Ok(())
    }

    pub fn fade(&self, graphics: &Graphics, animate: bool) -> Result<()> {
        unsafe {
            if !animate {
                return self.opacity.SetOpacity2(1.0);
            }
            // Hold still for the recording, then ease from opaque to clear.
            // Replacing this animation restarts the hold on a repeated chord.
            let animation = graphics.composition.CreateAnimation()?;
            let t = FADE.as_secs_f32();
            animation.AddCubic(0.0, 1., 0., 0., 0.)?;
            animation.AddCubic(HOLD.as_secs_f64(), 1., 0., -3. / (t * t), 2. / (t * t * t))?;
            animation.End((HOLD + FADE).as_secs_f64(), 0.)?;
            self.opacity.SetOpacity(&animation)
        }
    }

    #[cfg(test)]
    pub fn handle(&self) -> HWND {
        self.window.hwnd
    }
}

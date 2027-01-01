//! DirectComposition backing and drawing primitives shared by the native flyouts.
use super::*;

pub(super) struct Panel {
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    pub opacity: IDCompositionEffectGroup,
    surface: Option<IDCompositionSurface>,
    size: (i32, i32),
}

impl Panel {
    pub fn new(graphics: &Graphics, hwnd: HWND) -> Result<Self> {
        unsafe {
            let target = graphics.composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = graphics.composition.CreateVisual()?;
            let opacity = graphics.composition.CreateEffectGroup()?;
            visual.SetEffect(&opacity)?;
            target.SetRoot(&visual)?;
            Ok(Self { _target: target, visual, opacity, surface: None, size: (0, 0) })
        }
    }

    /// The owner commits after finishing all surfaces for the current update.
    pub fn draw(
        &mut self,
        graphics: &Graphics,
        rect: Rect,
        kind: DrawKind,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        unsafe {
            if self.size != (rect.width, rect.height) {
                let surface = graphics.border_surfaces.CreateSurface(
                    rect.width as u32,
                    rect.height as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                self.visual.SetContent(&surface)?;
                self.surface = Some(surface);
                self.size = (rect.width, rect.height);
            }
            let region = Rect::new(0, 0, rect.width, rect.height);
            let drawing = Drawing::begin(
                graphics,
                self.surface.as_ref().expect("non-empty popup"),
                region,
                kind,
            )?;
            graphics.context.Clear(None);
            draw()?;
            drawing.finish()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Face {
    Regular,
    Strong,
    Key,
    Symbol,
}

pub(super) struct Paint<'a> {
    pub g: &'a Graphics,
    pub brush: ID2D1SolidColorBrush,
    pub scale: f32,
}

impl<'a> Paint<'a> {
    pub fn new(g: &'a Graphics, scale: f32) -> Result<Self> {
        Ok(Self {
            g,
            brush: unsafe { g.context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)? },
            scale,
        })
    }

    pub fn px(&self, dip: i32) -> i32 {
        (dip as f32 * self.scale).round() as i32
    }

    pub fn font(&self, size: f32, face: Face) -> Result<IDWriteTextFormat> {
        unsafe {
            let font = self.g.write.CreateTextFormat(
                if matches!(face, Face::Symbol) {
                    w!("Segoe Fluent Icons")
                } else {
                    w!("Segoe UI")
                },
                None,
                match face {
                    Face::Key => DWRITE_FONT_WEIGHT_BOLD,
                    Face::Strong => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    _ => DWRITE_FONT_WEIGHT_NORMAL,
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size * self.scale,
                w!("en-us"),
            )?;
            font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = self.g.write.CreateEllipsisTrimmingSign(&font)?;
            font.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &sign,
            )?;
            Ok(font)
        }
    }

    fn layout(
        &self,
        font: &IDWriteTextFormat,
        text: &str,
        width: i32,
        height: i32,
    ) -> Result<IDWriteTextLayout> {
        let utf16: Vec<_> = text.encode_utf16().collect();
        unsafe {
            self.g.write.CreateTextLayout(&utf16, font, width.max(1) as f32, height.max(1) as f32)
        }
    }

    pub fn width(&self, font: &IDWriteTextFormat, text: &str) -> Result<i32> {
        let layout = self.layout(font, text, 16384, 1024)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics)?;
        }
        Ok(metrics.width.ceil() as i32)
    }

    pub fn text(
        &self,
        font: &IDWriteTextFormat,
        text: &str,
        rect: Rect,
        color: &str,
        center: bool,
    ) -> Result<()> {
        if rect.is_empty() || text.is_empty() {
            return Ok(());
        }
        let layout = self.layout(font, text, rect.width, rect.height)?;
        unsafe {
            self.brush.SetColor(&parse_color(color, 1.));
        }
        draw_bar_text(&self.g.context, &layout, rect, &self.brush, center)
    }

    pub fn rounded(&self, rect: Rect, radius: i32) -> D2D1_ROUNDED_RECT {
        let r = (self.px(radius) as f32).min(rect.width.min(rect.height) as f32 / 2.);
        D2D1_ROUNDED_RECT { rect: d2_rect(rect), radiusX: r, radiusY: r }
    }

    pub fn fill(&self, rect: Rect, radius: i32, color: &str, alpha: f32) {
        if rect.is_empty() {
            return;
        }
        unsafe {
            self.brush.SetColor(&parse_color(color, alpha));
            self.g.context.FillRoundedRectangle(&self.rounded(rect, radius), &self.brush);
        }
    }

    pub fn outline(&self, rect: Rect, radius: i32, color: &str, alpha: f32) {
        let stroke = self.scale.max(1.);
        let half = stroke * 0.5;
        let mut shape = self.rounded(rect, radius);
        shape.radiusX = (shape.radiusX - half).max(0.);
        shape.radiusY = shape.radiusX;
        let area = &mut shape.rect;
        area.left += half;
        area.top += half;
        area.right -= half;
        area.bottom -= half;
        unsafe {
            self.brush.SetColor(&parse_color(color, alpha));
            self.g.context.DrawRoundedRectangle(&shape, &self.brush, stroke, None);
        }
    }
}

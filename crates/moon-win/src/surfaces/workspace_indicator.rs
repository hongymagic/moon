//! Slide a rounded clip over stationary glyphs. Only the underline translates.
//! A single atlas holds the two accent colors and the underline for each bar.
use super::*;
use moon_core::{
    ids::WorkspaceId,
    motion::indicator::{IndicatorMotion, Span},
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

#[cfg(test)]
pub(super) mod tests;

struct Strip<'a> {
    bar: &'a BarScene,
    bounds: Rect,
    active: &'a BarItem,
    accent: D2D1_COLOR_F,
    inactive: &'a str,
    scale: f32,
}

fn buttons(bar: &BarScene) -> impl DoubleEndedIterator<Item = &BarItem> {
    bar.items.iter().filter(|i| i.workspace.is_some() && !i.rect.is_empty())
}

impl<'a> Strip<'a> {
    fn new(bar: &'a BarScene, scale: f32) -> Option<Self> {
        let active = buttons(bar).find(|i| i.selected)?;
        let inactive = buttons(bar).find(|i| !i.selected)?.background.as_deref()?;
        let accent = parse_color(active.background.as_deref()?, 1.0);
        let first = buttons(bar).next()?.rect;
        let last = buttons(bar).next_back()?.rect;
        // Leave a little room for the bounce, never over an adjacent widget.
        let pad = (4.0 * scale).ceil() as i32;
        let mut left = (first.x - pad).max(bar.rect.x);
        let mut right = (last.right() + pad).min(bar.rect.right());
        for item in bar.items.iter().filter(|i| i.workspace.is_none() && !i.rect.is_empty()) {
            if item.rect.right() <= first.x {
                left = left.max(item.rect.right());
            } else if item.rect.x >= last.right() {
                right = right.min(item.rect.x);
            }
        }
        let bounds = Rect::from_edges(left, first.y, right, first.bottom());
        Some(Self { bar, bounds, active, accent, inactive, scale })
    }

    fn target(&self) -> Rect {
        self.active.rect.translated(-self.bounds.x, -self.bounds.y)
    }

    fn compatible(&self, other: &Self) -> bool {
        fn identity(i: &BarItem) -> (Option<WorkspaceId>, Option<&str>, &str, f32) {
            (i.workspace, i.command.as_deref(), &i.text, i.font_size)
        }
        self.bounds.height == other.bounds.height
            && self.bar.rect == other.bar.rect
            && self.bar.font == other.bar.font
            && self.active.foreground == other.active.foreground
            && buttons(self.bar).map(identity).eq(buttons(other.bar).map(identity))
    }

    fn same_layout(&self, other: &Self) -> bool {
        self.bounds == other.bounds
            && buttons(self.bar).map(|i| i.rect).eq(buttons(other.bar).map(|i| i.rect))
    }
}

#[derive(Clone, Copy)]
struct Slide {
    motion: IndicatorMotion,
    started: i64,
    from: D2D1_COLOR_F,
    to: D2D1_COLOR_F,
}

// DWM can sample almost two refreshes ahead of the caller. Aim half a
// refresh into the curve on the first frame. This starts moving promptly
// and still leaves room to accelerate if the commit misses that frame.
fn frame_origin(frame: DCOMPOSITION_FRAME_STATISTICS) -> Option<(i64, i64)> {
    let frequency = frame.timeFrequency;
    if frequency <= 0 || frame.currentTime <= 0 {
        return None;
    }
    let rate = frame.currentCompositionRate;
    let interval = frequency
        .saturating_mul(i64::from(rate.Denominator))
        .checked_div(i64::from(rate.Numerator))
        .unwrap_or(0);
    // Bound stale predictions after a display change or compositor stall
    // to a frame and a half, with an absolute ceiling of 25 ms.
    let limit = interval.saturating_add(interval / 2).min(frequency / 40);
    let lead = frame
        .nextEstimatedFrameTime
        .saturating_sub(frame.currentTime)
        .saturating_sub(interval / 2)
        .clamp(0, limit);
    Some((frame.currentTime.saturating_add(lead), frequency))
}

fn frame_time(device: &IDCompositionDevice) -> Result<(i64, i64)> {
    if let Some(clock) = unsafe { device.GetFrameStatistics() }.ok().and_then(frame_origin) {
        return Ok(clock);
    }
    let mut now = 0;
    let mut frequency = 0;
    unsafe {
        QueryPerformanceCounter(&mut now)?;
        QueryPerformanceFrequency(&mut frequency)?;
    }
    Ok((now, frequency))
}

impl Slide {
    fn start(
        device: &IDCompositionDevice,
        old: &Strip,
        new: &Strip,
        previous: Option<&Self>,
    ) -> Result<Self> {
        // The native animations and interruption sampling share a QPC origin.
        // Time spent preparing/committing the frame cannot accumulate as lag.
        let origin = buttons(new.bar)
            .find(|i| i.workspace == old.active.workspace)
            .ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?
            .rect
            .translated(-new.bounds.x, -new.bounds.y);
        let scale = f64::from(new.scale);
        let previous = previous.copied().map(|mut slide| {
            slide.motion.reflow(old.bounds.width, new.bounds.width, origin, scale);
            slide
        });
        if let Some(slide) = previous
            && old.active.workspace == new.active.workspace
        {
            return Ok(slide);
        }
        let (started, frequency) = frame_time(device)?;
        let (motion, from) = if let Some(previous) = previous {
            let elapsed = (started - previous.started) as f64 / frequency as f64;
            let motion = previous.motion.retarget(elapsed, new.target(), scale);
            (motion, previous.color(elapsed))
        } else {
            (IndicatorMotion::new(origin, new.target(), scale), old.accent)
        };
        Ok(Self { motion, started, from, to: new.accent })
    }

    fn color(&self, elapsed: f64) -> D2D1_COLOR_F {
        let t = (elapsed / (self.motion.duration() * 0.5)).clamp(0.0, 1.0) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * (t * t * (3.0 - 2.0 * t));
        D2D1_COLOR_F {
            r: mix(self.from.r, self.to.r),
            g: mix(self.from.g, self.to.g),
            b: mix(self.from.b, self.to.b),
            a: 1.0,
        }
    }

    fn position(
        &self,
        device: &IDCompositionDevice,
        project: fn(Span) -> f64,
        offset: f64,
    ) -> Result<IDCompositionAnimation> {
        unsafe {
            let animation = device.CreateAnimation()?;
            animation.SetAbsoluteBeginTime(self.started)?;
            for segment in self.motion.cubics(project) {
                let [x, v, a, b] = segment.coefficients;
                animation.AddCubic(
                    segment.begin,
                    (x + offset) as f32,
                    v as f32,
                    a as f32,
                    b as f32,
                )?;
            }
            animation.End(self.motion.duration(), (project(self.motion.target) + offset) as f32)?;
            Ok(animation)
        }
    }
}

pub(super) struct WorkspaceIndicator {
    pub(super) atlas: Rect,
    surface: IDCompositionSurface,
    root: IDCompositionVisual,
    clip: IDCompositionRectangleClip,
    fade: IDCompositionEffectGroup,
    marker: IDCompositionVisual,
    underline: Rect,
    slide: Slide,
}

impl WorkspaceIndicator {
    fn new(g: &Graphics, strip: &Strip, slide: Slide) -> Result<Self> {
        let row = strip.bounds;
        let underline = Rect::new(
            0,
            2 * row.height,
            (10.0 * strip.scale).ceil() as i32,
            (3.0 * strip.scale).ceil() as i32,
        );
        let atlas = Rect::new(0, 0, row.width.max(underline.width), underline.bottom());
        unsafe {
            let surface = g.bar_surfaces.CreateSurface(
                atlas.width as u32,
                atlas.height as u32,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_ALPHA_MODE_PREMULTIPLIED,
            )?;
            let root = g.composition.CreateVisual()?;
            root.SetContent(&surface)?;
            // The inherited DirectComposition default aliases rounded clips.
            root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            let clip = g.composition.CreateRectangleClip()?;
            clip.SetTop2(0.0)?;
            clip.SetBottom2(row.height as f32)?;
            let radius = row.height as f32 * (5.0 / 28.0);
            round_clip(&clip, radius, radius)?;
            root.SetClip(&clip)?;

            // Crossfade just the two endpoint accents. Passing over other
            // buttons does not flash their colors or change the selection.
            let source = g.composition.CreateVisual()?;
            source.SetContent(&surface)?;
            source.SetOffsetY2(-row.height as f32)?;
            let fade = g.composition.CreateEffectGroup()?;
            source.SetEffect(&fade)?;
            root.AddVisual(&source, false, None)?;
            let marker = g.composition.CreateVisual()?;
            marker.SetContent(&surface)?;
            marker.SetClip2(&d2_rect(underline))?;
            marker.SetOffsetY2((row.height - underline.bottom()) as f32)?;
            root.AddVisual(&marker, true, &source)?;
            Ok(Self { atlas, surface, root, clip, fade, marker, underline, slide })
        }
    }

    fn animate(&self, device: &IDCompositionDevice, strip: &Strip) -> Result<()> {
        let slide = &self.slide;
        unsafe {
            self.root.SetOffsetX2((strip.bounds.x - strip.bar.rect.x) as f32)?;
            self.root.SetOffsetY2((strip.bounds.y - strip.bar.rect.y) as f32)?;
            self.clip.SetLeft(&slide.position(device, |s| s.left, 0.0)?)?;
            self.clip.SetRight(&slide.position(device, |s| s.right, 0.0)?)?;
            let offset = -f64::from(self.underline.width) / 2.0;
            self.marker.SetOffsetX(&slide.position(device, Span::center, offset)?)?;
            let fade = device.CreateAnimation()?;
            fade.SetAbsoluteBeginTime(slide.started)?;
            let seconds = slide.motion.duration() * 0.5;
            let rate = seconds.recip() as f32;
            fade.AddCubic(0.0, 1.0, 0.0, -3.0 * rate.powi(2), 2.0 * rate.powi(3))?;
            fade.End(seconds, 0.0)?;
            self.fade.SetOpacity(&fade)
        }
    }

    fn paint_rows(
        &self,
        g: &Graphics,
        strip: &Strip,
        format: &mut Option<TextFormat>,
        layouts: &mut TextLayouts,
    ) -> Result<()> {
        let row = strip.bounds;
        let foreground = parse_color(&strip.active.foreground, 1.0);
        let brush = unsafe { g.context.CreateSolidColorBrush(&foreground, None)? };
        unsafe { g.context.Clear(None) };
        for (top, color) in [(0, self.slide.to), (row.height, self.slide.from)] {
            let band = Rect::new(0, top, row.width, row.height);
            unsafe {
                brush.SetColor(&color);
                g.context.FillRectangle(&d2_rect(band), &brush);
            }
        }
        unsafe { brush.SetColor(&foreground) };
        for (slot, item) in layouts.0.iter_mut().zip(&strip.bar.items) {
            if item.workspace.is_none() || item.rect.is_empty() {
                continue;
            }
            let local = item.rect.translated(-row.x, -row.y);
            let bounds = text_bounds(local, strip.scale);
            let layout =
                text_layout(g, format, slot, &item.text, bounds, &strip.bar.font, item.font_size)?;
            for top in [0, row.height] {
                draw_bar_text(
                    &g.context,
                    &layout,
                    bounds.translated(0, top),
                    &brush,
                    item.center_content,
                )?;
            }
        }
        draw_underline(&g.context, &brush, self.underline, strip.scale);
        Ok(())
    }
}

impl Canvas {
    pub(super) fn clear_indicator(&mut self) -> Result<()> {
        if let Some(indicator) = self.indicator.take() {
            unsafe { self.visual.RemoveVisual(&indicator.root)? };
        }
        Ok(())
    }

    /// Return the inactive button fill only when an overlay owns the selection.
    pub(super) fn update_indicator<'a>(
        &mut self,
        g: &Graphics,
        bar: &'a BarScene,
        previous: Option<&BarScene>,
        scale: f32,
    ) -> Result<Option<&'a str>> {
        let pair =
            previous.and_then(|old| Some((Strip::new(old, scale)?, Strip::new(bar, scale)?)));
        let Some((old, new)) = pair.filter(|(old, new)| new.compatible(old)) else {
            self.clear_indicator()?;
            return Ok(None);
        };
        if old.active.workspace == new.active.workspace {
            // Clock, title, tooltip or hover changes must not restart a slide.
            if old.accent != new.accent {
                self.clear_indicator()?;
            }
            if self.indicator.is_none() || new.same_layout(&old) {
                return Ok(self.indicator.as_ref().map(|_| new.inactive));
            }
        }
        if self.slide_indicator(g, &old, &new).is_err() {
            // An optional animation failure must not tear down AppBars. A
            // failed regular bar draw still uses shared-device recovery.
            self.clear_indicator()?;
            let mut counters = g.diagnostics.borrow_mut();
            counters.indicator_fallbacks = counters.indicator_fallbacks.saturating_add(1);
            return Ok(None);
        }
        Ok(Some(new.inactive))
    }

    fn slide_indicator(&mut self, g: &Graphics, old: &Strip, new: &Strip) -> Result<()> {
        let slide =
            Slide::start(&g.composition, old, new, self.indicator.as_ref().map(|i| &i.slide))?;
        if self.indicator.as_ref().is_some_and(|i| i.atlas.width < new.bounds.width) {
            self.clear_indicator()?;
        }
        let indicator = if let Some(indicator) = &mut self.indicator {
            indicator.slide = slide;
            indicator
        } else {
            let indicator = WorkspaceIndicator::new(g, new, slide)?;
            // Insert below hover/press feedback.
            unsafe { self.visual.AddVisual(&indicator.root, true, None)? };
            self.indicator.insert(Box::new(indicator))
        };
        let drawing = Drawing::begin(g, &indicator.surface, indicator.atlas, DrawKind::Indicator)?;
        indicator.paint_rows(g, new, &mut self.text_format, &mut self.text_layouts)?;
        drawing.finish()?;
        indicator.animate(&g.composition, new)
    }
}

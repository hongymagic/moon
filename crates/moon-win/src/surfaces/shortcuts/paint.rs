use super::*;
use moon_core::help::{GuideGroup, GuideRow};
use window::{Buttons, Hit, Input};

struct Colors<'a> {
    surface: &'a str,
    edge: &'a str,
    text: &'a str,
    accent: &'a str,
    on_accent: &'a str,
    key: &'a str,
    on_key: &'a str,
    rim: &'a str,
    shade: &'a str,
}

impl<'a> From<&'a Preferences> for Colors<'a> {
    fn from(p: &'a Preferences) -> Self {
        if p.contrast {
            Self {
                surface: &p.window,
                edge: &p.text,
                text: &p.text,
                accent: &p.highlight,
                on_accent: &p.highlight_text,
                key: &p.button,
                on_key: &p.button_text,
                rim: &p.button_text,
                shade: &p.window,
            }
        } else {
            Self {
                surface: "#141417",
                edge: "#47474c",
                text: "#f5eee4",
                accent: "#eea176",
                on_accent: "#201714",
                key: "#303035",
                on_key: "#f5eee4",
                rim: "#49494f",
                shade: "#08080a",
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Face {
    Regular,
    Strong,
    Key,
    Symbol,
}

struct Paint<'a> {
    g: &'a Graphics,
    brush: ID2D1SolidColorBrush,
    colors: Colors<'a>,
    scale: f32,
}

impl<'a> Paint<'a> {
    fn new(g: &'a Graphics, preferences: &'a Preferences, scale: f32) -> Result<Self> {
        Ok(Self {
            g,
            brush: unsafe { g.context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)? },
            colors: preferences.into(),
            scale,
        })
    }

    fn px(&self, dip: i32) -> i32 {
        (dip as f32 * self.scale).round() as i32
    }

    fn font(&self, size: f32, face: Face) -> Result<IDWriteTextFormat> {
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

    fn width(&self, font: &IDWriteTextFormat, text: &str) -> Result<i32> {
        let layout = self.layout(font, text, 16384, 1024)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics)?;
        }
        Ok(metrics.width.ceil() as i32)
    }

    fn text(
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

    fn fill(&self, rect: Rect, radius: i32, color: &str, alpha: f32) {
        if rect.is_empty() {
            return;
        }
        let r = self.px(radius) as f32;
        unsafe {
            self.brush.SetColor(&parse_color(color, alpha));
            self.g.context.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: d2_rect(rect), radiusX: r, radiusY: r },
                &self.brush,
            );
        }
    }

    // Use the same stroke weight as the large type on the other keycaps.
    fn arrow(&self, rect: Rect, ink: &str, dx: f32, dy: f32) {
        let center = rect.center();
        let point = |x: f32, y: f32| Vector2 {
            x: center.x as f32 + (dx * x - dy * y) * self.scale,
            y: center.y as f32 + (dy * x + dx * y) * self.scale,
        };
        let stroke = 3.6 * self.scale;
        unsafe {
            self.brush.SetColor(&parse_color(ink, 1.));
            let line = |from, to| self.g.context.DrawLine(from, to, &self.brush, stroke, None);
            line(point(-14., 0.), point(12., 0.));
            for side in [-1., 1.] {
                line(point(3., side * 9.5), point(13.75, -side * 1.25));
            }
        }
    }

    fn outline(&self, rect: Rect, radius: i32, color: &str, alpha: f32) {
        let stroke = self.scale.max(1.);
        let half = stroke * 0.5;
        let r = self.px(radius) as f32 - half;
        let mut area = d2_rect(rect);
        area.left += half;
        area.top += half;
        area.right -= half;
        area.bottom -= half;
        unsafe {
            self.brush.SetColor(&parse_color(color, alpha));
            self.g.context.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: area, radiusX: r, radiusY: r },
                &self.brush,
                stroke,
                None,
            );
        }
    }
}

pub(super) struct FlashLayout {
    pub size: Size,
    scale: f32,
    caps: Vec<(String, i32)>,
    row_width: i32,
    separator: i32,
}

impl FlashLayout {
    pub fn new(
        g: &Graphics,
        prefs: &Preferences,
        monitor: &Monitor,
        keys: &[String],
        action: &str,
    ) -> Result<Self> {
        let mut scale = monitor.scale as f32;
        let limit = monitor.bounds;
        // Preserve the complete chord on small displays, including wide key
        // names such as Backspace. Only a long user-supplied name may elide.
        loop {
            let p = Paint::new(g, prefs, scale)?;
            let key = p.font(28., Face::Key)?;
            let caption = p.font(27., Face::Strong)?;
            let separator = p.px(50);
            let mut caps = Vec::with_capacity(keys.len());
            let mut row_width = 0;
            for text in keys {
                let width = (p.width(&key, text)? + p.px(38)).max(p.px(68));
                if !caps.is_empty() {
                    row_width += separator;
                }
                row_width += width;
                caps.push((text.clone(), width));
            }
            let required = row_width + p.px(48);
            let height = p.px(170);
            let fit = (limit.width as f32 / required.max(1) as f32)
                .min(limit.height as f32 / height.max(1) as f32);
            if fit < 1. && scale > 0.5 {
                scale = (scale * fit * 0.98).max(0.5);
                continue;
            }
            let width =
                (row_width + p.px(94)).max((p.width(&caption, action)? + p.px(72)).min(p.px(640)));
            return Ok(Self {
                size: Size {
                    width: width.min(limit.width).max(1),
                    height: height.min(limit.height).max(1),
                },
                scale,
                caps,
                row_width,
                separator,
            });
        }
    }

    pub fn draw(&self, g: &Graphics, prefs: &Preferences, action: &str) -> Result<()> {
        let p = Paint::new(g, prefs, self.scale)?;
        let c = &p.colors;
        let px = |n| p.px(n);
        let panel = Rect::new(0, 0, self.size.width, self.size.height);
        p.fill(panel, 26, c.surface, if prefs.transparency && !prefs.contrast { 0.94 } else { 1. });
        p.outline(panel, 26, c.edge, 1.);
        let key = p.font(28., Face::Key)?;
        let caption = p.font(27., Face::Strong)?;
        let mut x = (panel.width - self.row_width) / 2;
        for (i, (text, width)) in self.caps.iter().enumerate() {
            if i > 0 {
                p.text(&key, "+", Rect::new(x, px(25), self.separator, px(62)), c.text, true)?;
                x += self.separator;
            }
            let last = i + 1 == self.caps.len();
            let rect = Rect::new(x, px(25), *width, px(61));
            let (face, ink) = if last { (c.accent, c.on_accent) } else { (c.key, c.on_key) };
            p.fill(
                rect.translated(0, px(5)),
                11,
                if last && !prefs.contrast { "#ad6846" } else { c.shade },
                1.,
            );
            p.fill(rect, 11, face, 1.);
            p.outline(
                rect,
                11,
                if last { c.text } else { c.rim },
                if last && !prefs.contrast { 0.38 } else { 1. },
            );
            match text.as_str() {
                "←" => p.arrow(rect, ink, -1., 0.),
                "→" => p.arrow(rect, ink, 1., 0.),
                "↑" => p.arrow(rect, ink, 0., -1.),
                "↓" => p.arrow(rect, ink, 0., 1.),
                other => p.text(&key, other, rect, ink, true)?,
            }
            x += width;
        }
        p.text(
            &caption,
            action,
            Rect::new(px(18), px(104), panel.width - px(36), px(47)),
            c.text,
            true,
        )
    }
}

pub(super) struct GuideLayout<'a> {
    pub size: Size,
    pub page: usize,
    scale: f32,
    guide: &'a ShortcutGuide,
    columns: Vec<&'a [GuideRow]>,
    count: usize,
    row: i32,
}

impl<'a> GuideLayout<'a> {
    pub fn new(guide: &'a ShortcutGuide, area: Rect, scale: f32, page: usize) -> Self {
        // Two short columns by default. Keep the same frame across pages.
        let scale = scale.min(area.width as f32 / 350.).min(area.height as f32 / 148.).max(0.1);
        let px = |n: i32| (n as f32 * scale).round() as i32;
        let row = px(26).max(1);
        let capacity = ((area.height - px(96)) / row).clamp(2, 10) as usize;
        let columns = guide.columns(capacity);
        let count = if columns.len() > 1 && area.width >= px(710) { 2 } else { 1 };
        let width = px(if count == 2 { 732 } else { 378 }).min(area.width);
        let lines = columns
            .iter()
            .map(|col| {
                col.len() + 1 + col.windows(2).filter(|rows| rows[0].group != rows[1].group).count()
            })
            .max()
            .unwrap_or(1);
        let height = px(96) + lines as i32 * row;
        let page = page.min(columns.len().saturating_sub(1) / count);
        Self { size: Size { width, height }, page, scale, guide, columns, count, row }
    }

    pub fn draw(&self, g: &Graphics, prefs: &Preferences, input: &Input) -> Result<()> {
        let p = Paint::new(g, prefs, self.scale)?;
        let c = &p.colors;
        let px = |n| p.px(n);
        let Size { width, height } = self.size;
        let panel = Rect::new(0, 0, width, height);
        p.fill(panel, 14, c.surface, 1.);
        p.outline(panel, 14, c.edge, 1.);
        let title = p.font(18., Face::Strong)?;
        let label = p.font(14., Face::Regular)?;
        let legend = p.font(13., Face::Regular)?;
        let keys = p.font(13., Face::Strong)?;
        let group = p.font(14., Face::Strong)?;
        let icon = p.font(13., Face::Symbol)?;
        let margin = px(20);
        let accent = if prefs.contrast { c.text } else { c.accent };
        let mut buttons = Buttons {
            header: Rect::new(0, 0, width, px(46)),
            close: Rect::new(width - px(42), px(7), px(32), px(32)),
            ..Default::default()
        };
        let pages = self.columns.len().div_ceil(self.count);
        let mut end = buttons.close.x;
        if pages > 1 {
            let page = format!("{} / {pages}", self.page + 1);
            let page_width = p.width(&keys, &page)? + px(16);
            let next = buttons.close.translated(-px(36), 0);
            let previous = next.translated(-page_width - px(32), 0);
            if self.page > 0 {
                buttons.previous = previous;
            }
            if self.page + 1 < pages {
                buttons.next = next;
            }
            p.text(
                &keys,
                &page,
                Rect::new(previous.right(), next.y, page_width, next.height),
                c.text,
                true,
            )?;
            end = previous.x;
        }
        let heading = if self.guide.status.is_empty() {
            "Moon shortcuts".to_owned()
        } else {
            format!("Shortcuts  ·  {}", self.guide.status)
        };
        p.text(&title, &heading, Rect::new(margin, 0, end - margin, px(46)), c.text, false)?;
        for (hit, rect, glyph) in [
            (Hit::Close, buttons.close, "\u{e711}"),
            (Hit::Previous, buttons.previous, "\u{e76b}"),
            (Hit::Next, buttons.next, "\u{e76c}"),
        ] {
            if rect.is_empty() {
                continue;
            }
            let over = input.hover.get() == Some(hit);
            let pressed = input.pressed.get().is_some_and(|(value, _)| value == hit);
            if over {
                p.fill(rect, 7, if pressed { c.accent } else { c.key }, 1.);
            }
            let ink = if over && pressed {
                c.on_accent
            } else if over {
                c.on_key
            } else {
                c.text
            };
            p.text(&icon, glyph, rect, ink, true)?;
        }
        input.buttons.set(buttons);
        let col_width =
            (width - margin * 2 - if self.count == 2 { px(36) } else { 0 }) / self.count as i32;
        let rule = px(1).max(1);
        let top = px(46);
        let bottom = height - px(42);
        p.fill(Rect::new(margin, bottom, width - margin * 2, rule), 0, c.edge, 1.);
        if self.count == 2 {
            p.fill(Rect::new(width / 2, top + px(4), rule, bottom - top - px(16)), 0, c.edge, 1.);
        }
        if self.columns.is_empty() {
            p.text(
                &label,
                "No shortcuts in this mode",
                Rect::new(margin, top, col_width, self.row),
                c.text,
                false,
            )?;
        }
        for (index, col) in
            self.columns.iter().skip(self.page * self.count).take(self.count).enumerate()
        {
            let left = margin + (col_width + px(36)) * index as i32;
            let mut y = top;
            let mut previous = None;
            for item in *col {
                if previous != Some(item.group) {
                    let section = match item.group {
                        GuideGroup::Windows => "Windows",
                        GuideGroup::Workspaces => "Workspaces",
                        GuideGroup::Moon => "Moon",
                    };
                    p.text(
                        &group,
                        section,
                        Rect::new(left, y, col_width, self.row),
                        accent,
                        false,
                    )?;
                    if let Some(hint) =
                        col.iter().filter(|r| r.group == item.group).find_map(|r| r.hint)
                    {
                        let w = (p.width(&legend, hint)? + px(2))
                            .min(col_width - p.width(&group, section)? - px(12));
                        p.text(
                            &legend,
                            hint,
                            Rect::new(left + col_width - w, y, w, self.row),
                            if prefs.contrast { c.text } else { "#bdb9b6" },
                            false,
                        )?;
                    }
                    previous = Some(item.group);
                    y += self.row;
                }
                let key_width = (p.width(&keys, &item.keys)? + px(16)).min(col_width - px(85));
                let cap =
                    Rect::new(left + col_width - key_width, y + px(2), key_width, self.row - px(4));
                p.text(
                    &label,
                    &item.action,
                    Rect::new(left, y, col_width - key_width - px(10), self.row),
                    c.text,
                    false,
                )?;
                p.fill(cap, 5, c.key, 1.);
                p.outline(cap, 5, c.rim, 1.);
                p.text(&keys, &item.keys, cap, c.on_key, true)?;
                y += self.row;
            }
        }
        if let Some(chord) = &self.guide.emergency {
            let space = p.width(&keys, chord)? + px(4);
            let footer = Rect::new(margin, bottom, width - 2 * margin - space - px(8), px(40));
            p.text(&label, "Emergency restore", footer, c.text, false)?;
            p.text(
                &keys,
                chord,
                Rect::new(width - margin - space, bottom, space, px(40)),
                c.text,
                true,
            )?;
        }
        Ok(())
    }
}

use super::*;
use moon_core::{config::Config, world::WindowInfo};
use panel::{Face, Paint};
use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory2, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
            WICConvertBitmapSource,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::Owned,
};

struct Colors {
    panel: String,
    text: String,
    muted: String,
    edge: String,
    tile: [String; 2],
    accent: String,
    on_focus: String,
}

// Workspace accents can be any user-selected RGB value. Preserve the hue
// where possible, lifting a low-contrast icon and focus ring towards the ink.
fn luminance(rgb: u32) -> f32 {
    let linear = |n: u32| {
        let c = (n & 255) as f32 / 255.;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(rgb >> 16) + 0.7152 * linear(rgb >> 8) + 0.0722 * linear(rgb)
}

fn legible(accent: u32, background: u32, text: u32) -> u32 {
    let base = luminance(background) + 0.05;
    for step in 0..=10u32 {
        let channel =
            |n: u32| (((accent >> n) & 255) * (10 - step) + ((text >> n) & 255) * step) / 10;
        let rgb = (channel(16) << 16) | (channel(8) << 8) | channel(0);
        let ink = luminance(rgb) + 0.05;
        if ink.max(base) / ink.min(base) >= 4.5 {
            return rgb;
        }
    }
    text
}

impl Colors {
    fn new(config: &Config, request: Request, prefs: &Preferences) -> Self {
        if prefs.contrast {
            return Self {
                panel: prefs.window.clone(),
                text: prefs.text.clone(),
                muted: prefs.text.clone(),
                edge: prefs.text.clone(),
                tile: [prefs.window.clone(), prefs.window.clone()],
                accent: prefs.highlight.clone(),
                on_focus: prefs.highlight_text.clone(),
            };
        }
        let color = |name| {
            config.color_for(name, request.system_light.then_some("light")).unwrap_or(0xf0ebe0)
        };
        let hex = |rgb: u32| format!("#{rgb:06x}");
        let panel = color("base");
        let text = color("text");
        let style = &config.workspaces[request.workspace.index()];
        let accent = color(style.color.as_deref().unwrap_or("terracotta"));
        let mut tile = [color("surface1"), color("surface0")];
        if luminance(tile[0]) < luminance(tile[1]) {
            tile.swap(0, 1);
        }
        Self {
            panel: hex(panel),
            text: hex(text),
            muted: hex(legible(color("subtext0"), panel, text)),
            edge: hex(color("overlay0")),
            tile: tile.map(hex),
            accent: hex(legible(accent, panel, text)),
            on_focus: hex(text),
        }
    }
}

impl Layout {
    pub(super) fn paint(&self, g: &Graphics, prefs: &Preferences, world: &World) -> Result<()> {
        let p = Paint::new(g, self.scale)?;
        let c = Colors::new(&world.config, self.request, prefs);
        if self.card.x > 0 {
            for i in 1..=6 {
                p.fill(
                    self.card.translated(0, p.px(2)).outset(p.px(i)),
                    11 + i,
                    "#000000",
                    0.014 * (7 - i) as f32,
                );
            }
        }
        p.fill(self.card, 11, &c.panel, 1.);
        p.outline(self.card, 11, &c.edge, if prefs.contrast { 1. } else { 0.78 });
        self.heading(&p, &c, world, prefs.contrast)?;
        if self.tiles.is_empty() {
            return Ok(());
        }
        let apps = AppArtwork::new(&p)?;
        let surface = border_brush(g, &mut None, &c.tile)?;
        let workspace = &world.workspaces[self.request.workspace.index()];
        for (i, tile) in self.tiles.iter().enumerate() {
            let rect = tile.rect;
            let focused = Some(tile.id) == workspace.focused;
            let ink = if focused { &c.on_focus } else { &c.text };
            let compact = rect.width.min(rect.height) < p.px(20);
            let radius = if compact { 4 } else { 7 };
            let ring = if compact { 1 } else { 2 };
            if tile.floating && !prefs.contrast {
                p.fill(rect.translated(0, p.px(2)), radius, "#000000", 0.24);
            }
            let inner = if focused {
                p.fill(rect, radius, &c.accent, 1.);
                rect.outset(-p.px(ring))
            } else {
                rect
            };
            if !inner.is_empty() && !(focused && prefs.contrast) {
                unsafe {
                    surface.SetStartPoint(Vector2 { x: inner.x as f32, y: inner.y as f32 });
                    surface.SetEndPoint(Vector2 { x: inner.x as f32, y: inner.bottom() as f32 });
                    g.context.FillRoundedRectangle(
                        &p.rounded(inner, if focused { radius - ring } else { radius }),
                        &surface,
                    );
                }
                if focused {
                    p.fill(inner, radius - ring, &c.accent, 0.11);
                } else if rect.width.min(rect.height) > p.px(3) {
                    p.outline(rect, radius, &c.edge, if prefs.contrast { 1. } else { 0.58 });
                }
            }
            let area = label_area(rect, &self.tiles[i + 1..]);
            apps.draw(&p, area, &world.windows[&tile.id].info, ink, prefs.contrast)?;
        }
        Ok(())
    }

    fn heading(&self, p: &Paint, c: &Colors, world: &World, contrast: bool) -> Result<()> {
        let ws = &world.workspaces[self.request.workspace.index()];
        let style = &world.config.workspaces[ws.id.index()];
        let heading = p.font(15., Face::Strong)?;
        let secondary = p.font(12., Face::Regular)?;
        let row = self.header;
        let margin = p.px(15);
        let cell = |x, width| Rect::new(x, row.y, width, row.height);
        let mut start = row.x + margin;
        if let Some(icon) = style.icon.as_deref().filter(|icon| !icon.trim().is_empty()) {
            let extra = icon.chars().skip(1).take(2).count() as i32;
            let bounds = cell(start, p.px(20 + 10 * extra));
            let glyph = text_layout(
                p.g,
                &mut None,
                &mut None,
                icon,
                bounds,
                &world.config.bar.font,
                17. * p.scale,
            )?;
            let color = if contrast { &c.text } else { &c.accent };
            unsafe { p.brush.SetColor(&parse_color(color, 1.)) };
            draw_bar_text(&p.g.context, &glyph, bounds, &p.brush, true)?;
            start = bounds.right() + p.px(8);
        }
        let name = ws.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if name.chars().all(|c| c.is_ascii_digit()) {
            format!("Workspace {name}")
        } else {
            name
        };
        let count = match self.tiles.len() {
            0 => "No windows".to_owned(),
            1 => "1 window".to_owned(),
            n => format!("{n} windows"),
        };
        let mut summary = count;
        let available = row.right() - margin - start;
        if world.active.get(&self.request.monitor) == Some(&ws.id) {
            let current = format!("Current  ·  {summary}");
            if p.width(&secondary, &current)? + p.width(&heading, &title)? + p.px(20) < available {
                summary = current;
            }
        }
        let width = p.width(&secondary, &summary)? + p.px(2);
        if width + p.px(75) > available {
            // The only content on an empty workspace is this header. Preserve
            // its status even on a narrow work area by using a second line.
            let title_area = Rect::new(start, row.y + p.px(5), available, p.px(20));
            let status = Rect::new(start, title_area.bottom(), available, p.px(16));
            p.text(&heading, &title, title_area, &c.text, false)?;
            return p.text(&secondary, &summary, status, &c.muted, false);
        }
        let end = row.right() - margin - width;
        p.text(&heading, &title, cell(start, end - start - p.px(10)), &c.text, false)?;
        p.text(&secondary, &summary, cell(end, width), &c.muted, false)
    }
}

struct AppArtwork {
    icons: Option<IWICImagingFactory>,
    label: IDWriteTextFormat,
    compact: IDWriteTextFormat,
    initial: IDWriteTextFormat,
}

impl AppArtwork {
    fn new(p: &Paint) -> Result<Self> {
        Ok(Self {
            icons: unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_INPROC_SERVER).ok()
            },
            label: p.font(12., Face::Regular)?,
            compact: p.font(10.5, Face::Regular)?,
            initial: p.font(15., Face::Strong)?,
        })
    }

    fn draw(
        &self,
        p: &Paint,
        area: Rect,
        info: &WindowInfo,
        ink: &str,
        contrast: bool,
    ) -> Result<()> {
        let px = |n| p.px(n);
        let name = app_label(&info.process);
        let short = area.height < px(64);
        if area.width < px(16) || area.height < px(12) {
            return Ok(());
        }
        if area.height < px(25) && area.width >= px(48) && !name.is_empty() {
            let label = area.centered(Size { width: area.width - px(14), height: area.height });
            let font = if area.height < px(17) { &self.compact } else { &self.label };
            return p.text(font, name, label, ink, true);
        }
        let (icon, caption) = if short && area.width >= px(83) && !name.is_empty() {
            let side = (area.height - px(8)).min(px(22));
            let gap = px(6);
            let width = (p.width(&self.label, name)? + px(2)).min(area.width - side - gap - px(14));
            let row = area.centered(Size { width: side + gap + width, height: side });
            (
                Rect::new(row.x, row.y, side, side),
                Rect::new(row.x + side + gap, row.y, width, row.height),
            )
        } else {
            let label_height =
                if !short && area.width >= px(54) && !name.is_empty() { px(22) } else { 0 };
            let side = (area.width.min(area.height - label_height) - px(10)).clamp(px(12), px(32));
            let group = area.centered(Size { width: side, height: side + label_height });
            let icon = Rect::new(group.x, group.y, side, side);
            let label = Rect::from_edges(
                area.x + px(6),
                icon.bottom() + px(4),
                area.right() - px(6),
                group.bottom(),
            );
            (icon, label)
        };
        if let Some(bitmap) = self.icons.as_ref().and_then(|factory| app_icon(p.g, factory, info)) {
            unsafe {
                p.g.context.DrawBitmap(
                    &bitmap,
                    Some(&d2_rect(icon)),
                    1.,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
        } else {
            let small = icon.width < px(19);
            if !contrast && !small {
                p.fill(icon, 7, ink, 0.10);
            }
            let letter = name.chars().next().unwrap_or('□').to_uppercase().to_string();
            p.text(if small { &self.label } else { &self.initial }, &letter, icon, ink, true)?;
        }
        p.text(&self.label, name, caption, ink, true)
    }
}

// Native window discovery already supplies a process stem. Keep the label
// path-free even for imported state and never fall back to a document title.
fn app_label(process: &str) -> &str {
    let name = process.rsplit(['\\', '/']).next().unwrap_or_default().trim();
    moon_core::config::executable_stem(name)
}

fn app_icon(g: &Graphics, factory: &IWICImagingFactory, info: &WindowInfo) -> Option<ID2D1Bitmap1> {
    let icon = class_icon(info.id, info.process_id)?;
    unsafe {
        let source = factory.CreateBitmapFromHICON(*icon).ok()?;
        let premultiplied = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &source).ok()?;
        g.context.CreateBitmapFromWicBitmap(&premultiplied, None).ok()
    }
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

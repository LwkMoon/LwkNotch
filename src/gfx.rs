//! Thin drawing layer over Direct2D + DirectWrite.
//! Everything is measured in DIPs; the render target's DPI does the scaling.
//!
//! Frames are drawn on the CPU into a 32-bit bitmap and handed to Windows
//! with UpdateLayeredWindow. This keeps working even when the GPU or its
//! driver is having a bad moment, gives true per-pixel alpha (smooth,
//! anti-aliased edges) and makes fully transparent pixels click-through.
#![allow(dead_code)] // small drawing toolkit; some helpers are for later phases

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    pub const fn white(a: f32) -> Self {
        Self::rgba(1.0, 1.0, 1.0, a)
    }
    pub const fn black(a: f32) -> Self {
        Self::rgba(0.0, 0.0, 0.0, a)
    }
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a: self.a * a, ..self }
    }
    fn d2d(&self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: self.a }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FormatKey {
    size_x10: u32,
    weight: Weight,
    align: Align,
    icon: bool,
    /// Multi-line, top-aligned, word-wrapped.
    wrap: bool,
}

/// A decoded image ready to draw (premultiplied BGRA).
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct Gfx {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1DCRenderTarget>,
    hwnd: HWND,
    /// Memory DC + DIB the frame is drawn into.
    surface: Option<Surface>,
    size: (u32, u32),
    brush: Option<ID2D1SolidColorBrush>,
    formats: RefCell<HashMap<FormatKey, IDWriteTextFormat>>,
    text_font: HSTRING,
    icon_font: HSTRING,
    /// GPU copies of images (album art, clipboard thumbnails), keyed by caller id.
    image_cache: HashMap<u64, ID2D1Bitmap>,
    round_stroke: Option<ID2D1StrokeStyle>,
    dpi: f32,
    /// Drawn in place of white (text, icons, highlights) when the theme has its
    /// own ink, such as LwkMoon's cream.
    pub ink: Option<Color>,
    /// Colours from the screen are drawn as they are, never as ink.
    exact: bool,
}

impl Gfx {
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let text_font = pick_font(&dwrite, &["Segoe UI Variable Text", "Segoe UI"]);
            let icon_font = pick_font(&dwrite, &["Segoe Fluent Icons", "Segoe MDL2 Assets"]);
            Ok(Self {
                factory,
                dwrite,
                target: None,
                hwnd,
                surface: None,
                size: (1, 1),
                brush: None,
                formats: RefCell::new(HashMap::new()),
                text_font,
                icon_font,
                image_cache: HashMap::new(),
                ink: None,
                exact: false,
                round_stroke: None,
                dpi: 96.0,
            })
        }
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        self.dpi = dpi;
        if let Some(t) = &self.target {
            unsafe { t.SetDpi(dpi, dpi) };
        }
    }

    /// Size of the window in pixels.
    pub fn resize(&mut self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        if size != self.size {
            self.size = size;
            self.surface = None;
        }
    }

    fn ensure_surface(&mut self) -> Option<()> {
        if self.surface.is_none() {
            self.surface = Surface::new(self.size.0, self.size.1);
        }
        self.surface.as_ref().map(|_| ())
    }

    fn ensure_target(&mut self) -> Result<()> {
        if self.target.is_some() {
            return Ok(());
        }
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: self.dpi,
                dpiY: self.dpi,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let target = self.factory.CreateDCRenderTarget(&props)?;
            // Text sits on a transparent surface, so ClearType can't be used.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&Color::white(1.0).d2d(), None)?;
            self.target = Some(target);
            self.brush = Some(brush);
            self.image_cache.clear();
        }
        Ok(())
    }

    /// Draw a frame and put it on screen.
    pub fn frame(&mut self, draw: impl FnOnce(&mut Frame)) {
        if self.ensure_target().is_err() || self.ensure_surface().is_none() {
            return;
        }
        let target = self.target.clone().unwrap();
        let (w, h) = self.size;
        let dc = self.surface.as_ref().unwrap().dc;
        unsafe {
            let rc = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            if target.BindDC(dc, &rc).is_err() {
                return;
            }
            target.BeginDraw();
            target.Clear(Some(&Color::black(0.0).d2d()));
            {
                let mut f = Frame { g: self, t: target.clone() };
                draw(&mut f);
            }
            if let Err(e) = target.EndDraw(None, None) {
                log!("EndDraw failed: {e:?}");
                self.target = None;
                self.brush = None;
                self.image_cache.clear();
                return;
            }
            use windows::Win32::Graphics::Gdi::*;
            use windows::Win32::UI::WindowsAndMessaging::*;
            let size = SIZE { cx: w as i32, cy: h as i32 };
            let src = POINT::default();
            let blend =
                BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(self.hwnd, None, None, Some(&size), Some(dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    fn format(&self, size: f32, weight: Weight, align: Align, icon: bool) -> IDWriteTextFormat {
        self.format_ex(size, weight, align, icon, false)
    }

    fn format_ex(&self, size: f32, weight: Weight, align: Align, icon: bool, wrap: bool) -> IDWriteTextFormat {
        let key = FormatKey { size_x10: (size * 10.0) as u32, weight, align, icon, wrap };
        if let Some(f) = self.formats.borrow().get(&key) {
            return f.clone();
        }
        unsafe {
            let w = match weight {
                Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
                Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
            };
            let family = if icon { &self.icon_font } else { &self.text_font };
            let f = self
                .dwrite
                .CreateTextFormat(family, None, w, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
                .expect("text format");
            if wrap {
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            } else {
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            }
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&f) {
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                let _ = f.SetTrimming(&trim, &sign);
            }
            self.formats.borrow_mut().insert(key, f.clone());
            f
        }
    }

    /// Width of a single line of text, in DIPs.
    pub fn measure(&self, text: &str, size: f32, weight: Weight) -> f32 {
        let fmt = self.format(size, weight, Align::Left, false);
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &fmt, 10000.0, 100.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace;
                }
            }
        }
        0.0
    }
}

/// A memory DC with a 32-bit top-down DIB selected into it.
struct Surface {
    dc: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
}

impl Surface {
    fn new(w: u32, h: u32) -> Option<Self> {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap.into());
            Some(Self { dc, bitmap, old })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn pick_font(dwrite: &IDWriteFactory, names: &[&str]) -> HSTRING {
    unsafe {
        let mut coll: Option<IDWriteFontCollection> = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok()
            && let Some(coll) = coll
        {
            for n in names {
                let mut idx = 0u32;
                let mut exists = BOOL(0);
                let h = HSTRING::from(*n);
                if coll.FindFamilyName(&h, &mut idx, &mut exists).is_ok() && exists.as_bool() {
                    return h;
                }
            }
        }
    }
    HSTRING::from(*names.last().unwrap())
}

/// Drawing API available during a frame.
pub struct Frame<'a> {
    g: &'a mut Gfx,
    t: ID2D1DCRenderTarget,
}

impl Frame<'_> {
    /// Draw colours exactly (a picked colour), not white as the theme's ink.
    pub fn exact(&mut self, on: bool) {
        self.g.exact = on;
    }

    fn brush(&self, c: Color) -> &ID2D1SolidColorBrush {
        let c = match self.g.ink {
            Some(ink) if !self.g.exact && c.r >= 1.0 && c.g >= 1.0 && c.b >= 1.0 => ink.with_alpha(c.a),
            _ => c,
        };
        let b = self.g.brush.as_ref().unwrap();
        unsafe { b.SetColor(&c.d2d()) };
        b
    }

    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        unsafe { self.t.FillRectangle(&r.d2d(), self.brush(c)) };
    }

    pub fn fill_round(&mut self, r: Rect, radius: f32, c: Color) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.t.FillRoundedRectangle(&rr, self.brush(c)) };
    }

    pub fn stroke_round(&mut self, r: Rect, radius: f32, c: Color, width: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.t.DrawRoundedRectangle(&rr, self.brush(c), width, None) };
    }

    /// A line with round caps.
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, c: Color, width: f32) {
        unsafe {
            if self.g.round_stroke.is_none() {
                let props = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                };
                self.g.round_stroke = self.g.factory.CreateStrokeStyle(&props, None).ok();
            }
            let style = self.g.round_stroke.clone();
            self.t.DrawLine(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 }, self.brush(c), width, style.as_ref());
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius };
        unsafe { self.t.FillEllipse(&e, self.brush(c)) };
    }

    /// Fill a closed polygon (used for the notch outline).
    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], c: Color) {
        if let Some(geo) = self.polygon(pts, true) {
            unsafe { self.t.FillGeometry(&geo, self.brush(c), None) };
        }
    }

    pub fn stroke_polygon(&mut self, pts: &[(f32, f32)], c: Color, width: f32) {
        if let Some(geo) = self.polygon(pts, true) {
            unsafe { self.t.DrawGeometry(&geo, self.brush(c), width, None) };
        }
    }

    /// Stroke the points without closing them (the notch's rim, which leaves
    /// the screen edge alone).
    pub fn stroke_open(&mut self, pts: &[(f32, f32)], c: Color, width: f32) {
        if let Some(geo) = self.polygon(pts, false) {
            unsafe { self.t.DrawGeometry(&geo, self.brush(c), width, None) };
        }
    }

    fn polygon(&self, pts: &[(f32, f32)], closed: bool) -> Option<ID2D1PathGeometry> {
        if pts.len() < 3 {
            return None;
        }
        unsafe {
            let geo = self.g.factory.CreatePathGeometry().ok()?;
            let sink = geo.Open().ok()?;
            let v: Vec<Vector2> = pts.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
            sink.BeginFigure(v[0], if closed { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            sink.AddLines(&v[1..]);
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close().ok()?;
            Some(geo)
        }
    }

    pub fn text(&mut self, s: &str, r: Rect, size: f32, weight: Weight, align: Align, c: Color) {
        self.draw_text(s, r, size, weight, align, c, false);
    }

    /// Multi-line text wrapped to `r`'s width, starting at its top.
    pub fn text_wrapped(&mut self, s: &str, r: Rect, size: f32, c: Color) {
        if c.a <= 0.003 || s.is_empty() {
            return;
        }
        let fmt = self.g.format_ex(size, Weight::Regular, Align::Left, false, true);
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.t.DrawText(&wide, &fmt, &r.d2d(), self.brush(c), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Where the caret goes after the last character of wrapped text in `r`:
    /// (x, y, line height).
    pub fn caret_after(&self, s: &str, r: Rect, size: f32) -> (f32, f32, f32) {
        let fmt = self.g.format_ex(size, Weight::Regular, Align::Left, false, true);
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.g.dwrite.CreateTextLayout(&wide, &fmt, r.w, 10000.0) {
                let (mut x, mut y) = (0.0f32, 0.0f32);
                let mut m = DWRITE_HIT_TEST_METRICS::default();
                let pos = wide.len().saturating_sub(1) as u32;
                let trailing = !wide.is_empty();
                if layout.HitTestTextPosition(pos, trailing, &mut x, &mut y, &mut m).is_ok() {
                    // A trailing newline puts the caret at the start of the next line.
                    if s.ends_with('\n') {
                        return (r.x, r.y + m.top + m.height, m.height);
                    }
                    return (r.x + x, r.y + m.top, m.height);
                }
            }
        }
        (r.x, r.y, size * 1.3)
    }

    /// Height wrapped text would take at `r`'s width.
    pub fn wrapped_height(&self, s: &str, w: f32, size: f32) -> f32 {
        let fmt = self.g.format_ex(size, Weight::Regular, Align::Left, false, true);
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.g.dwrite.CreateTextLayout(&wide, &fmt, w, 10000.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.height;
                }
            }
        }
        0.0
    }

    /// Draw an icon glyph from Segoe Fluent Icons / MDL2 Assets, centered in `r`.
    pub fn icon(&mut self, glyph: char, r: Rect, size: f32, c: Color) {
        let mut buf = [0u16; 2];
        let s = glyph.encode_utf16(&mut buf);
        let s = String::from_utf16_lossy(s);
        self.draw_text(&s, r, size, Weight::Regular, Align::Center, c, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&mut self, s: &str, r: Rect, size: f32, weight: Weight, align: Align, c: Color, icon: bool) {
        if c.a <= 0.003 || s.is_empty() {
            return;
        }
        let fmt = self.g.format(size, weight, align, icon);
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.t.DrawText(&wide, &fmt, &r.d2d(), self.brush(c), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    pub fn measure(&self, text: &str, size: f32, weight: Weight) -> f32 {
        self.g.measure(text, size, weight)
    }

    /// Same as `image`; separate name for list thumbnails.
    pub fn image_cached(&mut self, id: u64, img: &Image, r: Rect, radius: f32, opacity: f32) {
        self.image(id, img, r, radius, opacity);
    }

    /// Draw an image into `r` with rounded corners. `id` identifies the image
    /// so the GPU copy is reused across frames.
    pub fn image(&mut self, id: u64, img: &Image, r: Rect, radius: f32, opacity: f32) {
        if opacity <= 0.003 || img.width == 0 {
            return;
        }
        // Snap to whole device pixels: an image placed between pixels gets
        // smeared by filtering and looks blurry.
        let s = self.g.dpi / 96.0;
        let snap = |v: f32| (v * s).round() / s;
        let r = Rect::new(snap(r.x), snap(r.y), snap(r.w), snap(r.h));
        unsafe {
            if !self.g.image_cache.contains_key(&id) {
                // Keep the cache small: album art + a screenful of thumbnails.
                if self.g.image_cache.len() >= 48 {
                    self.g.image_cache.clear();
                }
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let Ok(bmp) = self.t.CreateBitmap(
                    D2D_SIZE_U { width: img.width, height: img.height },
                    Some(img.pixels.as_ptr() as _),
                    img.width * 4,
                    &props,
                ) else {
                    return;
                };
                self.g.image_cache.insert(id, bmp);
            }
            let bmp = &self.g.image_cache[&id];
            let Ok(brush) = self.t.CreateBitmapBrush(bmp, None, None) else { return };
            // Map image pixels onto the destination rect.
            let sx = r.w / img.width as f32;
            let sy = r.h / img.height as f32;
            let m = Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: r.x, M32: r.y };
            brush.SetTransform(&m);
            brush.SetOpacity(opacity);
            brush.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            self.t.FillRoundedRectangle(&rr, &brush);
        }
    }

    pub fn push_clip(&mut self, r: Rect) {
        unsafe { self.t.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn pop_clip(&mut self) {
        unsafe { self.t.PopAxisAlignedClip() };
    }
}

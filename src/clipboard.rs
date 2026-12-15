//! Clipboard history: text and images, newest first, pins kept across restarts.
//!
//! Windows tells us when the clipboard changes (WM_CLIPBOARDUPDATE), so
//! nothing runs in between. Content that password managers mark as private
//! (ExcludeClipboardContentFromMonitorProcessing / CanIncludeInClipboardHistory = 0)
//! is never recorded. Images are kept PNG-compressed to stay light.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::core::*;

use crate::gfx::Image;

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const MAX_ITEMS: usize = 25;
const MAX_TEXT: usize = 1 << 20; // 1M chars
const IMAGE_BUDGET: usize = 20 << 20; // 20 MB of PNG data
const THUMB_W: u32 = 64;
const THUMB_H: u32 = 40;

pub enum ClipData {
    Text(String),
    Image { png: Vec<u8> },
}

pub struct Clip {
    pub id: u64,
    pub data: ClipData,
    /// One-line preview for text.
    pub preview: String,
    pub thumb: Option<Arc<Image>>,
    pub time_ms: i64,
    pub pinned: bool,
}

#[derive(Serialize, Deserialize)]
struct PinFile {
    text: Vec<String>,
}

pub struct Clipboard {
    items: Vec<Clip>,
    wic: Option<IWICImagingFactory>,
    fmt_exclude: u32,
    fmt_can_include: u32,
    fmt_ignore: u32,
    /// Bumped on every change (used as a cache key for thumbnails).
    pub version: u64,
}

fn hash_bytes(b: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

fn pins_path() -> std::path::PathBuf {
    crate::settings::dir().join("pins.json")
}

impl Clipboard {
    pub fn new(hwnd: HWND) -> Self {
        unsafe {
            let _ = AddClipboardFormatListener(hwnd);
        }
        let reg = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) };
        let mut c = Self {
            items: Vec::new(),
            wic: unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() },
            fmt_exclude: reg(w!("ExcludeClipboardContentFromMonitorProcessing")),
            fmt_can_include: reg(w!("CanIncludeInClipboardHistory")),
            fmt_ignore: reg(w!("Clipboard Viewer Ignore")),
            version: 0,
        };
        if let Ok(text) = std::fs::read_to_string(pins_path())
            && let Ok(pins) = serde_json::from_str::<PinFile>(&text)
        {
            for t in pins.text.into_iter().rev() {
                c.insert_text(t, true, 0);
            }
        }
        c
    }

    /// Pinned first, then newest first.
    pub fn items(&self) -> &[Clip] {
        &self.items
    }

    fn sort(&mut self) {
        self.items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.time_ms.cmp(&a.time_ms)));
        self.version += 1;
    }

    fn save_pins(&self) {
        let text = self
            .items
            .iter()
            .filter(|c| c.pinned)
            .filter_map(|c| match &c.data {
                ClipData::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        if let Ok(json) = serde_json::to_string_pretty(&PinFile { text }) {
            let _ = std::fs::write(pins_path(), json);
        }
    }

    fn insert_text(&mut self, text: String, pinned: bool, time_ms: i64) {
        let id = hash_bytes(text.as_bytes());
        if let Some(existing) = self.items.iter_mut().find(|c| c.id == id) {
            existing.time_ms = time_ms.max(existing.time_ms);
            existing.pinned |= pinned;
        } else {
            let preview: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
            self.items.push(Clip { id, data: ClipData::Text(text), preview, thumb: None, time_ms, pinned });
        }
    }

    fn trim(&mut self) {
        // Keep pins, plus the newest unpinned items within the limits.
        let mut kept = 0;
        let mut image_bytes = 0;
        self.items.retain(|c| {
            if c.pinned {
                return true;
            }
            kept += 1;
            if let ClipData::Image { png, .. } = &c.data {
                image_bytes += png.len();
                if image_bytes > IMAGE_BUDGET {
                    return false;
                }
            }
            kept <= MAX_ITEMS
        });
    }

    /// Read the clipboard after WM_CLIPBOARDUPDATE. Returns true if the list changed.
    pub fn on_update(&mut self, owner: HWND) -> bool {
        let Some(_guard) = ClipGuard::open(owner) else { return false };
        unsafe {
            if IsClipboardFormatAvailable(self.fmt_exclude).is_ok() || IsClipboardFormatAvailable(self.fmt_ignore).is_ok() {
                return false;
            }
            if IsClipboardFormatAvailable(self.fmt_can_include).is_ok()
                && let Some(bytes) = read_global(self.fmt_can_include)
                && bytes.len() >= 4
                && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
            {
                return false;
            }
        }
        // Copy the raw data out and release the clipboard right away;
        // decoding and compressing happen after, without blocking other apps.
        enum Raw {
            Text(Vec<u8>),
            Dib(Vec<u8>),
        }
        let raw = if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_ok() {
            read_global(CF_UNICODETEXT).map(Raw::Text)
        } else if unsafe { IsClipboardFormatAvailable(CF_DIB) }.is_ok() {
            read_global(CF_DIB).map(Raw::Dib)
        } else {
            None
        };
        drop(_guard);
        let now = crate::usage::now_ms();
        match raw {
            Some(Raw::Text(bytes)) => {
                let wide: Vec<u16> =
                    bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                let mut text = String::from_utf16_lossy(&wide);
                if text.trim().is_empty() {
                    return false;
                }
                if text.len() > MAX_TEXT {
                    text.truncate(text.floor_char_boundary(MAX_TEXT));
                }
                self.insert_text(text, false, now);
            }
            Some(Raw::Dib(dib)) => {
                let Some((w, h, bgra)) = dib_to_bgra(&dib) else { return false };
                let id = hash_bytes(&bgra);
                if let Some(existing) = self.items.iter_mut().find(|c| c.id == id) {
                    existing.time_ms = now;
                } else {
                    let Some(png) = self.wic.as_ref().and_then(|wic| encode_png(wic, w, h, &bgra)) else { return false };
                    let thumb = Some(Arc::new(thumbnail(w, h, &bgra)));
                    self.items.push(Clip {
                        id,
                        data: ClipData::Image { png },
                        preview: format!("Image · {w}×{h}"),
                        thumb,
                        time_ms: now,
                        pinned: false,
                    });
                }
            }
            None => return false,
        }
        self.trim();
        self.sort();
        true
    }

    /// Put an item back on the clipboard.
    pub fn copy(&mut self, index: usize, owner: HWND) -> bool {
        let Some(item) = self.items.get(index) else { return false };
        let payload: Option<(u32, Vec<u8>)> = match &item.data {
            ClipData::Text(t) => {
                let mut bytes: Vec<u8> = t.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect();
                bytes.shrink_to_fit();
                Some((CF_UNICODETEXT, bytes))
            }
            ClipData::Image { png, .. } => {
                self.wic.as_ref().and_then(|wic| decode_png(wic, png)).map(|(w, h, px)| (CF_DIB, bgra_to_dib(w, h, &px)))
            }
        };
        let Some((format, bytes)) = payload else { return false };
        set_data(owner, format, &bytes)
    }

    /// The pixels of an image item (top-down BGRA), to read its text.
    pub fn image_pixels(&self, index: usize) -> Option<(u32, u32, Vec<u8>)> {
        let ClipData::Image { png } = &self.items.get(index)?.data else { return None };
        decode_png(self.wic.as_ref()?, png)
    }

    pub fn toggle_pin(&mut self, index: usize) {
        if let Some(c) = self.items.get_mut(index) {
            c.pinned = !c.pinned;
            if c.time_ms == 0 {
                c.time_ms = crate::usage::now_ms();
            }
        }
        self.trim();
        self.sort();
        self.save_pins();
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            let was_pinned = self.items[index].pinned;
            self.items.remove(index);
            self.version += 1;
            if was_pinned {
                self.save_pins();
            }
        }
    }

    /// Remove everything except pins.
    pub fn clear(&mut self) {
        self.items.retain(|c| c.pinned);
        self.version += 1;
    }
}

/// Replace the clipboard contents with one format.
fn set_data(owner: HWND, format: u32, bytes: &[u8]) -> bool {
    let Some(_guard) = ClipGuard::open(owner) else { return false };
    unsafe {
        if EmptyClipboard().is_err() {
            return false;
        }
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
        let p = GlobalLock(mem);
        if p.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
        let _ = GlobalUnlock(mem);
        SetClipboardData(format, Some(HANDLE(mem.0))).is_ok()
    }
}

/// Put text on the clipboard.
pub fn set_text(owner: HWND, text: &str) -> bool {
    let bytes: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect();
    set_data(owner, CF_UNICODETEXT, &bytes)
}

/// Put a top-down BGRA image on the clipboard.
pub fn set_image(owner: HWND, w: u32, h: u32, px: &[u8]) -> bool {
    set_data(owner, CF_DIB, &bgra_to_dib(w, h, px))
}

/// Encode top-down BGRA as PNG.
pub fn encode_png_bgra(w: u32, h: u32, px: &[u8]) -> Option<Vec<u8>> {
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()? };
    encode_png(&wic, w, h, px)
}

/// Current clipboard text, if any (for pasting into our own fields).
pub fn read_text(owner: HWND) -> Option<String> {
    let _guard = ClipGuard::open(owner)?;
    unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.ok()?;
    let bytes = read_global(CF_UNICODETEXT)?;
    let wide: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    Some(String::from_utf16_lossy(&wide))
}

/// OpenClipboard with a few retries (another app may hold it briefly).
struct ClipGuard;

impl ClipGuard {
    fn open(owner: HWND) -> Option<Self> {
        for _ in 0..8 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(ClipGuard);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        None
    }
}

impl Drop for ClipGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn read_global(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = GetClipboardData(format).ok()?;
        let g = HGLOBAL(h.0);
        let size = GlobalSize(g);
        let p = GlobalLock(g);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p as *const u8, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }
}

/// CF_DIB (24/32-bit) → top-down opaque BGRA.
fn dib_to_bgra(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let rd32 = |o: usize| Some(u32::from_le_bytes(dib.get(o..o + 4)?.try_into().ok()?));
    let rd16 = |o: usize| Some(u16::from_le_bytes(dib.get(o..o + 2)?.try_into().ok()?));
    let header = rd32(0)? as usize;
    let width = rd32(4)? as i32;
    let height = rd32(8)? as i32;
    let bpp = rd16(14)?;
    let compression = rd32(16)?;
    let clr_used = rd32(32)? as usize;
    if width <= 0 || height == 0 || width > 16384 || height.abs() > 16384 || !(bpp == 24 || bpp == 32) {
        return None;
    }
    if compression != 0 && compression != 3 {
        return None; // only BI_RGB / BI_BITFIELDS
    }
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let offset = header + masks + clr_used * 4;
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let stride = (w * bpp as usize / 8 + 3) & !3;
    if dib.len() < offset + stride * h {
        return None;
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_row = if height > 0 { h - 1 - y } else { y };
        let src = &dib[offset + src_row * stride..];
        for x in 0..w {
            let s = x * (bpp as usize / 8);
            let d = (y * w + x) * 4;
            out[d..d + 3].copy_from_slice(&src[s..s + 3]);
            out[d + 3] = 255;
        }
    }
    Some((w as u32, h as u32, out))
}

/// Top-down BGRA → bottom-up 32-bit CF_DIB.
fn bgra_to_dib(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(40 + px.len());
    let push32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    push32(&mut out, 40);
    push32(&mut out, w);
    push32(&mut out, h); // positive = bottom-up, the most compatible layout
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    push32(&mut out, 0); // BI_RGB
    push32(&mut out, w * h * 4);
    push32(&mut out, 2835);
    push32(&mut out, 2835);
    push32(&mut out, 0);
    push32(&mut out, 0);
    let row = (w * 4) as usize;
    for y in (0..h as usize).rev() {
        out.extend_from_slice(&px[y * row..(y + 1) * row]);
    }
    out
}

/// Small preview, aspect-fit into THUMB_W × THUMB_H (premultiplied, opaque).
fn thumbnail(w: u32, h: u32, px: &[u8]) -> Image {
    thumbnail_fit(w, h, px, THUMB_W, THUMB_H)
}

/// Downscaled copy that fits in `max_w × max_h`.
pub fn thumbnail_fit(w: u32, h: u32, px: &[u8], max_w: u32, max_h: u32) -> Image {
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for y in 0..th {
        for x in 0..tw {
            let sx = ((x as f32 + 0.5) / scale) as u32;
            let sy = ((y as f32 + 0.5) / scale) as u32;
            let s = ((sy.min(h - 1) * w + sx.min(w - 1)) * 4) as usize;
            let d = ((y * tw + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&px[s..s + 4]);
        }
    }
    Image { width: tw, height: th, pixels: out }
}

fn encode_png(wic: &IWICImagingFactory, w: u32, h: u32, px: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let bitmap = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, px).ok()?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        frame.WriteSource(&bitmap, std::ptr::null()).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;
        let g = GetHGlobalFromStream(&stream).ok()?;
        let mut pos = 0u64;
        stream.Seek(0, STREAM_SEEK_CUR, Some(&mut pos)).ok()?;
        let p = GlobalLock(g);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p as *const u8, pos as usize).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }
}

fn decode_png(wic: &IWICImagingFactory, png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(png).ok()?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some((w, h, px))
    }
}

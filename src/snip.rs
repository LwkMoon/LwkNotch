//! Quick Snip: screen capture, cropping and saving.
//! The selection overlay itself lives in `app/snip_ui.rs`.

use std::path::PathBuf;

use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A full capture of the virtual screen (all monitors), top-down opaque BGRA.
pub struct Capture {
    /// Screen position of the capture's top-left corner.
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub fn capture_screen() -> Option<Capture> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let result = (|| {
            let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(mem, bmp.into());
            let ok = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
            let mut px = Vec::new();
            if ok && !bits.is_null() {
                px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                for p in px.chunks_exact_mut(4) {
                    p[3] = 255;
                }
            }
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            ok.then_some(Capture { x, y, w: w as u32, h: h as u32, px })
        })();
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}

impl Capture {
    /// Copy out a rectangle (capture coordinates).
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let start = ((row * self.w + x) * 4) as usize;
            out.extend_from_slice(&self.px[start..start + (w * 4) as usize]);
        }
        out
    }
}

/// Pictures\Screenshots (created if missing).
pub fn screenshots_dir() -> PathBuf {
    let base = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KNOWN_FOLDER_FLAG(0), None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                PathBuf::from(s)
            })
            .unwrap_or_else(|| PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Pictures"))
    };
    let dir = base.join("Screenshots");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Save as PNG with a timestamped name; returns the path.
pub fn save_png(w: u32, h: u32, px: &[u8]) -> Option<PathBuf> {
    let png = crate::clipboard::encode_png_bgra(w, h, px)?;
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let name = format!("LwkNotch {:04}-{:02}-{:02} {:02}{:02}{:02}.png", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let path = screenshots_dir().join(name);
    std::fs::write(&path, png).ok()?;
    Some(path)
}

/// Open Explorer with the file selected.
pub fn show_in_folder(path: &std::path::Path) {
    let args = windows::core::HSTRING::from(format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(None, windows::core::w!("open"), windows::core::w!("explorer.exe"), &args, windows::core::PCWSTR::null(), SW_SHOWNORMAL);
    }
}

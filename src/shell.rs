//! Small Windows shell helpers: file/app icons, the file picker, opening things.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::*;

use crate::gfx::Image;

/// The shell's icon (or thumbnail) for a file, folder or app, `size` px square.
pub fn icon(path: &str, size: i32) -> Option<Image> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let hbmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_BIGGERSIZEOK).ok()?;
        let out = bitmap_to_image(hbmp);
        let _ = DeleteObject(hbmp.into());
        out
    }
}

unsafe fn bitmap_to_image(hbmp: HBITMAP) -> Option<Image> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut bi = BITMAPINFO {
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
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        // Bitmaps without alpha come back fully transparent: make them opaque.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
        }
        Some(Image { width: w as u32, height: h as u32, pixels: px })
    }
}

/// "C:\...\Spotify.lnk" → "Spotify".
pub fn display_name(path: &str) -> String {
    let p = std::path::Path::new(path);
    let name = if p.is_dir() { p.file_name() } else { p.file_stem() };
    name.map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string())
}

/// Open a file, folder, app or URL with its default handler.
pub fn open(path: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Show the Open dialog. `filters` are (label, "*.exe;*.lnk") pairs.
pub fn pick_files(owner: HWND, title: &str, filters: &[(&str, &str)], start_dir: Option<&str>, multi: bool) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else { return out };
        let names: Vec<HSTRING> = filters.iter().map(|f| HSTRING::from(f.0)).collect();
        let specs: Vec<HSTRING> = filters.iter().map(|f| HSTRING::from(f.1)).collect();
        let spec: Vec<COMDLG_FILTERSPEC> = names
            .iter()
            .zip(&specs)
            .map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) })
            .collect();
        if !spec.is_empty() {
            let _ = dialog.SetFileTypes(&spec);
        }
        let _ = dialog.SetTitle(&HSTRING::from(title));
        if let Ok(opts) = dialog.GetOptions() {
            let mut o = opts | FOS_FORCEFILESYSTEM | FOS_NODEREFERENCELINKS;
            if multi {
                o |= FOS_ALLOWMULTISELECT;
            }
            let _ = dialog.SetOptions(o);
        }
        if let Some(dir) = start_dir {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        if dialog.Show(Some(owner)).is_err() {
            return out; // cancelled
        }
        let Ok(items) = dialog.GetResults() else { return out };
        let n = items.GetCount().unwrap_or(0);
        for i in 0..n {
            if let Ok(item) = items.GetItemAt(i) {
                if let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(s) = p.to_string() {
                        out.push(s);
                    }
                    CoTaskMemFree(Some(p.0 as _));
                }
            }
        }
    }
    out
}

/// The Start menu's Programs folder (a good place to pick apps from).
pub fn start_menu_programs() -> Option<String> {
    let base = std::env::var("APPDATA").ok()?;
    Some(format!("{base}\\Microsoft\\Windows\\Start Menu\\Programs"))
}

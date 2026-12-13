//! Notification-area (tray) icon and its context menu.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const ICON_ID: u32 = 1;

pub struct Tray {
    hwnd: HWND,
    msg: u32,
    icon: HICON,
}

impl Tray {
    pub fn new(hwnd: HWND, msg: u32) -> Self {
        let icon = make_icon(32);
        let t = Self { hwnd, msg, icon };
        t.add();
        t
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: self.msg,
            hIcon: self.icon,
            ..Default::default()
        };
        let tip: Vec<u16> = "LWK Notch".encode_utf16().collect();
        d.szTip[..tip.len()].copy_from_slice(&tip);
        d
    }

    /// Add the icon (also used again after Explorer restarts).
    pub fn add(&self) {
        unsafe {
            let d = self.data();
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    pub fn remove(&self) {
        unsafe {
            let d = self.data();
            let _ = Shell_NotifyIconW(NIM_DELETE, &d);
        }
    }
}

pub enum Item<'a> {
    Action { id: u32, label: &'a str, checked: bool, enabled: bool },
    Separator,
}

/// Show a popup menu at the cursor; returns the chosen id.
pub fn popup(owner: HWND, items: &[Item]) -> Option<u32> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for it in items {
            match it {
                Item::Action { id, label, checked, enabled } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    let _ = AppendMenuW(menu, flags, *id as usize, &HSTRING::from(*label));
                }
                Item::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, None, owner, None);
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        (cmd.0 != 0).then_some(cmd.0 as u32)
    }
}

/// Draw the app icon (a white notch shape) into an HICON at runtime,
/// so the exe needs no resource files.
fn make_icon(size: i32) -> HICON {
    unsafe {
        let s = size as f32;
        let mut pixels = vec![0u32; (size * size) as usize];
        // Notch body: flush with the top, rounded bottom.
        let (x0, x1, y0, y1, r) = (s * 0.12, s * 0.88, s * 0.22, s * 0.62, s * 0.2);
        const SS: i32 = 4; // supersampling for smooth edges
        for py in 0..size {
            for px in 0..size {
                let mut cover = 0;
                for sy in 0..SS {
                    for sx in 0..SS {
                        let x = px as f32 + (sx as f32 + 0.5) / SS as f32;
                        let y = py as f32 + (sy as f32 + 0.5) / SS as f32;
                        if x < x0 || x > x1 || y < y0 || y > y1 {
                            continue;
                        }
                        // Round only the bottom corners.
                        let cx = if x < x0 + r {
                            x0 + r
                        } else if x > x1 - r {
                            x1 - r
                        } else {
                            x
                        };
                        let cy = if y > y1 - r { y1 - r } else { y };
                        if (x - cx).powi(2) + (y - cy).powi(2) <= r * r {
                            cover += 1;
                        }
                    }
                }
                let a = (cover * 255 / (SS * SS)) as u32;
                // Premultiplied white.
                pixels[(py * size + px) as usize] = (a << 24) | (a << 16) | (a << 8) | a;
            }
        }
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

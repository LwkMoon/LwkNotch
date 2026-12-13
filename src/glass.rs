//! Glass look.
//!
//! Windows 10's blur-behind (SetWindowCompositionAttribute) always blurs the
//! whole window rectangle and ignores the window region, so it can't follow
//! the notch's rounded shape. Glass is therefore drawn as a dark translucent
//! tint with per-pixel alpha, and the system blur is kept switched off.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{BOOL, s, w};

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct CompositionData {
    attribute: u32,
    data: *mut core::ffi::c_void,
    size: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;

type SetWca = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;

/// Let per-pixel alpha from our drawing show through (translucency without blur).
pub fn enable_alpha(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::UI::Controls::MARGINS;
    unsafe {
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
}

/// Turn the blur on or off. Returns false if the OS refused.
pub fn set_blur(hwnd: HWND, enabled: bool) -> bool {
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return false };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
            return false;
        };
        let f: SetWca = core::mem::transmute(f);
        let mut policy = AccentPolicy {
            state: if enabled { ACCENT_ENABLE_BLURBEHIND } else { ACCENT_DISABLED },
            flags: 0,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = CompositionData {
            attribute: WCA_ACCENT_POLICY,
            data: &mut policy as *mut _ as _,
            size: core::mem::size_of::<AccentPolicy>(),
        };
        f(hwnd, &mut data).as_bool()
    }
}

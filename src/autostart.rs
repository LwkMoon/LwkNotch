//! "Start with Windows" via the per-user Run key (no admin needed).

use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("LwkNotch");

fn open() -> Option<HKEY> {
    let mut key = HKEY::default();
    unsafe {
        (RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_READ | KEY_WRITE, &mut key) == ERROR_SUCCESS).then_some(key)
    }
}

pub fn is_enabled() -> bool {
    let Some(key) = open() else { return false };
    unsafe {
        let ok = RegQueryValueExW(key, VALUE, None, None, None, None) == ERROR_SUCCESS;
        let _ = RegCloseKey(key);
        ok
    }
}

pub fn set_enabled(enabled: bool) {
    let Some(key) = open() else { return };
    unsafe {
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().chain(Some(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(key, VALUE, None, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(key, VALUE);
        }
        let _ = RegCloseKey(key);
    }
}

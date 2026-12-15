//! "Start with Windows" via the per-user Run key (no admin needed).

use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("LwkNotch");

fn open() -> Option<HKEY> {
    let mut key = HKEY::default();
    unsafe { (RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_READ | KEY_WRITE, &mut key) == ERROR_SUCCESS).then_some(key) }
}

pub fn is_enabled() -> bool {
    let Some(key) = open() else { return false };
    unsafe {
        let ok = RegQueryValueExW(key, VALUE, None, None, None, None) == ERROR_SUCCESS;
        let _ = RegCloseKey(key);
        ok
    }
}

/// The exe moved (or was installed elsewhere): point "Start with Windows"
/// at this copy. Does nothing when it's off.
pub fn repair() {
    let Some(key) = open() else { return };
    let current = unsafe {
        let mut size = 0u32;
        let ok = RegQueryValueExW(key, VALUE, None, None, None, Some(&mut size)) == ERROR_SUCCESS;
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let value = (ok && RegQueryValueExW(key, VALUE, None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut size)) == ERROR_SUCCESS)
            .then(|| String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string());
        let _ = RegCloseKey(key);
        value
    };
    let (Some(current), Ok(exe)) = (current, std::env::current_exe()) else { return };
    if current.trim_matches('"') != exe.display().to_string() {
        log!("autostart: {current} -> {}", exe.display());
        set_enabled(true);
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

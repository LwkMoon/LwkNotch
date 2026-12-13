//! Microphone / camera "in use" detection.
//!
//! Windows records every app's capability use under
//! HKCU\...\CapabilityAccessManager\ConsentStore. An app is using the device
//! while its `LastUsedTimeStop` is 0. We wait on registry change notifications,
//! so nothing runs until something actually changes.

use std::sync::Mutex;

use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Privacy {
    /// App using the microphone, if any.
    pub mic: Option<String>,
    /// App using the camera, if any.
    pub cam: Option<String>,
}

static STATE: Mutex<Option<Privacy>> = Mutex::new(None);

pub fn current() -> Privacy {
    STATE.lock().unwrap().clone().unwrap_or_default()
}

const ROOT: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore");

pub fn start(hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, ROOT, None, KEY_READ | KEY_NOTIFY, &mut key) != ERROR_SUCCESS {
            return;
        }
        let Ok(event) = CreateEventW(None, false, false, None) else { return };
        loop {
            // Arm the notification before scanning so no change is missed.
            if RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(event), true) != ERROR_SUCCESS {
                break;
            }
            let now = Privacy { mic: in_use(key, "microphone"), cam: in_use(key, "webcam") };
            let changed = {
                let mut s = STATE.lock().unwrap();
                let changed = s.as_ref() != Some(&now);
                *s = Some(now);
                changed
            };
            if changed {
                let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
            }
            WaitForSingleObject(event, INFINITE);
            // Apps write several values at once; settle before rescanning.
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

/// Name of an app currently using `capability`, if any.
fn in_use(root: HKEY, capability: &str) -> Option<String> {
    unsafe {
        let mut cap = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(capability), None, KEY_READ, &mut cap) != ERROR_SUCCESS {
            return None;
        }
        let mut found = None;
        for sub in subkeys(cap) {
            if sub == "NonPackaged" {
                let mut np = HKEY::default();
                if RegOpenKeyExW(cap, w!("NonPackaged"), None, KEY_READ, &mut np) == ERROR_SUCCESS {
                    found = subkeys(np).into_iter().find(|s| active(np, s)).map(|s| friendly(&s));
                    let _ = RegCloseKey(np);
                }
            } else if active(cap, &sub) {
                found = Some(friendly(&sub));
            }
            if found.is_some() {
                break;
            }
        }
        let _ = RegCloseKey(cap);
        found
    }
}

fn subkeys(key: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = [0u16; 512];
    for i in 0.. {
        let mut len = buf.len() as u32;
        let r = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    out
}

fn qword(key: HKEY, sub: &str, name: PCWSTR) -> Option<u64> {
    let mut v = 0u64;
    let mut size = 8u32;
    let r = unsafe { RegGetValueW(key, &HSTRING::from(sub), name, RRF_RT_REG_QWORD, None, Some(&mut v as *mut _ as _), Some(&mut size)) };
    (r == ERROR_SUCCESS).then_some(v)
}

fn active(key: HKEY, sub: &str) -> bool {
    qword(key, sub, w!("LastUsedTimeStop")) == Some(0) && qword(key, sub, w!("LastUsedTimeStart")).unwrap_or(0) != 0
}

/// "C:#Program Files#Discord#Discord.exe" → "Discord",
/// "Microsoft.WindowsCamera_8wekyb3d8bbwe" → "WindowsCamera".
fn friendly(raw: &str) -> String {
    if raw.contains('#') {
        let file = raw.rsplit('#').next().unwrap_or(raw);
        return file.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    }
    let name = raw.split('_').next().unwrap_or(raw);
    name.rsplit('.').next().unwrap_or(name).to_string()
}

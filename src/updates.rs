//! Optional update check against GitHub releases (off by default).
//! At most once a day; nothing is sent but the request itself.

use std::sync::Mutex;

use serde_json::Value;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const API: &str = "https://api.github.com/repos/LwkMoon/LwkNotch/releases/latest";
const DAY_MS: i64 = 86_400_000;

/// (version, release page) of a newer release, if one was found.
static FOUND: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn take_found() -> Option<(String, String)> {
    FOUND.lock().unwrap().take()
}

fn stamp_path() -> std::path::PathBuf {
    crate::settings::dir().join("last-update-check")
}

/// "0.10.2" > "0.9.9"
fn newer(remote: &str, local: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect() };
    parse(remote) > parse(local)
}

pub fn check(hwnd: HWND, msg: u32) {
    let now = crate::usage::now_ms();
    let last: i64 = std::fs::read_to_string(stamp_path()).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    if now - last < DAY_MS {
        return;
    }
    let _ = std::fs::write(stamp_path(), now.to_string());
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let Ok(body) = crate::http::get(API) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&body) else { return };
        let (Some(tag), Some(url)) = (v["tag_name"].as_str(), v["html_url"].as_str()) else { return };
        if newer(tag, env!("CARGO_PKG_VERSION")) {
            *FOUND.lock().unwrap() = Some((tag.trim_start_matches('v').to_string(), url.to_string()));
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::newer("v0.10.0", "0.9.3"));
        assert!(!super::newer("v0.1.0", "0.1.0"));
        assert!(super::newer("1.0.0", "0.99.99"));
    }
}

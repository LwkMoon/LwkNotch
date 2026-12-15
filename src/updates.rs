//! Optional update check against GitHub releases (off by default).
//! At most once a day; nothing is sent but the request itself.

use std::sync::Mutex;

use serde_json::Value;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const API: &str = "https://api.github.com/repos/LwkMoon/LwkNotch/releases/latest";
const DAY_MS: i64 = 86_400_000;

/// wparam of the posted message: a newer release was found.
pub const FOUND_MSG: usize = 0;
/// wparam of the posted message: the one-click update failed.
pub const FAILED_MSG: usize = 1;

/// A newer release.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release page (fallback when installing isn't possible).
    pub page: String,
    /// Installer and its SHA-256 file, when the release has both.
    pub installer: Option<(String, String)>,
}

static FOUND: Mutex<Option<Release>> = Mutex::new(None);

pub fn take_found() -> Option<Release> {
    FOUND.lock().unwrap().take()
}

/// Read the GitHub release JSON.
fn parse_release(v: &Value) -> Option<Release> {
    let tag = v["tag_name"].as_str()?;
    let page = v["html_url"].as_str()?;
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let url = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find(|a| a["name"].as_str().is_some_and(pred)).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string)
    };
    let setup = |n: &str| n.starts_with("LwkNotch-Setup-") && n.ends_with(".exe");
    let installer = url(&setup).zip(url(&|n: &str| n.starts_with("LwkNotch-Setup-") && n.ends_with(".exe.sha256")));
    Some(Release { version: tag.trim_start_matches('v').to_string(), page: page.to_string(), installer })
}

/// Download the installer, check it against the published SHA-256 and run
/// it silently. It closes this app, updates it and starts the new version.
/// On any problem the UI gets FAILED_MSG and opens the release page instead.
pub fn install(release: Release, hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let result = (|| -> std::result::Result<(), String> {
            let (url, sum_url) = release.installer.as_ref().ok_or("no installer")?;
            let want = crate::http::get(sum_url)?.split_whitespace().next().unwrap_or("").to_lowercase();
            let bytes = crate::http::get_bytes(url)?;
            let got = crate::http::sha256_hex(&bytes).ok_or("hash failed")?;
            if want.len() != 64 || got != want {
                return Err(format!("checksum mismatch {got} != {want}"));
            }
            let path = std::env::temp_dir().join(format!("LwkNotch-Setup-{}.exe", release.version));
            std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
            std::process::Command::new(&path)
                .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(e) = result {
            log!("update: {e}");
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(FAILED_MSG), LPARAM(0));
            }
        }
    });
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
        let Some(release) = serde_json::from_str::<Value>(&body).ok().as_ref().and_then(parse_release) else { return };
        if newer(&release.version, env!("CARGO_PKG_VERSION")) {
            *FOUND.lock().unwrap() = Some(release);
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(FOUND_MSG), LPARAM(0));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_installer_assets() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"v0.2.0","html_url":"https://example.com/r","assets":[
                {"name":"lwknotch.exe","browser_download_url":"https://example.com/lwknotch.exe"},
                {"name":"LwkNotch-Setup-0.2.0.exe","browser_download_url":"https://example.com/setup.exe"},
                {"name":"LwkNotch-Setup-0.2.0.exe.sha256","browser_download_url":"https://example.com/setup.sha256"}]}"#,
        )
        .unwrap();
        let r = super::parse_release(&v).unwrap();
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.installer, Some(("https://example.com/setup.exe".into(), "https://example.com/setup.sha256".into())));
        let old: serde_json::Value =
            serde_json::from_str(r#"{"tag_name":"v0.1.0","html_url":"https://example.com/r","assets":[]}"#).unwrap();
        assert_eq!(super::parse_release(&old).unwrap().installer, None);
    }

    #[test]
    fn versions() {
        assert!(super::newer("v0.10.0", "0.9.3"));
        assert!(!super::newer("v0.1.0", "0.1.0"));
        assert!(super::newer("1.0.0", "0.99.99"));
    }
}

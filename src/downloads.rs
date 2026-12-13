//! Download progress from the Downloads folder.
//!
//! Browsers write an in-progress file (Chrome/Edge/Brave/Opera `.crdownload`,
//! Firefox `.part`, …) and rename it when done. We wait on folder change
//! notifications; only while something is downloading do we also wake once a
//! second to measure speed. Browsers don't publish the total size to other
//! apps, so we show size so far and speed rather than a percentage.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::HSTRING;

const PARTIAL: [&str; 6] = ["crdownload", "part", "partial", "download", "opdownload", "!ut"];

#[derive(Clone, Debug)]
pub struct Active {
    pub name: String,
    pub size: u64,
    /// Bytes per second (smoothed).
    pub speed: f64,
}

#[derive(Default)]
struct Shared {
    active: Vec<Active>,
    done: VecDeque<(String, PathBuf)>,
    started: VecDeque<String>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

pub fn active() -> Vec<Active> {
    SHARED.lock().unwrap().as_ref().map(|s| s.active.clone()).unwrap_or_default()
}

/// Finished downloads since the last call: (name, full path).
pub fn take_done() -> Vec<(String, PathBuf)> {
    SHARED.lock().unwrap().as_mut().map(|s| s.done.drain(..).collect()).unwrap_or_default()
}

/// Downloads that just started.
pub fn take_started() -> Vec<String> {
    SHARED.lock().unwrap().as_mut().map(|s| s.started.drain(..).collect()).unwrap_or_default()
}

pub fn downloads_dir() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

fn is_partial(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PARTIAL.iter().any(|ext| lower.ends_with(&format!(".{ext}")))
}

fn ignored(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "desktop.ini" || lower.starts_with("~$") || lower.ends_with(".tmp") || lower.starts_with('.')
}

/// "report.pdf.crdownload" → "report.pdf"; "Unconfirmed 81234.crdownload" → "Starting download…"
fn display_name(name: &str) -> String {
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if stem.starts_with("Unconfirmed ") { "Starting download…".into() } else { stem }
}

/// Real size of a file another app is still writing. The size in the folder
/// listing only updates when the writer closes the file, so ask the file.
fn live_size(path: &Path) -> Option<u64> {
    unsafe {
        let h = CreateFileW(
            &HSTRING::from(path.as_os_str()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;
        let mut size = 0i64;
        let ok = GetFileSizeEx(h, &mut size).is_ok();
        let _ = CloseHandle(h);
        ok.then_some(size as u64)
    }
}

fn scan(dir: &Path) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if ignored(&name) {
                continue;
            }
            if let Ok(m) = e.metadata() {
                if m.is_file() {
                    let size = if is_partial(&name) { live_size(&e.path()).unwrap_or(m.len()) } else { m.len() };
                    out.insert(name, size);
                }
            }
        }
    }
    out
}

pub fn start(hwnd: HWND, msg: u32) {
    let Some(dir) = downloads_dir() else { return };
    *SHARED.lock().unwrap() = Some(Shared::default());
    let target = hwnd.0 as isize;
    std::thread::spawn(move || unsafe {
        let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE) else {
            return;
        };
        let mut known: HashSet<String> = scan(&dir).into_keys().collect();
        let mut partials: HashMap<String, (u64, Instant, f64)> = HashMap::new();
        let post = || {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        };
        loop {
            let timeout = if partials.is_empty() { INFINITE } else { 1000 };
            let r = WaitForSingleObject(h, timeout);
            if r == WAIT_OBJECT_0 {
                // Let a burst of writes settle.
                std::thread::sleep(std::time::Duration::from_millis(250));
                if FindNextChangeNotification(h).is_err() {
                    break;
                }
            } else if r != WAIT_TIMEOUT {
                break;
            }
            let files = scan(&dir);
            let now = Instant::now();
            let mut started = Vec::new();
            let mut next: HashMap<String, (u64, Instant, f64)> = HashMap::new();
            for (name, &size) in files.iter().filter(|(n, _)| is_partial(n)) {
                let entry = match partials.get(name) {
                    Some(&(prev, at, speed)) => {
                        let dt = now.duration_since(at).as_secs_f64().max(0.05);
                        let inst = size.saturating_sub(prev) as f64 / dt;
                        (size, now, speed * 0.6 + inst * 0.4)
                    }
                    None => {
                        if !known.contains(name) {
                            started.push(display_name(name));
                        }
                        (size, now, 0.0)
                    }
                };
                next.insert(name.clone(), entry);
            }
            // New finished files (renamed from a partial, or moved in by a download manager).
            let mut done = Vec::new();
            for (name, &size) in &files {
                if !is_partial(name) && !known.contains(name) && size > 0 {
                    done.push((name.clone(), dir.join(name)));
                }
            }
            known = files.into_keys().collect();
            partials = next;
            let mut active: Vec<Active> = partials
                .iter()
                .map(|(n, &(size, _, speed))| Active { name: display_name(n), size, speed })
                .collect();
            active.sort_by(|a, b| a.name.cmp(&b.name));
            if let Some(s) = SHARED.lock().unwrap().as_mut() {
                s.active = active;
                s.done.extend(done);
                s.started.extend(started);
            }
            post();
        }
    });
}

/// 3_400_000 → "3.4 MB".
pub fn fmt_bytes(n: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{v:.0} {}", UNITS[i]) } else { format!("{v:.1} {}", UNITS[i]) }
}

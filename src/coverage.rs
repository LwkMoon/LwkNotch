//! Decides whether any real app window is covering the notch area.
//! Driven by WinEvent hooks: no polling. Each relevant event just posts a
//! message; the app coalesces them and re-checks with `is_covered`.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);
static LOC_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Install the event hooks. Events are reported by posting `msg` to `hwnd`.
/// Must be called from the thread that runs the message loop.
pub fn install(hwnd: HWND, msg: u32) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg, Ordering::Relaxed);
    // Opening, closing and switching windows all change the foreground window,
    // so system-wide show/hide/destroy hooks (which fire for every tooltip and
    // menu in every app) aren't needed.
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];
    for (a, b) in ranges {
        unsafe {
            SetWinEventHook(a, b, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
    }
    unsafe { track_location(GetForegroundWindow()) };
}

/// Location changes (maximize, restore, snap, drag) are only watched for the
/// foreground window's process, to avoid waking up for every cursor move.
unsafe fn track_location(fg: HWND) {
    unsafe {
        let old = LOC_HOOK.swap(0, Ordering::Relaxed);
        if old != 0 {
            let _ = UnhookWinEvent(HWINEVENTHOOK(old as _));
        }
        if fg.0.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return;
        }
        let h = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(on_event),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        LOC_HOOK.store(h.0 as isize, Ordering::Relaxed);
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    unsafe {
        if hwnd.0.is_null() || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
            return;
        }
        if event == EVENT_SYSTEM_FOREGROUND {
            track_location(hwnd);
        } else if GetAncestor(hwnd, GA_ROOT) != hwnd {
            return; // child control, not a top-level window
        }
        let target = HWND(TARGET.load(Ordering::Relaxed) as _);
        let _ = PostMessageW(Some(target), MSG.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
    }
}

/// Screen-pixel rectangle.
#[derive(Clone, Copy, Debug, Default)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    fn intersects(&self, r: &RECT) -> bool {
        r.left < self.right && r.right > self.left && r.top < self.bottom && r.bottom > self.top
    }
}

struct Scan<'a> {
    area: PxRect,
    own_pid: u32,
    ignored: &'a [String],
    covered: bool,
}

/// True if a real, visible app window overlaps `area`.
pub fn is_covered(area: PxRect, ignored: &[String]) -> bool {
    let mut scan = Scan { area, own_pid: unsafe { GetCurrentProcessId() }, ignored, covered: false };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut scan as *mut Scan as isize));
    }
    scan.covered
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
    unsafe {
        let scan = &mut *(lp.0 as *mut Scan);
        if counts_as_cover(hwnd, scan) {
            scan.covered = true;
            return false.into(); // stop
        }
        true.into()
    }
}

unsafe fn counts_as_cover(hwnd: HWND, scan: &Scan) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rect as *mut _ as _, size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(hwnd, &mut rect);
        }
        if rect.right - rect.left < 2 || rect.bottom - rect.top < 2 || !scan.area.intersects(&rect) {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4).is_ok() && cloaked != 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == scan.own_pid {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        const SHELL: [&str; 7] = [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "NotifyIconOverflowWindow",
            "Windows.UI.Core.CoreWindow",
            "XamlExplorerHostIslandWindow",
        ];
        if SHELL.contains(&class.as_str()) {
            return false;
        }
        if !scan.ignored.is_empty() {
            if let Some(name) = process_name(pid) {
                if scan.ignored.iter().any(|i| i.eq_ignore_ascii_case(&name)) {
                    return false;
                }
            }
        }
        true
    }
}

/// Executable file name (e.g. "chrome.exe") of a process.
pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().map(|s| s.to_string())
    }
}

/// True while the foreground app is truly full screen on the given monitor:
/// an exclusive game, a presentation, a browser in F11 / video full screen, or
/// a borderless full-screen game. Maximized windows don't count.
pub fn fullscreen(monitor: RECT) -> bool {
    if game_mode() {
        return true;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || IsZoomed(fg).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        r.left <= monitor.left && r.top <= monitor.top && r.right >= monitor.right && r.bottom >= monitor.bottom
    }
}

/// True while an exclusive full-screen game or presentation is running.
pub fn game_mode() -> bool {
    unsafe {
        matches!(SHQueryUserNotificationState(), Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
    }
}

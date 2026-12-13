//! Hides Windows 10's own volume / brightness / media pop-up (the box in the
//! top-left corner) so it doesn't show twice.
//!
//! Safety: the pop-up is only *minimized*, never destroyed. A tiny watchdog
//! process waits for LWK Notch to exit, for any reason including a crash, and
//! then restores it, so you can never end up without a volume indicator.

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Find the system OSD host window (exists only after the first volume key press).
pub fn find() -> Option<HWND> {
    unsafe {
        let mut prev: Option<HWND> = None;
        loop {
            let h = FindWindowExW(None, prev, w!("NativeHWNDHost"), w!("")).ok()?;
            if FindWindowExW(Some(h), None, w!("DirectUIHWND"), w!("")).is_ok() {
                return Some(h);
            }
            prev = Some(h);
        }
    }
}

/// Minimized, the OSD can't appear. Returns the window if it was found.
pub fn hide() -> Option<HWND> {
    let h = find()?;
    unsafe {
        let _ = ShowWindow(h, SW_MINIMIZE);
    }
    Some(h)
}

/// Undo `hide`: restore, then hide again so Windows can show it when needed.
pub fn restore() {
    if let Some(h) = find() {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

/// Start the watchdog process (once). It restores the OSD when we exit.
pub fn spawn_watchdog() {
    let Ok(exe) = std::env::current_exe() else { return };
    let pid = std::process::id();
    let _ = std::process::Command::new(exe).arg("--osd-watchdog").arg(pid.to_string()).spawn();
}

/// Entry point of the watchdog process.
pub fn run_watchdog(parent_pid: u32) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) else {
            restore();
            return;
        };
        WaitForSingleObject(h, INFINITE);
        let _ = CloseHandle(h);
        restore();
    }
}

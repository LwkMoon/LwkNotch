#![windows_subsystem = "windows"]
//! LwkNotch: a lightweight Dynamic-Island-style notch for Windows that
//! slides out of the way whenever a window needs the top of the screen.

#[macro_use]
mod log;
mod agent;
mod anim;
mod app;
mod audio;
mod autostart;
mod awake;
mod bluetooth;
mod calendar;
mod clipboard;
mod colour;
mod coverage;
mod downloads;
mod dragdrop;
mod gfx;
mod github;
mod http;
mod media;
mod mic;
mod mixer;
mod mousehook;
mod ocr;
mod osd;
mod power;
mod privacy;
mod radios;
mod settings;
mod shape;
mod shell;
mod snip;
mod theme;
mod tray;
mod updates;
mod usage;
mod weather;
mod wifi;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::core::w;

fn main() {
    // Helper modes (no window, no single-instance lock).
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("hook") => return agent::run_hook(),
        // `lwknotch setup-claude [--remove]`: add or remove the Claude Code hooks.
        Some("setup-claude") => {
            let enable = args.get(2).map(String::as_str) != Some("--remove");
            if let Err(e) = agent::set_hooks(enable) {
                let msg = windows::core::HSTRING::from(format!("Couldn't update Claude Code settings:\n{e}"));
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                        None,
                        &msg,
                        w!("LwkNotch"),
                        windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
                    )
                };
            }
            return;
        }
        // `lwknotch --quit`: close a running notch cleanly (used by the installer).
        Some("--quit") => return quit_running(),
        Some("--osd-watchdog") => {
            if let Some(pid) = args.get(2).and_then(|p| p.parse().ok()) {
                osd::run_watchdog(pid);
            }
            return;
        }
        _ => {}
    }
    unsafe {
        // Only one notch at a time.
        let _mutex = CreateMutexW(None, true, w!("Local\\LwkNotch.SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE (not just COM): needed for drag and drop.
        let _ = windows::Win32::System::Ole::OleInitialize(None);
    }
    if let Err(e) = app::run() {
        let msg = windows::core::HSTRING::from(format!("LwkNotch failed to start:\n{e}"));
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            MessageBoxW(None, &msg, w!("LwkNotch"), MB_ICONERROR);
        }
    }
}

/// Ask a running notch to quit and wait (up to 5 s) until it has.
fn quit_running() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW};
    unsafe {
        let Ok(hwnd) = FindWindowW(app::WINDOW_CLASS, None) else { return };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok();
        let _ = PostMessageW(Some(hwnd), app::WM_APP_QUIT, WPARAM(0), LPARAM(0));
        if let Some(p) = process {
            WaitForSingleObject(p, 5000);
            let _ = windows::Win32::Foundation::CloseHandle(p);
        }
    }
}

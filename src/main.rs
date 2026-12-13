#![windows_subsystem = "windows"]
//! LWK Notch: a lightweight Dynamic-Island-style notch for Windows that
//! slides out of the way whenever a window needs the top of the screen.

#[macro_use]
mod log;
mod agent;
mod anim;
mod app;
mod audio;
mod bluetooth;
mod clipboard;
#[allow(dead_code)] // wired into the notch in the next step
mod downloads;
mod autostart;
mod coverage;
mod gfx;
mod github;
mod glass;
mod media;
mod mousehook;
mod osd;
mod power;
mod privacy;
mod settings;
mod shape;
#[allow(dead_code)]
mod snip;
mod tray;
mod usage;
#[allow(dead_code)]
mod wifi;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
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
                unsafe { windows::Win32::UI::WindowsAndMessaging::MessageBoxW(None, &msg, w!("LWK Notch"), windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING) };
            }
            return;
        }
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
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Err(e) = app::run() {
        let msg = windows::core::HSTRING::from(format!("LWK Notch failed to start:\n{e}"));
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            MessageBoxW(None, &msg, w!("LWK Notch"), MB_ICONERROR);
        }
    }
}

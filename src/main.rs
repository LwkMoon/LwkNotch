#![windows_subsystem = "windows"]
//! LWK Notch: a lightweight Dynamic-Island-style notch for Windows that
//! slides out of the way whenever a window needs the top of the screen.

#[macro_use]
mod log;
mod anim;
mod app;
mod autostart;
mod coverage;
mod gfx;
mod glass;
mod media;
mod mousehook;
mod settings;
mod shape;
mod tray;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::core::w;

fn main() {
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

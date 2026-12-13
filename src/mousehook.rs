//! Detects the cursor resting on the very top pixel row inside the trigger zone.
//!
//! A low-level mouse hook runs on its own tiny thread so it can never be slowed
//! down by drawing. It is only installed while the notch is hidden, and it does
//! nothing but compare a few integers and post a message when the state changes.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);

static ZONE_LEFT: AtomicI32 = AtomicI32::new(0);
static ZONE_RIGHT: AtomicI32 = AtomicI32::new(0);
static ZONE_TOP: AtomicI32 = AtomicI32::new(0);
static IN_ZONE: AtomicBool = AtomicBool::new(false);
static KEY_MSG: AtomicU32 = AtomicU32::new(0);

/// wparam values of the posted message.
pub const EDGE_LEAVE: usize = 0;
pub const EDGE_ENTER: usize = 1;
pub const EDGE_CLICK: usize = 2;

const CMD_INSTALL: u32 = WM_USER + 1;
const CMD_REMOVE: u32 = WM_USER + 2;

/// `key_msg` (if non-zero) is posted when Caps Lock is released.
pub fn start(hwnd: HWND, msg: u32, key_msg: u32) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg, Ordering::Relaxed);
    KEY_MSG.store(key_msg, Ordering::Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let mut m = MSG::default();
        // Create the message queue before announcing the thread id.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let _ = tx.send(GetCurrentThreadId());
        let mut hook: Option<HHOOK> = None;
        // The keyboard hook only looks at Caps Lock; every other key passes straight through.
        let _kb = (key_msg != 0).then(|| SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), None, 0).ok());
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                CMD_INSTALL if hook.is_none() => {
                    hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), None, 0).ok();
                    log!("mouse hook installed: {}", hook.is_some());
                }
                CMD_REMOVE => {
                    if hook.is_some() {
                        log!("mouse hook removed");
                    }
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    IN_ZONE.store(false, Ordering::Relaxed);
                }
                _ => {}
            }
        }
    });
    if let Ok(id) = rx.recv() {
        THREAD.store(id, Ordering::Relaxed);
    }
}

/// Set the trigger zone in screen pixels: x range and the top row's y.
pub fn set_zone(left: i32, right: i32, top: i32) {
    ZONE_LEFT.store(left, Ordering::Relaxed);
    ZONE_RIGHT.store(right, Ordering::Relaxed);
    ZONE_TOP.store(top, Ordering::Relaxed);
}

pub fn set_active(active: bool) {
    let t = THREAD.load(Ordering::Relaxed);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, if active { CMD_INSTALL } else { CMD_REMOVE }, WPARAM(0), LPARAM(0));
        }
    }
}

fn post(kind: usize) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as _);
    unsafe {
        let _ = PostMessageW(Some(target), MSG.load(Ordering::Relaxed), WPARAM(kind), LPARAM(0));
    }
}

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let msg = wp.0 as u32;
            if msg == WM_MOUSEMOVE {
                let p = info.pt;
                let inside = p.y <= ZONE_TOP.load(Ordering::Relaxed)
                    && p.x >= ZONE_LEFT.load(Ordering::Relaxed)
                    && p.x < ZONE_RIGHT.load(Ordering::Relaxed);
                if inside != IN_ZONE.swap(inside, Ordering::Relaxed) {
                    post(if inside { EDGE_ENTER } else { EDGE_LEAVE });
                }
            } else if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) && IN_ZONE.load(Ordering::Relaxed) {
                post(EDGE_CLICK);
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn key_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && (wp.0 as u32 == WM_KEYUP || wp.0 as u32 == WM_SYSKEYUP) {
            let info = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            if info.vkCode == 0x14 {
                // VK_CAPITAL
                let target = HWND(TARGET.load(Ordering::Relaxed) as _);
                let _ = PostMessageW(Some(target), KEY_MSG.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

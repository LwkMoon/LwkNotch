//! Wi-Fi status (network name and signal) via the WLAN API.
//! Windows calls us on connect, disconnect and signal changes; no polling.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Wifi {
    /// A Wi-Fi adapter exists on this machine.
    pub present: bool,
    pub connected: bool,
    pub ssid: String,
    /// 0..100
    pub signal: u32,
}

static STATE: Mutex<Wifi> = Mutex::new(Wifi { present: false, connected: false, ssid: String::new(), signal: 0 });
static HANDLE_: AtomicIsize = AtomicIsize::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);

/// wparam of the posted message: 1 = connected/disconnected, 0 = other change.
pub const CHANGED_CONNECTION: usize = 1;

pub fn current() -> Wifi {
    STATE.lock().unwrap().clone()
}

pub fn start(hwnd: HWND, msg: u32) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg, Ordering::Relaxed);
    unsafe {
        let mut version = 0u32;
        let mut h = HANDLE::default();
        if WlanOpenHandle(2, None, &mut version, &mut h) != 0 {
            return; // no WLAN service (desktop without Wi-Fi)
        }
        HANDLE_.store(h.0 as isize, Ordering::Relaxed);
        *STATE.lock().unwrap() = query(h);
        WlanRegisterNotification(h, WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM, true, Some(on_notify), None, None, None);
    }
}

unsafe extern "system" fn on_notify(data: *mut L2_NOTIFICATION_DATA, _: *mut core::ffi::c_void) {
    unsafe {
        let Some(d) = data.as_ref() else { return };
        let acm = d.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM;
        let code = d.NotificationCode as i32;
        let relevant = (acm && (code == wlan_notification_acm_connection_complete.0 || code == wlan_notification_acm_disconnected.0))
            || (d.NotificationSource == WLAN_NOTIFICATION_SOURCE_MSM && code == wlan_notification_msm_signal_quality_change.0);
        if !relevant {
            return;
        }
        let now = query(HANDLE(HANDLE_.load(Ordering::Relaxed) as _));
        let kind = {
            let mut s = STATE.lock().unwrap();
            if *s == now {
                return;
            }
            let kind = if s.connected != now.connected || s.ssid != now.ssid { CHANGED_CONNECTION } else { 0 };
            *s = now;
            kind
        };
        let _ = PostMessageW(Some(HWND(TARGET.load(Ordering::Relaxed) as _)), MSG.load(Ordering::Relaxed), WPARAM(kind), LPARAM(0));
    }
}

fn query(h: HANDLE) -> Wifi {
    let mut out = Wifi::default();
    unsafe {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() {
            return out;
        }
        let n = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
        out.present = n > 0;
        for info in items {
            if info.isState != wlan_interface_state_connected {
                continue;
            }
            let mut size = 0u32;
            let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
            if WlanQueryInterface(h, &info.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == 0
                && !data.is_null()
            {
                let attrs = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                let ssid = &attrs.wlanAssociationAttributes.dot11Ssid;
                out.connected = true;
                out.ssid = String::from_utf8_lossy(&ssid.ucSSID[..(ssid.uSSIDLength as usize).min(32)]).into_owned();
                out.signal = attrs.wlanAssociationAttributes.wlanSignalQuality.min(100);
                WlanFreeMemory(data);
                break;
            }
        }
        WlanFreeMemory(list as _);
    }
    out
}

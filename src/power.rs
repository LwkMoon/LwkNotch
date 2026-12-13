//! Brightness, AC power and battery level, via power-setting notifications.
//! Windows sends WM_POWERBROADCAST to our window when these change.

use windows::Win32::Foundation::*;
use windows::Win32::System::Power::*;
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
use windows::core::GUID;

const GUID_ACDC_POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
const GUID_BATTERY_PERCENTAGE_REMAINING: GUID = GUID::from_u128(0xa7ad8041_b45a_4cae_87a3_eecbb468a9e1);
const GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS: GUID = GUID::from_u128(0x8ffee2c6_2d01_46be_adb9_398addc5b4ff);

#[derive(Debug, Clone, Copy)]
pub enum Power {
    /// true = plugged in.
    Ac(bool),
    BatteryPercent(u32),
    Brightness(u32),
}

pub fn register(hwnd: HWND) {
    for guid in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS] {
        unsafe {
            let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }
}

/// Decode the lParam of WM_POWERBROADCAST / PBT_POWERSETTINGCHANGE.
pub fn decode(lp: LPARAM) -> Option<Power> {
    unsafe {
        let s = (lp.0 as *const POWERBROADCAST_SETTING).as_ref()?;
        if s.DataLength < 4 {
            return None;
        }
        let v = std::ptr::read_unaligned(s.Data.as_ptr() as *const u32);
        match s.PowerSetting {
            g if g == GUID_ACDC_POWER_SOURCE => Some(Power::Ac(v == 0)),
            g if g == GUID_BATTERY_PERCENTAGE_REMAINING => Some(Power::BatteryPercent(v)),
            g if g == GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS => Some(Power::Brightness(v)),
            _ => None,
        }
    }
}

/// True if this machine has a battery at all.
pub fn has_battery() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.BatteryFlag != 128 && s.BatteryFlag != 255 }
}

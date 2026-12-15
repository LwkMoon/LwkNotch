//! Microphone mute: a toggle for the default recording device and a watcher
//! that reports when it gets muted or unmuted (from anywhere). Event-driven.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};

use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);
static MUTED: AtomicBool = AtomicBool::new(false);
static PRESENT: AtomicBool = AtomicBool::new(false);

/// (there is a microphone, it is muted)
pub fn state() -> (bool, bool) {
    (PRESENT.load(Ordering::Relaxed), MUTED.load(Ordering::Relaxed))
}

fn post() {
    unsafe {
        let _ = PostMessageW(Some(HWND(TARGET.load(Ordering::Relaxed) as _)), MSG.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct MuteCallback;

impl IAudioEndpointVolumeCallback_Impl for MuteCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(d) = unsafe { data.as_ref() } {
            // Only mute changes: level changes (auto gain) must not pop up.
            let muted = d.bMuted.as_bool();
            if MUTED.swap(muted, Ordering::Relaxed) != muted {
                post();
            }
        }
        Ok(())
    }
}

/// Rebinds when the default recording device changes.
#[implement(IMMNotificationClient)]
struct DeviceWatcher {
    tx: Sender<()>,
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eCapture && role == eConsole {
            let _ = self.tx.send(());
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

fn default_mic(enumerator: &IMMDeviceEnumerator) -> Option<IAudioEndpointVolume> {
    unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).and_then(|d| d.Activate(CLSCTX_ALL, None)).ok() }
}

/// Mute or unmute the default microphone. The watcher then reports the
/// change. Returns false when there is no microphone.
pub fn toggle() -> bool {
    if !PRESENT.load(Ordering::Relaxed) {
        return false;
    }
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
        if let Some(vol) = default_mic(&enumerator)
            && let Ok(m) = vol.GetMute()
        {
            let _ = vol.SetMute(!m.as_bool(), std::ptr::null());
        }
    });
    true
}

pub fn start(hwnd: HWND, msg: u32) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg, Ordering::Relaxed);
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return;
        };
        let (tx, rx) = channel();
        let watcher: IMMNotificationClient = DeviceWatcher { tx }.into();
        let _ = enumerator.RegisterEndpointNotificationCallback(&watcher);
        let callback: IAudioEndpointVolumeCallback = MuteCallback.into();
        loop {
            let bound = default_mic(&enumerator);
            PRESENT.store(bound.is_some(), Ordering::Relaxed);
            if let Some(vol) = &bound {
                // Store the starting state silently.
                MUTED.store(vol.GetMute().map(|m| m.as_bool()).unwrap_or(false), Ordering::Relaxed);
                let _ = vol.RegisterControlChangeNotify(&callback);
            }
            // Redraw the mute dot for the new device.
            post();
            if rx.recv().is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            while rx.try_recv().is_ok() {}
            if let Some(vol) = bound {
                let _ = vol.UnregisterControlChangeNotify(&callback);
            }
        }
    });
}

/// Is Windows' Focus Assist (Do not disturb) on? Read when a pop-up is about
/// to show, never polled. Uses the same state the Action Center reads.
pub fn focus_assist_on() -> bool {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type QueryWnf = unsafe extern "system" fn(
        name: *const u64,
        type_id: *const core::ffi::c_void,
        scope: *const core::ffi::c_void,
        stamp: *mut u32,
        buffer: *mut core::ffi::c_void,
        size: *mut u32,
    ) -> i32;
    /// WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: 0 off, 1 priority only, 2 alarms only.
    const QUIET_HOURS: u64 = 0x0D83_063E_A3BF_1C75;
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return false };
        let Some(f) = GetProcAddress(ntdll, s!("NtQueryWnfStateData")) else { return false };
        let query: QueryWnf = std::mem::transmute(f);
        let (mut stamp, mut value, mut size) = (0u32, 0u32, 4u32);
        let status = query(&QUIET_HOURS, std::ptr::null(), std::ptr::null(), &mut stamp, &mut value as *mut u32 as *mut _, &mut size);
        status >= 0 && size == 4 && value != 0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn focus_assist_query_does_not_crash() {
        // The value depends on the machine; just make sure the call works.
        let _ = super::focus_assist_on();
    }
}

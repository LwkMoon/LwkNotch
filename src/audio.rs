//! Master volume / mute change notifications for the default output device.
//! Windows calls us when the volume changes; we never poll.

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
static VOLUME: AtomicU32 = AtomicU32::new(0);
static MUTED: AtomicBool = AtomicBool::new(false);
/// Friendly name of the output device after a switch (taken by the UI).
static DEVICE_CHANGED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// wparam of the posted message when the default output device changed.
pub const DEVICE_SWITCH: usize = 1;

pub fn take_device_change() -> Option<String> {
    DEVICE_CHANGED.lock().unwrap().take()
}

pub fn device_name(dev: &IMMDevice) -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let p = PropVariantToStringAlloc(&value).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Current master volume (0..1) and mute state.
pub fn current() -> (f32, bool) {
    (f32::from_bits(VOLUME.load(Ordering::Relaxed)), MUTED.load(Ordering::Relaxed))
}

fn post() {
    unsafe {
        let _ = PostMessageW(Some(HWND(TARGET.load(Ordering::Relaxed) as _)), MSG.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback;

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(d) = unsafe { data.as_ref() } {
            VOLUME.store(d.fMasterVolume.to_bits(), Ordering::Relaxed);
            MUTED.store(d.bMuted.as_bool(), Ordering::Relaxed);
            post();
        }
        Ok(())
    }
}

/// Rebinds to the new default device when the user switches outputs.
#[implement(IMMNotificationClient)]
struct DeviceWatcher {
    tx: Sender<()>,
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            let _ = self.tx.send(());
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// An active output device.
#[derive(Clone, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// Active output devices, the default one marked. Call with COM initialized.
pub fn outputs() -> Vec<Output> {
    unsafe {
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return Vec::new();
        };
        let default_id = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok().and_then(|d| device_id(&d));
        let Ok(list) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return Vec::new() };
        let n = list.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..n {
            let Ok(dev) = list.Item(i) else { continue };
            let (Some(id), Some(name)) = (device_id(&dev), device_name(&dev)) else { continue };
            out.push(Output { default: default_id.as_deref() == Some(id.as_str()), id, name });
        }
        out
    }
}

fn device_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let p = dev.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Windows' own (undocumented but long-stable) interface for picking the
/// default device: what the Sound control panel and every switcher use.
mod policy {
    #![allow(non_snake_case, dead_code)]
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::ERole;
    use windows::core::*;

    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        pub fn GetMixFormat(&self, id: PCWSTR, format: *mut *mut core::ffi::c_void) -> HRESULT;
        pub fn GetDeviceFormat(&self, id: PCWSTR, default: i32, format: *mut *mut core::ffi::c_void) -> HRESULT;
        pub fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        pub fn SetDeviceFormat(&self, id: PCWSTR, endpoint: *mut core::ffi::c_void, mix: *mut core::ffi::c_void) -> HRESULT;
        pub fn GetProcessingPeriod(&self, id: PCWSTR, default: i32, period: *mut i64, min: *mut i64) -> HRESULT;
        pub fn SetProcessingPeriod(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
        pub fn GetShareMode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
        pub fn SetShareMode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
        pub fn GetPropertyValue(&self, id: PCWSTR, fx: i32, key: *const PROPERTYKEY, value: *mut core::ffi::c_void) -> HRESULT;
        pub fn SetPropertyValue(&self, id: PCWSTR, fx: i32, key: *const PROPERTYKEY, value: *mut core::ffi::c_void) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
        pub fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }
}
use policy::IPolicyConfig;

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Make `id` the default output for every role. The device watcher then
/// shows the "Playing on ..." pop-up as usual.
pub fn set_default_output(id: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(policy) = CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) else {
            log!("audio: no policy config");
            return;
        };
        let wide = HSTRING::from(id.as_str());
        for role in [eConsole, eMultimedia, eCommunications] {
            let hr = policy.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role);
            if hr.is_err() {
                log!("audio: switch failed {hr:?}");
            }
        }
    });
}

/// Change the master volume by `delta` (-1..1). The change notification then
/// shows the volume pop-up as usual.
pub fn nudge(delta: f32) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
        let Ok(vol) =
            enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
        else {
            return;
        };
        if let Ok(v) = vol.GetMasterVolumeLevelScalar() {
            let _ = vol.SetMasterVolumeLevelScalar((v + delta).clamp(0.0, 1.0), std::ptr::null());
            if delta > 0.0 && vol.GetMute().is_ok_and(|m| m.as_bool()) {
                let _ = vol.SetMute(false, std::ptr::null());
            }
        }
    });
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
        let callback: IAudioEndpointVolumeCallback = VolumeCallback.into();

        let mut first = true;
        loop {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia);
            if !first && let Some(name) = device.as_ref().ok().and_then(device_name) {
                *DEVICE_CHANGED.lock().unwrap() = Some(name);
                let _ = PostMessageW(
                    Some(HWND(TARGET.load(Ordering::Relaxed) as _)),
                    MSG.load(Ordering::Relaxed),
                    WPARAM(DEVICE_SWITCH),
                    LPARAM(0),
                );
            }
            if first {
                log!("audio: output is {:?}", device.as_ref().ok().and_then(device_name));
            }
            first = false;
            let bound = device.and_then(|dev| dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None));
            if let Ok(vol) = &bound {
                // Store the starting values silently (no pop-up on startup / device switch).
                if let Ok(v) = vol.GetMasterVolumeLevelScalar() {
                    VOLUME.store(v.to_bits(), Ordering::Relaxed);
                }
                if let Ok(m) = vol.GetMute() {
                    MUTED.store(m.as_bool(), Ordering::Relaxed);
                }
                let _ = vol.RegisterControlChangeNotify(&callback);
            }
            if rx.recv().is_err() {
                break;
            }
            // Coalesce bursts of device-change notifications.
            std::thread::sleep(std::time::Duration::from_millis(200));
            while rx.try_recv().is_ok() {}
            if let Ok(vol) = bound {
                let _ = vol.UnregisterControlChangeNotify(&callback);
            }
        }
    });
}

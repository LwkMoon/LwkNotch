//! Bluetooth connect / disconnect events for paired devices (headphones,
//! earbuds, mice, controllers…), via a WinRT DeviceWatcher. Event-driven.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use windows::Devices::Bluetooth::BluetoothDevice;
use windows::Devices::Enumeration::*;
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Win32::Foundation::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;
use windows_collections::{IIterable, IMapView};

const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";

/// (device name, connected) events waiting for the UI.
static EVENTS: Mutex<VecDeque<(String, bool)>> = Mutex::new(VecDeque::new());

/// Names of currently connected devices.
static CONNECTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn connected_devices() -> Vec<String> {
    CONNECTED.lock().unwrap().clone()
}

fn publish(devices: &HashMap<String, (String, bool)>) {
    let mut names: Vec<String> = devices.values().filter(|d| d.1 && !d.0.is_empty()).map(|d| d.0.clone()).collect();
    names.sort();
    *CONNECTED.lock().unwrap() = names;
}

pub fn take_events() -> Vec<(String, bool)> {
    EVENTS.lock().unwrap().drain(..).collect()
}

#[derive(Default)]
struct State {
    /// id → (name, connected)
    devices: HashMap<String, (String, bool)>,
    /// Ignore the initial enumeration: only report real changes.
    ready: bool,
}

fn connected(props: &IMapView<HSTRING, IInspectable>) -> Option<bool> {
    let v = props.Lookup(&HSTRING::from(IS_CONNECTED)).ok()?;
    v.cast::<IReference<bool>>().ok()?.Value().ok()
}

pub fn start(hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let Some(watcher) = (|| -> Result<DeviceWatcher> {
            let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
            let props: IIterable<HSTRING> = vec![HSTRING::from(IS_CONNECTED)].into();
            DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
                &selector,
                &props,
                DeviceInformationKind::AssociationEndpoint,
            )
        })()
        .ok() else {
            return;
        };

        let state = Arc::new(Mutex::new(State::default()));
        let notify = move || unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        };

        let s = state.clone();
        let _ = watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
            if let Some(info) = info.as_ref() {
                let id = info.Id().map(|h| h.to_string()).unwrap_or_default();
                let name = info.Name().map(|h| h.to_string()).unwrap_or_default();
                let conn = info.Properties().ok().and_then(|p| connected(&p)).unwrap_or(false);
                let mut st = s.lock().unwrap();
                st.devices.insert(id, (name, conn));
                publish(&st.devices);
            }
            Ok(())
        }));

        let s = state.clone();
        let _ = watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
            if let Some(upd) = upd.as_ref() {
                let id = upd.Id().map(|h| h.to_string()).unwrap_or_default();
                let Some(conn) = upd.Properties().ok().and_then(|p| connected(&p)) else { return Ok(()) };
                let mut st = s.lock().unwrap();
                let ready = st.ready;
                let changed = match st.devices.get_mut(&id) {
                    Some((name, was)) if *was != conn => {
                        *was = conn;
                        Some(name.clone())
                    }
                    _ => None,
                };
                if let Some(name) = changed {
                    log!("bluetooth: {} connected={}", name, conn);
                    publish(&st.devices);
                    if ready && !name.is_empty() {
                        EVENTS.lock().unwrap().push_back((name, conn));
                        notify();
                    }
                }
            }
            Ok(())
        }));

        let s = state.clone();
        let _ = watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
            let mut st = s.lock().unwrap();
            st.ready = true;
            log!("bluetooth: {} paired devices, {} connected", st.devices.len(), st.devices.values().filter(|d| d.1).count());
            Ok(())
        }));

        if watcher.Start().is_err() {
            return;
        }
        // Keep the watcher alive for the life of the app.
        loop {
            std::thread::park();
        }
    });
}

//! Bluetooth connect / disconnect events for paired devices (headphones,
//! earbuds, mice, controllers…), via a WinRT DeviceWatcher. Event-driven.
//!
//! Battery levels come from a second watcher on the property Windows fills in
//! for hands-free headsets (what Settings → Bluetooth shows). Windows reports
//! every change, so nothing is polled.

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
/// DEVPKEY_Bluetooth_Battery: battery percentage of a hands-free device.
const BATTERY_KEY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// Warn when a device drops to or below these levels.
const LOW_LEVELS: [u8; 2] = [20, 10];

#[derive(Clone, Debug, PartialEq)]
pub enum BtEvent {
    /// A device connected or disconnected (battery if already known).
    Connection { name: String, connected: bool, battery: Option<u8> },
    /// The battery level of a connected device changed; `low` when it just
    /// crossed one of the warning levels.
    Battery { name: String, percent: u8, low: bool },
}

/// Events waiting for the UI.
static EVENTS: Mutex<VecDeque<BtEvent>> = Mutex::new(VecDeque::new());

/// Currently connected devices with their battery level, if known.
static CONNECTED: Mutex<Vec<(String, Option<u8>)>> = Mutex::new(Vec::new());

pub fn connected_devices() -> Vec<(String, Option<u8>)> {
    CONNECTED.lock().unwrap().clone()
}

pub fn take_events() -> Vec<BtEvent> {
    EVENTS.lock().unwrap().drain(..).collect()
}

struct Dev {
    name: String,
    connected: bool,
    /// "7D918DD4C923", to match the battery watcher's devices.
    mac: Option<String>,
}

#[derive(Default)]
struct State {
    /// association endpoint id → device
    devices: HashMap<String, Dev>,
    /// mac → battery percent
    battery: HashMap<String, u8>,
    /// Ignore the initial enumeration: only report real changes.
    ready: bool,
}

impl State {
    fn battery_of(&self, d: &Dev) -> Option<u8> {
        d.mac.as_ref().and_then(|m| self.battery.get(m).copied())
    }

    fn publish(&self) {
        let mut list: Vec<(String, Option<u8>)> =
            self.devices.values().filter(|d| d.connected && !d.name.is_empty()).map(|d| (d.name.clone(), self.battery_of(d))).collect();
        list.sort();
        *CONNECTED.lock().unwrap() = list;
    }
}

/// "Bluetooth#Bluetooth00:1a:7d:da:71:13-7d:91:8d:d4:c9:23" → "7D918DD4C923".
fn mac_from_aep(id: &str) -> Option<String> {
    let mac: String = id.rsplit('-').next()?.chars().filter(|c| *c != ':').collect::<String>().to_uppercase();
    (mac.len() == 12 && mac.chars().all(|c| c.is_ascii_hexdigit())).then_some(mac)
}

/// "BTHENUM\{0000111E-...}_VID&000105D6_PID&000A\8&19ED010B&0&7D918DD4C923_C00000000"
/// → "7D918DD4C923".
fn mac_from_instance(id: &str) -> Option<String> {
    let last = id.rsplit('\\').next()?;
    let part = last.rsplit('&').next()?;
    let mac = part.split('_').next()?.to_uppercase();
    (mac.len() == 12 && mac.chars().all(|c| c.is_ascii_hexdigit())).then_some(mac)
}

/// Did the battery just drop to or below a warning level?
fn crossed_low(old: Option<u8>, new: u8) -> bool {
    match old {
        Some(old) => LOW_LEVELS.iter().any(|&l| old > l && new <= l),
        None => false,
    }
}

fn connected(props: &IMapView<HSTRING, IInspectable>) -> Option<bool> {
    let v = props.Lookup(&HSTRING::from(IS_CONNECTED)).ok()?;
    v.cast::<IReference<bool>>().ok()?.Value().ok()
}

fn battery(props: &IMapView<HSTRING, IInspectable>) -> Option<u8> {
    let v = props.Lookup(&HSTRING::from(BATTERY_KEY)).ok()?;
    v.cast::<IReference<u8>>().ok()?.Value().ok().filter(|p| *p <= 100)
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
                let mac = mac_from_aep(&id);
                st.devices.insert(id, Dev { name, connected: conn, mac });
                st.publish();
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
                    Some(d) if d.connected != conn => {
                        d.connected = conn;
                        Some(d.name.clone())
                    }
                    _ => None,
                };
                if let Some(name) = changed {
                    log!("bluetooth: {} connected={}", name, conn);
                    st.publish();
                    if ready && !name.is_empty() {
                        let battery = if conn { st.devices.get(&id).and_then(|d| st.battery_of(d)) } else { None };
                        EVENTS.lock().unwrap().push_back(BtEvent::Connection { name, connected: conn, battery });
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
            log!("bluetooth: {} paired devices, {} connected", st.devices.len(), st.devices.values().filter(|d| d.connected).count());
            Ok(())
        }));

        if watcher.Start().is_err() {
            return;
        }
        let battery_watcher = watch_battery(state, notify);

        // Keep the watchers alive for the life of the app.
        let _keep = (watcher, battery_watcher);
        loop {
            std::thread::park();
        }
    });
}

/// Watch the devices that report a battery level.
fn watch_battery(state: Arc<Mutex<State>>, notify: impl Fn() + Send + Clone + 'static) -> Option<DeviceWatcher> {
    // Hands-free profile entries (where Windows puts the level), by id prefix.
    let filter = HSTRING::from(r#"System.Devices.DeviceInstanceId:~<"BTHENUM\{0000111E""#);
    let props: IIterable<HSTRING> = vec![HSTRING::from(BATTERY_KEY)].into();
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(&filter, &props, DeviceInformationKind::Device)
        .map_err(|e| log!("bluetooth: battery watcher {e:?}"))
        .ok()?;

    // Shared by Added and Updated: store the level, report changes.
    let on_level = move |id: String, level: Option<u8>| {
        let (Some(mac), Some(pct)) = (mac_from_instance(&id), level) else { return };
        let mut st = state.lock().unwrap();
        let old = st.battery.insert(mac.clone(), pct);
        if old == Some(pct) {
            return;
        }
        log!("bluetooth: battery {mac} {pct}%");
        st.publish();
        let dev = st.devices.values().find(|d| d.connected && d.mac.as_deref() == Some(mac.as_str()));
        if let Some(d) = dev
            && st.ready
            && !d.name.is_empty()
        {
            EVENTS.lock().unwrap().push_back(BtEvent::Battery { name: d.name.clone(), percent: pct, low: crossed_low(old, pct) });
        }
        drop(st);
        notify();
    };

    let f = on_level.clone();
    let _ = watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
        if let Some(info) = info.as_ref() {
            let id = info.Id().map(|h| h.to_string()).unwrap_or_default();
            f(id, info.Properties().ok().and_then(|p| battery(&p)));
        }
        Ok(())
    }));
    let f = on_level;
    let _ = watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
        if let Some(upd) = upd.as_ref() {
            let id = upd.Id().map(|h| h.to_string()).unwrap_or_default();
            f(id, upd.Properties().ok().and_then(|p| battery(&p)));
        }
        Ok(())
    }));
    watcher.Start().map_err(|e| log!("bluetooth: battery watcher start {e:?}")).ok()?;
    Some(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs_match_between_watchers() {
        let aep = "Bluetooth#Bluetooth00:1a:7d:da:71:13-7d:91:8d:d4:c9:23";
        let inst = r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&000105D6_PID&000A\8&19ED010B&0&7D918DD4C923_C00000000";
        assert_eq!(mac_from_aep(aep).as_deref(), Some("7D918DD4C923"));
        assert_eq!(mac_from_instance(inst), mac_from_aep(aep));
        assert_eq!(mac_from_aep("something-else"), None);
        assert_eq!(mac_from_instance(r"USB\VID_1234\5&abc&0&1"), None);
    }

    #[test]
    fn low_battery_only_when_crossing() {
        assert!(crossed_low(Some(21), 20));
        assert!(crossed_low(Some(15), 10));
        assert!(!crossed_low(Some(20), 19));
        assert!(!crossed_low(None, 5));
        assert!(!crossed_low(Some(50), 40));
    }
}

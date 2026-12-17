//! Wi-Fi and Bluetooth on / off (Windows.Devices.Radios), for the header
//! icons. One background thread owns the radios: it is woken only by a
//! click or by Windows reporting that a radio changed, and reports back by
//! posting a window message.

use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::IInspectable;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Wifi,
    Bluetooth,
}

impl Kind {
    fn index(self) -> usize {
        self as usize
    }

    fn radio_kind(self) -> RadioKind {
        match self {
            Kind::Wifi => RadioKind::WiFi,
            Kind::Bluetooth => RadioKind::Bluetooth,
        }
    }
}

/// On (Some(true)), off, or no such radio (None).
static STATE: Mutex<[Option<bool>; 2]> = Mutex::new([None, None]);

enum Cmd {
    Toggle(Kind),
    Refresh,
}

pub struct Radios {
    tx: Sender<Cmd>,
}

impl Radios {
    pub fn start(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel();
        let target = hwnd.0 as isize;
        let events = tx.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            let notify = || unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
            };
            let _ = Radio::RequestAccessAsync().and_then(|op| op.join());
            let radios: Vec<Radio> =
                Radio::GetRadiosAsync().and_then(|op| op.join()).map(|list| list.into_iter().collect()).unwrap_or_default();
            let find = |k: Kind| radios.iter().find(|r| r.Kind().ok() == Some(k.radio_kind()));
            let handler = TypedEventHandler::<Radio, IInspectable>::new(move |_, _| {
                let _ = events.send(Cmd::Refresh);
                Ok(())
            });
            for k in [Kind::Wifi, Kind::Bluetooth] {
                if let Some(r) = find(k) {
                    let _ = r.StateChanged(&handler);
                }
            }
            let refresh = || {
                let mut s = STATE.lock().unwrap();
                for k in [Kind::Wifi, Kind::Bluetooth] {
                    s[k.index()] = find(k).and_then(|r| r.State().ok()).map(|st| st == RadioState::On);
                }
            };
            refresh();
            notify();
            while let Ok(cmd) = rx.recv() {
                if let Cmd::Toggle(k) = cmd
                    && let Some(r) = find(k)
                {
                    let on = r.State().ok() == Some(RadioState::On);
                    let to = if on { RadioState::Off } else { RadioState::On };
                    match r.SetStateAsync(to).and_then(|op| op.join()) {
                        Ok(RadioAccessStatus::Allowed) => {}
                        Ok(status) => log!("radios: {k:?} not changed ({})", status.0),
                        Err(e) => log!("radios: {k:?}: {}", e.message()),
                    }
                }
                refresh();
                notify();
            }
        });
        Self { tx }
    }

    /// Turn the radio on if it's off, off if it's on.
    pub fn toggle(&self, k: Kind) {
        let _ = self.tx.send(Cmd::Toggle(k));
    }
}

/// Whether the radio is on (None when the PC doesn't have one).
pub fn state(k: Kind) -> Option<bool> {
    STATE.lock().unwrap()[k.index()]
}

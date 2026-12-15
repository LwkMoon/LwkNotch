//! Volume mixer: the default output device and every app playing sound on it.
//! Read on demand (when the Sound panel opens, then every couple of seconds
//! while it stays open); nothing runs otherwise.

use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::core::*;

pub struct App {
    /// Display name ("Spotify", "Chrome", "System sounds").
    pub name: String,
    /// Full exe path (for the icon), empty for system sounds.
    pub path: String,
    pub volume: f32,
    pub muted: bool,
    /// All sessions of this app (Chrome can have several).
    controls: Vec<ISimpleAudioVolume>,
}

pub struct Mixer {
    pub device: String,
    pub master: f32,
    pub master_muted: bool,
    endpoint: Option<IAudioEndpointVolume>,
    pub apps: Vec<App>,
}

pub(crate) fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// "C:\...\msedge.exe" → "Edge", "spotify.exe" → "Spotify".
fn pretty_name(path: &str) -> String {
    let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let known = [("msedge", "Edge"), ("chrome", "Chrome"), ("firefox", "Firefox"), ("vlc", "VLC"), ("brave", "Brave"), ("opera", "Opera")];
    if let Some((_, n)) = known.iter().find(|(k, _)| stem.eq_ignore_ascii_case(k)) {
        return n.to_string();
    }
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => stem,
    }
}

impl Mixer {
    /// Read the current state (must be called from a COM thread).
    pub fn read() -> Option<Mixer> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            let name = crate::audio::device_name(&device).unwrap_or_else(|| "Speakers".into());
            let endpoint: Option<IAudioEndpointVolume> = device.Activate(CLSCTX_ALL, None).ok();
            let (master, master_muted) = match &endpoint {
                Some(e) => (e.GetMasterVolumeLevelScalar().unwrap_or(0.0), e.GetMute().map(|m| m.as_bool()).unwrap_or(false)),
                None => (0.0, false),
            };
            let mut apps: Vec<App> = Vec::new();
            if let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                && let Ok(list) = manager.GetSessionEnumerator()
            {
                let n = list.GetCount().unwrap_or(0);
                for i in 0..n {
                    let Ok(ctl) = list.GetSession(i) else { continue };
                    if ctl.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                        continue;
                    }
                    let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                    let Ok(simple) = ctl.cast::<ISimpleAudioVolume>() else { continue };
                    let system = ctl2.IsSystemSoundsSession() == S_OK;
                    let pid = ctl2.GetProcessId().unwrap_or(0);
                    let path = if system { String::new() } else { process_path(pid).unwrap_or_default() };
                    if !system && path.is_empty() {
                        continue;
                    }
                    let name = if system { "System sounds".to_string() } else { pretty_name(&path) };
                    let volume = simple.GetMasterVolume().unwrap_or(1.0);
                    let muted = simple.GetMute().map(|m| m.as_bool()).unwrap_or(false);
                    match apps.iter_mut().find(|a| a.name == name) {
                        Some(a) => a.controls.push(simple),
                        None => apps.push(App { name, path, volume, muted, controls: vec![simple] }),
                    }
                }
            }
            // Apps first (alphabetical), system sounds last.
            apps.sort_by_key(|a| (a.path.is_empty(), a.name.to_lowercase()));
            Some(Mixer { device: name, master, master_muted, endpoint, apps })
        }
    }

    pub fn set_master(&mut self, v: f32) {
        self.master = v.clamp(0.0, 1.0);
        if let Some(e) = &self.endpoint {
            unsafe {
                let _ = e.SetMasterVolumeLevelScalar(self.master, std::ptr::null());
                if self.master_muted && self.master > 0.0 {
                    let _ = e.SetMute(false, std::ptr::null());
                    self.master_muted = false;
                }
            }
        }
    }

    pub fn toggle_master_mute(&mut self) {
        self.master_muted = !self.master_muted;
        if let Some(e) = &self.endpoint {
            unsafe {
                let _ = e.SetMute(self.master_muted, std::ptr::null());
            }
        }
    }

    pub fn set_app(&mut self, i: usize, v: f32) {
        if let Some(a) = self.apps.get_mut(i) {
            a.volume = v.clamp(0.0, 1.0);
            for c in &a.controls {
                unsafe {
                    let _ = c.SetMasterVolume(a.volume, std::ptr::null());
                    if a.muted {
                        let _ = c.SetMute(false, std::ptr::null());
                    }
                }
            }
            a.muted = false;
        }
    }

    pub fn toggle_app_mute(&mut self, i: usize) {
        if let Some(a) = self.apps.get_mut(i) {
            a.muted = !a.muted;
            for c in &a.controls {
                unsafe {
                    let _ = c.SetMute(a.muted, std::ptr::null());
                }
            }
        }
    }
}

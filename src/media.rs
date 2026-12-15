//! Now-playing info and controls via Windows' global media sessions
//! (Spotify, browsers, VLC, Groove... anything that shows in the Windows media flyout).
//!
//! All WinRT work happens on one background thread. It is woken only by media
//! events or commands from the UI, and reports back by posting a window message.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

use crate::gfx::{Color, Image};

#[derive(Clone, Default)]
pub struct MediaInfo {
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Position in seconds at `updated_ft`.
    pub position: f64,
    pub duration: f64,
    /// FILETIME (100 ns ticks) when `position` was measured.
    pub updated_ft: i64,
    pub art: Option<Arc<Image>>,
    /// Changes whenever the artwork changes (cache key for the GPU copy).
    pub art_id: u64,
    /// Dominant color of the artwork, for the visualizer and progress bar.
    pub accent: Option<Color>,
    pub can_prev: bool,
    pub can_next: bool,
    /// The app playing ("Spotify", "Chrome"...), "" if unknown.
    pub source: String,
    /// Its exe, for the icon (None for Store apps or when it can't be found).
    pub source_path: Option<String>,
}

impl MediaInfo {
    /// Current position, extrapolated while playing.
    pub fn position_now(&self) -> f64 {
        if !self.playing || self.duration <= 0.0 {
            return self.position.min(self.duration.max(self.position));
        }
        let elapsed = (now_ft() - self.updated_ft) as f64 / 1e7;
        (self.position + elapsed.max(0.0)).min(self.duration)
    }
}

pub fn now_ft() -> i64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

pub enum Cmd {
    Session,
    Props,
    Playback,
    Toggle,
    Next,
    Prev,
    /// Jump to a position, in seconds.
    Seek(f64),
}

pub struct Media {
    tx: Sender<Cmd>,
    pub info: Arc<Mutex<MediaInfo>>,
}

impl Media {
    pub fn start(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel();
        let info = Arc::new(Mutex::new(MediaInfo::default()));
        let worker = Worker { hwnd: hwnd.0 as isize, msg, info: info.clone(), tx: tx.clone() };
        std::thread::spawn(move || worker.run(rx));
        Self { tx, info }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    pub fn snapshot(&self) -> MediaInfo {
        self.info.lock().unwrap().clone()
    }
}

struct Worker {
    hwnd: isize,
    msg: u32,
    info: Arc<Mutex<MediaInfo>>,
    tx: Sender<Cmd>,
}

struct Bound {
    session: GlobalSystemMediaTransportControlsSession,
    tokens: [i64; 3],
}

impl Worker {
    fn run(self, rx: Receiver<Cmd>) {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let Ok(mgr) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.join()) else {
            return; // Media controls unavailable (very old Windows build).
        };
        let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };

        let _ = mgr.CurrentSessionChanged(&handler(self.tx.clone(), || Cmd::Session));
        let _ = mgr.SessionsChanged(&handler(self.tx.clone(), || Cmd::Session));

        let mut bound: Option<Bound> = None;
        let _ = self.tx.send(Cmd::Session);
        let mut art_counter = 0u64;
        // When the song last changed: its artwork can arrive a moment later.
        let mut title_changed = Instant::now();
        // Extra reads of the play state shortly after our own play / pause /
        // skip, for apps that report the change late. Nothing runs otherwise.
        let mut rechecks: Vec<Instant> = Vec::new();

        loop {
            let first = match rechecks.iter().min() {
                Some(&at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                },
            };
            let now = Instant::now();
            let recheck_due = rechecks.iter().any(|&t| t <= now);
            rechecks.retain(|&t| t > now);
            // Collapse bursts of events into one update.
            let mut cmds: Vec<Cmd> = first.into_iter().collect();
            while let Ok(c) = rx.try_recv() {
                cmds.push(c);
            }
            let mut want_props = false;
            let mut want_playback = recheck_due;
            for c in cmds {
                match c {
                    Cmd::Session => {
                        let current = mgr.GetCurrentSession().ok();
                        let same = match (&bound, &current) {
                            (Some(b), Some(c)) => b.session == *c,
                            (None, None) => true,
                            _ => false,
                        };
                        if !same {
                            if let Some(b) = bound.take() {
                                let _ = b.session.RemoveMediaPropertiesChanged(b.tokens[0]);
                                let _ = b.session.RemovePlaybackInfoChanged(b.tokens[1]);
                                let _ = b.session.RemoveTimelinePropertiesChanged(b.tokens[2]);
                            }
                            let mut info = self.info.lock().unwrap();
                            (info.source, info.source_path) = (String::new(), None);
                            if let Some(s) = current {
                                let aumid = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                                info.source = source_name(&aumid);
                                info.source_path = source_exe(&aumid).and_then(|exe| find_process(&exe));
                                bound = Some(self.bind(s));
                            }
                            // Another app: always load its artwork.
                            title_changed = Instant::now();
                        }
                        want_props = true;
                        want_playback = true;
                    }
                    Cmd::Props => want_props = true,
                    Cmd::Playback => want_playback = true,
                    Cmd::Seek(secs) => {
                        if let Some(b) = &bound {
                            let start = b.session.GetTimelineProperties().and_then(|t| t.StartTime()).map(|t| t.Duration).unwrap_or(0);
                            if let Ok(op) = b.session.TryChangePlaybackPositionAsync(start + (secs * 1e7) as i64) {
                                let _ = op.join();
                            }
                        }
                        want_playback = true;
                    }
                    Cmd::Toggle | Cmd::Next | Cmd::Prev => {
                        if let Some(b) = &bound {
                            let op = match c {
                                Cmd::Toggle => b.session.TryTogglePlayPauseAsync(),
                                Cmd::Next => b.session.TrySkipNextAsync(),
                                _ => b.session.TrySkipPreviousAsync(),
                            };
                            if let Ok(op) = op {
                                let _ = op.join();
                            }
                            let now = Instant::now();
                            rechecks.extend([150, 400, 900, 1800].map(|ms| now + Duration::from_millis(ms)));
                        }
                    }
                }
            }
            if !want_props && !want_playback {
                continue;
            }

            let Some(b) = &bound else {
                *self.info.lock().unwrap() = MediaInfo::default();
                self.notify();
                continue;
            };
            let s = &b.session;
            let mut info = self.info.lock().unwrap().clone();
            info.has_session = true;

            // Play state first: it's quick, and it's what you notice.
            if let Ok(pb) = s.GetPlaybackInfo() {
                info.playing =
                    pb.PlaybackStatus().map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing).unwrap_or(false);
                if let Ok(c) = pb.Controls() {
                    info.can_next = c.IsNextEnabled().unwrap_or(true);
                    info.can_prev = c.IsPreviousEnabled().unwrap_or(true);
                }
            }
            if let Ok(tl) = s.GetTimelineProperties() {
                let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
                info.duration = (end - start).max(0) as f64 / 1e7;
                info.position = (pos - start).max(0) as f64 / 1e7;
                info.updated_ft = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or_else(|_| now_ft());
                // Some apps never refresh LastUpdatedTime while paused.
                if !info.playing || info.updated_ft > now_ft() {
                    info.updated_ft = now_ft();
                }
            }
            *self.info.lock().unwrap() = info.clone();
            self.notify();

            if want_props && let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
                let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                if title != info.title || artist != info.artist {
                    title_changed = Instant::now();
                }
                // Decoding the artwork is the slow part: only when the song
                // changed (its art can follow a moment later), not on every
                // play / pause.
                let new_art = info.art.is_none() || title_changed.elapsed() < Duration::from_secs(5);
                {
                    let mut info = self.info.lock().unwrap();
                    info.title = title;
                    info.artist = artist;
                }
                if new_art {
                    // Show the new title now, the artwork when it's ready.
                    self.notify();
                    let art = wic.as_ref().and_then(|w| p.Thumbnail().ok().and_then(|t| decode_art(w, &t).ok()));
                    art_counter += 1;
                    let mut info = self.info.lock().unwrap();
                    info.art_id = art_counter;
                    info.accent = art.as_ref().map(accent_color);
                    info.art = art.map(Arc::new);
                }
                self.notify();
            }
        }
    }

    fn bind(&self, session: GlobalSystemMediaTransportControlsSession) -> Bound {
        let t0 = session.MediaPropertiesChanged(&handler(self.tx.clone(), || Cmd::Props)).unwrap_or(0);
        let t1 = session.PlaybackInfoChanged(&handler(self.tx.clone(), || Cmd::Playback)).unwrap_or(0);
        let t2 = session.TimelinePropertiesChanged(&handler(self.tx.clone(), || Cmd::Playback)).unwrap_or(0);
        Bound { session, tokens: [t0, t1, t2] }
    }

    fn notify(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as _)), self.msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// The app behind a media session, from its AppUserModelID:
/// "Spotify.exe", "Chrome", "MSEdge", "308046B0AF4A39CB" (Firefox),
/// "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"...
pub fn source_name(aumid: &str) -> String {
    let lower = aumid.to_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("vlc", "VLC"),
        ("zunemusic", "Media Player"),
        ("zunevideo", "Films & TV"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("foobar2000", "foobar2000"),
        ("musicbee", "MusicBee"),
        ("aimp", "AIMP"),
        ("discord", "Discord"),
        ("deezer", "Deezer"),
        ("tidal", "TIDAL"),
        ("youtube", "YouTube Music"),
    ];
    if let Some((_, n)) = known.iter().find(|(k, _)| lower.contains(k)) {
        return n.to_string();
    }
    // "Publisher.AppName_hash!App" → "AppName"; "player.exe" → "Player".
    let base = aumid.split('!').next().unwrap_or("");
    let base = base.split('_').next().unwrap_or(base);
    let base = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base);
    let base = base.rsplit('.').next().unwrap_or(base);
    if base.is_empty() || base.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The exe name to look for, when the session belongs to a desktop app.
fn source_exe(aumid: &str) -> Option<String> {
    let lower = aumid.to_lowercase();
    if lower.contains('!') {
        return None; // Store app
    }
    if lower.ends_with(".exe") {
        return Some(lower.rsplit(['\\', '/']).next().unwrap_or(&lower).to_string());
    }
    Some(match lower.as_str() {
        "308046b0af4a39cb" => "firefox.exe".to_string(),
        s if !s.is_empty() && !s.contains(['.', '\\', ' ']) => format!("{s}.exe"),
        _ => return None,
    })
}

/// Full path of a running process by exe name.
fn find_process(exe: &str) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                if name.eq_ignore_ascii_case(exe)
                    && let Some(p) = crate::mixer::process_path(e.th32ProcessID)
                {
                    found = Some(p);
                    break;
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// An event handler that just forwards a command to the worker.
fn handler<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: Sender<Cmd>, cmd: fn() -> Cmd) -> TypedEventHandler<S, A> {
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(cmd());
        Ok(())
    })
}

const ART_SIZE: u32 = 160;

/// Decode the thumbnail, center-crop it to a square and scale it down.
fn decode_art(wic: &IWICImagingFactory, thumb: &windows::Storage::Streams::IRandomAccessStreamReference) -> Result<Image> {
    unsafe {
        let stream = thumb.OpenReadAsync()?.join()?;
        let istream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let decoder = wic.CreateDecoderFromStream(&istream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(Error::from(E_FAIL));
        }
        let side = w.min(h);
        let clipper = wic.CreateBitmapClipper()?;
        let rc = WICRect { X: ((w - side) / 2) as i32, Y: ((h - side) / 2) as i32, Width: side as i32, Height: side as i32 };
        clipper.Initialize(&frame, &rc)?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&clipper, ART_SIZE, ART_SIZE, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut pixels = vec![0u8; (ART_SIZE * ART_SIZE * 4) as usize];
        conv.CopyPixels(std::ptr::null(), ART_SIZE * 4, &mut pixels)?;
        Ok(Image { width: ART_SIZE, height: ART_SIZE, pixels })
    }
}

/// A vivid version of the artwork's average color.
fn accent_color(img: &Image) -> Color {
    let (mut r, mut g, mut b, mut n) = (0f32, 0f32, 0f32, 0f32);
    for px in img.pixels.as_chunks::<4>().0.iter().step_by(7) {
        let (pb, pg, pr) = (px[0] as f32, px[1] as f32, px[2] as f32);
        let max = pr.max(pg).max(pb);
        let min = pr.min(pg).min(pb);
        // Weight saturated, mid-bright pixels more: they define the "color" of a cover.
        let weight = 0.1 + (max - min) / 255.0;
        if max < 25.0 {
            continue;
        }
        r += pr * weight;
        g += pg * weight;
        b += pb * weight;
        n += weight;
    }
    if n == 0.0 {
        return Color::white(0.9);
    }
    let (r, g, b) = (r / n / 255.0, g / n / 255.0, b / n / 255.0);
    // Push saturation and brightness up so it reads well on dark glass.
    let max = r.max(g).max(b).max(0.001);
    let l = 0.92 / max;
    let mean = (r + g + b) / 3.0;
    let sat = |c: f32| ((mean + (c - mean) * 1.6) * l).clamp(0.25, 1.0);
    Color::rgba(sat(r), sat(g), sat(b), 1.0)
}

#[cfg(test)]
mod tests {
    use super::{source_exe, source_name};

    #[test]
    fn names_from_app_ids() {
        assert_eq!(source_name("Spotify.exe"), "Spotify");
        assert_eq!(source_name("Chrome"), "Chrome");
        assert_eq!(source_name("MSEdge"), "Edge");
        assert_eq!(source_name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(source_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "Media Player");
        assert_eq!(source_name("Contoso.CoolPlayer_abc123!App"), "CoolPlayer");
        assert_eq!(source_name("winamp.exe"), "Winamp");
        assert_eq!(source_name("ABCDEF0123"), "");
        assert_eq!(source_name(""), "");
    }

    #[test]
    fn exe_names() {
        assert_eq!(source_exe("Spotify.exe").as_deref(), Some("spotify.exe"));
        assert_eq!(source_exe("Chrome").as_deref(), Some("chrome.exe"));
        assert_eq!(source_exe("308046B0AF4A39CB").as_deref(), Some("firefox.exe"));
        assert_eq!(source_exe("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), None);
    }
}

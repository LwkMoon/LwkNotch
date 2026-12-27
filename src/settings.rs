//! User settings, stored as JSON in `%APPDATA%\LwkNotch\settings.json`.
//! The file is watched and re-read whenever it is saved.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Blurred, transparent, dark glass.
    Glass,
    /// Solid black. Cheapest to draw.
    Solid,
}

/// Where the accent colour comes from.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AccentSource {
    /// `accent_color`.
    Custom,
    /// The accent picked in Windows' personalization settings.
    Windows,
    /// The colour of the album art while music plays (otherwise `accent_color`).
    Album,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "glass" or "solid".
    pub style: Style,
    /// How dark the glass tint is (0.0 = clear, 1.0 = black).
    pub glass_tint: f32,
    /// Draw the small concave "ears" where the notch meets the screen edge.
    pub ears: bool,

    /// 0 = primary monitor, 1.. = other monitors in system order.
    pub monitor: usize,

    /// Sizes in device-independent pixels (100% scale).
    pub collapsed_width: f32,
    pub collapsed_height: f32,
    pub expanded_width: f32,
    pub expanded_height: f32,

    /// Hide the notch when a window covers it.
    pub auto_hide: bool,
    /// How long the cursor must rest on the top pixel before the notch peeks.
    pub peek_dwell_ms: u32,
    /// Width of the top-edge trigger zone, centered on the notch.
    pub peek_zone_width: f32,
    /// Allow peeking while an exclusive full-screen game or presentation runs.
    pub peek_in_games: bool,
    /// Delay before a peeked notch slides away after the cursor leaves it.
    pub hide_delay_ms: u32,

    /// Hover time before the collapsed notch expands.
    pub hover_expand_delay_ms: u32,
    /// Delay before the expanded notch collapses after the cursor leaves it.
    pub collapse_delay_ms: u32,

    /// Animation speed multiplier (1.0 = default, 2.0 = twice as fast).
    pub animation_speed: f32,

    /// Small animated sound-wave next to the notch while music plays.
    pub show_visualizer: bool,

    /// Process names (e.g. "Rainmeter.exe") whose windows never hide the notch.
    pub ignored_apps: Vec<String>,

    /// Show volume changes in the notch.
    pub volume_hud: bool,
    /// Show brightness changes in the notch.
    pub brightness_hud: bool,
    /// Hide Windows' own volume/brightness pop-up (Windows 10).
    pub hide_system_osd: bool,
    /// How long volume/brightness/status pop-ups stay.
    pub hud_duration_ms: u32,
    /// Charging / unplugged / low-battery pop-ups.
    pub battery_alerts: bool,
    /// Battery level that counts as low.
    pub low_battery_percent: u32,
    /// Caps Lock on/off pop-up.
    pub caps_lock_hud: bool,
    /// Bluetooth connected/disconnected pop-up.
    pub bluetooth_hud: bool,
    /// Mic / camera in-use dots and pop-up.
    pub privacy_indicators: bool,
    /// Claude Code alerts (needs the hooks set up from the tray menu).
    pub agent_alerts: bool,
    /// Also alert when Claude finishes a turn (not only when it needs you).
    pub agent_alert_on_finish: bool,
    /// How long agent alerts stay before sliding away.
    pub agent_alert_duration_ms: u32,

    /// GitHub username for the contributions tab (set it from the notch).
    pub github_username: String,

    /// Wi-Fi connected / disconnected pop-up.
    pub wifi_hud: bool,
    /// Quick Snip button in the notch header.
    pub snip_enabled: bool,
    /// Global shortcut for Quick Snip, e.g. "Alt+Shift+S" ("" = none).
    pub snip_hotkey: String,
    /// Save every snip to Pictures\Screenshots automatically.
    pub snip_auto_save: bool,
    /// Row of app shortcuts on the Home tab.
    pub quick_launch: bool,
    /// Apps (or files/folders) in the quick-launch row.
    pub launchers: Vec<String>,
    /// Download progress and "Downloaded" pop-ups.
    pub downloads: bool,
    /// iCal links (Google / Outlook "secret address") for the Calendar tab.
    pub calendar_urls: Vec<String>,
    /// Focus timer length in minutes.
    pub focus_minutes: u32,
    /// Break length in minutes (Pomodoro).
    pub break_minutes: u32,
    /// Highlight color, e.g. "#D97757" (Claude orange) or "#0A84FF".
    pub accent_color: String,
    /// "custom" (accent_color), "windows" (the Windows accent colour) or
    /// "album" (the album art's colour while music plays).
    pub accent_source: AccentSource,
    /// Colour theme: midnight, lwkmoon, graphite, ocean, forest, rose, sunset, lavender, mono.
    pub theme: String,
    /// Thin accent glow around the notch (pop-ups glow in their own colour).
    pub glow: bool,
    /// Global shortcut to open/close the notch ("" = none).
    pub toggle_hotkey: String,
    /// Mouse wheel over the small notch changes the volume.
    pub scroll_volume: bool,
    /// City for the weather on Home ("" = no weather, nothing is fetched).
    pub weather_city: String,
    /// Show temperatures in °F instead of °C.
    pub weather_fahrenheit: bool,
    /// Look for a newer release on GitHub once a day.
    pub check_updates: bool,
    /// Pop up this many minutes before calendar events (0 = never).
    pub event_reminder_minutes: u32,
    /// Global shortcut that opens the Clipboard tab ("" = none).
    pub clipboard_hotkey: String,
    /// Overall size of the notch (1.0 = normal).
    pub ui_scale: f32,
    /// Global shortcut that mutes / unmutes the microphone ("" = none).
    pub mic_hotkey: String,
    /// Pop-ups stay quiet while Windows' Focus Assist is on (like Quiet mode).
    pub respect_focus_assist: bool,
    /// Global shortcut that turns Keep awake on / off ("" = none).
    pub keep_awake_hotkey: String,
    /// How long Keep awake lasts, in minutes (0 = until turned off).
    pub keep_awake_minutes: u32,
    /// Keep the screen on too, not just the PC.
    pub keep_awake_screen: bool,
    /// Global shortcut for the colour picker ("" = none).
    pub colour_hotkey: String,
    /// How a picked colour is copied: "hex", "rgb" or "hsl".
    pub colour_format: String,
    /// Global shortcut for text from screen ("" = none).
    pub text_hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::Glass,
            glass_tint: 0.86,
            ears: true,
            monitor: 0,
            collapsed_width: 190.0,
            collapsed_height: 32.0,
            expanded_width: 440.0,
            expanded_height: 176.0,
            auto_hide: true,
            peek_dwell_ms: 250,
            peek_zone_width: 300.0,
            peek_in_games: false,
            hide_delay_ms: 450,
            hover_expand_delay_ms: 120,
            collapse_delay_ms: 350,
            animation_speed: 1.0,
            show_visualizer: true,
            ignored_apps: vec![],
            volume_hud: true,
            brightness_hud: true,
            hide_system_osd: true,
            hud_duration_ms: 1600,
            battery_alerts: true,
            low_battery_percent: 20,
            caps_lock_hud: true,
            bluetooth_hud: true,
            privacy_indicators: true,
            agent_alerts: true,
            agent_alert_on_finish: true,
            agent_alert_duration_ms: 7000,
            github_username: String::new(),
            wifi_hud: true,
            snip_enabled: true,
            snip_hotkey: "Alt+Shift+S".into(),
            snip_auto_save: false,
            quick_launch: true,
            launchers: vec![],
            downloads: true,
            calendar_urls: vec![],
            focus_minutes: 25,
            break_minutes: 5,
            accent_color: "#D97757".into(),
            accent_source: AccentSource::Custom,
            theme: "midnight".into(),
            glow: false,
            toggle_hotkey: "Alt+Shift+N".into(),
            scroll_volume: true,
            weather_city: String::new(),
            weather_fahrenheit: false,
            check_updates: false,
            event_reminder_minutes: 5,
            clipboard_hotkey: "Alt+Shift+V".into(),
            ui_scale: 1.0,
            mic_hotkey: "Alt+Shift+M".into(),
            respect_focus_assist: true,
            keep_awake_hotkey: "Alt+Shift+K".into(),
            keep_awake_minutes: 60,
            keep_awake_screen: true,
            colour_hotkey: "Alt+Shift+C".into(),
            colour_format: "hex".into(),
            text_hotkey: "Alt+Shift+T".into(),
        }
    }
}

impl Settings {
    /// Clamp values so a typo in the file can't break the app.
    fn sanitize(mut self) -> Self {
        self.glass_tint = self.glass_tint.clamp(0.0, 1.0);
        self.collapsed_width = self.collapsed_width.clamp(80.0, 600.0);
        self.collapsed_height = self.collapsed_height.clamp(20.0, 80.0);
        self.expanded_width = self.expanded_width.clamp(360.0, 900.0);
        self.expanded_height = self.expanded_height.clamp(140.0, 500.0);
        self.peek_dwell_ms = self.peek_dwell_ms.clamp(0, 3000);
        self.peek_zone_width = self.peek_zone_width.clamp(40.0, 4000.0);
        self.hide_delay_ms = self.hide_delay_ms.clamp(0, 5000);
        self.hover_expand_delay_ms = self.hover_expand_delay_ms.clamp(0, 3000);
        self.collapse_delay_ms = self.collapse_delay_ms.clamp(0, 5000);
        self.animation_speed = self.animation_speed.clamp(0.25, 4.0);
        self.hud_duration_ms = self.hud_duration_ms.clamp(500, 10000);
        self.low_battery_percent = self.low_battery_percent.clamp(1, 99);
        self.agent_alert_duration_ms = self.agent_alert_duration_ms.clamp(1000, 60000);
        self.focus_minutes = self.focus_minutes.clamp(1, 240);
        self.ui_scale = if self.ui_scale.is_finite() { self.ui_scale.clamp(0.7, 1.6) } else { 1.0 };
        self.break_minutes = self.break_minutes.clamp(1, 120);
        self.keep_awake_minutes = self.keep_awake_minutes.min(24 * 60);
        self
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("LwkNotch")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

/// Load settings, writing a default file on first run.
/// Returns an error message if the file exists but can't be parsed.
pub fn load() -> (Settings, Option<String>) {
    let p = path();
    match std::fs::read_to_string(&p) {
        Ok(text) => match serde_json::from_str::<Settings>(&text) {
            Ok(s) => {
                let s = s.sanitize();
                // Rewrite with every option listed, so new ones are easy to find.
                if serde_json::to_string_pretty(&s).is_ok_and(|full| full != text) {
                    save(&s);
                }
                (s, None)
            }
            Err(e) => (Settings::default(), Some(format!("settings.json: {e}"))),
        },
        Err(_) => {
            let s = Settings::default();
            save(&s);
            (s, None)
        }
    }
}

pub fn save(s: &Settings) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(path(), text);
    }
}

/// Spawn a thread that posts `msg` to `hwnd` whenever the settings folder changes.
pub fn watch(hwnd: isize, msg: u32) {
    use windows::Win32::Foundation::*;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    use windows::core::HSTRING;

    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    std::thread::spawn(move || unsafe {
        let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(d.as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE) else {
            return;
        };
        loop {
            if WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 {
                break;
            }
            // Editors often write in several steps; let them finish.
            std::thread::sleep(std::time::Duration::from_millis(150));
            let _ = PostMessageW(Some(HWND(hwnd as _)), msg, WPARAM(0), LPARAM(0));
            if FindNextChangeNotification(h).is_err() {
                break;
            }
        }
    });
}

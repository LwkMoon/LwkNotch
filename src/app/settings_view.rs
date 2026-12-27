//! Settings panel inside the notch (the gear button): on/off switches for
//! every feature, grouped, scrollable. Everything else lives in settings.json.

use super::*;
use crate::settings::AccentSource;
use crate::theme::{ACCENTS, THEMES};
use crate::{agent, autostart};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Opt {
    StartWithWindows,
    AutoHide,
    Glass,
    Glow,
    Visualizer,
    VolumeHud,
    HideSystemOsd,
    Battery,
    Bluetooth,
    Wifi,
    Caps,
    Privacy,
    Downloads,
    ClaudeAlerts,
    ClaudeFinish,
    Snip,
    SnipAutoSave,
    QuickLaunch,
    PeekInGames,
    Fahrenheit,
    CheckUpdates,
    ScrollVolume,
    FocusAssist,
    MicShortcut,
    AwakeShortcut,
    AwakeScreen,
    ColourShortcut,
    TextShortcut,
}

const ROW: f32 = 30.0;
const HEADER: f32 = 26.0;
/// A label line plus a row of colour swatches.
const SWATCH_ROW: f32 = 60.0;

/// Settings with a few values, cycled by clicking.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Choice {
    Size,
    Monitor,
    Speed,
    AwakeFor,
    ColourFormat,
}

/// Rows of colour swatches.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Swatch {
    Theme,
    Accent,
}

const SIZES: [(f32, &str); 4] = [(0.9, "Small"), (1.0, "Normal"), (1.15, "Large"), (1.3, "Larger")];
const SPEEDS: [(f32, &str); 3] = [(0.7, "Relaxed"), (1.0, "Normal"), (1.4, "Snappy")];

enum Line {
    Header(&'static str),
    Pick(Choice, &'static str),
    Toggle(Opt, &'static str),
    Text(Field, &'static str),
    Swatches(Swatch, &'static str),
}

const LINES: &[Line] = &[
    Line::Header("General"),
    Line::Toggle(Opt::StartWithWindows, "Start with Windows"),
    Line::Pick(Choice::Size, "Size"),
    Line::Pick(Choice::Monitor, "Show on monitor"),
    Line::Toggle(Opt::AutoHide, "Hide when a window covers the notch"),
    Line::Toggle(Opt::PeekInGames, "Allow peeking in full-screen games"),
    Line::Toggle(Opt::Visualizer, "Sound-wave while music plays"),
    Line::Toggle(Opt::ScrollVolume, "Scroll over the notch for volume"),
    Line::Toggle(Opt::CheckUpdates, "Check for updates once a day"),
    Line::Header("Appearance"),
    Line::Swatches(Swatch::Theme, "Theme"),
    Line::Swatches(Swatch::Accent, "Accent"),
    Line::Toggle(Opt::Glass, "Glass look (off = solid)"),
    Line::Toggle(Opt::Glow, "Glow around the notch"),
    Line::Pick(Choice::Speed, "Animations"),
    Line::Header("Weather"),
    Line::Text(Field::WeatherCity, "City"),
    Line::Toggle(Opt::Fahrenheit, "Use °F"),
    Line::Header("Pop-ups"),
    Line::Toggle(Opt::VolumeHud, "Volume and brightness"),
    Line::Toggle(Opt::HideSystemOsd, "Hide Windows' own volume pop-up"),
    Line::Toggle(Opt::Battery, "Charging and low battery"),
    Line::Toggle(Opt::Bluetooth, "Bluetooth devices"),
    Line::Toggle(Opt::Wifi, "Wi-Fi connect and disconnect"),
    Line::Toggle(Opt::Caps, "Caps Lock (applies after restart)"),
    Line::Toggle(Opt::Privacy, "Microphone and camera in use"),
    Line::Toggle(Opt::Downloads, "Downloads (applies after restart)"),
    Line::Toggle(Opt::FocusAssist, "Stay quiet while Focus Assist is on"),
    Line::Header("Claude Code"),
    Line::Toggle(Opt::ClaudeAlerts, "Alerts when Claude needs you"),
    Line::Toggle(Opt::ClaudeFinish, "Also when Claude finishes a turn"),
    Line::Header("Screen tools"),
    Line::Toggle(Opt::Snip, "Quick Snip button (Alt+Shift+S)"),
    Line::Toggle(Opt::SnipAutoSave, "Save every snip to Pictures"),
    Line::Toggle(Opt::ColourShortcut, "Pick a colour with Alt+Shift+C"),
    Line::Pick(Choice::ColourFormat, "Copy colours as"),
    Line::Toggle(Opt::TextShortcut, "Copy text from screen with Alt+Shift+T"),
    Line::Header("Tools"),
    Line::Toggle(Opt::MicShortcut, "Mute the microphone with Alt+Shift+M"),
    Line::Toggle(Opt::AwakeShortcut, "Keep awake with Alt+Shift+K"),
    Line::Pick(Choice::AwakeFor, "Keep awake for"),
    Line::Toggle(Opt::AwakeScreen, "Keep the screen on too"),
    Line::Toggle(Opt::QuickLaunch, "App shortcuts on Home"),
];

impl App {
    fn opt_value(&self, o: Opt) -> bool {
        let s = &self.s;
        match o {
            Opt::StartWithWindows => self.autostart_cached,
            Opt::AutoHide => s.auto_hide,
            Opt::Glass => s.style == Style::Glass,
            Opt::Glow => s.glow,
            Opt::Visualizer => s.show_visualizer,
            Opt::VolumeHud => s.volume_hud && s.brightness_hud,
            Opt::HideSystemOsd => s.hide_system_osd,
            Opt::Battery => s.battery_alerts,
            Opt::Bluetooth => s.bluetooth_hud,
            Opt::Wifi => s.wifi_hud,
            Opt::Caps => s.caps_lock_hud,
            Opt::Privacy => s.privacy_indicators,
            Opt::Downloads => s.downloads,
            Opt::ClaudeAlerts => s.agent_alerts && self.claude_hooks_cached,
            Opt::ClaudeFinish => s.agent_alert_on_finish,
            Opt::Snip => s.snip_enabled,
            Opt::SnipAutoSave => s.snip_auto_save,
            Opt::QuickLaunch => s.quick_launch,
            Opt::PeekInGames => s.peek_in_games,
            Opt::Fahrenheit => s.weather_fahrenheit,
            Opt::CheckUpdates => s.check_updates,
            Opt::ScrollVolume => s.scroll_volume,
            Opt::FocusAssist => s.respect_focus_assist,
            Opt::MicShortcut => !s.mic_hotkey.trim().is_empty(),
            Opt::AwakeShortcut => !s.keep_awake_hotkey.trim().is_empty(),
            Opt::AwakeScreen => s.keep_awake_screen,
            Opt::ColourShortcut => !s.colour_hotkey.trim().is_empty(),
            Opt::TextShortcut => !s.text_hotkey.trim().is_empty(),
        }
    }

    pub(super) fn toggle_opt(&mut self, o: Opt) {
        let on = !self.opt_value(o);
        let s = &mut self.s;
        match o {
            Opt::StartWithWindows => {
                autostart::set_enabled(on);
                self.autostart_cached = autostart::is_enabled();
            }
            Opt::AutoHide => s.auto_hide = on,
            Opt::Glass => s.style = if on { Style::Glass } else { Style::Solid },
            Opt::Glow => s.glow = on,
            Opt::Visualizer => s.show_visualizer = on,
            Opt::VolumeHud => {
                s.volume_hud = on;
                s.brightness_hud = on;
            }
            Opt::HideSystemOsd => s.hide_system_osd = on,
            Opt::Battery => s.battery_alerts = on,
            Opt::Bluetooth => s.bluetooth_hud = on,
            Opt::Wifi => s.wifi_hud = on,
            Opt::Caps => s.caps_lock_hud = on,
            Opt::Privacy => s.privacy_indicators = on,
            Opt::Downloads => s.downloads = on,
            Opt::ClaudeAlerts => {
                s.agent_alerts = on;
                if let Err(e) = agent::set_hooks(on) {
                    log!("claude hooks: {e}");
                }
                self.claude_hooks_cached = agent::hooks_installed();
            }
            Opt::ClaudeFinish => s.agent_alert_on_finish = on,
            Opt::Snip => s.snip_enabled = on,
            Opt::SnipAutoSave => s.snip_auto_save = on,
            Opt::QuickLaunch => s.quick_launch = on,
            Opt::PeekInGames => s.peek_in_games = on,
            Opt::Fahrenheit => s.weather_fahrenheit = on,
            Opt::CheckUpdates => s.check_updates = on,
            Opt::ScrollVolume => s.scroll_volume = on,
            Opt::FocusAssist => s.respect_focus_assist = on,
            Opt::MicShortcut => s.mic_hotkey = if on { "Alt+Shift+M".into() } else { String::new() },
            Opt::AwakeShortcut => s.keep_awake_hotkey = if on { "Alt+Shift+K".into() } else { String::new() },
            Opt::ColourShortcut => s.colour_hotkey = if on { "Alt+Shift+C".into() } else { String::new() },
            Opt::TextShortcut => s.text_hotkey = if on { "Alt+Shift+T".into() } else { String::new() },
            Opt::AwakeScreen => {
                s.keep_awake_screen = on;
                if self.awake.is_some() {
                    crate::awake::set(true, on);
                }
            }
        }
        if o == Opt::Fahrenheit {
            self.refresh_weather(true);
        }
        if o == Opt::CheckUpdates && on {
            crate::updates::check(self.hwnd, WM_APP_UPDATE);
        }
        settings::save(&self.s);
        self.apply_osd();
        self.register_hotkeys();
        self.check_cover();
        self.update_targets();
    }

    fn choice_label(&self, c: Choice) -> String {
        match c {
            Choice::Size => {
                let i = SIZES.iter().position(|s| (s.0 - self.s.ui_scale).abs() < 0.01).unwrap_or(1);
                SIZES[i].1.to_string()
            }
            Choice::Monitor => {
                if self.s.monitor == 0 {
                    "1 (main)".to_string()
                } else {
                    format!("{}", self.s.monitor + 1)
                }
            }
            Choice::Speed => SPEEDS[speed_index(self.s.animation_speed)].1.to_string(),
            Choice::AwakeFor => crate::awake::duration_label(self.s.keep_awake_minutes),
            Choice::ColourFormat => crate::colour::Format::from_id(&self.s.colour_format).label().to_string(),
        }
    }

    pub(super) fn cycle_choice(&mut self, c: Choice) {
        match c {
            Choice::Size => {
                let i = SIZES.iter().position(|s| (s.0 - self.s.ui_scale).abs() < 0.01).unwrap_or(1);
                self.s.ui_scale = SIZES[(i + 1) % SIZES.len()].0;
            }
            Choice::Monitor => self.s.monitor = (self.s.monitor + 1) % monitor_count(),
            Choice::Speed => self.s.animation_speed = SPEEDS[(speed_index(self.s.animation_speed) + 1) % SPEEDS.len()].0,
            Choice::AwakeFor => self.s.keep_awake_minutes = crate::awake::next_duration(self.s.keep_awake_minutes),
            Choice::ColourFormat => self.s.colour_format = crate::colour::Format::from_id(&self.s.colour_format).next().id().to_string(),
        }
        settings::save(&self.s);
        self.layout_window();
        self.check_cover();
        self.update_targets();
    }

    /// A theme swatch was clicked: its background and matching accent.
    pub(super) fn pick_theme(&mut self, i: usize) {
        let Some(t) = THEMES.get(i) else { return };
        self.s.theme = t.id.to_string();
        self.s.accent_color = t.accent.to_string();
        self.s.accent_source = AccentSource::Custom;
        settings::save(&self.s);
        self.dirty = true;
    }

    /// An accent swatch was clicked (the last one follows Windows).
    pub(super) fn pick_accent(&mut self, i: usize) {
        match ACCENTS.get(i) {
            Some((hex, _)) => {
                self.s.accent_color = hex.to_string();
                self.s.accent_source = AccentSource::Custom;
            }
            None if i == ACCENTS.len() => {
                self.windows_accent = crate::theme::windows_accent();
                self.s.accent_source = AccentSource::Windows;
            }
            None => self.s.accent_source = AccentSource::Album,
        }
        settings::save(&self.s);
        self.dirty = true;
    }

    /// Label and colour swatches; the name of the hovered (or current) swatch on the right.
    fn draw_swatches(&mut self, f: &mut Frame, row: Rect, kind: Swatch, label: &str, a: f32) {
        f.text(label, Rect::new(row.x + 8.0, row.y, 120.0, 26.0), 12.0, Weight::Regular, Align::Left, Color::white(0.88 * a));
        let current_theme = crate::theme::index(&self.s.theme);
        let windows = self.s.accent_source == AccentSource::Windows;
        let album = self.s.accent_source == AccentSource::Album;
        let current_accent = match self.s.accent_source {
            AccentSource::Windows => ACCENTS.len(),
            AccentSource::Album => ACCENTS.len() + 1,
            AccentSource::Custom => {
                ACCENTS.iter().position(|(h, _)| h.eq_ignore_ascii_case(self.s.accent_color.trim())).unwrap_or(usize::MAX)
            }
        };
        let (count, step, size) = match kind {
            Swatch::Theme => (THEMES.len(), 40.0, 28.0),
            Swatch::Accent => (ACCENTS.len() + 2, 34.0, 22.0),
        };
        let mut name = match kind {
            Swatch::Theme => THEMES[current_theme].name.to_string(),
            Swatch::Accent if windows => "Windows".to_string(),
            Swatch::Accent if album => "Album art".to_string(),
            Swatch::Accent => ACCENTS.get(current_accent).map_or_else(|| self.s.accent_color.clone(), |(_, n)| n.to_string()),
        };
        let cy = row.y + 26.0 + 16.0;
        for i in 0..count {
            let cx = row.x + 8.0 + size / 2.0 + i as f32 * step;
            let hit = Rect::new(cx - step / 2.0, cy - 16.0, step, 32.0);
            let btn = match kind {
                Swatch::Theme => Btn::Theme(i),
                Swatch::Accent => Btn::Accent(i),
            };
            let hover = self.hovered_btn == Some(btn);
            let chip = Rect::new(cx - size / 2.0, cy - size / 2.0, size, size);
            match kind {
                Swatch::Theme => {
                    let Some(t) = THEMES.get(i) else { continue };
                    f.fill_round(chip, 8.0, t.bg.with_alpha(a));
                    let edge = t.rim.map_or(Color::white(if hover { 0.4 } else { 0.18 }), |(rim, _)| rim);
                    f.stroke_round(chip, 8.0, edge.with_alpha(a), 1.0);
                    if let Some(c) = crate::theme::parse_hex(t.accent) {
                        f.fill_circle(cx, cy, 5.5, c.with_alpha(a));
                    }
                    if i == current_theme {
                        let ring = Rect::new(chip.x - 3.5, chip.y - 3.5, chip.w + 7.0, chip.h + 7.0);
                        f.stroke_round(ring, 10.5, self.accent().with_alpha(a), 1.6);
                    }
                    if hover {
                        name = t.name.to_string();
                    }
                }
                Swatch::Accent => {
                    if let Some((hex, n)) = ACCENTS.get(i) {
                        let c = crate::theme::parse_hex(hex).unwrap_or(CLAUDE);
                        f.fill_circle(cx, cy, size / 2.0, c.with_alpha(a));
                        if hover {
                            name = n.to_string();
                        }
                    } else if i == ACCENTS.len() + 1 {
                        // Album: the cover's colour while music plays, a note otherwise.
                        f.fill_circle(cx, cy, size / 2.0, Color::white(0.1 * a));
                        match self.info.accent.filter(|_| self.info.has_session) {
                            Some(c) => {
                                f.fill_circle(cx, cy, size / 2.0 - 4.0, c.with_alpha(a));
                                f.icon(GLYPH_MUSIC, Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0), 8.0, Color::black(0.7 * a));
                            }
                            None => f.icon(GLYPH_MUSIC, Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0), 10.0, Color::white(0.7 * a)),
                        }
                        if hover {
                            name = "Album art".to_string();
                        }
                    } else {
                        // Windows: four little squares in its accent colour.
                        let c = self.windows_accent.unwrap_or(Color::white(0.6));
                        f.fill_circle(cx, cy, size / 2.0, Color::white(0.1 * a));
                        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                            f.fill_rect(Rect::new(cx + dx * 3.2 - 2.8, cy + dy * 3.2 - 2.8, 5.6, 5.6), c.with_alpha(a));
                        }
                        if hover {
                            name = "Windows".to_string();
                        }
                    }
                    if i == current_accent {
                        f.stroke_round(
                            Rect::new(cx - size / 2.0 - 3.5, cy - size / 2.0 - 3.5, size + 7.0, size + 7.0),
                            size / 2.0 + 3.5,
                            Color::white(0.9 * a),
                            1.6,
                        );
                    }
                }
            }
            self.buttons.push((hit, btn));
        }
        f.text(&name, Rect::new(row.right() - 170.0, row.y, 160.0, 26.0), 11.5, Weight::Semibold, Align::Right, Color::white(0.6 * a));
    }

    pub(super) fn draw_settings(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 16.0;
        let list = Rect::new(r.x + pad, r.y + 38.0, r.w - pad * 2.0, r.h - 38.0 - 34.0);
        let single = monitor_count() < 2;
        let total: f32 = LINES
            .iter()
            .filter(|l| !(single && matches!(l, Line::Pick(Choice::Monitor, _))))
            .map(|l| match l {
                Line::Header(_) => HEADER,
                Line::Swatches(..) => SWATCH_ROW,
                _ => ROW,
            })
            .sum();
        self.settings_scroll = self.settings_scroll.clamp(0.0, (total - list.h).max(0.0));
        f.push_clip(list);
        let mut y = list.y - self.settings_scroll;
        for line in LINES {
            match line {
                Line::Header(title) => {
                    if y + HEADER > list.y && y < list.bottom() {
                        f.text(
                            title,
                            Rect::new(list.x + 4.0, y + 6.0, list.w, 18.0),
                            10.5,
                            Weight::Semibold,
                            Align::Left,
                            Color::white(0.4 * a),
                        );
                    }
                    y += HEADER;
                }
                Line::Pick(choice, label) => {
                    // Only offer the monitor choice when there's more than one.
                    if *choice == Choice::Monitor && monitor_count() < 2 {
                        continue;
                    }
                    let row = Rect::new(list.x, y, list.w, ROW);
                    if y + ROW > list.y && y < list.bottom() {
                        let btn = Btn::Choice(*choice);
                        if self.hovered_btn == Some(btn) {
                            f.fill_round(row, 8.0, Color::white(0.06 * a));
                        }
                        f.text(
                            label,
                            Rect::new(row.x + 8.0, row.y, row.w - 140.0, row.h),
                            12.0,
                            Weight::Regular,
                            Align::Left,
                            Color::white(0.88 * a),
                        );
                        let value = self.choice_label(*choice);
                        let vw = f.measure(&value, 11.5, Weight::Semibold) + 30.0;
                        let pill = Rect::new(row.right() - 10.0 - vw, row.cy() - 11.0, vw, 22.0);
                        f.fill_round(pill, 11.0, Color::white(0.12 * a));
                        f.text(
                            &value,
                            Rect::new(pill.x, pill.y, pill.w - 14.0, pill.h),
                            11.5,
                            Weight::Semibold,
                            Align::Center,
                            Color::white(0.9 * a),
                        );
                        f.icon('\u{E76C}', Rect::new(pill.right() - 18.0, pill.y, 12.0, pill.h), 8.0, Color::white(0.6 * a));
                        self.buttons.push((row, btn));
                    }
                    y += ROW;
                }
                Line::Swatches(kind, label) => {
                    let row = Rect::new(list.x, y, list.w, SWATCH_ROW);
                    if y + SWATCH_ROW > list.y && y < list.bottom() {
                        self.draw_swatches(f, row, *kind, label, a);
                    }
                    y += SWATCH_ROW;
                }
                Line::Text(field, label) => {
                    let row = Rect::new(list.x, y, list.w, ROW);
                    if y + ROW > list.y && y < list.bottom() {
                        f.text(
                            label,
                            Rect::new(row.x + 8.0, row.y, 120.0, row.h),
                            12.0,
                            Weight::Regular,
                            Align::Left,
                            Color::white(0.88 * a),
                        );
                        let boxr = Rect::new(row.right() - 210.0, row.y + 3.0, 200.0, ROW - 6.0);
                        let editing = self.edit_text(*field).map(str::to_string);
                        let btn = Btn::Field(*field);
                        let hover = self.hovered_btn == Some(btn);
                        f.fill_round(
                            boxr,
                            7.0,
                            Color::white(
                                if editing.is_some() {
                                    0.12
                                } else if hover {
                                    0.09
                                } else {
                                    0.06
                                } * a,
                            ),
                        );
                        if editing.is_some() {
                            f.stroke_round(boxr, 7.0, Color::white(0.35 * a), 1.0);
                        }
                        let value = editing.clone().unwrap_or_else(|| self.s.weather_city.clone());
                        let tr = Rect::new(boxr.x + 8.0, boxr.y, boxr.w - 16.0, boxr.h);
                        if value.is_empty() {
                            let hint = if editing.is_some() { "" } else { "e.g. Lahore" };
                            f.text(hint, tr, 11.5, Weight::Regular, Align::Left, Color::white(0.35 * a));
                        } else {
                            f.text(&value, tr, 11.5, Weight::Regular, Align::Left, Color::white(0.9 * a));
                        }
                        if editing.is_some() {
                            let w = f.measure(&value, 11.5, Weight::Regular).min(tr.w);
                            f.line(tr.x + w + 1.0, boxr.y + 5.0, tr.x + w + 1.0, boxr.bottom() - 5.0, Color::white(0.9 * a), 1.2);
                        } else if let Some(e) = &self.weather_error {
                            f.text(
                                e,
                                Rect::new(row.x + 8.0, row.y + 16.0, 180.0, 12.0),
                                9.0,
                                Weight::Regular,
                                Align::Left,
                                RED.with_alpha(a),
                            );
                        }
                        self.buttons.push((boxr, btn));
                    }
                    y += ROW;
                }
                Line::Toggle(opt, label) => {
                    let row = Rect::new(list.x, y, list.w, ROW);
                    if y + ROW > list.y && y < list.bottom() {
                        let btn = Btn::Opt(*opt);
                        if self.hovered_btn == Some(btn) {
                            f.fill_round(row, 8.0, Color::white(0.06 * a));
                        }
                        f.text(
                            label,
                            Rect::new(row.x + 8.0, row.y, row.w - 60.0, row.h),
                            12.0,
                            Weight::Regular,
                            Align::Left,
                            Color::white(0.88 * a),
                        );
                        draw_switch(f, Rect::new(row.right() - 44.0, row.cy() - 9.0, 34.0, 18.0), self.opt_value(*opt), a);
                        self.buttons.push((row, btn));
                    }
                    y += ROW;
                }
            }
        }
        f.pop_clip();
        let foot = Rect::new(r.x + pad + 8.0, r.bottom() - 30.0, r.w - pad * 2.0 - 16.0, 20.0);
        f.text(&format!("LwkNotch {}", env!("CARGO_PKG_VERSION")), foot, 10.5, Weight::Regular, Align::Left, Color::white(0.32 * a));
        let more = Rect::new(foot.right() - 136.0, foot.y - 2.0, 136.0, 24.0);
        if self.hovered_btn == Some(Btn::OpenSettingsFile) {
            f.fill_round(more, 12.0, Color::white(0.1 * a));
        }
        f.text("More in settings.json", more, 11.0, Weight::Semibold, Align::Center, Color::white(0.6 * a));
        self.buttons.push((more, Btn::OpenSettingsFile));
    }
}

fn speed_index(speed: f32) -> usize {
    SPEEDS.iter().position(|s| (s.0 - speed).abs() < 0.01).unwrap_or(1)
}

/// An iOS-style on/off switch.
fn draw_switch(f: &mut Frame, r: Rect, on: bool, a: f32) {
    let track = if on { GREEN } else { Color::white(0.18) };
    f.fill_round(r, r.h / 2.0, track.with_alpha(a));
    let knob_x = if on { r.right() - r.h / 2.0 } else { r.x + r.h / 2.0 };
    f.fill_circle(knob_x, r.cy(), r.h / 2.0 - 2.0, Color::white(a));
}

//! Settings panel inside the notch (the gear button): on/off switches for
//! every feature, grouped, scrollable. Everything else lives in settings.json.

use super::*;
use crate::{agent, autostart};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Opt {
    StartWithWindows,
    AutoHide,
    Glass,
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
}

const ROW: f32 = 30.0;
const HEADER: f32 = 26.0;

/// Settings with a few values, cycled by clicking.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Choice {
    Size,
    Monitor,
}

const SIZES: [(f32, &str); 4] = [(0.9, "Small"), (1.0, "Normal"), (1.15, "Large"), (1.3, "Larger")];

enum Line {
    Header(&'static str),
    Pick(Choice, &'static str),
    Toggle(Opt, &'static str),
    Text(Field, &'static str),
}

const LINES: &[Line] = &[
    Line::Header("General"),
    Line::Toggle(Opt::StartWithWindows, "Start with Windows"),
    Line::Pick(Choice::Size, "Size"),
    Line::Pick(Choice::Monitor, "Show on monitor"),
    Line::Toggle(Opt::AutoHide, "Hide when a window covers the notch"),
    Line::Toggle(Opt::PeekInGames, "Allow peeking in full-screen games"),
    Line::Toggle(Opt::Glass, "Glass look (off = solid black)"),
    Line::Toggle(Opt::Visualizer, "Sound-wave while music plays"),
    Line::Toggle(Opt::ScrollVolume, "Scroll over the notch for volume"),
    Line::Toggle(Opt::CheckUpdates, "Check for updates once a day"),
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
    Line::Header("Claude Code"),
    Line::Toggle(Opt::ClaudeAlerts, "Alerts when Claude needs you"),
    Line::Toggle(Opt::ClaudeFinish, "Also when Claude finishes a turn"),
    Line::Header("Tools"),
    Line::Toggle(Opt::Snip, "Quick Snip button (Alt+Shift+S)"),
    Line::Toggle(Opt::SnipAutoSave, "Save every snip to Pictures"),
    Line::Toggle(Opt::QuickLaunch, "App shortcuts on Home"),
];

impl App {
    fn opt_value(&self, o: Opt) -> bool {
        let s = &self.s;
        match o {
            Opt::StartWithWindows => self.autostart_cached,
            Opt::AutoHide => s.auto_hide,
            Opt::Glass => s.style == Style::Glass,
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
        }
    }

    pub(super) fn cycle_choice(&mut self, c: Choice) {
        match c {
            Choice::Size => {
                let i = SIZES.iter().position(|s| (s.0 - self.s.ui_scale).abs() < 0.01).unwrap_or(1);
                self.s.ui_scale = SIZES[(i + 1) % SIZES.len()].0;
            }
            Choice::Monitor => self.s.monitor = (self.s.monitor + 1) % monitor_count(),
        }
        settings::save(&self.s);
        self.layout_window();
        self.check_cover();
        self.update_targets();
    }

    pub(super) fn draw_settings(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 16.0;
        let list = Rect::new(r.x + pad, r.y + 38.0, r.w - pad * 2.0, r.h - 38.0 - 34.0);
        let single = monitor_count() < 2;
        let total: f32 = LINES
            .iter()
            .filter(|l| !(single && matches!(l, Line::Pick(Choice::Monitor, _))))
            .map(|l| if matches!(l, Line::Header(_)) { HEADER } else { ROW })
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
        f.text(&format!("LWK Notch {}", env!("CARGO_PKG_VERSION")), foot, 10.5, Weight::Regular, Align::Left, Color::white(0.32 * a));
        let more = Rect::new(foot.right() - 136.0, foot.y - 2.0, 136.0, 24.0);
        if self.hovered_btn == Some(Btn::OpenSettingsFile) {
            f.fill_round(more, 12.0, Color::white(0.1 * a));
        }
        f.text("More in settings.json", more, 11.0, Weight::Semibold, Align::Center, Color::white(0.6 * a));
        self.buttons.push((more, Btn::OpenSettingsFile));
    }
}

/// An iOS-style on/off switch.
fn draw_switch(f: &mut Frame, r: Rect, on: bool, a: f32) {
    let track = if on { GREEN } else { Color::white(0.18) };
    f.fill_round(r, r.h / 2.0, track.with_alpha(a));
    let knob_x = if on { r.right() - r.h / 2.0 } else { r.x + r.h / 2.0 };
    f.fill_circle(knob_x, r.cy(), r.h / 2.0 - 2.0, Color::white(a));
}

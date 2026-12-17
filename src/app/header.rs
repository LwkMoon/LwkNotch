//! The expanded notch's header: icon tabs on the left (the selected one shows
//! its name), status icons and actions on the right.

use super::*;
use crate::radios::{self, Kind};

impl Tab {
    pub(super) const ALL: [Tab; 7] = [Tab::Home, Tab::Calendar, Tab::Ai, Tab::Clipboard, Tab::Shelf, Tab::Focus, Tab::Github];

    pub(super) fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Calendar => "Calendar",
            Tab::Ai => "Claude",
            Tab::Clipboard => "Clipboard",
            Tab::Shelf => "Shelf",
            Tab::Focus => "Focus",
            Tab::Github => "GitHub",
            Tab::Settings => "Settings",
            Tab::Sound => "Sound",
        }
    }

    /// Draw the tab's icon centered in `r`.
    fn draw_icon(self, f: &mut Frame, r: Rect, c: Color) {
        let glyph = match self {
            Tab::Home => '\u{E80F}',
            Tab::Calendar => '\u{E787}',
            Tab::Clipboard => '\u{E77F}',
            Tab::Shelf => '\u{E7B8}',
            Tab::Focus => '\u{E916}',
            Tab::Settings => GLYPH_SETTINGS,
            Tab::Sound => '\u{E767}',
            Tab::Ai => {
                draw_sparkle(f, r.cx(), r.cy(), 6.0, c);
                return;
            }
            Tab::Github => {
                // A tiny contribution grid.
                for i in 0..3 {
                    for j in 0..3 {
                        let alpha = [0.35, 0.7, 1.0][(i + j) % 3];
                        f.fill_round(
                            Rect::new(r.cx() - 5.5 + i as f32 * 4.0, r.cy() - 5.5 + j as f32 * 4.0, 3.0, 3.0),
                            0.8,
                            c.with_alpha(alpha),
                        );
                    }
                }
                return;
            }
        };
        f.icon(glyph, r, 12.0, c);
    }
}

const GLYPH_WIFI: [char; 4] = ['\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
const GLYPH_SNIP: char = '\u{E8C6}';

impl App {
    pub(super) fn draw_header(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let header = Rect::new(r.x + pad, r.y + 8.0, r.w - pad * 2.0, 22.0);

        // Tabs.
        let mut x = header.x - 8.0;
        for t in Tab::ALL {
            let selected = self.tab == t;
            let label_w = if selected { f.measure(t.label(), 11.5, Weight::Semibold) + 8.0 } else { 0.0 };
            let pill = Rect::new(x, header.y, 28.0 + label_w, header.h);
            if selected {
                f.fill_round(pill, 11.0, Color::white(0.14 * a));
            } else if self.hovered_btn == Some(Btn::Tab(t)) {
                f.fill_round(pill, 11.0, Color::white(0.07 * a));
            }
            let c = if selected { Color::white(0.95 * a) } else { Color::white(0.5 * a) };
            t.draw_icon(f, Rect::new(pill.x + 2.0, pill.y, 24.0, pill.h), c);
            if selected {
                f.text(t.label(), Rect::new(pill.x + 24.0, pill.y, label_w, pill.h), 11.5, Weight::Semibold, Align::Left, c);
            }
            self.buttons.push((pill, Btn::Tab(t)));
            x += pill.w + 1.0;
        }

        // Right side, from the edge inwards.
        let gear = Rect::new(r.right() - pad - 24.0, header.y - 1.0, 24.0, 24.0);
        if self.tab == Tab::Settings {
            f.fill_circle(gear.cx(), gear.cy(), 12.0, Color::white(0.16 * a));
        }
        self.button(f, gear, Btn::Settings, GLYPH_SETTINGS, 12.0, a);
        let mut right = gear.x - 4.0;
        if let (Some(pct), true) = (self.battery, power::has_battery()) {
            let icon = Rect::new(right - 24.0, header.cy() - 5.5, 20.0, 11.0);
            draw_battery(f, icon, pct, self.on_ac == Some(true), a);
            right = icon.x - 4.0;
        }
        // Bluetooth and Wi-Fi: click to turn the radio on or off. Off shows
        // a dim icon with a slash.
        let bt_radio = radios::state(Kind::Bluetooth);
        if bt_radio.is_some() || !self.bt_devices.is_empty() {
            let on = bt_radio != Some(false);
            let start = right;
            // The lowest battery among connected devices that report one.
            if on && let Some(pct) = self.bt_devices.iter().filter_map(|d| d.1).min() {
                let label = format!("{pct}%");
                let w = f.measure(&label, 10.0, Weight::Semibold) + 2.0;
                let c = if pct <= 20 { RED } else { Color::white(0.7) };
                f.text(&label, Rect::new(right - w, header.y, w, header.h), 10.0, Weight::Semibold, Align::Right, c.with_alpha(a));
                right -= w;
            }
            let icon = Rect::new(right - 20.0, header.y, 20.0, header.h);
            let hit = Rect::new(icon.x, header.y - 1.0, start - icon.x, 24.0);
            let btn = Btn::Radio(Kind::Bluetooth);
            if bt_radio.is_some() && self.hovered_btn == Some(btn) {
                f.fill_round(hit, 12.0, Color::white(0.12 * a));
            }
            let c = if on { BLUE } else { Color::white(0.4) };
            f.icon(GLYPH_BLUETOOTH, icon, 11.0, c.with_alpha(a));
            if !on {
                radio_off_slash(f, icon, a);
            }
            if bt_radio.is_some() {
                self.buttons.push((hit, btn));
            }
            right = icon.x;
        }
        let wifi_radio = radios::state(Kind::Wifi);
        if self.wifi.present || wifi_radio.is_some() {
            let b = Rect::new(right - 22.0, header.y, 22.0, header.h);
            let btn = Btn::Radio(Kind::Wifi);
            if wifi_radio.is_some() && self.hovered_btn == Some(btn) {
                f.fill_circle(b.cx(), b.cy(), 12.0, Color::white(0.12 * a));
            }
            if wifi_radio == Some(false) {
                f.icon(GLYPH_WIFI[3], b, 12.0, Color::white(0.3 * a));
                radio_off_slash(f, b, a);
            } else if self.wifi.connected {
                let level = ((self.wifi.signal as f32 / 100.0) * 3.0).round() as usize;
                // Faint full fan behind, the current strength on top.
                f.icon(GLYPH_WIFI[3], b, 12.0, Color::white(0.22 * a));
                f.icon(GLYPH_WIFI[level.min(3)], b, 12.0, Color::white(0.85 * a));
            } else {
                f.icon(GLYPH_WIFI[3], b, 12.0, Color::white(0.22 * a));
            }
            if wifi_radio.is_some() {
                self.buttons.push((Rect::new(b.x, header.y - 1.0, b.w, 24.0), btn));
            }
            right = b.x - 2.0;
        }
        {
            let b = Rect::new(right - 24.0, header.y - 1.0, 24.0, 24.0);
            if self.tab == Tab::Sound {
                f.fill_circle(b.cx(), b.cy(), 12.0, Color::white(0.16 * a));
            }
            self.button(f, b, Btn::SoundPanel, '\u{E767}', 12.0, a);
            right = b.x;
        }
        if self.s.snip_enabled {
            let b = Rect::new(right - 24.0, header.y - 1.0, 24.0, 24.0);
            self.button(f, b, Btn::Snip, GLYPH_SNIP, 12.0, a);
            right = b.x;
        }
        if self.pending_alert.is_some() {
            let b = Rect::new(right - 24.0, header.y - 1.0, 24.0, 24.0);
            if self.hovered_btn == Some(Btn::Agent) {
                f.fill_circle(b.cx(), b.cy(), 12.0, Color::white(0.12 * a));
            }
            draw_sparkle(f, b.cx(), b.cy(), 6.5, CLAUDE.with_alpha(a));
            self.buttons.push((b, Btn::Agent));
        }
    }
}

/// The slash across a Wi-Fi / Bluetooth icon whose radio is off.
fn radio_off_slash(f: &mut Frame, r: Rect, a: f32) {
    f.line(r.cx() - 6.0, r.cy() + 6.0, r.cx() + 6.0, r.cy() - 6.0, Color::white(0.75 * a), 1.4);
}

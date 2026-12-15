//! Pop-ups: volume/brightness HUDs, status messages, Claude alerts and
//! the logic that decides when they show.

use super::*;

impl App {
    pub(super) fn show_transient(&mut self, t: Transient) {
        // The cursor is in the expanded notch: don't yank it into a pop-up.
        if self.expanded && self.hover {
            return;
        }
        // Quiet mode: only feedback for things you just did yourself.
        let own_action = matches!(
            t,
            Transient::Volume { .. }
                | Transient::Brightness(_)
                | Transient::Caps(_)
                | Transient::Snip
                | Transient::TimerDone(_)
                | Transient::Welcome
                | Transient::Mic(_)
                | Transient::Awake(_)
                | Transient::Colour { .. }
                | Transient::Text(_)
        );
        let focus_assist = self.s.respect_focus_assist && crate::mic::focus_assist_on();
        if (self.quiet() || focus_assist) && !own_action {
            return;
        }
        if self.fullscreen {
            if t.waits_for_fullscreen()
                && let Transient::Agent(a) = t
            {
                self.deferred_alert = Some(a);
            }
            return;
        }
        self.expanded = false;
        // Things you need to act on stay longer than a volume change.
        let ms = match &t {
            Transient::Agent(_) => self.s.agent_alert_duration_ms,
            Transient::Welcome => 12_000,
            Transient::Reminder(_) => 15_000,
            Transient::TimerDone(_) => 10_000,
            Transient::Snip | Transient::Colour { .. } => 8_000,
            Transient::Download { path: Some(_), .. } => 5_000,
            _ => self.s.hud_duration_ms,
        };
        self.transient = Some(t);
        self.set_timer(T_TRANSIENT, ms);
        self.update_targets();
    }

    /// Hide (or restore) Windows' own volume pop-up to match the settings.
    pub(super) fn apply_osd(&mut self) {
        let want = self.s.hide_system_osd && (self.s.volume_hud || self.s.brightness_hud) && !self.fullscreen;
        if want && !self.osd_hidden {
            if osd::hide().is_some() {
                self.osd_hidden = true;
                if !self.osd_watchdog {
                    osd::spawn_watchdog();
                    self.osd_watchdog = true;
                }
            }
        } else if !want && self.osd_hidden {
            osd::restore();
            self.osd_hidden = false;
        }
    }

    pub(super) fn on_power(&mut self, p: Power) {
        match p {
            Power::Brightness(b) => {
                let changed = self.brightness.is_some_and(|old| old != b);
                self.brightness = Some(b);
                if changed && self.s.brightness_hud {
                    self.apply_osd();
                    self.show_transient(Transient::Brightness(b));
                }
            }
            Power::Ac(ac) => {
                let changed = self.on_ac.is_some_and(|old| old != ac);
                self.on_ac = Some(ac);
                if changed && self.s.battery_alerts && power::has_battery() {
                    let percent = self.battery.unwrap_or(0);
                    self.show_transient(Transient::Battery { percent, charging: ac, low: false });
                }
            }
            Power::BatteryPercent(pct) => {
                let prev = self.battery;
                self.battery = Some(pct);
                let low = self.s.low_battery_percent;
                let crossed = |limit: u32| prev.is_some_and(|old| old > limit) && pct <= limit;
                if self.s.battery_alerts && self.on_ac == Some(false) && (crossed(low) || crossed(10)) {
                    self.show_transient(Transient::Battery { percent: pct, charging: false, low: true });
                }
                self.dirty = true;
            }
        }
    }

    pub(super) fn on_agent(&mut self, alert: Alert) {
        // A finished turn changes the usage numbers.
        self.usage_asked_ms = 0;
        if !self.s.agent_alerts || (alert.kind == AlertKind::Finished && !self.s.agent_alert_on_finish) {
            return;
        }
        // A finished turn in the window you're already looking at needs no alert.
        // "Needs you" always shows: one app window can hold several sessions.
        let looking = alert.hwnd != 0 && unsafe { GetForegroundWindow() }.0 as isize == alert.hwnd;
        if looking && alert.kind == AlertKind::Finished {
            return;
        }
        self.pending_alert = Some(alert.clone());
        self.show_transient(Transient::Agent(alert));
    }

    /// Bring the window Claude Code runs in to the front.
    pub(super) fn open_alert(&mut self) {
        if let Some(a) = self.pending_alert.take()
            && a.hwnd != 0
        {
            let h = HWND(a.hwnd as _);
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
        }
        if matches!(self.transient, Some(Transient::Agent(_))) {
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
        }
        self.expanded = false;
        self.update_targets();
    }

    pub(super) fn draw_transient(&mut self, f: &mut Frame, t: &Transient, r: Rect, a: f32) {
        if a <= 0.0 {
            return;
        }
        let pad = 16.0;
        let icon = Rect::new(r.x + pad - 2.0, r.y, 24.0, r.h);
        let text_x = icon.right() + 8.0;
        let value_w = 46.0;
        match t {
            Transient::Volume { level, muted } => {
                let glyph = if *muted || *level <= 0.001 { GLYPH_MUTE } else { GLYPH_VOL[((level * 3.0).ceil() as usize).min(3)] };
                f.icon(glyph, icon, 15.0, Color::white(0.95 * a));
                let fill = if *muted { 0.0 } else { *level };
                self.hud_bar(f, r, text_x, value_w, fill, Color::white(if *muted { 0.4 } else { 0.95 }), a);
                let label = if *muted { "Muted".to_string() } else { format!("{}", (level * 100.0).round() as u32) };
                f.text(
                    &label,
                    Rect::new(r.right() - pad - value_w, r.y, value_w, r.h),
                    12.5,
                    Weight::Semibold,
                    Align::Right,
                    Color::white(0.9 * a),
                );
            }
            Transient::Brightness(b) => {
                f.icon(GLYPH_BRIGHTNESS, icon, 16.0, Color::white(0.95 * a));
                self.hud_bar(f, r, text_x, value_w, *b as f32 / 100.0, Color::rgba(1.0, 0.92, 0.55, 1.0), a);
                f.text(
                    &format!("{b}"),
                    Rect::new(r.right() - pad - value_w, r.y, value_w, r.h),
                    12.5,
                    Weight::Semibold,
                    Align::Right,
                    Color::white(0.9 * a),
                );
            }
            Transient::Battery { percent, charging, low } => {
                let bat = Rect::new(icon.x, r.cy() - 6.0, 24.0, 12.0);
                draw_battery(f, bat, *percent, *charging, a);
                let (label, color) = if *charging {
                    ("Charging", GREEN)
                } else if *low {
                    ("Battery low", RED)
                } else {
                    ("On battery", Color::white(0.95))
                };
                f.text(
                    label,
                    Rect::new(text_x + 4.0, r.y, r.w - text_x - value_w, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    color.with_alpha(a),
                );
                f.text(
                    &format!("{percent}%"),
                    Rect::new(r.right() - pad - value_w, r.y, value_w, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Right,
                    color.with_alpha(a),
                );
            }
            Transient::Caps(on) => {
                let key = Rect::new(icon.x + 2.0, r.cy() - 10.0, 20.0, 20.0);
                f.stroke_round(key, 5.0, Color::white(0.8 * a), 1.4);
                f.icon(GLYPH_UP, key, 10.0, Color::white(0.95 * a));
                f.text("Caps Lock", Rect::new(text_x, r.y, 150.0, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let (label, c) = if *on { ("On", GREEN) } else { ("Off", Color::white(0.5)) };
                f.text(
                    label,
                    Rect::new(r.right() - pad - value_w, r.y, value_w, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Right,
                    c.with_alpha(a),
                );
            }
            Transient::Bluetooth { name, connected, battery, low } => {
                f.icon(GLYPH_BLUETOOTH, icon, 15.0, if *low { RED } else { BLUE }.with_alpha(a));
                let sw = 92.0;
                // Battery: a small gauge and the percentage instead of "Connected".
                if let (true, Some(pct)) = (*connected, battery) {
                    let c = if *pct <= 20 { RED } else { GREEN };
                    let label = if *low { format!("Low  {pct}%") } else { format!("{pct}%") };
                    let lw = f.measure(&label, 12.5, Weight::Semibold) + 2.0;
                    let lx = r.right() - pad - lw;
                    f.text(&label, Rect::new(lx, r.y, lw, r.h), 12.5, Weight::Semibold, Align::Right, c.with_alpha(a));
                    let gauge = Rect::new(lx - 28.0, r.cy() - 5.5, 22.0, 11.0);
                    draw_battery(f, gauge, *pct as u32, false, a);
                    f.text(
                        name,
                        Rect::new(text_x, r.y, gauge.x - text_x - 8.0, r.h),
                        13.0,
                        Weight::Semibold,
                        Align::Left,
                        Color::white(0.95 * a),
                    );
                    return;
                }
                let status = if *connected { "Connected" } else { "Disconnected" };
                f.text(
                    name,
                    Rect::new(text_x, r.y, r.right() - pad - sw - text_x - 6.0, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
                let c = if *connected { GREEN } else { Color::white(0.5) };
                f.text(status, Rect::new(r.right() - pad - sw, r.y, sw, r.h), 12.0, Weight::Regular, Align::Right, c.with_alpha(a));
            }
            Transient::Snip => self.draw_snip_preview(f, r, a),
            Transient::Colour { rgb, format } => self.draw_colour_popup(f, r, *rgb, *format, a),
            Transient::Text(t) => self.draw_text_popup(f, r, t, a),
            Transient::Mic(state) => {
                let off = *state != Some(false);
                f.icon('\u{E720}', icon, 15.0, Color::white(0.95 * a));
                if off {
                    f.line(icon.x + 5.0, icon.cy() + 8.0, icon.right() - 5.0, icon.cy() - 8.0, RED.with_alpha(a), 1.8);
                }
                let label = if state.is_none() { "No microphone found" } else { "Microphone" };
                f.text(label, Rect::new(text_x, r.y, 180.0, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                if let Some(muted) = state {
                    let (status, c) = if *muted { ("Muted", RED) } else { ("On", GREEN) };
                    f.text(
                        status,
                        Rect::new(r.right() - pad - value_w - 20.0, r.y, value_w + 20.0, r.h),
                        13.0,
                        Weight::Semibold,
                        Align::Right,
                        c.with_alpha(a),
                    );
                }
            }
            Transient::Awake(state) => {
                let c = if state.is_some() { AMBER } else { Color::white(0.95) };
                draw_cup(f, icon.cx(), icon.cy(), 1.0, c.with_alpha(a));
                f.text("Keep awake", Rect::new(text_x, r.y, 120.0, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let (status, c) = match state {
                    Some(min) => (crate::awake::duration_label(*min), AMBER),
                    None => ("Off".to_string(), Color::white(0.5)),
                };
                f.text(
                    &status,
                    Rect::new(text_x + 110.0, r.y, r.right() - pad - text_x - 110.0, r.h),
                    12.5,
                    Weight::Semibold,
                    Align::Right,
                    c.with_alpha(a),
                );
            }
            Transient::AudioDevice(name) => {
                f.icon(output_glyph(name), icon, 15.0, Color::white(0.95 * a));
                let tw = f.measure("Playing on", 12.5, Weight::Regular) + 8.0;
                f.text("Playing on", Rect::new(text_x, r.y, tw, r.h), 12.5, Weight::Regular, Align::Left, Color::white(0.6 * a));
                f.text(
                    name,
                    Rect::new(text_x + tw, r.y, r.right() - 16.0 - text_x - tw, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
            }
            Transient::Reminder(e) => {
                f.icon('\u{E787}', Rect::new(r.x + 20.0, r.y, 28.0, r.h), 18.0, self.accent().with_alpha(a));
                let tx = r.x + 62.0;
                let tw = r.right() - 20.0 - tx;
                let mins = ((e.start - usage::now_ms()) as f64 / 60_000.0).ceil().max(0.0) as i64;
                let when = if mins <= 0 {
                    "Starting now".to_string()
                } else {
                    format!("In {mins} min  ·  {}", super::calendar_view::fmt_clock(e.start))
                };
                f.text(&e.title, Rect::new(tx, r.y + 13.0, tw, 22.0), 14.0, Weight::Semibold, Align::Left, Color::white(0.97 * a));
                let sub = if e.location.is_empty() { when } else { format!("{when}  ·  {}", e.location) };
                f.text(&sub, Rect::new(tx, r.y + 36.0, tw, 20.0), 12.0, Weight::Regular, Align::Left, Color::white(0.62 * a));
            }
            Transient::Welcome => {
                draw_sparkle(f, r.x + 34.0, r.cy(), 12.0, self.accent().with_alpha(a));
                let tx = r.x + 62.0;
                let tw = r.right() - 20.0 - tx;
                f.text(
                    "Hi! This is LwkNotch",
                    Rect::new(tx, r.y + 13.0, tw, 22.0),
                    14.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.97 * a),
                );
                f.text(
                    "Hover to open it. Hidden? Push the cursor to the top edge.",
                    Rect::new(tx, r.y + 36.0, tw, 20.0),
                    11.5,
                    Weight::Regular,
                    Align::Left,
                    Color::white(0.62 * a),
                );
            }
            Transient::Update { release, busy } => {
                f.icon('\u{E896}', icon, 15.0, self.accent().with_alpha(a));
                let label =
                    if *busy { format!("Updating to {}...", release.version) } else { format!("LwkNotch {} is out", release.version) };
                f.text(
                    &label,
                    Rect::new(text_x, r.y, r.right() - 70.0 - text_x, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
                if !*busy {
                    let b = Rect::new(r.right() - 72.0, r.cy() - 12.0, 58.0, 24.0);
                    f.fill_round(b, 12.0, self.accent().with_alpha(0.9 * a));
                    let action = if release.installer.is_some() { "Update" } else { "Get" };
                    f.text(action, b, 11.5, Weight::Semibold, Align::Center, Color::white(a));
                }
            }
            Transient::TimerDone(mode) => {
                let (c, label, action) = match mode {
                    Mode::Focus => (CLAUDE, "Focus done. Time for a break", "Start"),
                    Mode::Break => (GREEN, "Break's over. Back to focus", "Start"),
                };
                f.icon(focus::GLYPH_TIMER, icon, 15.0, c.with_alpha(a));
                f.text(
                    label,
                    Rect::new(text_x, r.y, r.right() - 70.0 - text_x, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
                let b = Rect::new(r.right() - 64.0, r.cy() - 12.0, 50.0, 24.0);
                f.fill_round(b, 12.0, c.with_alpha(0.9 * a));
                f.text(action, b, 11.5, Weight::Semibold, Align::Center, Color::white(a));
            }
            Transient::Download { name, path } => {
                let done = path.is_some();
                f.icon(GLYPH_DOWNLOAD, icon, 15.0, if done { GREEN.with_alpha(a) } else { Color::white(0.9 * a) });
                let verb = if done { "Downloaded" } else { "Downloading" };
                let tw = f.measure(verb, 13.0, Weight::Semibold) + 8.0;
                f.text(verb, Rect::new(text_x, r.y, tw, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let right = if done { 40.0 } else { 16.0 };
                f.text(
                    name,
                    Rect::new(text_x + tw, r.y, r.right() - right - text_x - tw, r.h),
                    12.5,
                    Weight::Regular,
                    Align::Left,
                    Color::white(0.6 * a),
                );
                if done {
                    f.icon(GLYPH_FORWARD, Rect::new(r.right() - 36.0, r.y, 24.0, r.h), 11.0, Color::white(0.7 * a));
                }
            }
            Transient::Wifi { connected, ssid } => {
                let c = if *connected { Color::white(0.95) } else { Color::white(0.45) };
                f.icon('\u{E701}', icon, 15.0, c.with_alpha(a));
                let label = if *connected { format!("Connected to {ssid}") } else { "Wi-Fi disconnected".to_string() };
                f.text(
                    &label,
                    Rect::new(text_x, r.y, r.right() - pad - text_x, r.h),
                    13.0,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
            }
            Transient::Privacy { mic, app } => {
                let (glyph, c, what) = if *mic { (GLYPH_MIC, ORANGE, "microphone") } else { (GLYPH_CAMERA, GREEN, "camera") };
                f.icon(glyph, icon, 15.0, c.with_alpha(a));
                let label = format!("{app} is using your {what}");
                f.text(
                    &label,
                    Rect::new(text_x, r.y, r.right() - pad - text_x, r.h),
                    12.5,
                    Weight::Semibold,
                    Align::Left,
                    Color::white(0.95 * a),
                );
            }
            Transient::Agent(alert) => {
                let hovered = self.hover;
                draw_sparkle(f, r.x + 34.0, r.cy(), 13.0, CLAUDE.with_alpha(a));
                let tx = r.x + 62.0;
                let tw = r.right() - 44.0 - tx;
                f.text(&alert.title, Rect::new(tx, r.y + 13.0, tw, 22.0), 14.0, Weight::Semibold, Align::Left, Color::white(0.97 * a));
                f.text(&alert.body, Rect::new(tx, r.y + 36.0, tw, 20.0), 12.0, Weight::Regular, Align::Left, Color::white(0.62 * a));
                let go = Rect::new(r.right() - 40.0, r.cy() - 14.0, 28.0, 28.0);
                if hovered {
                    f.fill_circle(go.cx(), go.cy(), 14.0, Color::white(0.12 * a));
                }
                f.icon(GLYPH_FORWARD, go, 12.0, Color::white(0.85 * a));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn hud_bar(&self, f: &mut Frame, r: Rect, x: f32, value_w: f32, fill: f32, c: Color, a: f32) {
        let bar = Rect::new(x + 4.0, r.cy() - 3.0, r.right() - 16.0 - value_w - x - 10.0, 6.0);
        f.fill_round(bar, 3.0, Color::white(0.16 * a));
        if fill > 0.0 {
            f.fill_round(Rect::new(bar.x, bar.y, (bar.w * fill.clamp(0.0, 1.0)).max(6.0), bar.h), 3.0, c.with_alpha(a));
        }
    }
}

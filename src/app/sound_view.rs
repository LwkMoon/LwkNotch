//! Sound panel (speaker button in the header): master volume for the output
//! device and a slider per app. Click or drag a slider, scroll over it, or
//! click an icon to mute.

use super::*;
use crate::mixer::Mixer;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Slider {
    Master,
    App(usize),
}

const ROW: f32 = 34.0;

impl App {
    pub(super) fn refresh_mixer(&mut self) {
        if self.slider_drag.is_none() {
            self.mixer = Mixer::read();
            self.mixer_read_ms = usage::now_ms();
            self.dirty = true;
        }
    }

    fn slider_value(&self, s: Slider) -> f32 {
        match (&self.mixer, s) {
            (Some(m), Slider::Master) => m.master,
            (Some(m), Slider::App(i)) => m.apps.get(i).map(|a| a.volume).unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub(super) fn set_slider(&mut self, s: Slider, v: f32) {
        if let Some(m) = self.mixer.as_mut() {
            match s {
                Slider::Master => m.set_master(v),
                Slider::App(i) => m.set_app(i, v),
            }
        }
        self.dirty = true;
    }

    /// Slider value for a cursor x (DIPs) inside the slider's track.
    pub(super) fn slider_at(&self, track: Rect, x: f32) -> f32 {
        ((x - track.x) / track.w).clamp(0.0, 1.0)
    }

    pub(super) fn nudge_slider(&mut self, s: Slider, delta: f32) {
        let v = self.slider_value(s) + delta;
        self.set_slider(s, v);
    }

    pub(super) fn toggle_mute(&mut self, s: Slider) {
        if let Some(m) = self.mixer.as_mut() {
            match s {
                Slider::Master => m.toggle_master_mute(),
                Slider::App(i) => m.toggle_app_mute(i),
            }
        }
        self.dirty = true;
    }

    /// Draw one slider row; registers the track and the mute button.
    #[allow(clippy::too_many_arguments)]
    fn slider_row(&mut self, f: &mut Frame, row: Rect, s: Slider, label: &str, icon: Option<(String, u64)>, muted: bool, a: f32) {
        let mute_r = Rect::new(row.x, row.cy() - 13.0, 26.0, 26.0);
        if self.hovered_btn == Some(Btn::Mute(s)) {
            f.fill_circle(mute_r.cx(), mute_r.cy(), 13.0, Color::white(0.1 * a));
        }
        match icon {
            Some((path, _)) => match self.file_icon(&path, 18.0) {
                Some((img, id)) => {
                    f.image(id, &img, Rect::new(mute_r.cx() - 9.0, mute_r.cy() - 9.0, 18.0, 18.0), 0.0, a * if muted { 0.4 } else { 1.0 })
                }
                None => f.icon('\u{E7F5}', mute_r, 12.0, Color::white(0.7 * a)),
            },
            None => {
                let glyph = if muted { '\u{E74F}' } else { '\u{E767}' };
                f.icon(glyph, mute_r, 13.0, Color::white(0.9 * a));
            }
        }
        if muted && matches!(s, Slider::App(_)) {
            f.line(mute_r.x + 6.0, mute_r.bottom() - 6.0, mute_r.right() - 6.0, mute_r.y + 6.0, RED.with_alpha(a), 1.6);
        }
        self.buttons.push((mute_r, Btn::Mute(s)));

        let name_r = Rect::new(mute_r.right() + 8.0, row.y, 112.0, row.h);
        let weight = if s == Slider::Master { Weight::Semibold } else { Weight::Regular };
        f.text(label, name_r, 12.0, weight, Align::Left, Color::white(0.9 * a));
        let value_w = 34.0;
        let track = Rect::new(name_r.right() + 8.0, row.cy() - 2.0, row.right() - value_w - name_r.right() - 16.0, 4.0);
        let v = self.slider_value(s);
        let hot = self.hovered_btn == Some(Btn::Slider(s)) || self.slider_drag.is_some_and(|(d, _)| d == s);
        let c = if muted { Color::white(0.35) } else { self.accent() };
        f.fill_round(track, 2.0, Color::white(0.15 * a));
        f.fill_round(Rect::new(track.x, track.y, (track.w * v).max(4.0), track.h), 2.0, c.with_alpha(a));
        f.fill_circle(track.x + track.w * v, track.cy(), if hot { 7.0 } else { 5.5 }, Color::white(a));
        f.text(
            &format!("{}", (v * 100.0).round() as u32),
            Rect::new(row.right() - value_w, row.y, value_w, row.h),
            11.5,
            Weight::Semibold,
            Align::Right,
            Color::white(0.7 * a),
        );
        // A taller hit area than the thin track.
        self.buttons.push((Rect::new(track.x - 6.0, row.y + 4.0, track.w + 12.0, row.h - 8.0), Btn::Slider(s)));
        self.slider_tracks.push((s, track));
    }

    pub(super) fn draw_sound(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        self.slider_tracks.clear();
        let top = r.y + 40.0;
        let Some((device, muted)) = self.mixer.as_ref().map(|m| (m.device.clone(), m.master_muted)) else {
            f.text(
                "No audio device found",
                Rect::new(r.x, top + 60.0, r.w, 20.0),
                12.0,
                Weight::Regular,
                Align::Center,
                Color::white(0.45 * a),
            );
            return;
        };
        // Microphone mute (same as Alt+Shift+M), right of the output picker.
        let has_mic = self.mic.0;
        let mic_w = if has_mic { 36.0 } else { 0.0 };
        if has_mic {
            let b = Rect::new(r.right() - pad - 28.0, top, 28.0, 28.0);
            let mic_muted = self.mic.1;
            if mic_muted {
                f.fill_circle(b.cx(), b.cy(), 14.0, RED.with_alpha(0.22 * a));
            } else if self.hovered_btn == Some(Btn::MicMute) {
                f.fill_circle(b.cx(), b.cy(), 14.0, Color::white(0.12 * a));
            }
            let c = if mic_muted { RED } else { Color::white(0.9) };
            f.icon(GLYPH_MIC, b, 12.0, c.with_alpha(a));
            if mic_muted {
                f.line(b.x + 8.0, b.bottom() - 7.0, b.right() - 8.0, b.y + 7.0, RED.with_alpha(a), 1.6);
            }
            self.buttons.push((b, Btn::MicMute));
        }
        // Output device: click to pick another one.
        let out = Rect::new(r.x + pad, top, r.w - pad * 2.0 - mic_w, 28.0);
        let open = self.sound_outputs.is_some();
        if open || self.hovered_btn == Some(Btn::OutputMenu) {
            f.fill_round(out, 9.0, Color::white(if open { 0.1 } else { 0.07 } * a));
        }
        f.icon(output_glyph(&device), Rect::new(out.x + 8.0, out.y, 18.0, out.h), 12.0, Color::white(0.85 * a));
        f.text("Output", Rect::new(out.x + 32.0, out.y, 60.0, out.h), 11.5, Weight::Regular, Align::Left, Color::white(0.5 * a));
        f.text(
            &device,
            Rect::new(out.x + 86.0, out.y, out.w - 86.0 - 30.0, out.h),
            12.0,
            Weight::Semibold,
            Align::Left,
            Color::white(0.92 * a),
        );
        let chevron = if open { '\u{E70E}' } else { '\u{E70D}' };
        f.icon(chevron, Rect::new(out.right() - 26.0, out.y, 18.0, out.h), 9.0, Color::white(0.6 * a));
        self.buttons.push((out, Btn::OutputMenu));

        if let Some(outputs) = self.sound_outputs.clone() {
            let mut y = out.bottom() + 6.0;
            if outputs.is_empty() {
                f.text(
                    "No output devices",
                    Rect::new(r.x, y + 20.0, r.w, 20.0),
                    12.0,
                    Weight::Regular,
                    Align::Center,
                    Color::white(0.45 * a),
                );
            }
            for (i, o) in outputs.iter().enumerate() {
                if y + 30.0 > r.bottom() - 6.0 {
                    break;
                }
                let row = Rect::new(out.x, y, out.w, 30.0);
                let btn = Btn::Output(i);
                if self.hovered_btn == Some(btn) {
                    f.fill_round(row, 9.0, Color::white(0.08 * a));
                }
                let c = if o.default { self.accent() } else { Color::white(0.85) };
                f.icon(output_glyph(&o.name), Rect::new(row.x + 8.0, row.y, 18.0, row.h), 12.0, c.with_alpha(a));
                f.text(
                    &o.name,
                    Rect::new(row.x + 32.0, row.y, row.w - 64.0, row.h),
                    12.0,
                    if o.default { Weight::Semibold } else { Weight::Regular },
                    Align::Left,
                    Color::white(0.9 * a),
                );
                if o.default {
                    f.icon('\u{E73E}', Rect::new(row.right() - 28.0, row.y, 18.0, row.h), 11.0, self.accent().with_alpha(a));
                }
                self.buttons.push((row, btn));
                y += 32.0;
            }
            return;
        }

        let master = Rect::new(r.x + pad, out.bottom() + 2.0, r.w - pad * 2.0, 40.0);
        self.slider_row(f, master, Slider::Master, "Volume", None, muted, a);
        f.fill_rect(Rect::new(r.x + pad, master.bottom() + 4.0, r.w - pad * 2.0, 1.0), Color::white(0.08 * a));

        let list = Rect::new(r.x + pad, master.bottom() + 10.0, r.w - pad * 2.0, r.bottom() - master.bottom() - 24.0);
        let apps: Vec<(String, String, bool)> =
            self.mixer.as_ref().map(|m| m.apps.iter().map(|a| (a.name.clone(), a.path.clone(), a.muted)).collect()).unwrap_or_default();
        if apps.is_empty() {
            f.text(
                "No apps are playing sound",
                Rect::new(list.x, list.y + 24.0, list.w, 20.0),
                12.0,
                Weight::Regular,
                Align::Center,
                Color::white(0.4 * a),
            );
            return;
        }
        let max_scroll = (apps.len() as f32 * ROW - list.h).max(0.0);
        self.sound_scroll = self.sound_scroll.clamp(0.0, max_scroll);
        f.push_clip(list);
        for (i, (name, path, muted)) in apps.iter().enumerate() {
            let y = list.y + i as f32 * ROW - self.sound_scroll;
            if y + ROW < list.y || y > list.bottom() {
                continue;
            }
            let icon = (!path.is_empty()).then(|| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                ("mixer", path).hash(&mut h);
                (path.clone(), h.finish())
            });
            self.slider_row(f, Rect::new(list.x, y, list.w, ROW), Slider::App(i), name, icon, *muted, a);
        }
        f.pop_clip();
    }
}

//! The collapsed notch: live activities (music, downloads, timer) and
//! status dots.

use super::*;

impl App {
    /// "report.pdf · 45.2 MB · 3.1 MB/s" (or a count when several are running).
    pub(super) fn download_label(&self) -> String {
        match self.downloads.as_slice() {
            [] => String::new(),
            [d] => {
                let speed = if d.speed > 1.0 { format!(" · {}/s", downloads::fmt_bytes(d.speed)) } else { String::new() };
                format!("{} · {}{speed}", d.name, downloads::fmt_bytes(d.size as f64))
            }
            many => {
                let speed: f64 = many.iter().map(|d| d.speed).sum();
                format!("{} downloads · {}/s", many.len(), downloads::fmt_bytes(speed))
            }
        }
    }

    /// Status dots: mic (orange), camera (green), mic muted (red), Claude waiting (Claude orange),
    /// quiet mode (lavender), keep awake (amber).
    pub(super) fn indicator_dots(&self) -> Vec<Color> {
        let mut v = Vec::new();
        if self.s.privacy_indicators && self.privacy.mic.is_some() {
            v.push(ORANGE);
        }
        if self.s.privacy_indicators && self.privacy.cam.is_some() {
            v.push(GREEN);
        }
        if self.s.privacy_indicators && self.mic == (true, true) {
            v.push(RED);
        }
        if self.pending_alert.is_some() {
            v.push(CLAUDE);
        }
        if self.quiet() {
            v.push(Color::rgba(0.62, 0.55, 1.0, 1.0));
        }
        if self.awake.is_some() {
            v.push(AMBER);
        }
        v
    }

    /// Pop-ups are paused (tray → Pause pop-ups for 1 hour).
    pub(super) fn quiet(&self) -> bool {
        self.quiet_until.is_some_and(|t| t > usage::now_ms())
    }

    pub(super) fn draw_collapsed(&mut self, f: &mut Frame, body: Rect, a: f32) {
        let ch = self.s.collapsed_height;
        let pad = (ch - 20.0) / 2.0 + 4.0;
        let dots = self.indicator_dots();
        let dots_w = dots.len() as f32 * 10.0;
        for (i, c) in dots.iter().enumerate() {
            let x = body.right() - pad - 3.5 - i as f32 * 10.0;
            f.fill_circle(x, body.y + ch / 2.0, 3.5, c.with_alpha(a));
        }
        let timer = self.timer.clone().filter(Timer::running);
        if let (Some(t), true, false) = (&timer, self.downloads.is_empty(), self.info.has_session) {
            // Timer only: icon on the left, countdown in the middle.
            let c = if t.mode == Mode::Focus { CLAUDE } else { GREEN };
            let icon = Rect::new(body.x + pad - 2.0, body.y, 20.0, ch);
            f.icon(focus::GLYPH_TIMER, icon, 12.0, c.with_alpha(a));
            let tr = Rect::new(icon.right() + 6.0, body.y, body.right() - pad - dots_w - icon.right() - 10.0, ch);
            let what = if t.mode == Mode::Focus { "Focus" } else { "Break" };
            f.text(&format!("{}  ·  {what}", t.label()), tr, 12.0, Weight::Semibold, Align::Center, Color::white(0.88 * a));
            return;
        }
        if !self.downloads.is_empty() && !self.info.has_session {
            // Download only: arrow on the left, progress text in the middle.
            let icon = Rect::new(body.x + pad - 2.0, body.y, 20.0, ch);
            f.icon(GLYPH_DOWNLOAD, icon, 12.0, GREEN.with_alpha(a));
            let tr = Rect::new(icon.right() + 6.0, body.y, body.right() - pad - dots_w - icon.right() - 10.0, ch);
            f.text(&self.download_label(), tr, 11.5, Weight::Regular, Align::Center, Color::white(0.78 * a));
            return;
        }
        if !self.info.has_session {
            return;
        }
        let pad_right = pad + dots_w;
        let art_size = ch - 12.0;
        let art = Rect::new(body.x + pad, body.y + (ch - art_size) / 2.0, art_size, art_size);
        match &self.info.art {
            Some(img) => f.image(self.info.art_id, img, art, 5.0, a),
            None => f.icon(GLYPH_MUSIC, art, 12.0, Color::white(0.7 * a)),
        }
        // Visualizer bars on the right.
        let accent = crate::theme::get(&self.s.theme).music_colour().or(self.info.accent).unwrap_or(Color::white(0.9));
        let bars = 4;
        let bw = 3.0;
        let gap = 2.5;
        let total = bars as f32 * bw + (bars - 1) as f32 * gap;
        let bx = body.right() - pad_right - total;
        let mid = body.y + ch / 2.0;
        let t = self.start.elapsed().as_secs_f32();
        for i in 0..bars {
            let hgt = if self.info.playing && self.s.show_visualizer {
                let ph = i as f32 * 1.7;
                let v = 0.55 + 0.45 * ((t * (5.0 + i as f32 * 1.3) + ph).sin() * (t * 2.3 + ph * 0.5).cos());
                (4.0 + v * (ch - 16.0)).max(3.0)
            } else {
                3.0
            };
            let r = Rect::new(bx + i as f32 * (bw + gap), mid - hgt / 2.0, bw, hgt);
            f.fill_round(r, bw / 2.0, accent.with_alpha(a));
        }
        // Title in the middle.
        let tx = art.right() + 8.0;
        let tw = bx - 8.0 - tx;
        if let (true, true, Some(t)) = (tw > 30.0, self.downloads.is_empty(), &timer) {
            let c = if t.mode == Mode::Focus { CLAUDE } else { GREEN };
            f.text(&t.label(), Rect::new(tx, body.y, tw, ch), 12.0, Weight::Semibold, Align::Center, c.with_alpha(a));
        } else if tw > 30.0 && !self.downloads.is_empty() {
            f.text(
                &format!("↓ {}", self.download_label()),
                Rect::new(tx, body.y, tw, ch),
                11.5,
                Weight::Regular,
                Align::Center,
                GREEN.with_alpha(0.9 * a),
            );
        } else if tw > 30.0 {
            let label =
                if self.info.artist.is_empty() { self.info.title.clone() } else { format!("{} · {}", self.info.title, self.info.artist) };
            f.text(&label, Rect::new(tx, body.y, tw, ch), 11.5, Weight::Regular, Align::Center, Color::white(0.72 * a));
        }
    }
}

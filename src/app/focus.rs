//! Focus tab: a Pomodoro-style timer and a quick note.
//!
//! The timer keeps running when the notch is collapsed or hidden (the small
//! notch shows the countdown) and pops up when time is up. The note is saved
//! to %APPDATA%\LwkNotch\note.txt.

use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mode {
    Focus,
    Break,
}

#[derive(Clone, Debug)]
pub(super) struct Timer {
    pub mode: Mode,
    pub total_ms: i64,
    /// While running: when it ends. While paused: None.
    pub ends_at: Option<i64>,
    /// While paused: what's left.
    pub left_ms: i64,
}

impl Timer {
    pub fn new(mode: Mode, minutes: u32) -> Self {
        let total = minutes as i64 * 60_000;
        Self { mode, total_ms: total, ends_at: None, left_ms: total }
    }
    pub fn running(&self) -> bool {
        self.ends_at.is_some()
    }
    pub fn left(&self) -> i64 {
        match self.ends_at {
            Some(end) => (end - usage::now_ms()).max(0),
            None => self.left_ms,
        }
    }
    pub fn label(&self) -> String {
        let s = (self.left() + 999) / 1000;
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn note_path() -> std::path::PathBuf {
    crate::settings::dir().join("note.txt")
}

pub(super) fn load_note() -> String {
    std::fs::read_to_string(note_path()).unwrap_or_default()
}

const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_PAUSE: char = '\u{E769}';
const GLYPH_RESET: char = '\u{E72C}';
const GLYPH_MINUS: char = '\u{E738}';
const GLYPH_PLUS: char = '\u{E710}';
pub(super) const GLYPH_TIMER: char = '\u{E916}';

impl App {
    pub(super) fn save_note(&mut self, text: String) {
        self.note = text;
        let _ = std::fs::write(note_path(), &self.note);
    }

    pub(super) fn timer_minutes(&self, mode: Mode) -> u32 {
        match mode {
            Mode::Focus => self.s.focus_minutes,
            Mode::Break => self.s.break_minutes,
        }
    }

    pub(super) fn timer_toggle(&mut self) {
        let t = self.timer.get_or_insert_with(|| Timer::new(Mode::Focus, self.s.focus_minutes));
        match t.ends_at {
            Some(_) => {
                t.left_ms = t.left();
                t.ends_at = None;
            }
            None => {
                if t.left_ms <= 0 {
                    t.left_ms = t.total_ms;
                }
                t.ends_at = Some(usage::now_ms() + t.left_ms);
            }
        }
        self.update_timer_tick();
        self.update_targets();
    }

    /// Keep awake on (for the length set in settings) or off, with a pop-up.
    pub(super) fn toggle_awake(&mut self) {
        let on = self.awake.is_none();
        self.set_awake(on);
        self.show_transient(Transient::Awake(on.then_some(self.s.keep_awake_minutes)));
    }

    pub(super) fn set_awake(&mut self, on: bool) {
        self.kill_timer(T_AWAKE);
        self.awake = None;
        if on {
            let min = self.s.keep_awake_minutes;
            let ms = min as i64 * 60_000;
            self.awake = Some((min > 0).then(|| usage::now_ms() + ms));
            if min > 0 {
                self.set_timer(T_AWAKE, ms as u32);
            }
        }
        crate::awake::set(on, self.s.keep_awake_screen);
        self.update_targets();
    }

    pub(super) fn timer_reset(&mut self) {
        let mode = self.timer.as_ref().map(|t| t.mode).unwrap_or(Mode::Focus);
        self.timer = Some(Timer::new(mode, self.timer_minutes(mode)));
        self.update_timer_tick();
        self.update_targets();
    }

    pub(super) fn timer_mode(&mut self, mode: Mode) {
        self.timer = Some(Timer::new(mode, self.timer_minutes(mode)));
        self.update_timer_tick();
        self.update_targets();
    }

    /// Change the current mode's length by `delta` minutes (only while stopped).
    pub(super) fn timer_adjust(&mut self, delta: i32) {
        let mode = self.timer.as_ref().map(|t| t.mode).unwrap_or(Mode::Focus);
        if self.timer.as_ref().is_some_and(Timer::running) {
            return;
        }
        let m = (self.timer_minutes(mode) as i32 + delta).clamp(1, 240) as u32;
        match mode {
            Mode::Focus => self.s.focus_minutes = m,
            Mode::Break => self.s.break_minutes = m,
        }
        settings::save(&self.s);
        self.timer = Some(Timer::new(mode, m));
        self.dirty = true;
    }

    /// One tick a second while a timer runs; nothing otherwise.
    pub(super) fn update_timer_tick(&mut self) {
        if self.timer.as_ref().is_some_and(Timer::running) {
            if !self.timer_pending(T_TIMER) {
                self.set_timer(T_TIMER, 1000);
            }
        } else {
            self.kill_timer(T_TIMER);
        }
        self.dirty = true;
    }

    pub(super) fn on_timer_tick(&mut self) {
        let Some(t) = self.timer.as_ref() else { return self.kill_timer(T_TIMER) };
        if t.running() && t.left() == 0 {
            let finished = t.mode;
            unsafe {
                use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
                let _ = PlaySoundW(w!("SystemAsterisk"), None, SND_ALIAS | SND_ASYNC);
            }
            let next = if finished == Mode::Focus {
                self.pomodoros += 1;
                Mode::Break
            } else {
                Mode::Focus
            };
            self.timer = Some(Timer::new(next, self.timer_minutes(next)));
            self.update_timer_tick();
            self.show_transient(Transient::TimerDone(finished));
            self.update_targets();
        }
        self.dirty = true;
    }

    pub(super) fn draw_focus(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let top = r.y + 40.0;
        let t = self.timer.clone().unwrap_or_else(|| Timer::new(Mode::Focus, self.s.focus_minutes));
        let left = Rect::new(r.x + pad, top, 196.0, r.h - 40.0 - 14.0);

        // Mode chips.
        let mut x = left.x;
        for (label, mode) in [("Focus", Mode::Focus), ("Break", Mode::Break)] {
            let w = f.measure(label, 11.0, Weight::Semibold) + 20.0;
            let chip = Rect::new(x, left.y, w, 22.0);
            let selected = t.mode == mode;
            let btn = Btn::TimerMode(mode == Mode::Break);
            if selected {
                f.fill_round(chip, 11.0, Color::white(0.14 * a));
            } else if self.hovered_btn == Some(btn) {
                f.fill_round(chip, 11.0, Color::white(0.07 * a));
            }
            f.text(label, chip, 11.0, Weight::Semibold, Align::Center, Color::white(if selected { 0.95 } else { 0.5 } * a));
            self.buttons.push((chip, btn));
            x += w + 4.0;
        }
        // Pomodoros done this session.
        for i in 0..self.pomodoros.min(8) {
            f.fill_circle(left.right() - 4.0 - i as f32 * 9.0, left.y + 11.0, 3.0, self.accent().with_alpha(a));
        }

        // Big countdown with -/+ around it while stopped.
        let time_r = Rect::new(left.x, left.y + 30.0, left.w, 46.0);
        let accent = if t.mode == Mode::Focus { self.accent() } else { GREEN };
        f.text(&t.label(), time_r, 38.0, Weight::Semibold, Align::Center, Color::white(0.96 * a));
        if !t.running() {
            let minus = Rect::new(time_r.x, time_r.cy() - 12.0, 24.0, 24.0);
            let plus = Rect::new(time_r.right() - 24.0, time_r.cy() - 12.0, 24.0, 24.0);
            self.button(f, minus, Btn::TimerAdjust(-1), GLYPH_MINUS, 10.0, a);
            self.button(f, plus, Btn::TimerAdjust(1), GLYPH_PLUS, 10.0, a);
        }
        let bar = Rect::new(left.x + 10.0, time_r.bottom() + 4.0, left.w - 20.0, 4.0);
        let done = 1.0 - t.left() as f32 / t.total_ms.max(1) as f32;
        f.fill_round(bar, 2.0, Color::white(0.12 * a));
        if done > 0.0 {
            f.fill_round(Rect::new(bar.x, bar.y, (bar.w * done).max(4.0), bar.h), 2.0, accent.with_alpha(a));
        }

        // Start / pause and reset.
        let by = bar.bottom() + 12.0;
        let main = Rect::new(left.cx() - 52.0, by, 76.0, 30.0);
        let hovered = self.hovered_btn == Some(Btn::TimerToggle);
        f.fill_round(main, 15.0, accent.with_alpha(if hovered { 1.0 } else { 0.85 } * a));
        let (glyph, label) = if t.running() { (GLYPH_PAUSE, "Pause") } else { (GLYPH_PLAY, "Start") };
        f.icon(glyph, Rect::new(main.x + 10.0, main.y, 16.0, main.h), 10.0, Color::white(a));
        f.text(label, Rect::new(main.x + 26.0, main.y, main.w - 32.0, main.h), 12.0, Weight::Semibold, Align::Center, Color::white(a));
        self.buttons.push((main, Btn::TimerToggle));
        let reset = Rect::new(main.right() + 8.0, by + 1.0, 28.0, 28.0);
        self.button(f, reset, Btn::TimerReset, GLYPH_RESET, 11.0, a);
        // Keep awake, left of Start: amber while it's on.
        let cup = Rect::new(main.x - 36.0, by + 1.0, 28.0, 28.0);
        let on = self.awake.is_some();
        if on {
            f.fill_circle(cup.cx(), cup.cy(), cup.w / 2.0, AMBER.with_alpha(0.2 * a));
        } else if self.hovered_btn == Some(Btn::Awake) {
            f.fill_circle(cup.cx(), cup.cy(), cup.w / 2.0, Color::white(0.12 * a));
        }
        let c = if on { AMBER } else { Color::white(0.92) };
        draw_cup(f, cup.cx() + 0.5, cup.cy() + 0.5, 0.78, c.with_alpha(a));
        self.buttons.push((cup, Btn::Awake));

        // Quick note.
        let note = Rect::new(left.right() + 18.0, top, r.right() - pad - left.right() - 18.0, r.h - 40.0 - 14.0);
        f.fill_rect(Rect::new(note.x - 9.0, note.y, 1.0, note.h - 6.0), Color::white(0.07 * a));
        let editing = self.edit_text(Field::Note).map(str::to_string);
        let box_r = Rect::new(note.x, note.y, note.w, note.h - 4.0);
        let hover = self.hovered_btn == Some(Btn::Field(Field::Note));
        if editing.is_some() || hover {
            f.fill_round(box_r, 10.0, Color::white(if editing.is_some() { 0.09 } else { 0.05 } * a));
        }
        if editing.is_some() {
            f.stroke_round(box_r, 10.0, Color::white(0.3 * a), 1.0);
        }
        let text_r = Rect::new(box_r.x + 10.0, box_r.y + 8.0, box_r.w - 20.0, box_r.h - 16.0);
        let text = editing.clone().unwrap_or_else(|| self.note.clone());
        if text.is_empty() {
            let hint = if editing.is_some() { "Type a note…" } else { "Quick note: click to write" };
            f.text(hint, Rect::new(text_r.x, text_r.y, text_r.w, 16.0), 12.0, Weight::Regular, Align::Left, Color::white(0.35 * a));
        } else {
            // Keep the end in view while typing a long note.
            let h = f.wrapped_height(&text, text_r.w, 12.0);
            let shift = if editing.is_some() { (h - text_r.h + 4.0).max(0.0) } else { 0.0 };
            f.push_clip(text_r);
            let shifted = Rect::new(text_r.x, text_r.y - shift, text_r.w, text_r.h + shift);
            f.text_wrapped(&text, shifted, 12.0, Color::white(0.88 * a));
            if editing.is_some() {
                let (cx, cy, ch) = f.caret_after(&text, shifted, 12.0);
                f.line(cx + 1.0, cy + 1.0, cx + 1.0, cy + ch - 1.0, Color::white(0.9 * a), 1.2);
            }
            f.pop_clip();
        }
        if editing.is_some() && text.is_empty() {
            f.line(text_r.x, text_r.y + 1.0, text_r.x, text_r.y + 15.0, Color::white(0.9 * a), 1.2);
        }
        self.buttons.push((box_r, Btn::Field(Field::Note)));
    }
}

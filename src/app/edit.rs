//! Single- and multi-line text fields inside the notch.
//!
//! The notch normally never takes keyboard focus. While a field is being
//! edited it temporarily becomes activatable, takes focus, and gives it back
//! to the previous window when editing ends.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{App, EDITING, clean_username};
use crate::settings;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Field {
    GithubUser,
    CalendarUrl,
    Note,
    WeatherCity,
    ClipSearch,
}

#[derive(Clone, Debug)]
pub(super) struct Edit {
    pub field: Field,
    pub text: String,
}

impl Field {
    fn max_len(self) -> usize {
        match self {
            Field::GithubUser => 60,
            Field::CalendarUrl => 2000,
            Field::Note => 3000,
            Field::WeatherCity => 60,
            Field::ClipSearch => 100,
        }
    }
    fn multiline(self) -> bool {
        self == Field::Note
    }
}

impl App {
    /// Text currently being edited in `field`, if any.
    pub(super) fn edit_text(&self, field: Field) -> Option<&str> {
        self.editing.as_ref().filter(|e| e.field == field).map(|e| e.text.as_str())
    }

    pub(super) fn start_edit(&mut self, field: Field) {
        if self.editing.as_ref().is_some_and(|e| e.field == field) {
            return;
        }
        self.end_edit(true);
        let text = match field {
            Field::GithubUser => self.s.github_username.clone(),
            Field::CalendarUrl => String::new(),
            Field::Note => self.note.clone(),
            Field::WeatherCity => self.s.weather_city.clone(),
            Field::ClipSearch => self.clip_query.clone(),
        };
        self.editing = Some(Edit { field, text });
        EDITING.with(|e| e.set(true));
        unsafe {
            self.edit_prev_fg = GetForegroundWindow().0 as isize;
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & !WS_EX_NOACTIVATE.0;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
        self.dirty = true;
    }

    pub(super) fn end_edit(&mut self, commit: bool) {
        let Some(edit) = self.editing.take() else { return };
        EDITING.with(|e| e.set(false));
        unsafe {
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 | WS_EX_NOACTIVATE.0;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
            if self.edit_prev_fg != 0 && GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(HWND(self.edit_prev_fg as _));
            }
        }
        if commit {
            match edit.field {
                Field::GithubUser => {
                    let user = clean_username(&edit.text);
                    if user != self.s.github_username {
                        self.s.github_username = user;
                        settings::save(&self.s);
                        self.gh = None;
                        self.gh_error = None;
                        self.on_tab_shown();
                    }
                }
                Field::CalendarUrl => self.add_calendar_url(&edit.text),
                Field::Note => self.save_note(edit.text),
                Field::WeatherCity => {
                    self.s.weather_city = edit.text.trim().to_string();
                    settings::save(&self.s);
                    self.weather_error = None;
                    self.refresh_weather(true);
                }
                Field::ClipSearch => self.clip_query = edit.text,
            }
        } else if edit.field == Field::ClipSearch {
            self.clip_query.clear();
        }
        self.dirty = true;
    }

    pub(super) fn on_char(&mut self, c: u16) {
        if c == 13 && self.editing.as_ref().is_some_and(|e| e.field == Field::ClipSearch) {
            return self.clip_search_enter();
        }
        let Some(edit) = self.editing.as_mut() else { return };
        let field = edit.field;
        match c {
            8 => {
                edit.text.pop();
            }
            13 if field.multiline() => edit.text.push('\n'),
            13 => return self.end_edit(true),
            // Escape: a note is kept (never lose typing), other fields cancel.
            27 => return self.end_edit(field.multiline()),
            22 => {
                // Ctrl+V
                if let Some(t) = crate::clipboard::read_text(self.owner) {
                    let t = match field {
                        Field::GithubUser => clean_username(&t),
                        Field::CalendarUrl => t.trim().to_string(),
                        Field::Note => t.replace("\r\n", "\n"),
                        Field::WeatherCity => t.trim().to_string(),
                        Field::ClipSearch => t.lines().next().unwrap_or("").trim().to_string(),
                    };
                    edit.text.push_str(&t);
                }
            }
            c if c >= 32 => {
                if let Some(ch) = char::from_u32(c as u32) {
                    let ok = match field {
                        Field::GithubUser => ch.is_ascii_alphanumeric() || "-@/.".contains(ch),
                        Field::CalendarUrl => !ch.is_whitespace(),
                        Field::Note => true,
                        Field::WeatherCity => ch.is_alphanumeric() || " ,.-'".contains(ch),
                        Field::ClipSearch => true,
                    };
                    if ok {
                        edit.text.push(ch);
                    }
                }
            }
            _ => {}
        }
        let max = field.max_len();
        if edit.text.chars().count() > max {
            edit.text = edit.text.chars().take(max).collect();
        }
        self.dirty = true;
    }
}

//! Calendar tab: a month grid and the agenda for the selected day, with
//! events from iCal links (Google / Outlook).

use super::*;
use crate::calendar::{self, Event, civil_from_days, days_from_civil};

const DAY_MS: i64 = 86_400_000;
const GLYPH_PREV_MONTH: char = '\u{E76B}';
const GLYPH_NEXT_MONTH: char = '\u{E76C}';
const MONTH_NAMES: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

impl App {
    /// Today's local day number (days since 1970-01-01).
    pub(super) fn today(&self) -> i64 {
        (usage::now_ms() + calendar::local_offset_ms()).div_euclid(DAY_MS)
    }

    /// Events overlapping a local day.
    pub(super) fn events_on(&self, day: i64) -> Vec<Event> {
        let Some(cal) = &self.cal else { return Vec::new() };
        let off = calendar::local_offset_ms();
        let (a, b) = (day * DAY_MS - off, (day + 1) * DAY_MS - off);
        cal.events.iter().filter(|e| e.start < b && e.end.max(e.start + 1) > a).cloned().collect()
    }

    /// The next event that hasn't ended yet (for Home).
    pub(super) fn next_event(&self) -> Option<Event> {
        let now = usage::now_ms();
        let cal = self.cal.as_ref()?;
        cal.events.iter().find(|e| !e.all_day && e.end > now && e.start < now + 2 * DAY_MS).cloned()
    }

    /// Arm one timer for the next event reminder (nothing runs in between).
    pub(super) fn schedule_reminder(&mut self) {
        self.kill_timer(T_REMIND);
        let lead = self.s.event_reminder_minutes as i64 * 60_000;
        if lead == 0 {
            return;
        }
        let now = usage::now_ms();
        let next = self.cal.as_ref().and_then(|c| {
            c.events
                .iter()
                .filter(|e| !e.all_day && e.start > now && !self.reminded.contains(&(e.start, e.title.clone())))
                .map(|e| e.start - lead)
                .min()
        });
        if let Some(at) = next {
            // SetTimer can't wait longer than ~24 days; re-arm in chunks.
            let ms = (at - now).clamp(500, 6 * 3_600_000) as u32;
            self.set_timer(T_REMIND, ms);
        }
    }

    pub(super) fn refresh_calendar(&mut self, force: bool) {
        if self.s.calendar_urls.is_empty() || self.cal_loading {
            return;
        }
        let stale = match &self.cal {
            Some(c) => c.urls != self.s.calendar_urls || usage::now_ms() - c.fetched_ms > calendar::REFRESH_MS,
            None => true,
        };
        if stale || force {
            self.cal_loading = true;
            calendar::fetch(self.s.calendar_urls.clone(), self.hwnd, WM_APP_CALENDAR);
        }
    }

    pub(super) fn add_calendar_url(&mut self, url: &str) {
        let url = url.trim();
        if url.is_empty() || self.s.calendar_urls.iter().any(|u| u == url) {
            return;
        }
        if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("webcal://")) {
            self.cal_error = Some("Paste a link that starts with https://".into());
            return;
        }
        self.s.calendar_urls.push(url.to_string());
        settings::save(&self.s);
        self.cal_error = None;
        self.refresh_calendar(true);
    }

    pub(super) fn clear_calendars(&mut self) {
        self.s.calendar_urls.clear();
        settings::save(&self.s);
        self.cal = None;
        self.cal_error = None;
        let _ = std::fs::remove_file(crate::settings::dir().join("calendar.json"));
        self.dirty = true;
    }

    pub(super) fn draw_calendar(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let top = r.y + 40.0;
        let today = self.today();
        let (ty, tm, _) = civil_from_days(today);
        let total = (tm - 1) + self.cal_month as i64;
        let (y, m) = (ty + total.div_euclid(12), total.rem_euclid(12) + 1);
        let selected = self.cal_selected.unwrap_or(today);

        // Month grid.
        let grid = Rect::new(r.x + pad, top, 190.0, r.h - 40.0 - 14.0);
        f.text(
            &format!("{} {}", MONTH_NAMES[(m - 1) as usize], y),
            Rect::new(grid.x + 2.0, grid.y, 130.0, 20.0),
            12.5,
            Weight::Semibold,
            Align::Left,
            Color::white(0.92 * a),
        );
        let prev = Rect::new(grid.right() - 46.0, grid.y - 2.0, 22.0, 22.0);
        let next = Rect::new(grid.right() - 22.0, grid.y - 2.0, 22.0, 22.0);
        self.button(f, prev, Btn::CalPrev, GLYPH_PREV_MONTH, 9.0, a);
        self.button(f, next, Btn::CalNext, GLYPH_NEXT_MONTH, 9.0, a);
        let cw = grid.w / 7.0;
        let ch = 21.0;
        for (i, d) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            f.text(
                d,
                Rect::new(grid.x + i as f32 * cw, grid.y + 22.0, cw, 14.0),
                9.5,
                Weight::Semibold,
                Align::Center,
                Color::white(0.35 * a),
            );
        }
        let first = days_from_civil(y, m, 1);
        let lead = (first + 3).rem_euclid(7); // Monday = 0
        let start = first - lead;
        let gy = grid.y + 38.0;
        for i in 0..42 {
            let day = start + i;
            let (_, dm, dd) = civil_from_days(day);
            let cell = Rect::new(grid.x + (i % 7) as f32 * cw, gy + (i / 7) as f32 * ch, cw, ch);
            let in_month = dm == m;
            if day == today {
                f.fill_circle(cell.cx(), cell.cy(), 9.5, self.accent().with_alpha(a));
            } else if day == selected {
                f.fill_circle(cell.cx(), cell.cy(), 9.5, Color::white(0.16 * a));
            } else if self.hovered_btn == Some(Btn::CalDay(day)) {
                f.fill_circle(cell.cx(), cell.cy(), 9.5, Color::white(0.08 * a));
            }
            let alpha = if day == today {
                1.0
            } else if in_month {
                0.85
            } else {
                0.25
            };
            f.text(
                &dd.to_string(),
                cell,
                10.5,
                if day == today { Weight::Bold } else { Weight::Regular },
                Align::Center,
                Color::white(alpha * a),
            );
            if in_month && day != today && !self.events_on(day).is_empty() {
                f.fill_circle(cell.cx(), cell.bottom() - 2.0, 1.4, self.accent().with_alpha(0.9 * a));
            }
            self.buttons.push((cell, Btn::CalDay(day)));
        }

        // Agenda.
        let list = Rect::new(grid.right() + 18.0, top, r.right() - pad - grid.right() - 18.0, r.h - 40.0 - 14.0);
        f.fill_rect(Rect::new(list.x - 9.0, list.y, 1.0, list.h - 6.0), Color::white(0.07 * a));
        let (_, sm, sd) = civil_from_days(selected);
        let wd = WEEKDAYS[((selected + 4).rem_euclid(7)) as usize];
        let heading = match selected - today {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            -1 => "Yesterday".to_string(),
            _ => format!("{wd}, {sd} {}", MONTHS[(sm - 1) as usize]),
        };
        f.text(&heading, Rect::new(list.x, list.y, list.w, 20.0), 12.5, Weight::Semibold, Align::Left, Color::white(0.92 * a));

        if self.s.calendar_urls.is_empty() || self.edit_text(Field::CalendarUrl).is_some() {
            self.draw_calendar_link(f, list, a);
            return;
        }
        let events = self.events_on(selected);
        let mut y = list.y + 26.0;
        if events.is_empty() {
            let msg = if self.cal.is_none() {
                if self.cal_loading { "Loading events…" } else { self.cal_error.as_deref().unwrap_or("No events") }
            } else {
                "No events"
            };
            f.text(msg, Rect::new(list.x, y, list.w, 18.0), 11.5, Weight::Regular, Align::Left, Color::white(0.4 * a));
        }
        let now = usage::now_ms();
        for e in events.iter().take(5) {
            let past = e.end < now && !e.all_day;
            let when = if e.all_day { "All day".to_string() } else { format!("{} – {}", fmt_clock(e.start), fmt_clock(e.end)) };
            f.fill_round(Rect::new(list.x, y + 3.0, 3.0, 26.0), 1.5, self.accent().with_alpha(if past { 0.35 } else { 1.0 } * a));
            f.text(
                &e.title,
                Rect::new(list.x + 10.0, y, list.w - 10.0, 17.0),
                12.0,
                Weight::Semibold,
                Align::Left,
                Color::white(if past { 0.45 } else { 0.92 } * a),
            );
            let sub = if e.location.is_empty() { when } else { format!("{when}  ·  {}", e.location) };
            f.text(
                &sub,
                Rect::new(list.x + 10.0, y + 16.0, list.w - 10.0, 15.0),
                10.5,
                Weight::Regular,
                Align::Left,
                Color::white(0.45 * a),
            );
            y += 36.0;
        }
        if events.len() > 5 {
            f.text(
                &format!("+{} more", events.len() - 5),
                Rect::new(list.x + 10.0, y, list.w, 14.0),
                10.5,
                Weight::Regular,
                Align::Left,
                Color::white(0.4 * a),
            );
        }
        // Footer: linked calendars.
        let foot = Rect::new(list.x, list.bottom() - 18.0, list.w, 18.0);
        let n = self.s.calendar_urls.len();
        let label = format!("{n} calendar{} linked", if n == 1 { "" } else { "s" });
        f.text(&label, foot, 10.0, Weight::Regular, Align::Left, Color::white(0.3 * a));
        let add = Rect::new(foot.right() - 92.0, foot.y - 3.0, 44.0, 22.0);
        let remove = Rect::new(foot.right() - 46.0, foot.y - 3.0, 46.0, 22.0);
        for (b, label, btn) in [(add, "Add", Btn::Field(Field::CalendarUrl)), (remove, "Clear", Btn::CalClear)] {
            if self.hovered_btn == Some(btn) {
                f.fill_round(b, 11.0, Color::white(0.1 * a));
            }
            f.text(label, b, 10.5, Weight::Semibold, Align::Center, Color::white(0.55 * a));
            self.buttons.push((b, btn));
        }
    }

    /// The "paste your calendar link" field and help text.
    fn draw_calendar_link(&mut self, f: &mut Frame, list: Rect, a: f32) {
        let editing = self.edit_text(Field::CalendarUrl).map(str::to_string);
        let field = Rect::new(list.x, list.y + 28.0, list.w, 28.0);
        f.fill_round(field, 8.0, Color::white(if editing.is_some() { 0.12 } else { 0.07 } * a));
        if editing.is_some() {
            f.stroke_round(field, 8.0, Color::white(0.35 * a), 1.0);
        }
        let tr = Rect::new(field.x + 10.0, field.y, field.w - 20.0, field.h);
        match &editing {
            Some(t) if !t.is_empty() => {
                // Show the end of long links, where the typing happens.
                let shown: String = if t.chars().count() > 34 {
                    format!("…{}", t.chars().rev().take(33).collect::<Vec<_>>().into_iter().rev().collect::<String>())
                } else {
                    t.clone()
                };
                f.text(&shown, tr, 11.5, Weight::Regular, Align::Left, Color::white(0.9 * a));
                let w = f.measure(&shown, 11.5, Weight::Regular).min(tr.w);
                f.line(tr.x + w + 1.0, field.y + 7.0, tr.x + w + 1.0, field.bottom() - 7.0, Color::white(0.9 * a), 1.2);
            }
            Some(_) => {
                f.text("Paste the link (Ctrl+V), then Enter", tr, 11.5, Weight::Regular, Align::Left, Color::white(0.4 * a));
                f.line(tr.x, field.y + 7.0, tr.x, field.bottom() - 7.0, Color::white(0.9 * a), 1.2);
            }
            None => f.text("Add a calendar link", tr, 11.5, Weight::Semibold, Align::Left, Color::white(0.75 * a)),
        }
        self.buttons.push((field, Btn::Field(Field::CalendarUrl)));
        let help = [
            "Google: Settings → your calendar →",
            "“Secret address in iCal format”",
            "Outlook: Settings → Calendar → Shared",
            "calendars → Publish → ICS link",
        ];
        for (i, line) in help.iter().enumerate() {
            f.text(
                line,
                Rect::new(list.x, field.bottom() + 8.0 + i as f32 * 15.0, list.w, 14.0),
                10.0,
                Weight::Regular,
                Align::Left,
                Color::white(0.38 * a),
            );
        }
        if let Some(e) = &self.cal_error {
            f.text(e, Rect::new(list.x, list.bottom() - 18.0, list.w, 16.0), 10.5, Weight::Regular, Align::Left, RED.with_alpha(a));
        }
    }
}

/// Local "10:30 AM" (or 24h per the system's format) for a UTC timestamp.
pub(super) fn fmt_clock(ms: i64) -> String {
    let local = ms + calendar::local_offset_ms();
    let t = local.rem_euclid(DAY_MS) / 60_000;
    let st = windows::Win32::Foundation::SYSTEMTIME {
        wHour: (t / 60) as u16,
        wMinute: (t % 60) as u16,
        wYear: 2000,
        wMonth: 1,
        wDay: 1,
        ..Default::default()
    };
    let mut buf = [0u16; 32];
    let n = unsafe {
        windows::Win32::Globalization::GetTimeFormatEx(
            PCWSTR::null(),
            windows::Win32::Globalization::TIME_NOSECONDS,
            Some(&st),
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

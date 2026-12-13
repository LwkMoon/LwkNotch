//! Calendar events from iCal (.ics) links, e.g. Google Calendar's "secret
//! address in iCal format" or an Outlook published calendar.
//!
//! Windows only lets packaged Store apps read its own calendar, so links are
//! the most reliable way for a small desktop app. Fetched in the background,
//! cached on disk, refreshed every 30 minutes while the calendar is in view.

use std::collections::HashSet;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const REFRESH_MS: i64 = 30 * 60 * 1000;
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Event {
    /// UTC milliseconds.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Calendar {
    pub fetched_ms: i64,
    pub urls: Vec<String>,
    pub events: Vec<Event>,
    pub error: Option<String>,
}

static RESULT: Mutex<Option<Calendar>> = Mutex::new(None);

pub fn take_result() -> Option<Calendar> {
    RESULT.lock().unwrap().take()
}

fn cache_path() -> std::path::PathBuf {
    crate::settings::dir().join("calendar.json")
}

pub fn load_cache() -> Option<Calendar> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()
}

/// Fetch all links in the background; posts `msg` when done.
pub fn fetch(urls: Vec<String>, hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let now = crate::usage::now_ms();
        let off = local_offset_ms();
        let from = (now + off).div_euclid(DAY_MS) * DAY_MS - off - DAY_MS;
        let to = from + 40 * DAY_MS;
        let mut events = Vec::new();
        let mut error = None;
        for url in &urls {
            match crate::http::get(url) {
                Ok(text) if text.contains("BEGIN:VCALENDAR") => events.extend(parse(&text, from, to, off)),
                Ok(_) => error = Some("That link isn't an iCal calendar".to_string()),
                Err(e) => error = Some(if e == "404" { "Calendar link not found".into() } else { e }),
            }
        }
        events.sort_by_key(|e| (e.start, e.end));
        events.dedup();
        let cal = Calendar { fetched_ms: now, urls, events, error };
        if let Ok(json) = serde_json::to_string(&cal) {
            let _ = std::fs::write(cache_path(), json);
        }
        *RESULT.lock().unwrap() = Some(cal);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

/// Local time minus UTC, in milliseconds.
pub fn local_offset_ms() -> i64 {
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    unsafe {
        let utc = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        let mut local = FILETIME::default();
        if FileTimeToLocalFileTime(&utc, &mut local).is_err() {
            return 0;
        }
        let a = ((utc.dwHighDateTime as i64) << 32) | utc.dwLowDateTime as i64;
        let b = ((local.dwHighDateTime as i64) << 32) | local.dwLowDateTime as i64;
        (b - a) / 10_000
    }
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    let next = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
    next - days_from_civil(y, m, 1)
}

/// One content line: NAME;PARAMS:VALUE
struct Prop<'a> {
    name: String,
    params: &'a str,
    value: &'a str,
}

fn split_prop(line: &str) -> Option<Prop<'_>> {
    // The value starts at the first ':' that isn't inside a quoted parameter.
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let head = &line[..colon];
    let (name, params) = match head.find(';') {
        Some(i) => (&head[..i], &head[i + 1..]),
        None => (head, ""),
    };
    Some(Prop { name: name.to_ascii_uppercase(), params, value: &line[colon + 1..] })
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\")
}

/// Parse a DATE or DATE-TIME. Returns (UTC ms, all-day).
/// Times with a TZID or no zone are treated as this computer's local time.
fn parse_time(value: &str, params: &str, off: i64) -> Option<(i64, bool)> {
    let v = value.trim();
    let num = |a: usize, b: usize| v.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(4, 6)?, num(6, 8)?);
    let day = days_from_civil(y, m, d);
    if v.len() == 8 || params.to_ascii_uppercase().contains("VALUE=DATE") && !v.contains('T') {
        return Some((day * DAY_MS - off, true));
    }
    let (h, mi, s) = (num(9, 11)?, num(11, 13)?, num(13, 15).unwrap_or(0));
    let local = day * DAY_MS + ((h * 60 + mi) * 60 + s) * 1000;
    Some(if v.ends_with('Z') { (local, false) } else { (local - off, false) })
}

/// "PT1H30M", "P1D" → milliseconds.
fn parse_duration(v: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut num = 0i64;
    let mut in_time = false;
    for c in v.trim_start_matches(['+', '-']).chars() {
        match c {
            'P' => {}
            'T' => in_time = true,
            '0'..='9' => num = num * 10 + c.to_digit(10)? as i64,
            'W' => (total, num) = (total + num * 7 * DAY_MS, 0),
            'D' => (total, num) = (total + num * DAY_MS, 0),
            'H' if in_time => (total, num) = (total + num * 3_600_000, 0),
            'M' if in_time => (total, num) = (total + num * 60_000, 0),
            'S' if in_time => (total, num) = (total + num * 1000, 0),
            _ => return None,
        }
    }
    Some(total)
}

#[derive(Default)]
struct Raw {
    uid: String,
    title: String,
    location: String,
    start: Option<(i64, bool)>,
    end: Option<i64>,
    duration: Option<i64>,
    rrule: Option<String>,
    exdates: Vec<i64>,
    recurrence_id: Option<i64>,
    cancelled: bool,
}

/// Parse a calendar and expand repeating events within [from, to).
pub fn parse(text: &str, from: i64, to: i64, off: i64) -> Vec<Event> {
    // Unfold continuation lines.
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut raws = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut depth = 0; // ignore nested components (VALARM)
    for line in &lines {
        let Some(p) = split_prop(line) else { continue };
        match (p.name.as_str(), p.value) {
            ("BEGIN", "VEVENT") => {
                cur = Some(Raw::default());
                depth = 0;
            }
            ("BEGIN", _) if cur.is_some() => depth += 1,
            ("END", "VEVENT") => raws.extend(cur.take()),
            ("END", _) if cur.is_some() => depth -= 1,
            _ => {
                let Some(r) = cur.as_mut() else { continue };
                if depth > 0 {
                    continue;
                }
                match p.name.as_str() {
                    "UID" => r.uid = p.value.to_string(),
                    "SUMMARY" => r.title = unescape(p.value),
                    "LOCATION" => r.location = unescape(p.value),
                    "DTSTART" => r.start = parse_time(p.value, p.params, off),
                    "DTEND" => r.end = parse_time(p.value, p.params, off).map(|t| t.0),
                    "DURATION" => r.duration = parse_duration(p.value),
                    "RRULE" => r.rrule = Some(p.value.to_string()),
                    "EXDATE" => r.exdates.extend(p.value.split(',').filter_map(|v| parse_time(v, p.params, off).map(|t| t.0))),
                    "RECURRENCE-ID" => r.recurrence_id = parse_time(p.value, p.params, off).map(|t| t.0),
                    "STATUS" => r.cancelled = p.value.eq_ignore_ascii_case("CANCELLED"),
                    _ => {}
                }
            }
        }
    }
    // Occurrences moved or cancelled individually replace the series instance.
    let overridden: HashSet<(String, i64)> = raws.iter().filter_map(|r| r.recurrence_id.map(|t| (r.uid.clone(), t))).collect();

    let mut out = Vec::new();
    for r in &raws {
        let Some((start, all_day)) = r.start else { continue };
        let length = r.end.map(|e| e - start).or(r.duration).unwrap_or(if all_day { DAY_MS } else { 0 }).max(0);
        let mut emit = |s: i64| {
            if r.cancelled || s + length.max(1) <= from || s >= to {
                return;
            }
            if r.exdates.iter().any(|&x| (x - s).abs() < 60_000) {
                return;
            }
            if r.recurrence_id.is_none() && overridden.contains(&(r.uid.clone(), s)) {
                return;
            }
            let title = if r.title.is_empty() { "(No title)".to_string() } else { r.title.clone() };
            out.push(Event { start: s, end: s + length, all_day, title, location: r.location.clone() });
        };
        match (&r.rrule, r.recurrence_id) {
            (Some(rule), None) => expand(rule, start, off, to, &mut emit),
            _ => emit(start),
        }
    }
    out
}

/// Expand an RRULE (FREQ, INTERVAL, COUNT, UNTIL, BYDAY for weekly).
fn expand(rule: &str, start: i64, off: i64, to: i64, emit: &mut dyn FnMut(i64)) {
    let mut freq = "";
    let mut interval = 1i64;
    let mut count: Option<i64> = None;
    let mut until: Option<i64> = None;
    let mut byday: Vec<i64> = Vec::new(); // 0 = Monday
    for part in rule.split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k.to_ascii_uppercase().as_str() {
            "FREQ" => freq = v,
            "INTERVAL" => interval = v.parse().unwrap_or(1).max(1),
            "COUNT" => count = v.parse().ok(),
            "UNTIL" => until = parse_time(v, "", off).map(|t| if t.1 { t.0 + DAY_MS - 1 } else { t.0 }),
            "BYDAY" => {
                for d in v.split(',') {
                    let code: String = d.chars().filter(|c| c.is_ascii_alphabetic()).collect();
                    if let Some(i) = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|x| x.eq_ignore_ascii_case(&code)) {
                        byday.push(i as i64);
                    }
                }
            }
            _ => {}
        }
    }
    let limit = until.unwrap_or(i64::MAX).min(to);
    let local = start + off;
    let day0 = local.div_euclid(DAY_MS);
    let tod = local.rem_euclid(DAY_MS);
    let (y0, m0, d0) = civil_from_days(day0);
    let mut emitted = 0i64;
    let mut go = |s: i64, emitted: &mut i64| -> bool {
        if s > limit || count.is_some_and(|c| *emitted >= c) {
            return false;
        }
        if s >= start {
            emit(s);
            *emitted += 1;
        }
        true
    };
    for k in 0..5000i64 {
        match freq.to_ascii_uppercase().as_str() {
            "DAILY" => {
                if !go((day0 + k * interval) * DAY_MS + tod - off, &mut emitted) {
                    return;
                }
            }
            "WEEKLY" => {
                let monday = day0 - (day0 + 3).rem_euclid(7); // 1970-01-01 was a Thursday
                let week = monday + k * 7 * interval;
                let days: Vec<i64> = if byday.is_empty() { vec![(day0 + 3).rem_euclid(7)] } else { byday.clone() };
                let mut days = days;
                days.sort();
                for wd in days {
                    if !go((week + wd) * DAY_MS + tod - off, &mut emitted) {
                        return;
                    }
                }
            }
            "MONTHLY" => {
                let total = (m0 - 1) + k * interval;
                let (y, m) = (y0 + total.div_euclid(12), total.rem_euclid(12) + 1);
                if d0 <= days_in_month(y, m) && !go(days_from_civil(y, m, d0) * DAY_MS + tod - off, &mut emitted) {
                    return;
                }
                if days_from_civil(y, m, 1) * DAY_MS - off > limit {
                    return;
                }
            }
            "YEARLY" => {
                let y = y0 + k * interval;
                if d0 <= days_in_month(y, m0) && !go(days_from_civil(y, m0, d0) * DAY_MS + tod - off, &mut emitted) {
                    return;
                }
                if days_from_civil(y, 1, 1) * DAY_MS - off > limit {
                    return;
                }
            }
            _ => {
                go(start, &mut emitted);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_expands() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Standup\r\nDTSTART:20261214T100000Z\r\nDTEND:20261214T101500Z\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4\r\nEXDATE:20261216T100000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Holiday\\, yay\r\nDTSTART;VALUE=DATE:20261225\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let from = days_from_civil(2026, 12, 13) * DAY_MS;
        let to = from + 40 * DAY_MS;
        let ev = parse(ics, from, to, 0);
        let standups: Vec<_> = ev.iter().filter(|e| e.title == "Standup").collect();
        // Mon 14, (Wed 16 excluded), Mon 21, Wed 23 = 3 of the 4 counted occurrences.
        assert_eq!(standups.len(), 3);
        assert_eq!(standups[0].end - standups[0].start, 15 * 60_000);
        let hol = ev.iter().find(|e| e.title == "Holiday, yay").unwrap();
        assert!(hol.all_day);
        assert_eq!(civil_from_days(hol.start.div_euclid(DAY_MS)), (2026, 12, 25));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT1H30M"), Some(90 * 60_000));
        assert_eq!(parse_duration("P1D"), Some(DAY_MS));
    }
}

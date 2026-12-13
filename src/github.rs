//! GitHub contributions for any username, no login: the public contribution
//! calendar at github.com/users/<name>/contributions, fetched with Windows'
//! own WinHTTP, parsed, and cached on disk for an hour.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

pub const REFRESH_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Day {
    /// Days since 1970-01-01.
    pub day: i64,
    pub level: u8,
    pub count: u32,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Contributions {
    pub username: String,
    pub fetched_ms: i64,
    pub days: Vec<Day>,
    pub total: u32,
}

impl Contributions {
    /// (current streak, longest streak) in days.
    pub fn streaks(&self) -> (u32, u32) {
        let mut longest = 0;
        let mut run = 0;
        for d in &self.days {
            run = if d.count > 0 || d.level > 0 { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        // Current: count back from the last day; today not done yet doesn't break it.
        let mut current = 0;
        let mut it = self.days.iter().rev().peekable();
        if it.peek().is_some_and(|d| d.count == 0 && d.level == 0) {
            it.next();
        }
        for d in it {
            if d.count > 0 || d.level > 0 {
                current += 1;
            } else {
                break;
            }
        }
        (current, longest)
    }
}

static RESULT: Mutex<Option<std::result::Result<Contributions, String>>> = Mutex::new(None);

pub fn take_result() -> Option<std::result::Result<Contributions, String>> {
    RESULT.lock().unwrap().take()
}

fn cache_path() -> std::path::PathBuf {
    crate::settings::dir().join("github.json")
}

pub fn load_cache() -> Option<Contributions> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()
}

fn save_cache(c: &Contributions) {
    if let Ok(json) = serde_json::to_string(c) {
        let _ = std::fs::write(cache_path(), json);
    }
}

/// Fetch in the background; posts `msg` to `hwnd` when done.
pub fn fetch(username: String, hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let r = valid_username(&username)
            .then(|| get(&format!("/users/{username}/contributions")))
            .unwrap_or_else(|| Err("That isn't a valid GitHub username".into()))
            .and_then(|html| parse(&username, &html));
        if let Ok(c) = &r {
            save_cache(c);
        }
        *RESULT.lock().unwrap() = Some(r);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

pub fn valid_username(u: &str) -> bool {
    !u.is_empty() && u.len() <= 39 && u.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !u.starts_with('-')
}

/// HTTPS GET from github.com; returns the body.
fn get(path: &str) -> std::result::Result<String, String> {
    unsafe {
        let session = WinHttpOpen(w!("LwkNotch"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("Network unavailable".into());
        }
        let _close_session = Closer(session);
        let _ = WinHttpSetTimeouts(session, 5000, 5000, 10000, 15000);
        let connect = WinHttpConnect(session, w!("github.com"), INTERNET_DEFAULT_HTTPS_PORT, 0);
        if connect.is_null() {
            return Err("Couldn't reach github.com".into());
        }
        let _close_connect = Closer(connect);
        let request = WinHttpOpenRequest(connect, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
        if request.is_null() {
            return Err("Couldn't create the request".into());
        }
        let _close_request = Closer(request);
        WinHttpSendRequest(request, None, None, 0, 0, 0).map_err(|_| "Couldn't reach github.com".to_string())?;
        WinHttpReceiveResponse(request, std::ptr::null_mut()).map_err(|_| "No response from github.com".to_string())?;

        let mut status = 0u32;
        let mut len = 4u32;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut _ as _),
            &mut len,
            std::ptr::null_mut(),
        );
        if status == 404 {
            return Err("No GitHub user with that name".into());
        }
        if status != 200 {
            return Err(format!("GitHub answered {status}"));
        }
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr() as _, avail, &mut read).is_err() || read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > 8 << 20 {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }
}

struct Closer(*mut core::ffi::c_void);

impl Drop for Closer {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    Some(&tag[start..end])
}

/// "2026-12-13" → days since 1970-01-01.
fn parse_date(s: &str) -> Option<i64> {
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    Some(era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468)
}

fn parse(username: &str, html: &str) -> std::result::Result<Contributions, String> {
    use std::collections::HashMap;
    // Tooltips hold the exact counts: <tool-tip for="contribution-day-component-0-0">3 contributions on …</tool-tip>
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for part in html.split("<tool-tip").skip(1) {
        let Some(close) = part.find('>') else { continue };
        let Some(id) = attr(&part[..close], "for") else { continue };
        let text = part[close + 1..].split("</tool-tip>").next().unwrap_or("").trim();
        let n: String = text.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(|c| *c != ',').collect();
        counts.insert(id, n.parse().unwrap_or(0));
    }
    let mut days = Vec::new();
    for part in html.split("<td").skip(1) {
        let Some(close) = part.find('>') else { continue };
        let tag = &part[..close];
        let (Some(date), Some(level)) = (attr(tag, "data-date"), attr(tag, "data-level")) else { continue };
        let Some(day) = parse_date(date) else { continue };
        let count = attr(tag, "id").and_then(|id| counts.get(id).copied()).unwrap_or(0);
        days.push(Day { day, level: level.parse().unwrap_or(0).min(4), count });
    }
    if days.is_empty() {
        return Err("Couldn't read the contribution calendar".into());
    }
    days.sort_by_key(|d| d.day);
    days.dedup_by_key(|d| d.day);
    let summed: u32 = days.iter().map(|d| d.count).sum();
    // The headline number ("1,234 contributions in the last year"), if present.
    let total = html
        .find("contributions\n")
        .and_then(|i| {
            let before = html[..i].trim_end();
            let digits: String = before.chars().rev().take_while(|c| c.is_ascii_digit() || *c == ',').collect::<String>().chars().rev().filter(|c| *c != ',').collect();
            digits.parse().ok()
        })
        .unwrap_or(summed);
    Ok(Contributions { username: username.to_string(), fetched_ms: crate::usage::now_ms(), days, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calendar() {
        let html = r#"<h2 id="js-contribution-activity-description">
      1,204
      contributions
        in the last year
</h2>
<td tabindex="0" data-date="2026-12-12" id="contribution-day-component-6-52" data-level="2" class="ContributionCalendar-day"></td>
<td tabindex="0" data-date="2026-12-13" id="contribution-day-component-0-53" data-level="0" class="ContributionCalendar-day"></td>
<td tabindex="0" data-date="2026-12-11" id="contribution-day-component-5-52" data-level="1" class="ContributionCalendar-day"></td>
<tool-tip id="t1" for="contribution-day-component-6-52" class="sr-only">7 contributions on December 12th.</tool-tip>
<tool-tip id="t2" for="contribution-day-component-0-53" class="sr-only">No contributions on December 13th.</tool-tip>
<tool-tip id="t3" for="contribution-day-component-5-52" class="sr-only">1 contribution on December 11th.</tool-tip>"#;
        let c = parse("someone", html).unwrap();
        assert_eq!(c.total, 1204);
        assert_eq!(c.days.len(), 3);
        assert_eq!(c.days[0].count, 1);
        assert_eq!(c.days[1].count, 7);
        assert_eq!(c.streaks(), (2, 2));
        assert_eq!(parse_date("1970-01-01"), Some(0));
    }
}

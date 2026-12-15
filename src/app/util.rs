//! Small drawing and formatting helpers shared by the views.

use super::*;

/// Small battery icon with fill level and a bolt while charging.
pub(super) fn draw_battery(f: &mut Frame, r: Rect, pct: u32, charging: bool, a: f32) {
    let low = pct <= 20 && !charging;
    let c = if charging {
        GREEN
    } else if low {
        RED
    } else {
        Color::white(0.9)
    };
    let body = Rect::new(r.x, r.y, r.w - 2.5, r.h);
    f.stroke_round(body, 3.0, Color::white(0.55 * a), 1.0);
    f.fill_round(Rect::new(body.right() + 0.5, r.cy() - 2.5, 2.0, 5.0), 1.0, Color::white(0.55 * a));
    let inner = Rect::new(body.x + 2.0, body.y + 2.0, (body.w - 4.0) * (pct.min(100) as f32 / 100.0), body.h - 4.0);
    if inner.w > 0.5 {
        f.fill_round(inner, 1.5, c.with_alpha(a));
    }
    if charging {
        f.icon(GLYPH_BOLT, body, r.h * 0.8, Color::white(a));
    }
}

/// Claude-style sparkle: four rays crossing at the center.
pub(super) fn draw_sparkle(f: &mut Frame, cx: f32, cy: f32, r: f32, c: Color) {
    for i in 0..4 {
        let ang = i as f32 * std::f32::consts::PI / 4.0;
        let len = if i % 2 == 0 { r } else { r * 0.78 };
        let (dx, dy) = (ang.cos() * len, ang.sin() * len);
        f.line(cx - dx, cy - dy, cx + dx, cy + dy, c, r * 0.28);
    }
    f.fill_circle(cx, cy, r * 0.22, c);
}

/// A coffee cup on a saucer, with steam, about 16 px wide at `s` = 1.
pub(super) fn draw_cup(f: &mut Frame, cx: f32, cy: f32, s: f32, c: Color) {
    let w = 1.4 * s;
    // Handle first, so the cup's side covers its inner half.
    f.stroke_round(Rect::new(cx + 1.5 * s, cy - 1.0 * s, 4.5 * s, 4.5 * s), 2.2 * s, c, w);
    f.fill_round(Rect::new(cx - 6.0 * s, cy - 2.5 * s, 9.0 * s, 7.5 * s), 2.0 * s, c);
    f.line(cx - 7.5 * s, cy + 6.5 * s, cx + 5.5 * s, cy + 6.5 * s, c, w);
    for x in [-3.6, -0.4] {
        f.line(cx + x * s, cy - 8.0 * s, cx + x * s, cy - 5.0 * s, c, w);
    }
}

pub(super) const CLIP_TAB_HEIGHT: f32 = 262.0;
pub(super) const HOTKEY_SNIP: usize = 1;
pub(super) const HOTKEY_TOGGLE: usize = 2;
pub(super) const HOTKEY_CLIPBOARD: usize = 3;
pub(super) const HOTKEY_MIC: usize = 4;
pub(super) const HOTKEY_AWAKE: usize = 5;
pub(super) const HOTKEY_COLOUR: usize = 6;
pub(super) const HOTKEY_TEXT: usize = 7;

/// "Alt+Shift+S" → (modifiers, virtual key).
pub(super) fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_uppercase()) {
        match part.as_str() {
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "ALT" => mods |= MOD_ALT,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" => mods |= MOD_WIN,
            "PRINTSCREEN" | "PRTSC" => vk = Some(0x2C),
            p if p.len() == 1 && p.chars().all(|c| c.is_ascii_alphanumeric()) => vk = Some(p.as_bytes()[0] as u32),
            p if p.starts_with('F') && p[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n)) => {
                vk = Some(0x70 + p[1..].parse::<u32>().unwrap() - 1)
            }
            _ => return None,
        }
    }
    vk.map(|v| (mods, v))
}
/// The header needs this much room for all tabs and status icons.
pub(super) const MIN_EXPANDED_W: f32 = 460.0;
/// Height of the quick-launch row under Home.
pub(super) const LAUNCH_ROW: f32 = 62.0;
pub(super) const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub(super) const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Days since 1970-01-01 → (year, month, day).
pub(super) fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// Today's local weekday, 0 = Sunday.
pub(super) fn local_weekday() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wDayOfWeek as u32 }
}

pub(super) fn fmt_ago(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

pub(super) fn fmt_duration(ms: i64) -> String {
    let m = (ms.max(0) / 60_000) as u64;
    if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m}m") }
}

pub(super) fn fmt_thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Aspect-fit `w × h` into `r`, centered.
pub(super) fn fit_rect(r: Rect, w: f32, h: f32) -> Rect {
    let s = (r.w / w).min(r.h / h);
    let (fw, fh) = (w * s, h * s);
    Rect::new(r.cx() - fw / 2.0, r.cy() - fh / 2.0, fw, fh)
}

/// "@name", "github.com/name" or "https://github.com/name" → "name".
pub(super) fn clean_username(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('/');
    let t = t.rsplit('/').next().unwrap_or(t);
    t.trim_start_matches('@').chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(39).collect()
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub(super) fn local_time() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

pub(super) fn local_date() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, w!("ddd, d MMM"), Some(&mut buf), PCWSTR::null()) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

pub(super) fn open_settings_file() {
    let path = HSTRING::from(settings::path().as_os_str());
    unsafe {
        let r = ShellExecuteW(None, w!("open"), &path, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if (r.0 as isize) <= 32 {
            ShellExecuteW(None, w!("open"), w!("notepad.exe"), &path, PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

/// Headphones or speaker icon for an output device name.
pub(super) fn output_glyph(name: &str) -> char {
    let n = name.to_lowercase();
    let headphones = ["head", "ear", "buds", "airpods", "hands-free", "wh-", "wf-"].iter().any(|k| n.contains(k));
    if headphones { '\u{E7F6}' } else { '\u{E7F5}' }
}

/// Clipboard search: case-insensitive match on the whole text; images only
/// show while the search is empty. `query` must already be lowercase.
pub(super) fn clip_matches_query(data: &crate::clipboard::ClipData, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    match data {
        crate::clipboard::ClipData::Text(t) => t.to_lowercase().contains(query),
        crate::clipboard::ClipData::Image { .. } => false,
    }
}

#[cfg(test)]
mod clip_search_tests {
    use super::clip_matches_query;
    use crate::clipboard::ClipData;

    #[test]
    fn matches_text_case_insensitively() {
        let t = ClipData::Text("Meeting at 5PM\nroom 204".into());
        assert!(clip_matches_query(&t, ""));
        assert!(clip_matches_query(&t, "5pm"));
        assert!(clip_matches_query(&t, "room 204"));
        assert!(!clip_matches_query(&t, "lunch"));
    }

    #[test]
    fn images_only_without_a_query() {
        let img = ClipData::Image { png: Vec::new() };
        assert!(clip_matches_query(&img, ""));
        assert!(!clip_matches_query(&img, "a"));
    }
}

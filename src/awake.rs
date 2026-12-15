//! Keep awake: stop Windows from sleeping (and optionally from turning the
//! screen off) while it's on.
//!
//! The request belongs to the thread that made it, and Windows drops it by
//! itself when the app exits or crashes, so nothing needs cleaning up.

use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

/// How long "Keep awake for" can be, in minutes (0 = until turned off).
pub const DURATIONS: [u32; 4] = [30, 60, 120, 0];

/// Ask Windows to stay awake (`on`), keeping the screen on too if `screen`.
/// Call it from the main thread: the request lasts as long as that thread.
pub fn set(on: bool, screen: bool) {
    let mut flags = ES_CONTINUOUS;
    if on {
        flags |= ES_SYSTEM_REQUIRED;
        if screen {
            flags |= ES_DISPLAY_REQUIRED;
        }
    }
    unsafe {
        SetThreadExecutionState(flags);
    }
}

/// "30 min", "1 hour", "2 hours" or "Until turned off".
pub fn duration_label(minutes: u32) -> String {
    match minutes {
        0 => "Until turned off".into(),
        60 => "1 hour".into(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} min"),
    }
}

/// What's left, rounded up: "58 min", "1 h 12 min", "2 h".
pub fn left_label(ms: i64) -> String {
    let min = ((ms.max(0) + 59_999) / 60_000).max(1);
    match (min / 60, min % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// The next choice after `minutes` (for the settings picker).
pub fn next_duration(minutes: u32) -> u32 {
    let i = DURATIONS.iter().position(|&d| d == minutes).unwrap_or(1);
    DURATIONS[(i + 1) % DURATIONS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(duration_label(30), "30 min");
        assert_eq!(duration_label(60), "1 hour");
        assert_eq!(duration_label(120), "2 hours");
        assert_eq!(duration_label(0), "Until turned off");
        assert_eq!(left_label(58 * 60_000 + 1), "59 min");
        assert_eq!(left_label(60 * 60_000), "1 h");
        assert_eq!(left_label(72 * 60_000), "1 h 12 min");
        assert_eq!(left_label(0), "1 min");
    }

    #[test]
    fn durations_cycle() {
        assert_eq!(next_duration(30), 60);
        assert_eq!(next_duration(0), 30);
        assert_eq!(next_duration(45), 120);
    }
}

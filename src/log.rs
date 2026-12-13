//! Opt-in debug log: set the environment variable `LWKNOTCH_LOG=1` and events
//! are appended to `%TEMP%\lwknotch.log`. Costs nothing when off.

use std::sync::OnceLock;

static ENABLED: OnceLock<bool> = OnceLock::new();

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| std::env::var_os("LWKNOTCH_LOG").is_some())
}

pub fn write(msg: std::fmt::Arguments) {
    use std::io::Write;
    let path = std::env::temp_dir().join("lwknotch.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let _ = writeln!(f, "{}.{:03} {}", t.as_secs() % 100000, t.subsec_millis(), msg);
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {
        if $crate::log::enabled() {
            $crate::log::write(format_args!($($t)*));
        }
    };
}

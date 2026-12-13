//! Claude Code usage from its local transcripts (`~/.claude/projects/**/*.jsonl`).
//!
//! Runs on a background thread and only when asked (the AI tab is open, or a
//! Claude turn just finished). Each file is read incrementally: only bytes
//! appended since the last scan are parsed. Costs are API-equivalent
//! estimates at current list prices; on a Claude plan you don't pay them.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const KEEP_DAYS: i64 = 35;
const HOUR_MS: i64 = 3_600_000;
const BLOCK_MS: i64 = 5 * HOUR_MS;

#[derive(Clone, Copy, Default, Debug)]
pub struct Stat {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub cost: f64,
    pub messages: u32,
}

impl Stat {
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache_write + self.cache_read
    }
    fn add(&mut self, e: &Entry) {
        self.input += e.input;
        self.output += e.output;
        self.cache_write += e.cache_write;
        self.cache_read += e.cache_read;
        self.cost += e.cost;
        self.messages += 1;
    }
}

#[derive(Clone, Default, Debug)]
pub struct Usage {
    /// False until the first scan has finished.
    pub ready: bool,
    pub today: Stat,
    /// Last 7 days, oldest first (index 6 = today).
    pub week: [Stat; 7],
    /// Last 30 days.
    pub month: Stat,
    /// Current 5-hour usage window: (stats, ms until it resets).
    pub window: Option<(Stat, i64)>,
    /// Model with the most output today (or this week).
    pub top_model: Option<String>,
    pub sessions_today: u32,
}

#[derive(Clone)]
struct Entry {
    /// UTC milliseconds.
    ts: i64,
    model: String,
    session: u64,
    input: u64,
    output: u64,
    cache_write: u64,
    cache_read: u64,
    cost: f64,
}

pub struct UsageReader {
    tx: Sender<()>,
    pub data: Arc<Mutex<Usage>>,
}

impl UsageReader {
    pub fn start(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel::<()>();
        let data = Arc::new(Mutex::new(Usage::default()));
        let out = data.clone();
        let target = hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut state = Scanner::default();
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                state.scan();
                *out.lock().unwrap() = state.summarize();
                unsafe {
                    let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
                }
            }
        });
        Self { tx, data }
    }

    /// Ask for a fresh scan (cheap: only new lines are read).
    pub fn refresh(&self) {
        let _ = self.tx.send(());
    }

    pub fn snapshot(&self) -> Usage {
        self.data.lock().unwrap().clone()
    }
}

#[derive(Default)]
struct Scanner {
    offsets: HashMap<PathBuf, u64>,
    seen: HashSet<u64>,
    entries: Vec<Entry>,
}

fn projects_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".claude").join("projects"))
}

fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

impl Scanner {
    fn scan(&mut self) {
        let Some(root) = projects_dir() else { return };
        let cutoff = now_ms() - KEEP_DAYS * 24 * HOUR_MS;
        let mut files = Vec::new();
        collect_jsonl(&root, &mut files, 0);
        for (path, len, mtime_ms) in files {
            if mtime_ms < cutoff {
                continue;
            }
            let start = *self.offsets.get(&path).unwrap_or(&0);
            if len <= start {
                if len < start {
                    self.offsets.insert(path, 0); // file was rewritten
                }
                continue;
            }
            let consumed = self.read_from(&path, start, cutoff);
            self.offsets.insert(path, start + consumed);
        }
        self.entries.retain(|e| e.ts >= cutoff);
        self.entries.sort_by_key(|e| e.ts);
    }

    /// Parse complete lines from `start`; returns the bytes consumed.
    fn read_from(&mut self, path: &Path, start: u64, cutoff: i64) -> u64 {
        let Ok(mut f) = std::fs::File::open(path) else { return 0 };
        if f.seek(SeekFrom::Start(start)).is_err() {
            return 0;
        }
        let mut buf = Vec::new();
        if f.read_to_end(&mut buf).is_err() {
            return 0;
        }
        // Only whole lines: the last one may still be being written.
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else { return 0 };
        let session = hash_str(&path.to_string_lossy());
        for line in buf[..end].split(|&b| b == b'\n') {
            // Cheap pre-filter before JSON parsing.
            if !contains(line, b"\"usage\"") || !contains(line, b"\"assistant\"") {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
            if v["type"] != "assistant" {
                continue;
            }
            let msg = &v["message"];
            let model = msg["model"].as_str().unwrap_or("");
            if model.is_empty() || model == "<synthetic>" {
                continue;
            }
            let Some(ts) = v["timestamp"].as_str().and_then(parse_iso_ms) else { continue };
            if ts < cutoff {
                continue;
            }
            // Streaming writes the same message more than once.
            let key = format!("{}:{}", msg["id"].as_str().unwrap_or(""), v["requestId"].as_str().unwrap_or(""));
            if key != ":" && !self.seen.insert(hash_str(&key)) {
                continue;
            }
            let u = &msg["usage"];
            let n = |k: &str| u[k].as_u64().unwrap_or(0);
            let (input, output, cache_write, cache_read) =
                (n("input_tokens"), n("output_tokens"), n("cache_creation_input_tokens"), n("cache_read_input_tokens"));
            let cost = price(model).cost(input, output, cache_write, cache_read);
            self.entries.push(Entry { ts, model: model.to_string(), session, input, output, cache_write, cache_read, cost });
        }
        end as u64 + 1
    }

    fn summarize(&self) -> Usage {
        let now = now_ms();
        let off = local_offset_ms();
        let today = (now + off).div_euclid(24 * HOUR_MS);
        let mut u = Usage { ready: true, ..Default::default() };
        let mut sessions = HashSet::new();
        let mut models: HashMap<&str, u64> = HashMap::new();
        for e in &self.entries {
            let day = (e.ts + off).div_euclid(24 * HOUR_MS);
            let ago = today - day;
            if (0..7).contains(&ago) {
                u.week[(6 - ago) as usize].add(e);
                *models.entry(e.model.as_str()).or_default() += e.output;
            }
            if ago == 0 {
                u.today.add(e);
                sessions.insert(e.session);
            }
            if ago < 30 {
                u.month.add(e);
            }
        }
        u.sessions_today = sessions.len() as u32;
        u.top_model = models.into_iter().max_by_key(|m| m.1).map(|m| pretty_model(m.0));

        // 5-hour windows: a window starts at the first message (floored to the
        // hour) and lasts 5 hours; the next message after it starts a new one.
        let mut start: Option<i64> = None;
        let mut stat = Stat::default();
        for e in &self.entries {
            match start {
                Some(s) if e.ts < s + BLOCK_MS => stat.add(e),
                _ => {
                    start = Some(e.ts - e.ts.rem_euclid(HOUR_MS));
                    stat = Stat::default();
                    stat.add(e);
                }
            }
        }
        if let Some(s) = start {
            if now < s + BLOCK_MS {
                u.window = Some((stat, s + BLOCK_MS - now));
            }
        }
        u
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn collect_jsonl(dir: &Path, out: &mut Vec<(PathBuf, u64, i64)>, depth: u32) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            collect_jsonl(&p, out, depth + 1);
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push((p, meta.len(), mtime));
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Local time minus UTC, in milliseconds.
fn local_offset_ms() -> i64 {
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

/// "2026-12-13T21:05:33.123Z" → UTC milliseconds.
fn parse_iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let ms = if b.get(19) == Some(&b'.') {
        let digits: String = s[20..].chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
        format!("{digits:0<3}").parse::<i64>().unwrap_or(0)
    } else {
        0
    };
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + ms)
}

/// Per-million-token prices.
struct Price {
    input: f64,
    output: f64,
    cache_read: f64,
}

impl Price {
    fn cost(&self, input: u64, output: u64, cache_write: u64, cache_read: u64) -> f64 {
        (input as f64 * self.input
            + output as f64 * self.output
            + cache_write as f64 * self.input * 1.25
            + cache_read as f64 * self.cache_read)
            / 1e6
    }
}

/// Anthropic list prices (input / output / cache read per million tokens).
fn price(model: &str) -> Price {
    let p = |input: f64, output: f64, cache_read: f64| Price { input, output, cache_read };
    let m = model.to_ascii_lowercase();
    let has = |k: &str| m.contains(k);
    if has("fable-5-2") || has("mythos-5-2") {
        p(8.0, 40.0, 0.20)
    } else if has("fable") || has("mythos") {
        p(10.0, 50.0, 1.0)
    } else if has("opus-5-5") {
        p(4.0, 20.0, 0.20)
    } else if has("opus-5") || has("opus-4-8") || has("opus-4-7") || has("opus-4-6") || has("opus-4-5") {
        p(5.0, 25.0, 0.50)
    } else if has("opus") {
        p(15.0, 75.0, 1.50)
    } else if has("sonnet-5-5") {
        p(2.0, 10.0, 0.10)
    } else if has("sonnet-5") {
        p(2.0, 10.0, 0.20)
    } else if has("sonnet") {
        p(3.0, 15.0, 0.30)
    } else if has("haiku-5-5") {
        p(0.10, 0.50, 0.01)
    } else if has("haiku-4-5") {
        p(1.0, 5.0, 0.10)
    } else if has("haiku") {
        p(0.80, 4.0, 0.08)
    } else {
        p(4.0, 20.0, 0.20)
    }
}

/// "claude-opus-5-5" → "Opus 5.5".
fn pretty_model(id: &str) -> String {
    let rest = id.trim_start_matches("claude-");
    let mut parts = rest.split('-');
    let family = parts.next().unwrap_or(rest);
    let version: Vec<&str> = parts.take_while(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit())).collect();
    let mut name = family.to_string();
    if let Some(f) = name.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    if version.is_empty() { name } else { format!("{name} {}", version.join(".")) }
}

/// 1234 → "1.2K", 3_400_000 → "3.4M".
pub fn fmt_tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{:.2}B", n as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("2026-12-13T21:05:33.123Z"), Some(1_797_195_933_123));
    }

    #[test]
    fn models() {
        assert_eq!(pretty_model("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(pretty_model("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
        assert_eq!(fmt_tokens(3_400_000), "3.4M");
    }
}

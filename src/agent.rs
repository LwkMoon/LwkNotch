//! Claude Code alerts.
//!
//! Claude Code runs `lwknotch.exe hook` (configured as a hook) when it needs
//! your input (`Notification`) or finishes a turn (`Stop`). That short-lived
//! process reads the hook's JSON from stdin, finds the window Claude Code is
//! running in, and hands an `Alert` to the running notch via WM_COPYDATA.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Marks our WM_COPYDATA messages ("LWKA").
pub const COPYDATA_ID: usize = 0x4C574B41;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AlertKind {
    /// Claude is waiting for you: a question or a permission prompt.
    NeedsInput,
    /// Claude finished its turn.
    Finished,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Alert {
    pub kind: AlertKind,
    pub title: String,
    pub body: String,
    /// Window Claude Code runs in (terminal, editor or the Claude app), 0 if unknown.
    pub hwnd: isize,
}

// ---------------------------------------------------------------------------
// `lwknotch.exe hook`: runs inside Claude Code's hook
// ---------------------------------------------------------------------------

pub fn run_hook() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let event = v["hook_event_name"].as_str().unwrap_or("");
    log!("hook: event {event:?} ({} bytes of input)", input.len());
    let project = v["cwd"]
        .as_str()
        .and_then(|c| PathBuf::from(c).file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "Claude Code".into());

    let alert = match event {
        "Notification" => {
            let msg = v["message"].as_str().unwrap_or("Claude is waiting for your input");
            Alert { kind: AlertKind::NeedsInput, title: format!("Claude needs you · {project}"), body: msg.to_string(), hwnd: 0 }
        }
        "Stop" => {
            let summary = v["transcript_path"].as_str().and_then(last_assistant_text).unwrap_or_else(|| "Your turn.".into());
            Alert { kind: AlertKind::Finished, title: format!("Claude finished · {project}"), body: summary, hwnd: 0 }
        }
        _ => return,
    };
    let alert = Alert { hwnd: host_window().map(|h| h.0 as isize).unwrap_or(0), ..alert };
    send(&alert);
}

fn send(alert: &Alert) {
    let Ok(data) = serde_json::to_vec(alert) else { return };
    unsafe {
        let Ok(target) = FindWindowW(w!("LwkNotchWindow"), w!("LwkNotch")) else {
            log!("hook: LwkNotch isn't running");
            return;
        };
        let cds = COPYDATASTRUCT { dwData: COPYDATA_ID, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
        let r = SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            2000,
            None,
        );
        log!("hook: sent {:?} -> {}", alert.kind, r.0);
    }
}

/// Parse an alert received via WM_COPYDATA.
pub fn decode(lp: LPARAM) -> Option<Alert> {
    unsafe {
        let cds = (lp.0 as *const COPYDATASTRUCT).as_ref()?;
        if cds.dwData != COPYDATA_ID || cds.lpData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
        serde_json::from_slice(bytes).ok()
    }
}

/// The first ancestor process that owns a visible window: the terminal,
/// editor or app Claude Code is running in.
fn host_window() -> Option<HWND> {
    let parents = process_parents();
    let mut pid = std::process::id();
    for _ in 0..12 {
        pid = *parents.get(&pid)?;
        if let Some(h) = main_window_of(pid) {
            return Some(h);
        }
    }
    None
}

fn process_parents() -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return map };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                map.insert(e.th32ProcessID, e.th32ParentProcessID);
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

fn main_window_of(pid: u32) -> Option<HWND> {
    struct Find {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let f = &mut *(lp.0 as *mut Find);
            let mut p = 0;
            GetWindowThreadProcessId(h, Some(&mut p));
            if p == f.pid
                && IsWindowVisible(h).as_bool()
                && GetWindow(h, GW_OWNER).is_err()
                && GetWindowTextLengthW(h) > 0
                && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            {
                f.found = Some(h);
                return false.into();
            }
            true.into()
        }
    }
    let mut f = Find { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut f as *mut _ as isize));
    }
    f.found
}

/// The start of Claude's last reply, read from the end of the transcript.
fn last_assistant_text(path: &str) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = String::new();
    f.read_to_string(&mut tail).ok()?;
    for line in tail.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["type"] != "assistant" {
            continue;
        }
        let Some(parts) = v["message"]["content"].as_array() else { continue };
        let text: String = parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(" ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// One-click setup: add/remove our hooks in ~/.claude/settings.json
// ---------------------------------------------------------------------------

fn claude_settings() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".claude").join("settings.json"))
}

fn hook_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" hook", exe.display().to_string().replace('\\', "/")))
}

fn is_ours(entry: &Value) -> bool {
    entry["hooks"].as_array().is_some_and(|hs| hs.iter().any(|h| h["command"].as_str().is_some_and(|c| c.contains("lwknotch"))))
}

/// The command our hook runs now, if the hooks are installed.
fn installed_command() -> Option<String> {
    let text = std::fs::read_to_string(claude_settings()?).ok()?;
    let v = serde_json::from_str::<Value>(&text).ok()?;
    let entry = v["hooks"]["Notification"].as_array()?.iter().find(|e| is_ours(e))?.clone();
    entry["hooks"].as_array()?.iter().filter_map(|h| h["command"].as_str()).find(|c| c.contains("lwknotch")).map(str::to_string)
}

/// The exe moved: point the Claude Code hooks at this copy. Does nothing
/// when the hooks aren't installed.
pub fn repair_hooks() {
    if let (Some(now), Some(want)) = (installed_command(), hook_command())
        && now != want
    {
        log!("claude hooks: {now} -> {want}");
        if let Err(e) = set_hooks(true) {
            log!("claude hooks: {e}");
        }
    }
}

pub fn hooks_installed() -> bool {
    let Some(path) = claude_settings() else { return false };
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    v["hooks"]["Notification"].as_array().is_some_and(|a| a.iter().any(is_ours))
}

/// Add (or remove) our Notification + Stop hooks, keeping everything else.
pub fn set_hooks(enabled: bool) -> std::result::Result<(), String> {
    // Nothing to remove: don't create or touch the file.
    if !enabled && !hooks_installed() {
        return Ok(());
    }
    let path = claude_settings().ok_or("no user profile")?;
    let cmd = hook_command().ok_or("can't locate lwknotch.exe")?;
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into());
    let mut root: Value = serde_json::from_str(&text).map_err(|e| format!("~/.claude/settings.json: {e}"))?;
    if !root.is_object() {
        return Err("~/.claude/settings.json is not a JSON object".into());
    }
    // Keep a one-time backup of the original file.
    let backup = path.with_extension("json.lwknotch-backup");
    if path.exists() && !backup.exists() {
        let _ = std::fs::copy(&path, &backup);
    }
    let hooks = root.as_object_mut().unwrap().entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    for event in ["Notification", "Stop"] {
        let list = hooks.as_object_mut().unwrap().entry(event).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let arr = list.as_array_mut().unwrap();
        arr.retain(|e| !is_ours(e));
        if enabled {
            arr.push(json!({ "hooks": [ { "type": "command", "command": cmd } ] }));
        }
    }
    // Don't leave empty lists behind when removing.
    let h = hooks.as_object_mut().unwrap();
    h.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
    if h.is_empty() {
        root.as_object_mut().unwrap().remove("hooks");
    }
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    std::fs::write(&path, out).map_err(|e| e.to_string())
}

//! The notch: window, state machine, layout and drawing.
//!
//! Window messages never touch app state directly: the window procedure only
//! queues events, and the main loop hands them to `App::handle`. This keeps
//! re-entrant calls (ShowWindow, SetWindowPos, menus...) from ever clashing.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::anim::{Spring, progress};
use crate::coverage::{self, PxRect};
use crate::gfx::{Align, Color, Frame, Gfx, Rect, Weight};
use crate::media::{self, Media, MediaInfo};
use crate::settings::{self, AccentSource, Settings, Style};
use crate::theme;
mod calendar_view;
mod collapsed;
mod edit;
mod focus;
mod header;
mod launch;
mod popups;
mod settings_view;
mod shelf;
mod snip_ui;
mod sound_view;
mod tabs;
mod util;
use edit::{Edit, Field};
use focus::{Mode, Timer};
use settings_view::Opt;
use snip_ui::{Shot, SnipSession, TextRead};
use sound_view::Slider;
use util::*;

use crate::agent::{self, Alert, AlertKind};
use crate::clipboard::Clipboard;
use crate::github::{self, Contributions};
use crate::power::Power;
use crate::usage::{self, Usage, UsageReader};
use crate::{audio, autostart, bluetooth, downloads, mousehook, osd, power, privacy, shape, tray, wifi};

// ---------------------------------------------------------------------------
// Messages, timers, events
// ---------------------------------------------------------------------------

const WM_APP_COVER: u32 = WM_APP + 1;
const WM_APP_EDGE: u32 = WM_APP + 2;
const WM_APP_MEDIA: u32 = WM_APP + 3;
const WM_APP_TRAY: u32 = WM_APP + 4;
const WM_APP_SETTINGS: u32 = WM_APP + 5;
const WM_APP_VOLUME: u32 = WM_APP + 6;
const WM_APP_KEY: u32 = WM_APP + 7;
const WM_APP_PRIVACY: u32 = WM_APP + 8;
const WM_APP_BT: u32 = WM_APP + 9;
const WM_APP_USAGE: u32 = WM_APP + 10;
const WM_APP_GITHUB: u32 = WM_APP + 11;
const WM_APP_WIFI: u32 = WM_APP + 12;
const WM_APP_DOWNLOADS: u32 = WM_APP + 13;
const WM_APP_CALENDAR: u32 = WM_APP + 14;
const WM_APP_DRAG: u32 = WM_APP + 15;
const WM_APP_WEATHER: u32 = WM_APP + 16;
const WM_APP_UPDATE: u32 = WM_APP + 17;
const WM_APP_MIC: u32 = WM_APP + 18;
/// Sent by `lwknotch --quit` (the installer) to close the app cleanly.
pub const WM_APP_QUIT: u32 = WM_APP + 19;
const WM_APP_OCR: u32 = WM_APP + 20;
const WM_APP_RADIO: u32 = WM_APP + 21;
pub const WINDOW_CLASS: PCWSTR = w!("LwkNotchWindow");
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;

const WM_MOUSELEAVE: u32 = 0x02A3;

const T_COVER: usize = 1; // coalesce window events
const T_DWELL: usize = 2; // cursor resting on the top edge
const T_HIDE: usize = 3; // peeked notch slides away
const T_HOVER: usize = 4; // hover before expanding
const T_COLLAPSE: usize = 5; // leave before collapsing
const T_VIS: usize = 6; // visualizer frames
const T_TICK: usize = 7; // clock / progress bar while expanded
const T_TRANSIENT: usize = 8; // pop-up (HUD / alert) lifetime
const T_CAPS: usize = 9; // read Caps Lock state after the key settles
const T_FLASH: usize = 10; // "Copied" feedback in the clipboard list
const T_TIMER: usize = 11; // focus timer, once a second while running
const T_REMIND: usize = 12; // next calendar reminder
const T_QUIET: usize = 13; // end of quiet mode
const T_AWAKE: usize = 14; // end of keep awake

#[derive(Debug)]
enum Ev {
    Timer(usize),
    MouseMove(i32, i32),
    MouseLeave,
    Click(i32, i32),
    RightClick(i32, i32),
    Cover,
    Edge(usize),
    Media,
    Tray(u32),
    Settings,
    Display,
    TaskbarCreated,
    Volume,
    Power(Power),
    Caps,
    Privacy,
    Bluetooth,
    Agent(Alert),
    Usage,
    Github,
    Clipboard,
    Wheel(i32),
    Char(u16),
    FocusLost,
    Wifi(usize),
    Hotkey(usize),
    Downloads,
    Calendar,
    Drag(usize),
    MouseDown(i32, i32),
    Weather,
    Update(usize),
    AudioDevice,
    SnipDown(i32, i32),
    SnipMove(i32, i32),
    SnipUp(i32, i32),
    SnipCancel,
    /// A key pressed on the frozen screen (arrows and Enter for the colour picker).
    SnipKey(u16),
    WindowsAccent,
    Mic,
    Quit,
    Ocr,
    /// Wi-Fi or Bluetooth was turned on or off.
    Radio,
}

thread_local! {
    /// True while the GitHub username field has keyboard focus.
    static EDITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn push(ev: Ev) {
    QUEUE.with(|q| q.borrow_mut().push_back(ev));
}

fn lo(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l.0 >> 16) & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let before = QUEUE.with(|q| q.borrow().len());
    let result = unsafe { wndproc_inner(hwnd, msg, wp, lp) };
    // Messages *sent* from other threads or processes (WM_COPYDATA, power
    // and display changes) are handled inside GetMessage without waking the
    // main loop. If one queued an event, post a no-op so the loop runs it now.
    if QUEUE.with(|q| q.borrow().len()) > before && unsafe { InSendMessage() }.as_bool() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
    result
}

unsafe fn wndproc_inner(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => {
                let ma = if EDITING.with(|e| e.get()) { MA_ACTIVATE } else { MA_NOACTIVATE };
                return LRESULT(ma as isize);
            }
            WM_MOUSEWHEEL => push(Ev::Wheel(((wp.0 >> 16) & 0xFFFF) as i16 as i32)),
            WM_CHAR => push(Ev::Char(wp.0 as u16)),
            WM_KILLFOCUS => push(Ev::FocusLost),
            WM_CLIPBOARDUPDATE => push(Ev::Clipboard),
            WM_APP_USAGE => push(Ev::Usage),
            WM_APP_GITHUB => push(Ev::Github),
            WM_APP_WIFI => push(Ev::Wifi(wp.0)),
            WM_HOTKEY => push(Ev::Hotkey(wp.0)),
            WM_APP_DOWNLOADS => push(Ev::Downloads),
            WM_APP_CALENDAR => push(Ev::Calendar),
            WM_APP_DRAG => push(Ev::Drag(wp.0)),
            WM_APP_WEATHER => push(Ev::Weather),
            WM_APP_UPDATE => push(Ev::Update(wp.0)),
            WM_APP_MIC => push(Ev::Mic),
            WM_APP_QUIT => push(Ev::Quit),
            WM_APP_OCR => push(Ev::Ocr),
            WM_APP_RADIO => push(Ev::Radio),
            WM_LBUTTONDOWN => push(Ev::MouseDown(lo(lp), hi(lp))),
            WM_MOUSEMOVE => push(Ev::MouseMove(lo(lp), hi(lp))),
            WM_MOUSELEAVE => push(Ev::MouseLeave),
            WM_LBUTTONUP => push(Ev::Click(lo(lp), hi(lp))),
            WM_RBUTTONUP => push(Ev::RightClick(lo(lp), hi(lp))),
            WM_TIMER => push(Ev::Timer(wp.0)),
            WM_APP_COVER => push(Ev::Cover),
            WM_APP_EDGE => push(Ev::Edge(wp.0)),
            WM_APP_MEDIA => push(Ev::Media),
            WM_APP_TRAY => push(Ev::Tray(lp.0 as u32 & 0xFFFF)),
            WM_APP_SETTINGS => push(Ev::Settings),
            WM_APP_VOLUME if wp.0 == audio::DEVICE_SWITCH => push(Ev::AudioDevice),
            WM_APP_VOLUME => push(Ev::Volume),
            WM_APP_KEY => push(Ev::Caps),
            WM_APP_PRIVACY => push(Ev::Privacy),
            WM_APP_BT => push(Ev::Bluetooth),
            WM_POWERBROADCAST if wp.0 == PBT_POWERSETTINGCHANGE => {
                if let Some(p) = power::decode(lp) {
                    push(Ev::Power(p));
                }
                return LRESULT(1);
            }
            WM_COPYDATA => {
                if let Some(a) = agent::decode(lp) {
                    push(Ev::Agent(a));
                    return LRESULT(1);
                }
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                push(Ev::Display);
                return LRESULT(0);
            }
            WM_SETTINGCHANGE if wp.0 == SPI_SETWORKAREA.0 as usize => push(Ev::Display),
            WM_DWMCOLORIZATIONCOLORCHANGED => push(Ev::WindowsAccent),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_CLOSE => return LRESULT(0), // only the tray menu quits
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            m if m == TASKBAR_CREATED.with(|c| c.get()) && m != 0 => push(Ev::TaskbarCreated),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

// ---------------------------------------------------------------------------
// Glyphs (Segoe Fluent Icons / MDL2 Assets share these code points)
// ---------------------------------------------------------------------------

const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_PAUSE: char = '\u{E769}';
const GLYPH_PREV: char = '\u{E892}';
const GLYPH_NEXT: char = '\u{E893}';
const GLYPH_SETTINGS: char = '\u{E713}';
const GLYPH_MUSIC: char = '\u{E8D6}';
const GLYPH_MUTE: char = '\u{E74F}';
const GLYPH_VOL: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
const GLYPH_BRIGHTNESS: char = '\u{E706}';
const GLYPH_BLUETOOTH: char = '\u{E702}';
const GLYPH_MIC: char = '\u{E720}';
const GLYPH_CAMERA: char = '\u{E722}';
const GLYPH_BOLT: char = '\u{E945}';
const GLYPH_UP: char = '\u{E74A}';
const GLYPH_FORWARD: char = '\u{E72A}';
const GLYPH_DOWNLOAD: char = '\u{E896}';

const CLAUDE: Color = Color::rgba(0.851, 0.467, 0.341, 1.0);
const GREEN: Color = Color::rgba(0.19, 0.82, 0.35, 1.0);
const RED: Color = Color::rgba(1.0, 0.27, 0.23, 1.0);
const ORANGE: Color = Color::rgba(1.0, 0.62, 0.04, 1.0);
const BLUE: Color = Color::rgba(0.04, 0.52, 1.0, 1.0);
const AMBER: Color = Color::rgba(1.0, 0.8, 0.25, 1.0);

/// Short-lived pop-ups shown in the notch.
#[derive(Clone, Debug)]
enum Transient {
    Volume {
        level: f32,
        muted: bool,
    },
    Brightness(u32),
    Battery {
        percent: u32,
        charging: bool,
        low: bool,
    },
    Caps(bool),
    /// `low`: the battery just dropped to a warning level.
    Bluetooth {
        name: String,
        connected: bool,
        battery: Option<u8>,
        low: bool,
    },
    Privacy {
        mic: bool,
        app: String,
    },
    Wifi {
        connected: bool,
        ssid: String,
    },
    Snip,
    Download {
        name: String,
        path: Option<std::path::PathBuf>,
    },
    TimerDone(Mode),
    Welcome,
    Reminder(crate::calendar::Event),
    AudioDevice(String),
    /// Microphone muted (Some(true)), unmuted, or no microphone (None).
    Mic(Option<bool>),
    /// Keep awake turned on for this many minutes (0 = until turned off), or off (None).
    Awake(Option<u32>),
    /// A picked colour, and the format that was copied (None = copying failed).
    Colour {
        rgb: [u8; 3],
        format: Option<crate::colour::Format>,
    },
    /// Text from screen finished.
    Text(TextRead),
    /// `busy`: downloading / installing after a click.
    Update {
        release: crate::updates::Release,
        busy: bool,
    },
    Agent(Alert),
}

impl Transient {
    fn size(&self) -> (f32, f32) {
        match self {
            Transient::Agent(_) => (420.0, 74.0),
            Transient::Snip => (440.0, 116.0),
            Transient::Download { .. } => (360.0, 44.0),
            Transient::TimerDone(_) => (340.0, 44.0),
            Transient::Welcome => (420.0, 74.0),
            Transient::Reminder(_) => (400.0, 74.0),
            Transient::AudioDevice(_) => (360.0, 44.0),
            Transient::Update { .. } => (340.0, 44.0),
            Transient::Awake(_) => (330.0, 44.0),
            Transient::Colour { .. } => (440.0, 84.0),
            Transient::Text(_) => (460.0, 44.0),
            _ => (300.0, 44.0),
        }
    }
    /// Pop-ups you can click: hovering keeps them open instead of expanding.
    fn interactive(&self) -> bool {
        matches!(
            self,
            Transient::Agent(_)
                | Transient::Snip
                | Transient::Download { path: Some(_), .. }
                | Transient::TimerDone(_)
                | Transient::Update { .. }
                | Transient::Reminder(_)
                | Transient::Colour { .. }
        )
    }

    /// Claude alerts wait for you to leave full screen; the rest are dropped.
    fn waits_for_fullscreen(&self) -> bool {
        matches!(self, Transient::Agent(_))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    Prev,
    PlayPause,
    Next,
    Settings,
    Agent,
    Tab(Tab),
    Snip,
    Launch(usize),
    LaunchAdd,
    CalPrev,
    CalNext,
    CalDay(i64),
    CalClear,
    TimerToggle,
    TimerReset,
    TimerMode(bool),
    TimerAdjust(i32),
    Seek,
    ShelfItem(usize),
    ShelfReveal(usize),
    ShelfRemove(usize),
    ShelfClear,
    Opt(Opt),
    Choice(settings_view::Choice),
    Theme(usize),
    Accent(usize),
    SoundPanel,
    Slider(Slider),
    Mute(Slider),
    OutputMenu,
    Output(usize),
    Awake,
    ColourRecent(usize),
    ColourFormat(usize),
    OpenSettingsFile,
    SnipSave,
    SnipCopy,
    SnipShow,
    ClipItem(usize),
    ClipPin(usize),
    ClipDelete(usize),
    /// Read the text in an image item.
    ClipText(usize),
    /// The colour picker / text from screen buttons in the Clipboard tab.
    ClipColour,
    ClipScreenText,
    MicMute,
    /// The Wi-Fi / Bluetooth icons in the header: turn the radio on or off.
    Radio(crate::radios::Kind),
    ClipClear,
    Field(Field),
    GithubRefresh,
    GithubDay(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Home,
    Calendar,
    Ai,
    Clipboard,
    Shelf,
    Focus,
    Github,
    /// The gear: not in the tab bar.
    Settings,
    /// The speaker button: not in the tab bar.
    Sound,
}

const GLYPH_PIN: char = '\u{E718}';
const GLYPH_DELETE: char = '\u{E711}';
const GLYPH_IMAGE: char = '\u{EB9F}';
const GLYPH_EYEDROPPER: char = '\u{EF3C}';
/// "Aa": text from screen / copy the text in an image.
const GLYPH_TEXT: char = '\u{E8D2}';
const GLYPH_REFRESH: char = '\u{E72C}';
const GLYPH_EDIT: char = '\u{E70F}';
const CLIP_ROW: f32 = 34.0;

// ---------------------------------------------------------------------------
// Monitor geometry
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Monitor {
    rect: RECT,
    scale: f32,
}

/// How many monitors are connected.
fn monitor_count() -> usize {
    unsafe { GetSystemMetrics(SM_CMONITORS).max(1) as usize }
}

fn pick_monitor(index: usize) -> Monitor {
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        unsafe {
            let v = &mut *(lp.0 as *mut Vec<(HMONITOR, RECT, bool)>);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(h, &mut mi).as_bool() {
                v.push((h, mi.rcMonitor, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
            true.into()
        }
    }
    unsafe {
        let mut mons: Vec<(HMONITOR, RECT, bool)> = Vec::new();
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut mons as *mut _ as isize));
        // Primary first, then the rest in system order.
        mons.sort_by_key(|m| !m.2);
        let (h, rect) = mons
            .get(index)
            .or(mons.first())
            .map(|m| (m.0, m.1))
            .unwrap_or_else(|| (MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), RECT::default()));
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Monitor { rect, scale: dx as f32 / 96.0 }
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    hwnd: HWND,
    /// Hidden window that owns the tray icon and menus.
    owner: HWND,
    gfx: Option<Gfx>,
    tray: tray::Tray,
    media: Media,
    radios: crate::radios::Radios,
    info: MediaInfo,
    s: Settings,
    settings_error: Option<String>,

    mon: Monitor,
    /// Window size in DIPs.
    win_w: f32,
    win_h: f32,

    // Animated geometry (DIPs).
    w: Spring,
    h: Spring,
    top: Spring,

    // State.
    covered: bool,
    game: bool,
    peek: bool,
    hover: bool,
    expanded: bool,
    shown: bool,
    timers: u32,
    hovered_btn: Option<Btn>,
    pressed_btn: Option<Btn>,
    buttons: Vec<(Rect, Btn)>,
    last_tick: Option<Instant>,
    dirty: bool,
    start: Instant,

    // Phase 2: pop-ups and indicators.
    transient: Option<Transient>,
    pending_alert: Option<Alert>,
    on_ac: Option<bool>,
    battery: Option<u32>,
    brightness: Option<u32>,
    privacy: privacy::Privacy,
    osd_hidden: bool,
    osd_watchdog: bool,
    /// Foreground app is truly full screen (not just maximized).
    fullscreen: bool,
    /// Claude alert that arrived during full screen, shown afterwards.
    deferred_alert: Option<Alert>,

    // Phase 3: tabs.
    tab: Tab,
    usage: UsageReader,
    usage_data: Usage,
    usage_asked_ms: i64,
    clip: Clipboard,
    clip_scroll: f32,
    clip_flash: Option<u64>,
    /// A short note shown instead of a clipboard item's preview ("Reading text…").
    clip_note: Option<(u64, String)>,
    /// The image item whose text is being read (its result shows on that row).
    ocr_clip: Option<u64>,
    /// Clipboard search text (kept while the tab is open).
    clip_query: String,
    gh: Option<Contributions>,
    gh_error: Option<String>,
    gh_loading: bool,
    gh_hover: Option<usize>,
    /// Text field being edited (Some while it has keyboard focus).
    editing: Option<Edit>,
    edit_prev_fg: isize,

    // Phase 4.
    wifi: wifi::Wifi,
    /// Connected Bluetooth devices and their battery level, if known.
    bt_devices: Vec<(String, Option<u8>)>,
    snip: Option<Box<SnipSession>>,
    shot: Option<Shot>,
    downloads: Vec<downloads::Active>,
    launch_icons: std::collections::HashMap<String, Option<std::sync::Arc<crate::gfx::Image>>>,
    cal: Option<crate::calendar::Calendar>,
    cal_loading: bool,
    cal_error: Option<String>,
    /// Months away from the current one shown in the grid.
    cal_month: i32,
    cal_selected: Option<i64>,
    timer: Option<Timer>,
    pomodoros: u32,
    note: String,
    shelf: Vec<String>,
    shelf_scroll: f32,
    /// Item pressed with the mouse (might become a drag): index, x, y.
    shelf_press: Option<(usize, i32, i32)>,
    drop_hover: bool,
    settings_scroll: f32,
    prev_tab: Tab,
    autostart_cached: bool,
    /// Windows' accent colour, refreshed when Windows says it changed.
    windows_accent: Option<Color>,
    /// Default microphone: (present, muted).
    mic: (bool, bool),
    claude_hooks_cached: bool,
    /// The wheel was used over the small notch: don't expand on hover until the cursor leaves.
    wheel_volume: bool,
    weather: Option<crate::weather::Weather>,
    weather_loading: bool,
    weather_error: Option<String>,
    /// settings.json as last loaded (to ignore unrelated folder changes).
    settings_text: String,
    /// Reminders already shown (start, title).
    reminded: std::collections::HashSet<(i64, String)>,
    /// Pop-ups paused until this time (UTC ms).
    quiet_until: Option<i64>,
    /// Keep awake is on: Some(end time in UTC ms, or None = until turned off).
    awake: Option<Option<i64>>,
    /// Colours picked this session, newest first.
    colours: Vec<[u8; 3]>,
    /// Play / pause clicked in the notch: show this state until the app
    /// confirms it (or until this time, UTC ms), so the button never flips back.
    play_expect: Option<(bool, i64)>,
    mixer: Option<crate::mixer::Mixer>,
    mixer_read_ms: i64,
    /// Slider being dragged and its track.
    slider_drag: Option<(Slider, Rect)>,
    slider_tracks: Vec<(Slider, Rect)>,
    sound_scroll: f32,
    /// Output devices while the device picker in the Sound panel is open.
    sound_outputs: Option<Vec<audio::Output>>,
}

impl App {
    fn new() -> Result<Self> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = WINDOW_CLASS;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst.into(),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class,
                w!("LwkNotch"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            let owner =
                CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("LwkNotch Tray"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None)?;
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

            let (s, settings_error) = settings::load();
            let tray = tray::Tray::new(owner, WM_APP_TRAY);
            let media = Media::start(hwnd, WM_APP_MEDIA);
            let radios = crate::radios::Radios::start(hwnd, WM_APP_RADIO);
            audio::start(hwnd, WM_APP_VOLUME);
            crate::mic::start(hwnd, WM_APP_MIC);
            power::register(hwnd);
            privacy::start(hwnd, WM_APP_PRIVACY);
            bluetooth::start(hwnd, WM_APP_BT);
            let gfx = Gfx::new(hwnd)?;

            let mut app = Self {
                hwnd,
                owner,
                gfx: Some(gfx),
                tray,
                media,
                radios,
                info: MediaInfo::default(),
                settings_error,
                mon: Monitor::default(),
                win_w: 0.0,
                win_h: 0.0,
                w: Spring::new(s.collapsed_width, 420.0, 0.78),
                h: Spring::new(s.collapsed_height, 420.0, 0.82),
                top: Spring::new(-(s.collapsed_height + 20.0), 300.0, 0.9),
                s,
                covered: false,
                game: false,
                peek: false,
                hover: false,
                expanded: false,
                shown: false,
                timers: 0,
                hovered_btn: None,
                pressed_btn: None,
                buttons: Vec::new(),
                last_tick: None,
                dirty: true,
                start: Instant::now(),
                transient: None,
                pending_alert: None,
                on_ac: None,
                battery: None,
                brightness: None,
                privacy: privacy::Privacy::default(),
                osd_hidden: false,
                osd_watchdog: false,
                fullscreen: false,
                deferred_alert: None,
                tab: Tab::Home,
                usage: UsageReader::start(hwnd, WM_APP_USAGE),
                usage_data: Usage::default(),
                usage_asked_ms: 0,
                clip: Clipboard::new(hwnd),
                clip_scroll: 0.0,
                clip_flash: None,
                clip_note: None,
                ocr_clip: None,
                clip_query: String::new(),
                gh: github::load_cache(),
                gh_error: None,
                gh_loading: false,
                gh_hover: None,
                editing: None,
                edit_prev_fg: 0,
                wifi: wifi::Wifi::default(),
                bt_devices: Vec::new(),
                snip: None,
                shot: None,
                downloads: Vec::new(),
                launch_icons: std::collections::HashMap::new(),
                cal: crate::calendar::load_cache(),
                cal_loading: false,
                cal_error: None,
                cal_month: 0,
                cal_selected: None,
                timer: None,
                pomodoros: 0,
                note: focus::load_note(),
                shelf: shelf::load_shelf(),
                shelf_scroll: 0.0,
                shelf_press: None,
                drop_hover: false,
                settings_scroll: 0.0,
                prev_tab: Tab::Home,
                autostart_cached: autostart::is_enabled(),
                windows_accent: theme::windows_accent(),
                mic: (false, false),
                claude_hooks_cached: agent::hooks_installed(),
                wheel_volume: false,
                weather: crate::weather::load_cache(),
                weather_loading: false,
                weather_error: None,
                settings_text: std::fs::read_to_string(settings::path()).unwrap_or_default(),
                reminded: std::collections::HashSet::new(),
                quiet_until: None,
                awake: None,
                colours: Vec::new(),
                play_expect: None,
                mixer: None,
                mixer_read_ms: 0,
                slider_drag: None,
                slider_tracks: Vec::new(),
                sound_scroll: 0.0,
                sound_outputs: None,
            };
            app.schedule_reminder();
            // First run: say hello and explain how to open it.
            let marker = crate::settings::dir().join("welcomed");
            if !marker.exists() {
                let _ = std::fs::write(&marker, "");
                app.show_transient(Transient::Welcome);
            }
            if app.s.check_updates {
                crate::updates::check(hwnd, WM_APP_UPDATE);
            }
            crate::dragdrop::register(hwnd, WM_APP_DRAG);
            if app.s.downloads {
                downloads::start(hwnd, WM_APP_DOWNLOADS);
            }
            app.register_hotkeys();
            wifi::start(hwnd, WM_APP_WIFI);
            app.wifi = wifi::current();
            app.apply_style();
            app.layout_window();
            coverage::install(hwnd, WM_APP_COVER);
            let caps_msg = if app.s.caps_lock_hud { WM_APP_KEY } else { 0 };
            mousehook::start(hwnd, WM_APP_EDGE, caps_msg);
            app.apply_osd();
            settings::watch(hwnd.0 as isize, WM_APP_SETTINGS);
            app.check_cover();
            app.update_targets();
            Ok(app)
        }
    }

    // ----- timers -----------------------------------------------------------

    fn set_timer(&mut self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.hwnd), id, ms.max(1), None) };
        self.timers |= 1 << id;
    }

    fn kill_timer(&mut self, id: usize) {
        if self.timers & (1 << id) != 0 {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), id);
            }
            self.timers &= !(1 << id);
        }
    }

    fn timer_pending(&self, id: usize) -> bool {
        self.timers & (1 << id) != 0
    }

    // ----- geometry ---------------------------------------------------------

    fn ear(&self) -> f32 {
        if self.s.ears { 7.0 } else { 0.0 }
    }

    /// Extra collapsed width while media is active (art on the left, bars on the right).
    fn media_extra(&self) -> f32 {
        let timer = self.timer.as_ref().is_some_and(Timer::running);
        if self.info.has_session || !self.downloads.is_empty() || timer { self.s.collapsed_height * 2.4 } else { 0.0 }
    }

    fn collapsed_size(&self) -> (f32, f32) {
        (self.s.collapsed_width + self.media_extra(), self.s.collapsed_height)
    }

    /// Size and place the window at the top-center of the chosen monitor.
    fn layout_window(&mut self) {
        self.mon = pick_monitor(self.s.monitor);
        // The size setting simply scales everything, like a DPI change.
        self.mon.scale *= self.s.ui_scale;
        let sc = self.mon.scale;
        self.win_w =
            self.s.expanded_width.max(self.s.collapsed_width + self.s.collapsed_height * 2.4).max(MIN_EXPANDED_W) + self.ear() * 2.0 + 8.0;
        self.win_h = (self.s.expanded_height + LAUNCH_ROW).max(CLIP_TAB_HEIGHT).max(240.0) + 8.0;
        let pw = (self.win_w * sc).ceil() as i32;
        let ph = (self.win_h * sc).ceil() as i32;
        let mw = self.mon.rect.right - self.mon.rect.left;
        let x = self.mon.rect.left + (mw - pw) / 2;
        let y = self.mon.rect.top;
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, pw, ph, SWP_NOACTIVATE);
        }
        if let Some(g) = &mut self.gfx {
            g.set_dpi(96.0 * sc);
            g.resize(pw as u32, ph as u32);
        }
        // Top-edge trigger zone.
        let half = (self.s.peek_zone_width * sc / 2.0) as i32;
        let cx = self.mon.rect.left + mw / 2;
        mousehook::set_zone(cx - half, cx + half, self.mon.rect.top);
        self.dirty = true;
    }

    /// The screen area that, if covered by a window, hides the notch.
    fn cover_area(&self) -> PxRect {
        let sc = self.mon.scale;
        let half = ((self.s.collapsed_width + self.s.collapsed_height * 2.4) / 2.0 + self.ear()) * sc;
        let cx = (self.mon.rect.left + self.mon.rect.right) as f32 / 2.0;
        PxRect {
            left: (cx - half) as i32,
            right: (cx + half) as i32,
            top: self.mon.rect.top,
            bottom: self.mon.rect.top + ((self.s.collapsed_height + 2.0) * sc) as i32,
        }
    }

    fn apply_style(&mut self) {
        self.dirty = true;
    }

    // ----- state machine ----------------------------------------------------

    /// Expanded size depends on the tab: lists get more room.
    fn expanded_size(&self) -> (f32, f32) {
        let h = self.s.expanded_height;
        let th = match self.tab {
            Tab::Home => h + if self.s.quick_launch { LAUNCH_ROW } else { 0.0 },
            Tab::Ai => h.max(206.0),
            // The clipboard's search box gets its own row.
            Tab::Clipboard => CLIP_TAB_HEIGHT + 32.0,
            Tab::Shelf | Tab::Settings | Tab::Sound => CLIP_TAB_HEIGHT,
            Tab::Github => h.max(190.0),
            Tab::Calendar => h.max(236.0),
            Tab::Focus => h.max(214.0),
        };
        (self.s.expanded_width.max(MIN_EXPANDED_W), th)
    }

    fn copy_clip(&mut self, i: usize) {
        if self.clip.copy(i, self.owner) {
            self.clip_flash = self.clip.items().get(i).map(|c| c.id);
            self.set_timer(T_FLASH, 1100);
        }
    }

    /// Indices of the clipboard items matching the search (all when it's empty).
    fn clip_matches(&self) -> Vec<usize> {
        let q = self.edit_text(Field::ClipSearch).unwrap_or(&self.clip_query).trim().to_lowercase();
        self.clip.items().iter().enumerate().filter(|(_, c)| clip_matches_query(&c.data, &q)).map(|(i, _)| i).collect()
    }

    /// Enter in the search box: copy the top match and close the notch.
    fn clip_search_enter(&mut self) {
        let first = self.clip_matches().first().copied();
        self.end_edit(true);
        if let Some(i) = first {
            self.copy_clip(i);
            if self.expanded {
                push(Ev::Hotkey(HOTKEY_TOGGLE));
            }
        }
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.clip_scroll = 0.0;
        self.clip_query.clear();
        self.on_tab_shown();
        self.update_targets();
    }

    /// Refresh whatever the visible tab shows, if it's stale.
    fn on_tab_shown(&mut self) {
        let now = usage::now_ms();
        match self.tab {
            Tab::Home => {
                self.refresh_calendar(false);
                self.refresh_weather(false);
            }
            Tab::Calendar => self.refresh_calendar(false),
            Tab::Sound => self.refresh_mixer(),
            Tab::Ai if now - self.usage_asked_ms > 15_000 => {
                self.usage_asked_ms = now;
                self.usage.refresh();
            }
            Tab::Github => {
                let user = self.s.github_username.trim().to_string();
                let stale = match &self.gh {
                    Some(c) => !c.username.eq_ignore_ascii_case(&user) || now - c.fetched_ms > github::REFRESH_MS,
                    None => true,
                };
                if !user.is_empty() && stale && !self.gh_loading {
                    self.gh_loading = true;
                    github::fetch(user, self.hwnd, WM_APP_GITHUB);
                }
            }
            _ => {}
        }
    }

    fn register_hotkeys(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_SNIP as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_TOGGLE as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_CLIPBOARD as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_MIC as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_AWAKE as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_COLOUR as i32);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_TEXT as i32);
            if let Some((mods, vk)) = parse_hotkey(&self.s.text_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_TEXT as i32, mods | MOD_NOREPEAT, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&self.s.colour_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_COLOUR as i32, mods | MOD_NOREPEAT, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&self.s.keep_awake_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_AWAKE as i32, mods | MOD_NOREPEAT, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&self.s.mic_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_MIC as i32, mods | MOD_NOREPEAT, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&self.s.clipboard_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_CLIPBOARD as i32, mods | MOD_NOREPEAT, vk);
            }
            if let Some((mods, vk)) = parse_hotkey(&self.s.toggle_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_TOGGLE as i32, mods | MOD_NOREPEAT, vk);
            }
            if self.s.snip_enabled
                && let Some((mods, vk)) = parse_hotkey(&self.s.snip_hotkey)
            {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_SNIP as i32, mods | MOD_NOREPEAT, vk);
            }
        }
    }

    pub(super) fn refresh_weather(&mut self, force: bool) {
        let city = self.s.weather_city.trim().to_string();
        if city.is_empty() || self.weather_loading {
            return;
        }
        let stale = match &self.weather {
            Some(w) => {
                !w.city.eq_ignore_ascii_case(&city)
                    || w.fahrenheit != self.s.weather_fahrenheit
                    || usage::now_ms() - w.fetched_ms > crate::weather::REFRESH_MS
            }
            None => true,
        };
        if stale || force {
            self.weather_loading = true;
            crate::weather::fetch(city, self.s.weather_fahrenheit, self.hwnd, WM_APP_WEATHER);
        }
    }

    /// The accent colour: the user's pick, or Windows' accent.
    fn accent(&self) -> Color {
        let custom = || theme::parse_hex(&self.s.accent_color).unwrap_or(CLAUDE);
        match self.s.accent_source {
            AccentSource::Windows => self.windows_accent.unwrap_or_else(custom),
            AccentSource::Album => self.info.accent.filter(|_| self.info.has_session).unwrap_or_else(custom),
            AccentSource::Custom => custom(),
        }
    }

    /// The colour a pop-up glows in (None = the accent).
    fn transient_tint(&self, t: &Transient) -> Option<Color> {
        Some(match t {
            Transient::Battery { charging: true, .. } => GREEN,
            Transient::Battery { low: true, .. } => RED,
            Transient::Bluetooth { low: true, .. } => RED,
            Transient::Bluetooth { .. } | Transient::Wifi { connected: true, .. } => BLUE,
            Transient::Privacy { mic: true, .. } => ORANGE,
            Transient::Privacy { mic: false, .. } => GREEN,
            Transient::Agent(_) => CLAUDE,
            Transient::Mic(Some(true)) | Transient::Mic(None) => RED,
            Transient::Mic(Some(false)) => GREEN,
            Transient::Awake(Some(_)) => AMBER,
            Transient::Colour { rgb, .. } => snip_ui::colour_of(*rgb),
            _ => return None,
        })
    }

    fn peek_allowed(&self) -> bool {
        self.s.auto_hide && self.covered && (!self.game || self.s.peek_in_games)
    }

    fn should_hide(&self) -> bool {
        if self.snip.is_some() {
            return true; // out of the picture while snipping
        }
        if !self.s.auto_hide {
            return false;
        }
        // Pop-ups show over anything except a full-screen app.
        if self.transient.is_some() && !self.fullscreen {
            return false;
        }
        if self.game && !self.s.peek_in_games {
            return self.covered;
        }
        self.covered && !self.peek
    }

    fn check_cover(&mut self) {
        let was = self.covered;
        self.covered = coverage::is_covered(self.cover_area(), &self.s.ignored_apps);
        self.game = coverage::game_mode();
        let was_full = self.fullscreen;
        self.fullscreen = coverage::fullscreen(self.mon.rect);
        if was_full != self.fullscreen {
            // Windows' own volume pop-up is the only feedback in full screen.
            self.apply_osd();
            if self.fullscreen {
                self.transient = None;
            } else if let Some(a) = self.deferred_alert.take() {
                // Show the Claude alert that arrived during full screen.
                self.show_transient(Transient::Agent(a));
            }
        }
        if self.covered && !was && self.hover {
            // Don't yank the notch out from under the cursor: treat it as a peek.
            self.peek = true;
        }
        if !self.covered {
            self.peek = false;
            self.kill_timer(T_DWELL);
        }
        mousehook::set_active(self.peek_allowed() && !self.peek);
    }

    fn update_targets(&mut self) {
        let hide = self.should_hide();
        if hide {
            self.expanded = false;
        }
        let (cw, ch) = self.collapsed_size();
        let (tw, th) = if self.expanded {
            self.expanded_size()
        } else if let Some(t) = &self.transient {
            t.size()
        } else {
            (cw, ch)
        };
        self.w.set(tw);
        self.h.set(th);
        let top_target = if hide { -(th.max(self.h.pos) + self.ear() + 6.0) } else { 0.0 };
        self.top.set(top_target);
        if !hide && !self.shown {
            self.show_window();
        }
        mousehook::set_active(self.peek_allowed() && !self.peek && hide);
        self.update_periodic_timers();
        self.dirty = true;
    }

    fn update_periodic_timers(&mut self) {
        let visible = self.shown && !self.should_hide();
        let vis = visible && !self.expanded && self.info.playing && self.s.show_visualizer;
        if vis && !self.timer_pending(T_VIS) {
            self.set_timer(T_VIS, 33);
        } else if !vis {
            self.kill_timer(T_VIS);
        }
        let tick = visible && self.expanded;
        if tick && !self.timer_pending(T_TICK) {
            self.set_timer(T_TICK, 1000);
        } else if !tick {
            self.kill_timer(T_TICK);
        }
    }

    fn show_window(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        self.shown = true;
    }

    fn hide_window(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.shown = false;
        self.hover = false;
        self.hovered_btn = None;
        self.update_periodic_timers();
    }

    pub fn animating(&self) -> bool {
        self.shown && !(self.w.settled() && self.h.settled() && self.top.settled())
    }

    fn handle(&mut self, ev: Ev) {
        if !matches!(ev, Ev::MouseMove(..) | Ev::Timer(T_VIS)) {
            log!(
                "event {:?} covered={} peek={} expanded={} shown={} full={}",
                ev,
                self.covered,
                self.peek,
                self.expanded,
                self.shown,
                self.fullscreen
            );
        }
        match ev {
            Ev::Cover => {
                if !self.timer_pending(T_COVER) {
                    self.set_timer(T_COVER, 40);
                }
            }
            Ev::Timer(T_COVER) => {
                self.kill_timer(T_COVER);
                if let Some(a) = &self.pending_alert
                    && a.hwnd != 0
                    && unsafe { GetForegroundWindow() }.0 as isize == a.hwnd
                {
                    self.pending_alert = None;
                    self.dirty = true;
                }
                self.check_cover();
                self.update_targets();
            }
            Ev::Edge(kind) => match kind {
                mousehook::EDGE_ENTER if self.peek_allowed() && !self.peek => {
                    self.set_timer(T_DWELL, self.s.peek_dwell_ms);
                }
                _ => self.kill_timer(T_DWELL),
            },
            Ev::Timer(T_DWELL) => {
                self.kill_timer(T_DWELL);
                // Re-check: things may have changed during the dwell.
                self.check_cover();
                if self.peek_allowed() {
                    self.peek = true;
                    self.expanded = true;
                    // If the cursor never enters the notch, slide away again.
                    self.set_timer(T_HIDE, self.s.hide_delay_ms + 1200);
                }
                self.update_targets();
            }
            Ev::MouseMove(x, y) => self.on_mouse_move(x, y),
            Ev::MouseLeave if self.editing.is_some() || self.slider_drag.is_some() => {
                // Typing: stay open even if the cursor wanders off.
                self.hover = false;
                self.hovered_btn = None;
                self.dirty = true;
            }
            Ev::MouseLeave => {
                self.gh_hover = None;
                self.wheel_volume = false;
                if self.transient.as_ref().is_some_and(Transient::interactive) {
                    self.set_timer(T_TRANSIENT, 2500);
                }
                self.hover = false;
                self.hovered_btn = None;
                self.pressed_btn = None;
                self.kill_timer(T_HOVER);
                if self.peek {
                    self.set_timer(T_HIDE, self.s.hide_delay_ms);
                } else if self.expanded {
                    self.set_timer(T_COLLAPSE, self.s.collapse_delay_ms);
                }
                self.dirty = true;
            }
            Ev::Timer(T_HOVER) => {
                self.kill_timer(T_HOVER);
                if self.hover {
                    self.kill_timer(T_TRANSIENT);
                    self.transient = None;
                    self.expanded = true;
                    self.on_tab_shown();
                    self.update_targets();
                }
            }
            Ev::Timer(T_COLLAPSE) => {
                self.kill_timer(T_COLLAPSE);
                if !self.hover {
                    self.expanded = false;
                    self.update_targets();
                }
            }
            Ev::Timer(T_HIDE) => {
                self.kill_timer(T_HIDE);
                if !self.hover {
                    self.peek = false;
                    self.expanded = false;
                    self.check_cover();
                    self.update_targets();
                }
            }
            Ev::Timer(T_VIS) => self.dirty = true,
            Ev::Timer(T_TICK) if self.expanded && self.tab == Tab::Sound && usage::now_ms() - self.mixer_read_ms > 2000 => {
                self.refresh_mixer();
            }
            Ev::Timer(T_TICK) => {
                // While the Claude tab is open, keep its numbers fresh.
                if self.expanded && self.tab == Tab::Ai && usage::now_ms() - self.usage_asked_ms > 30_000 {
                    self.on_tab_shown();
                }
                self.dirty = true;
            }
            Ev::Timer(T_TIMER) => self.on_timer_tick(),
            Ev::Drag(kind) => self.on_drag(kind),
            Ev::Weather => {
                self.weather_loading = false;
                match crate::weather::take_result() {
                    Some(Ok(w)) => {
                        self.weather = Some(w);
                        self.weather_error = None;
                    }
                    Some(Err(e)) => self.weather_error = Some(e),
                    None => {}
                }
                self.dirty = true;
            }
            Ev::AudioDevice => {
                if self.tab == Tab::Sound {
                    self.refresh_mixer();
                }
                if let Some(name) = audio::take_device_change()
                    && self.s.volume_hud
                {
                    self.show_transient(Transient::AudioDevice(name));
                }
            }
            Ev::Update(crate::updates::FAILED_MSG) => {
                // Couldn't install it here: open the release page instead.
                if let Some(Transient::Update { release, .. }) = self.transient.take() {
                    crate::shell::open(&release.page);
                }
                self.kill_timer(T_TRANSIENT);
                self.update_targets();
            }
            Ev::Update(_) => {
                if let Some(release) = crate::updates::take_found() {
                    self.show_transient(Transient::Update { release, busy: false });
                }
            }
            Ev::MouseDown(x, y) => {
                let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
                if let Some(Btn::Slider(s)) = self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1)
                    && let Some(&(_, track)) = self.slider_tracks.iter().find(|(t, _)| *t == s)
                {
                    self.slider_drag = Some((s, track));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    let v = self.slider_at(track, dx);
                    self.set_slider(s, v);
                    return;
                }
                self.shelf_press = match self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) {
                    Some(Btn::ShelfItem(i)) => Some((i, x, y)),
                    _ => None,
                };
            }
            Ev::Timer(T_FLASH) => {
                self.kill_timer(T_FLASH);
                self.clip_flash = None;
                self.clip_note = None;
                self.dirty = true;
            }
            Ev::Usage => {
                self.usage_data = self.usage.snapshot();
                self.dirty = true;
            }
            Ev::Github => {
                self.gh_loading = false;
                match github::take_result() {
                    Some(Ok(c)) => {
                        self.gh = Some(c);
                        self.gh_error = None;
                    }
                    Some(Err(e)) => self.gh_error = Some(e),
                    None => {}
                }
                self.dirty = true;
            }
            Ev::Clipboard => {
                if self.clip.on_update(self.owner) {
                    self.dirty = true;
                }
            }
            Ev::Wheel(delta) if self.expanded && self.tab == Tab::Sound => {
                if let Some(Btn::Slider(s)) = self.hovered_btn {
                    self.nudge_slider(s, delta as f32 / 120.0 * 0.05);
                } else {
                    self.sound_scroll -= delta as f32 / 120.0 * 34.0;
                    self.dirty = true;
                }
            }
            Ev::Wheel(delta) => {
                if !self.expanded && self.s.scroll_volume {
                    // Scrolling over the small notch changes the volume (and
                    // doesn't open it: you're scrolling, not hovering).
                    self.kill_timer(T_HOVER);
                    self.wheel_volume = true;
                    audio::nudge(delta as f32 / 120.0 * 0.02);
                } else if self.expanded && self.tab == Tab::Clipboard {
                    self.clip_scroll -= delta as f32 / 120.0 * CLIP_ROW;
                    self.dirty = true;
                } else if self.expanded && self.tab == Tab::Shelf {
                    self.shelf_scroll -= delta as f32 / 120.0 * CLIP_ROW;
                    self.dirty = true;
                } else if self.expanded && self.tab == Tab::Settings {
                    self.settings_scroll -= delta as f32 / 120.0 * 30.0;
                    self.dirty = true;
                }
            }
            Ev::Char(c) => self.on_char(c),
            Ev::Hotkey(HOTKEY_SNIP) => self.start_snip(),
            Ev::Hotkey(HOTKEY_CLIPBOARD) => {
                if self.expanded && self.tab == Tab::Clipboard {
                    push(Ev::Hotkey(HOTKEY_TOGGLE));
                } else {
                    self.tab = Tab::Clipboard;
                    self.clip_scroll = 0.0;
                    self.clip_query.clear();
                    // Ready to type: search right away, Enter copies the top match.
                    if !self.clip.items().is_empty() {
                        self.start_edit(Field::ClipSearch);
                    }
                    if self.expanded {
                        self.update_targets();
                    } else {
                        push(Ev::Hotkey(HOTKEY_TOGGLE));
                    }
                }
            }
            Ev::Hotkey(HOTKEY_TOGGLE) => {
                if self.expanded {
                    self.expanded = false;
                    self.peek = false;
                    self.end_edit(true);
                } else {
                    self.transient = None;
                    self.kill_timer(T_TRANSIENT);
                    if self.covered {
                        self.peek = true;
                    }
                    self.expanded = true;
                    self.on_tab_shown();
                    // Opened from the keyboard: close again unless the cursor comes in.
                    if self.peek {
                        self.set_timer(T_HIDE, 5000);
                    } else {
                        self.set_timer(T_COLLAPSE, 5000);
                    }
                }
                self.update_targets();
            }
            Ev::Calendar => {
                self.cal_loading = false;
                if let Some(c) = crate::calendar::take_result() {
                    self.cal_error = c.error.clone();
                    self.cal = Some(c);
                }
                self.schedule_reminder();
                self.dirty = true;
            }
            Ev::Timer(T_AWAKE) => {
                self.set_awake(false);
                self.show_transient(Transient::Awake(None));
            }
            Ev::Timer(T_QUIET) => {
                self.kill_timer(T_QUIET);
                self.quiet_until = None;
                self.update_targets();
            }
            Ev::Timer(T_REMIND) => {
                self.kill_timer(T_REMIND);
                let now = usage::now_ms();
                let lead = self.s.event_reminder_minutes as i64 * 60_000;
                // Everything starting within the lead time that we haven't announced yet.
                let due: Vec<_> = self
                    .cal
                    .as_ref()
                    .map(|c| c.events.iter().filter(|e| !e.all_day && e.start > now && e.start - lead <= now + 1000).cloned().collect())
                    .unwrap_or_default();
                for e in due {
                    if self.reminded.insert((e.start, e.title.clone())) {
                        self.show_transient(Transient::Reminder(e));
                    }
                }
                self.schedule_reminder();
            }
            Ev::Downloads => {
                let had = !self.downloads.is_empty();
                self.downloads = downloads::active();
                if !self.downloads.is_empty() {
                    log!("downloads: {}", self.download_label());
                }
                if self.s.downloads {
                    for name in downloads::take_started() {
                        self.show_transient(Transient::Download { name, path: None });
                    }
                    for (name, path) in downloads::take_done() {
                        self.show_transient(Transient::Download { name, path: Some(path) });
                    }
                }
                if had != !self.downloads.is_empty() {
                    self.update_targets();
                }
                self.dirty = true;
            }
            Ev::Hotkey(HOTKEY_MIC) => {
                if !crate::mic::toggle() {
                    self.show_transient(Transient::Mic(None));
                }
            }
            Ev::Hotkey(HOTKEY_AWAKE) => self.toggle_awake(),
            Ev::Hotkey(HOTKEY_COLOUR) => self.start_colour_pick(),
            Ev::Hotkey(HOTKEY_TEXT) => self.start_text_pick(),
            Ev::Hotkey(_) => {}
            ev @ (Ev::SnipDown(..) | Ev::SnipMove(..) | Ev::SnipUp(..) | Ev::SnipCancel | Ev::SnipKey(_)) => self.on_snip_event(ev),
            Ev::Wifi(kind) => {
                let now = wifi::current();
                if kind == wifi::CHANGED_CONNECTION && self.s.wifi_hud && now.connected != self.wifi.connected {
                    let ssid = if now.connected { now.ssid.clone() } else { self.wifi.ssid.clone() };
                    self.show_transient(Transient::Wifi { connected: now.connected, ssid });
                }
                self.wifi = now;
                self.dirty = true;
            }
            Ev::FocusLost => {
                if self.editing.is_some() {
                    self.end_edit(true);
                }
            }
            Ev::Click(x, y) => self.on_click(x, y),
            Ev::RightClick(x, y) => {
                let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
                match self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) {
                    Some(Btn::Launch(i)) if self.expanded => self.remove_launcher(i),
                    Some(Btn::ClipItem(i)) if self.expanded => self.clip.remove(i),
                    _ => self.show_menu(),
                }
            }
            Ev::Media => {
                let had = self.info.has_session;
                let mut snap = self.media.snapshot();
                if let Some((want, until)) = self.play_expect {
                    if snap.playing == want || !snap.has_session || usage::now_ms() > until {
                        self.play_expect = None;
                    } else {
                        snap.playing = want;
                    }
                }
                self.info = snap;
                if had != self.info.has_session {
                    self.update_targets();
                }
                self.update_periodic_timers();
                self.dirty = true;
            }
            Ev::Tray(m) => {
                if m == WM_LBUTTONUP || m == WM_RBUTTONUP {
                    self.show_menu();
                }
            }
            Ev::Settings => self.reload_settings(),
            Ev::Quit => self.quit(),
            Ev::Ocr => self.on_ocr(),
            Ev::Radio => self.dirty = true,
            Ev::Mic => {
                let (present, muted) = crate::mic::state();
                let (was_present, was_muted) = self.mic;
                self.mic = (present, muted);
                // A mute change on the same device (not a new device / startup).
                if present && was_present && muted != was_muted {
                    self.show_transient(Transient::Mic(Some(muted)));
                }
                self.dirty = true;
            }
            Ev::WindowsAccent => {
                self.windows_accent = theme::windows_accent();
                self.dirty = true;
            }
            Ev::Display => {
                self.layout_window();
                self.check_cover();
                self.update_targets();
            }
            Ev::TaskbarCreated => {
                self.tray.add();
                // Explorer restarted: its OSD window is new.
                self.osd_hidden = false;
                self.apply_osd();
            }
            Ev::Timer(T_TRANSIENT) => {
                self.kill_timer(T_TRANSIENT);
                self.transient = None;
                self.update_targets();
            }
            Ev::Volume => {
                if self.s.volume_hud {
                    self.apply_osd();
                    let (level, muted) = audio::current();
                    self.show_transient(Transient::Volume { level, muted });
                }
            }
            Ev::Power(p) => self.on_power(p),
            Ev::Caps => self.set_timer(T_CAPS, 30),
            Ev::Timer(T_CAPS) => {
                self.kill_timer(T_CAPS);
                let on = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
                self.show_transient(Transient::Caps(on));
            }
            Ev::Privacy => {
                let now = privacy::current();
                if self.s.privacy_indicators {
                    if let (Some(app), None) = (&now.mic, &self.privacy.mic) {
                        self.show_transient(Transient::Privacy { mic: true, app: app.clone() });
                    }
                    if let (Some(app), None) = (&now.cam, &self.privacy.cam) {
                        self.show_transient(Transient::Privacy { mic: false, app: app.clone() });
                    }
                }
                self.privacy = now;
                self.dirty = true;
            }
            Ev::Bluetooth => {
                self.bt_devices = bluetooth::connected_devices();
                self.dirty = true;
                for ev in bluetooth::take_events() {
                    if !self.s.bluetooth_hud {
                        continue;
                    }
                    match ev {
                        bluetooth::BtEvent::Connection { name, connected, battery } => {
                            self.show_transient(Transient::Bluetooth { name, connected, battery, low: false });
                        }
                        bluetooth::BtEvent::Battery { name, percent, low: true } => {
                            self.show_transient(Transient::Bluetooth { name, connected: true, battery: Some(percent), low: true });
                        }
                        // The level often arrives a moment after connecting:
                        // fill it into the pop-up that's showing.
                        bluetooth::BtEvent::Battery { name, percent, low: false } => {
                            if let Some(Transient::Bluetooth { name: n, connected: true, battery, .. }) = self.transient.as_mut()
                                && *n == name
                            {
                                *battery = Some(percent);
                            }
                        }
                    }
                }
            }
            Ev::Agent(alert) => self.on_agent(alert),
            Ev::Timer(_) => {}
        }
    }

    // ----- phase 2 ----------------------------------------------------------

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if let Some((slider, track)) = self.slider_drag {
            let v = self.slider_at(track, x as f32 / self.mon.scale);
            self.set_slider(slider, v);
            return;
        }
        if !self.hover {
            self.hover = true;
            let mut tme =
                TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        self.kill_timer(T_HIDE);
        self.kill_timer(T_COLLAPSE);
        let over_alert = self.transient.as_ref().is_some_and(Transient::interactive);
        if over_alert {
            // Keep the alert while the cursor is on it.
            self.kill_timer(T_TRANSIENT);
        } else if !self.expanded && !self.timer_pending(T_HOVER) && !self.wheel_volume {
            self.set_timer(T_HOVER, self.s.hover_expand_delay_ms);
        }
        let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
        // A pressed shelf item that moves a few pixels becomes a drag.
        if let Some((i, px, py)) = self.shelf_press {
            let held = unsafe { GetKeyState(VK_LBUTTON.0 as i32) } < 0;
            if !held {
                self.shelf_press = None;
            } else if (x - px).abs() + (y - py).abs() > 6 {
                self.shelf_drag_out(i);
                return;
            }
        }
        let hb = self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1);
        let day = if let Some(Btn::GithubDay(i)) = hb { Some(i) } else { None };
        if day != self.gh_hover {
            self.gh_hover = day;
            self.dirty = true;
        }
        if hb != self.hovered_btn {
            self.hovered_btn = hb;
            self.dirty = true;
        }
    }

    fn on_click(&mut self, x: i32, y: i32) {
        if self.slider_drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.dirty = true;
            return;
        }
        let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
        if !self.expanded && matches!(self.transient, Some(Transient::Agent(_))) {
            self.open_alert();
            return;
        }
        if let (false, Some(Transient::Reminder(e))) = (self.expanded, &self.transient) {
            let day = (e.start + crate::calendar::local_offset_ms()).div_euclid(86_400_000);
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
            self.cal_selected = Some(day);
            self.cal_month = 0;
            self.tab = Tab::Calendar;
            self.expanded = true;
            self.update_targets();
            return;
        }
        if let (false, Some(Transient::Update { release, busy })) = (self.expanded, self.transient.as_mut()) {
            if *busy {
                return;
            }
            if release.installer.is_some() {
                // One click: download, verify and install; the installer
                // closes this app and starts the new version.
                *busy = true;
                crate::updates::install(release.clone(), self.hwnd, WM_APP_UPDATE);
                self.set_timer(T_TRANSIENT, 120_000);
                self.dirty = true;
                return;
            }
            crate::shell::open(&release.page);
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
            self.update_targets();
            return;
        }
        if let (false, Some(Transient::TimerDone(_))) = (self.expanded, &self.transient) {
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
            self.timer_toggle();
            return;
        }
        if let (false, Some(Transient::Download { path: Some(p), .. })) = (self.expanded, &self.transient) {
            crate::snip::show_in_folder(p);
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
            self.update_targets();
            return;
        }
        if !self.expanded && matches!(self.transient, Some(Transient::Snip)) {
            match self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) {
                Some(Btn::SnipSave) => self.save_shot(),
                Some(Btn::SnipCopy) => self.copy_shot(),
                Some(Btn::SnipShow) => {
                    if let Some(p) = self.shot.as_ref().and_then(|s| s.saved.clone()) {
                        crate::snip::show_in_folder(&p);
                    }
                }
                _ => {}
            }
            return;
        }
        if !self.expanded {
            self.kill_timer(T_HOVER);
            self.expanded = true;
            self.update_targets();
            return;
        }
        // Topmost (last drawn) wins: row buttons sit on top of the row itself.
        let Some(btn) = self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) else {
            if self.editing.is_some() {
                self.end_edit(true);
            }
            return;
        };
        if self.editing.is_some() && !matches!(btn, Btn::Field(_)) {
            self.end_edit(true);
        }
        self.pressed_btn = Some(btn);
        match btn {
            Btn::PlayPause => {
                // Feel instant: flip locally, the real state follows shortly.
                self.info.playing = !self.info.playing;
                self.play_expect = Some((self.info.playing, usage::now_ms() + 2000));
                self.media.send(media::Cmd::Toggle);
            }
            Btn::Next => self.media.send(media::Cmd::Next),
            Btn::Seek => {
                if let Some((r, _)) = self.buttons.iter().find(|(_, b)| *b == Btn::Seek) {
                    let frac = ((dx - r.x) / r.w).clamp(0.0, 1.0) as f64;
                    let secs = frac * self.info.duration;
                    self.info.position = secs;
                    self.info.updated_ft = media::now_ft();
                    self.media.send(media::Cmd::Seek(secs));
                }
            }
            Btn::Prev => self.media.send(media::Cmd::Prev),
            Btn::Settings => {
                if self.tab == Tab::Settings {
                    let back = self.prev_tab;
                    self.select_tab(back);
                } else {
                    self.prev_tab = self.tab;
                    self.autostart_cached = autostart::is_enabled();
                    self.claude_hooks_cached = agent::hooks_installed();
                    self.settings_scroll = 0.0;
                    self.select_tab(Tab::Settings);
                }
            }
            Btn::Opt(o) => self.toggle_opt(o),
            Btn::SoundPanel => {
                if self.tab == Tab::Sound {
                    let back = self.prev_tab;
                    self.select_tab(back);
                } else {
                    if self.tab != Tab::Settings {
                        self.prev_tab = self.tab;
                    }
                    self.sound_scroll = 0.0;
                    self.sound_outputs = None;
                    self.select_tab(Tab::Sound);
                }
            }
            Btn::Mute(s) => self.toggle_mute(s),
            Btn::OutputMenu => {
                self.sound_outputs = match self.sound_outputs {
                    Some(_) => None,
                    None => Some(audio::outputs()),
                };
            }
            Btn::Output(i) => {
                if let Some(o) = self.sound_outputs.take().and_then(|v| v.into_iter().nth(i))
                    && !o.default
                {
                    audio::set_default_output(o.id);
                }
            }
            Btn::Slider(_) => {}
            Btn::Choice(c) => self.cycle_choice(c),
            Btn::Theme(i) => self.pick_theme(i),
            Btn::Accent(i) => self.pick_accent(i),
            Btn::OpenSettingsFile => open_settings_file(),
            Btn::Agent => self.open_alert(),
            Btn::Tab(t) => self.select_tab(t),
            Btn::Snip => self.start_snip(),
            Btn::Launch(i) => {
                if let Some(p) = self.s.launchers.get(i).cloned() {
                    crate::shell::open(&p);
                    self.expanded = false;
                    self.peek = false;
                    self.update_targets();
                }
            }
            Btn::LaunchAdd => self.add_launchers(),
            Btn::CalPrev => self.cal_month -= 1,
            Btn::CalNext => self.cal_month += 1,
            Btn::CalDay(d) => {
                self.cal_selected = Some(d);
                let (ty, tm, _) = crate::calendar::civil_from_days(self.today());
                let (y, m, _) = crate::calendar::civil_from_days(d);
                self.cal_month = ((y - ty) * 12 + (m - tm)) as i32;
            }
            Btn::CalClear => self.clear_calendars(),
            Btn::TimerToggle => self.timer_toggle(),
            Btn::TimerReset => self.timer_reset(),
            Btn::ColourRecent(i) => {
                if let Some(&rgb) = self.colours.get(i) {
                    self.copy_colour(rgb, crate::colour::Format::from_id(&self.s.colour_format));
                }
            }
            Btn::ColourFormat(i) => {
                if let (Some(Transient::Colour { rgb, .. }), Some(&fmt)) = (&self.transient, crate::colour::FORMATS.get(i)) {
                    let rgb = *rgb;
                    self.copy_colour(rgb, fmt);
                }
            }
            Btn::Awake => {
                self.toggle_awake();
                self.dirty = true;
            }
            Btn::TimerMode(brk) => self.timer_mode(if brk { Mode::Break } else { Mode::Focus }),
            Btn::TimerAdjust(d) => self.timer_adjust(d),
            Btn::ShelfItem(i) => {
                self.shelf_press = None;
                if let Some(p) = self.shelf.get(i).cloned() {
                    crate::shell::open(&p);
                }
            }
            Btn::ShelfReveal(i) => {
                if let Some(p) = self.shelf.get(i).cloned() {
                    crate::snip::show_in_folder(std::path::Path::new(&p));
                }
            }
            Btn::ShelfRemove(i) => self.shelf_remove(i),
            Btn::ShelfClear => self.shelf_clear(),
            Btn::SnipSave | Btn::SnipCopy | Btn::SnipShow => {}
            Btn::ClipItem(i) => self.copy_clip(i),
            Btn::ClipPin(i) => self.clip.toggle_pin(i),
            Btn::ClipDelete(i) => self.clip.remove(i),
            Btn::ClipText(i) => {
                if let Some((w, h, px)) = self.clip.image_pixels(i) {
                    let id = self.clip.items()[i].id;
                    self.ocr_clip = Some(id);
                    self.clip_note = Some((id, "Reading text…".into()));
                    self.kill_timer(T_FLASH);
                    crate::ocr::read(w, h, px, self.hwnd, WM_APP_OCR);
                }
            }
            Btn::ClipColour => self.start_colour_pick(),
            Btn::ClipScreenText => self.start_text_pick(),
            Btn::Radio(k) => self.radios.toggle(k),
            Btn::MicMute => {
                if !crate::mic::toggle() {
                    self.show_transient(Transient::Mic(None));
                }
            }
            Btn::ClipClear => {
                self.clip.clear();
                self.clip_scroll = 0.0;
            }
            Btn::Field(field) => self.start_edit(field),
            Btn::GithubRefresh => {
                if let Some(c) = &mut self.gh {
                    c.fetched_ms = 0;
                }
                self.on_tab_shown();
            }
            Btn::GithubDay(_) => {}
        }
        self.dirty = true;
    }

    fn reload_settings(&mut self) {
        // The folder watcher also fires for pins, the shelf, notes and caches:
        // only reload when settings.json itself changed.
        let text = std::fs::read_to_string(settings::path()).unwrap_or_default();
        if text == self.settings_text {
            return;
        }
        self.settings_text = text;
        let (s, err) = settings::load();
        self.settings_error = err;
        if self.settings_error.is_none() {
            self.s = s;
        }
        self.apply_style();
        self.apply_osd();
        self.register_hotkeys();
        self.layout_window();
        self.check_cover();
        self.update_targets();
    }

    fn show_menu(&mut self) {
        const ID_AUTOHIDE: u32 = 10;
        const ID_GLASS: u32 = 11;
        const ID_STARTUP: u32 = 12;
        const ID_SETTINGS: u32 = 13;
        const ID_CLAUDE: u32 = 14;
        const ID_OSD: u32 = 15;
        const ID_QUIT: u32 = 19;
        const ID_OPEN: u32 = 16;
        const ID_SNIP: u32 = 17;
        const ID_PANEL: u32 = 18;
        const ID_QUIET: u32 = 20;
        const ID_AWAKE: u32 = 21;
        const ID_COLOUR: u32 = 22;
        const ID_TEXT: u32 = 23;
        const ID_MIC: u32 = 24;
        let mic_label = match parse_hotkey(&self.s.mic_hotkey) {
            Some(_) => format!("Mute microphone\t{}", self.s.mic_hotkey.trim()),
            None => "Mute microphone".to_string(),
        };
        let text_label = match parse_hotkey(&self.s.text_hotkey) {
            Some(_) => format!("Copy text from screen\t{}", self.s.text_hotkey.trim()),
            None => "Copy text from screen".to_string(),
        };
        let colour_label = match parse_hotkey(&self.s.colour_hotkey) {
            Some(_) => format!("Pick a colour\t{}", self.s.colour_hotkey.trim()),
            None => "Pick a colour".to_string(),
        };
        let mut awake_label = match self.awake {
            Some(Some(end)) => format!("Keep awake ({} left)", crate::awake::left_label(end - usage::now_ms())),
            _ => "Keep awake".to_string(),
        };
        if parse_hotkey(&self.s.keep_awake_hotkey).is_some() {
            awake_label = format!("{awake_label}\t{}", self.s.keep_awake_hotkey.trim());
        }
        let autostart_on = autostart::is_enabled();
        let claude_on = agent::hooks_installed();
        let title = format!("LwkNotch {}", env!("CARGO_PKG_VERSION"));
        let error = self.settings_error.clone();
        let mut items = vec![tray::Item::Action { id: 1, label: &title, checked: false, enabled: false }];
        if let Some(e) = &error {
            items.push(tray::Item::Action { id: 2, label: e, checked: false, enabled: false });
        }
        items.extend([
            tray::Item::Separator,
            tray::Item::Action { id: ID_OPEN, label: "Open the notch\tAlt+Shift+N", checked: false, enabled: true },
            tray::Item::Action { id: ID_SNIP, label: "Quick Snip\tAlt+Shift+S", checked: false, enabled: true },
            tray::Item::Action { id: ID_COLOUR, label: &colour_label, checked: false, enabled: true },
            tray::Item::Action { id: ID_TEXT, label: &text_label, checked: false, enabled: true },
            tray::Item::Action { id: ID_PANEL, label: "Settings…", checked: false, enabled: true },
            tray::Item::Action { id: ID_AWAKE, label: &awake_label, checked: self.awake.is_some(), enabled: true },
            tray::Item::Action { id: ID_MIC, label: &mic_label, checked: self.mic.1, enabled: self.mic.0 },
            tray::Item::Action { id: ID_QUIET, label: "Pause pop-ups for 1 hour", checked: self.quiet(), enabled: true },
            tray::Item::Separator,
            tray::Item::Action { id: ID_AUTOHIDE, label: "Auto-hide when covered", checked: self.s.auto_hide, enabled: true },
            tray::Item::Action { id: ID_GLASS, label: "Glass style", checked: self.s.style == Style::Glass, enabled: true },
            tray::Item::Action { id: ID_STARTUP, label: "Start with Windows", checked: autostart_on, enabled: true },
            tray::Item::Separator,
            tray::Item::Action { id: ID_CLAUDE, label: "Claude Code alerts", checked: claude_on, enabled: true },
            tray::Item::Action { id: ID_OSD, label: "Hide Windows volume pop-up", checked: self.s.hide_system_osd, enabled: true },
            tray::Item::Separator,
            tray::Item::Action { id: ID_SETTINGS, label: "Open settings file", checked: false, enabled: true },
            tray::Item::Separator,
            tray::Item::Action { id: ID_QUIT, label: "Quit", checked: false, enabled: true },
        ]);
        match tray::popup(self.owner, &items) {
            Some(ID_OPEN) => push(Ev::Hotkey(HOTKEY_TOGGLE)),
            Some(ID_QUIET) => {
                if self.quiet() {
                    self.quiet_until = None;
                    self.kill_timer(T_QUIET);
                } else {
                    self.quiet_until = Some(usage::now_ms() + 3_600_000);
                    self.set_timer(T_QUIET, 3_600_000);
                }
                self.update_targets();
            }
            Some(ID_SNIP) => self.start_snip(),
            Some(ID_AWAKE) => self.toggle_awake(),
            Some(ID_COLOUR) => self.start_colour_pick(),
            Some(ID_TEXT) => self.start_text_pick(),
            Some(ID_MIC) => {
                crate::mic::toggle();
            }
            Some(ID_PANEL) => {
                self.prev_tab = if self.tab == Tab::Settings { Tab::Home } else { self.tab };
                self.autostart_cached = autostart::is_enabled();
                self.claude_hooks_cached = agent::hooks_installed();
                self.tab = Tab::Settings;
                push(Ev::Hotkey(HOTKEY_TOGGLE));
            }
            Some(ID_AUTOHIDE) => {
                self.s.auto_hide = !self.s.auto_hide;
                settings::save(&self.s);
                self.check_cover();
                self.update_targets();
            }
            Some(ID_GLASS) => {
                self.s.style = if self.s.style == Style::Glass { Style::Solid } else { Style::Glass };
                settings::save(&self.s);
                self.apply_style();
            }
            Some(ID_STARTUP) => autostart::set_enabled(!autostart_on),
            Some(ID_CLAUDE) => {
                if let Err(e) = agent::set_hooks(!claude_on) {
                    let msg = HSTRING::from(format!("Couldn't update Claude Code settings:\n{e}"));
                    unsafe { MessageBoxW(None, &msg, w!("LwkNotch"), MB_ICONWARNING) };
                }
            }
            Some(ID_OSD) => {
                self.s.hide_system_osd = !self.s.hide_system_osd;
                settings::save(&self.s);
                self.apply_osd();
            }
            Some(ID_SETTINGS) => open_settings_file(),
            Some(ID_QUIT) => self.quit(),
            _ => {}
        }
    }

    /// Close for good: give Windows its volume pop-up back, remove the tray icon.
    fn quit(&mut self) {
        osd::restore();
        crate::awake::set(false, false);
        self.tray.remove();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    // ----- frame ------------------------------------------------------------

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = match self.last_tick {
            Some(t) => (now - t).as_secs_f32().min(0.05),
            None => 1.0 / 60.0,
        };
        self.last_tick = Some(now);
        let sp = self.s.animation_speed;
        self.w.step(dt, sp);
        self.h.step(dt, sp);
        self.top.step(dt, sp);

        // Fully slid away: stop drawing and hide the window.
        if self.should_hide() && self.top.settled() && self.shown {
            self.hide_window();
            return;
        }
        self.render();
    }

    fn render(&mut self) {
        if !self.shown {
            return;
        }
        self.dirty = false;
        let cx = self.win_w / 2.0;
        let (w, h, top) = (self.w.pos, self.h.pos, self.top.pos);
        let p = progress(h, self.s.collapsed_height, self.s.expanded_height);
        let radius = lerp(self.s.collapsed_height * 0.5, 24.0, p);
        let outline = shape::outline(cx, top, w, h, radius, self.ear());

        // The layered window's per-pixel alpha is the shape: transparent
        // pixels are click-through, so no window region is needed.
        let mut gfx = self.gfx.take().unwrap();
        gfx.ink = theme::get(&self.s.theme).ink;
        gfx.frame(|f| self.draw(f, &outline, cx, top, w, h, p));
        self.gfx = Some(gfx);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, f: &mut Frame, outline: &[(f32, f32)], cx: f32, top: f32, w: f32, h: f32, p: f32) {
        let t = theme::get(&self.s.theme);
        match self.s.style {
            Style::Glass => {
                // Over an app (peek / pop-up) the glass gets darker so the text
                // behind doesn't compete; over the desktop it stays lighter.
                let tint = if self.covered { self.s.glass_tint.max(0.94) } else { self.s.glass_tint };
                f.fill_polygon(outline, t.bg.with_alpha(tint));
                if t.rim.is_none() {
                    f.stroke_polygon(outline, Color::white(0.08), 1.0);
                }
            }
            Style::Solid => f.fill_polygon(outline, t.bg),
        }
        if let Some((rim, halo)) = t.rim {
            f.stroke_open(outline, halo, 4.0);
            f.stroke_open(outline, rim, 1.0);
        }
        if self.s.glow {
            let c = self.transient.as_ref().and_then(|t| self.transient_tint(t)).unwrap_or_else(|| self.accent());
            f.stroke_polygon(outline, c.with_alpha(0.10), 4.0);
            f.stroke_polygon(outline, c.with_alpha(0.55), 1.2);
        }
        self.buttons.clear();
        let body = Rect::new(cx - w / 2.0, top, w, h);
        f.push_clip(body);

        if let (Some(t), false) = (self.transient.clone(), self.expanded) {
            let (tw, th) = t.size();
            let closeness = 1.0 - ((w - tw).abs() + (h - th).abs()) / 60.0;
            let a = closeness.clamp(0.0, 1.0).powf(1.5);
            self.draw_transient(f, &t, Rect::new(cx - tw / 2.0, top, tw, th), a);
            f.pop_clip();
            return;
        }
        let collapsed_alpha = (1.0 - p * 2.5).clamp(0.0, 1.0);
        let expanded_alpha = ((p - 0.45) / 0.55).clamp(0.0, 1.0);
        if collapsed_alpha > 0.0 {
            self.draw_collapsed(f, body, collapsed_alpha);
        }
        if expanded_alpha > 0.0 {
            // Lay out at full size, anchored to the top: the shape reveals it.
            let (ew, eh) = self.expanded_size();
            let r = Rect::new(cx - ew / 2.0, top, ew, eh);
            self.draw_expanded(f, r, expanded_alpha);
        }
        f.pop_clip();
    }

    fn draw_expanded(&mut self, f: &mut Frame, r: Rect, a: f32) {
        self.draw_header(f, r, a);
        match self.tab {
            Tab::Home => {
                self.draw_home(f, r, a);
                if self.s.quick_launch {
                    let row = Rect::new(r.x, r.y + self.s.expanded_height - 2.0, r.w, LAUNCH_ROW);
                    self.draw_launch_row(f, row, a);
                }
            }
            Tab::Ai => self.draw_ai(f, r, a),
            Tab::Clipboard => self.draw_clipboard(f, r, a),
            Tab::Github => self.draw_github(f, r, a),
            Tab::Calendar => self.draw_calendar(f, r, a),
            Tab::Focus => self.draw_focus(f, r, a),
            Tab::Shelf => self.draw_shelf(f, r, a),
            Tab::Settings => self.draw_settings(f, r, a),
            Tab::Sound => self.draw_sound(f, r, a),
        }
    }

    fn button(&mut self, f: &mut Frame, r: Rect, btn: Btn, glyph: char, size: f32, a: f32) {
        if self.hovered_btn == Some(btn) {
            f.fill_circle(r.cx(), r.cy(), r.w / 2.0, Color::white(0.12 * a));
        }
        f.icon(glyph, r, size, Color::white(0.92 * a));
        self.buttons.push((r, btn));
    }
}

// ---------------------------------------------------------------------------
// Main loop
// ---------------------------------------------------------------------------

pub fn run() -> Result<()> {
    // Moved or freshly installed: keep "Start with Windows" and the Claude
    // hooks pointing at this exe.
    autostart::repair();
    agent::repair_hooks();
    let mut app = App::new()?;
    let mut msg = MSG::default();
    loop {
        unsafe {
            if app.animating() {
                // Animation: drain messages, draw, wait for vsync.
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return Ok(());
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                drain(&mut app);
                app.tick();
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            } else {
                // Idle: block until something happens. Zero CPU.
                app.last_tick = None;
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                drain(&mut app);
                if app.animating() {
                    continue;
                }
                if app.shown && app.should_hide() {
                    app.hide_window();
                } else if app.dirty {
                    app.render();
                }
            }
        }
    }
}

fn drain(app: &mut App) {
    while let Some(ev) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        app.handle(ev);
    }
}

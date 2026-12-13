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
use crate::settings::{self, Settings, Style};
mod calendar_view;
mod edit;
mod focus;
mod header;
mod launch;
mod settings_view;
mod shelf;
mod snip_ui;
use edit::{Edit, Field};
use focus::{Mode, Timer};
use settings_view::Opt;
use snip_ui::{Shot, SnipSession};

use crate::agent::{self, Alert, AlertKind};
use crate::power::Power;
use crate::clipboard::{ClipData, Clipboard};
use crate::github::{self, Contributions};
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
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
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
    SnipDown(i32, i32),
    SnipMove(i32, i32),
    SnipUp(i32, i32),
    SnipCancel,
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

/// Short-lived pop-ups shown in the notch.
#[derive(Clone, Debug)]
enum Transient {
    Volume { level: f32, muted: bool },
    Brightness(u32),
    Battery { percent: u32, charging: bool, low: bool },
    Caps(bool),
    Bluetooth { name: String, connected: bool },
    Privacy { mic: bool, app: String },
    Wifi { connected: bool, ssid: String },
    Snip,
    Download { name: String, path: Option<std::path::PathBuf> },
    TimerDone(Mode),
    Agent(Alert),
}

impl Transient {
    fn size(&self) -> (f32, f32) {
        match self {
            Transient::Agent(_) => (420.0, 74.0),
            Transient::Snip => (440.0, 116.0),
            Transient::Download { .. } => (360.0, 44.0),
            Transient::TimerDone(_) => (340.0, 44.0),
            _ => (300.0, 44.0),
        }
    }
    /// Pop-ups you can click: hovering keeps them open instead of expanding.
    fn interactive(&self) -> bool {
        matches!(self, Transient::Agent(_) | Transient::Snip | Transient::Download { path: Some(_), .. } | Transient::TimerDone(_))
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
    ShelfItem(usize),
    ShelfReveal(usize),
    ShelfRemove(usize),
    ShelfClear,
    Opt(Opt),
    OpenSettingsFile,
    SnipSave,
    SnipCopy,
    SnipShow,
    ClipItem(usize),
    ClipPin(usize),
    ClipDelete(usize),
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
}

const GLYPH_PIN: char = '\u{E718}';
const GLYPH_DELETE: char = '\u{E711}';
const GLYPH_IMAGE: char = '\u{EB9F}';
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
    gh: Option<Contributions>,
    gh_error: Option<String>,
    gh_loading: bool,
    gh_hover: Option<usize>,
    /// Text field being edited (Some while it has keyboard focus).
    editing: Option<Edit>,
    edit_prev_fg: isize,

    // Phase 4.
    wifi: wifi::Wifi,
    bt_devices: Vec<String>,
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
    claude_hooks_cached: bool,
}

impl App {
    fn new() -> Result<Self> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = w!("LwkNotchWindow");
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
                w!("LWK Notch"),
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
            let owner = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("LWK Notch Tray"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

            let (s, settings_error) = settings::load();
            let tray = tray::Tray::new(owner, WM_APP_TRAY);
            let media = Media::start(hwnd, WM_APP_MEDIA);
            audio::start(hwnd, WM_APP_VOLUME);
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
                claude_hooks_cached: agent::hooks_installed(),
            };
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
        let sc = self.mon.scale;
        self.win_w = self.s.expanded_width.max(self.s.collapsed_width + self.s.collapsed_height * 2.4).max(MIN_EXPANDED_W) + self.ear() * 2.0 + 8.0;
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
            Tab::Clipboard | Tab::Shelf | Tab::Settings => CLIP_TAB_HEIGHT,
            Tab::Github => h.max(190.0),
            Tab::Calendar => h.max(236.0),
            Tab::Focus => h.max(214.0),
        };
        (self.s.expanded_width.max(MIN_EXPANDED_W), th)
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.clip_scroll = 0.0;
        self.on_tab_shown();
        self.update_targets();
    }

    /// Refresh whatever the visible tab shows, if it's stale.
    fn on_tab_shown(&mut self) {
        let now = usage::now_ms();
        match self.tab {
            Tab::Home | Tab::Calendar => self.refresh_calendar(false),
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
            if let Some((mods, vk)) = parse_hotkey(&self.s.toggle_hotkey) {
                let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_TOGGLE as i32, mods | MOD_NOREPEAT, vk);
            }
            if self.s.snip_enabled {
                if let Some((mods, vk)) = parse_hotkey(&self.s.snip_hotkey) {
                    let _ = RegisterHotKey(Some(self.hwnd), HOTKEY_SNIP as i32, mods | MOD_NOREPEAT, vk);
                }
            }
        }
    }

    /// The user's accent color (settings: "accent_color": "#RRGGBB").
    fn accent(&self) -> Color {
        parse_hex_color(&self.s.accent_color).unwrap_or(CLAUDE)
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
            log!("event {:?} covered={} peek={} expanded={} shown={} full={}", ev, self.covered, self.peek, self.expanded, self.shown, self.fullscreen);
        }
        match ev {
            Ev::Cover => {
                if !self.timer_pending(T_COVER) {
                    self.set_timer(T_COVER, 40);
                }
            }
            Ev::Timer(T_COVER) => {
                self.kill_timer(T_COVER);
                if let Some(a) = &self.pending_alert {
                    if a.hwnd != 0 && unsafe { GetForegroundWindow() }.0 as isize == a.hwnd {
                        self.pending_alert = None;
                        self.dirty = true;
                    }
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
            Ev::MouseLeave if self.editing.is_some() => {
                // Typing: stay open even if the cursor wanders off.
                self.hover = false;
                self.hovered_btn = None;
                self.dirty = true;
            }
            Ev::MouseLeave => {
                self.gh_hover = None;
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
            Ev::Timer(T_TICK) => {
                // While the Claude tab is open, keep its numbers fresh.
                if self.expanded && self.tab == Tab::Ai && usage::now_ms() - self.usage_asked_ms > 30_000 {
                    self.on_tab_shown();
                }
                self.dirty = true;
            }
            Ev::Timer(T_TIMER) => self.on_timer_tick(),
            Ev::Drag(kind) => self.on_drag(kind),
            Ev::MouseDown(x, y) => {
                let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
                self.shelf_press = match self.buttons.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) {
                    Some(Btn::ShelfItem(i)) => Some((i, x, y)),
                    _ => None,
                };
            }
            Ev::Timer(T_FLASH) => {
                self.kill_timer(T_FLASH);
                self.clip_flash = None;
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
            Ev::Wheel(delta) => {
                if self.expanded && self.tab == Tab::Clipboard {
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
                self.dirty = true;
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
            Ev::Hotkey(_) => {}
            ev @ (Ev::SnipDown(..) | Ev::SnipMove(..) | Ev::SnipUp(..) | Ev::SnipCancel) => self.on_snip_event(ev),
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
                self.info = self.media.snapshot();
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
                for (name, connected) in bluetooth::take_events() {
                    if self.s.bluetooth_hud {
                        self.show_transient(Transient::Bluetooth { name, connected });
                    }
                }
            }
            Ev::Agent(alert) => self.on_agent(alert),
            Ev::Timer(_) => {}
        }
    }

    // ----- phase 2 ----------------------------------------------------------

    fn show_transient(&mut self, t: Transient) {
        // The cursor is in the expanded notch: don't yank it into a pop-up.
        if self.expanded && self.hover {
            return;
        }
        if self.fullscreen {
            if t.waits_for_fullscreen() {
                if let Transient::Agent(a) = t {
                    self.deferred_alert = Some(a);
                }
            }
            return;
        }
        self.expanded = false;
        let ms = if matches!(t, Transient::Agent(_)) { self.s.agent_alert_duration_ms } else { self.s.hud_duration_ms };
        self.transient = Some(t);
        self.set_timer(T_TRANSIENT, ms);
        self.update_targets();
    }

    /// Hide (or restore) Windows' own volume pop-up to match the settings.
    fn apply_osd(&mut self) {
        let want = self.s.hide_system_osd && (self.s.volume_hud || self.s.brightness_hud) && !self.fullscreen;
        if want && !self.osd_hidden {
            if osd::hide().is_some() {
                self.osd_hidden = true;
                if !self.osd_watchdog {
                    osd::spawn_watchdog();
                    self.osd_watchdog = true;
                }
            }
        } else if !want && self.osd_hidden {
            osd::restore();
            self.osd_hidden = false;
        }
    }

    fn on_power(&mut self, p: Power) {
        match p {
            Power::Brightness(b) => {
                let changed = self.brightness.is_some_and(|old| old != b);
                self.brightness = Some(b);
                if changed && self.s.brightness_hud {
                    self.apply_osd();
                    self.show_transient(Transient::Brightness(b));
                }
            }
            Power::Ac(ac) => {
                let changed = self.on_ac.is_some_and(|old| old != ac);
                self.on_ac = Some(ac);
                if changed && self.s.battery_alerts && power::has_battery() {
                    let percent = self.battery.unwrap_or(0);
                    self.show_transient(Transient::Battery { percent, charging: ac, low: false });
                }
            }
            Power::BatteryPercent(pct) => {
                let prev = self.battery;
                self.battery = Some(pct);
                let low = self.s.low_battery_percent;
                let crossed = |limit: u32| prev.is_some_and(|old| old > limit) && pct <= limit;
                if self.s.battery_alerts && self.on_ac == Some(false) && (crossed(low) || crossed(10)) {
                    self.show_transient(Transient::Battery { percent: pct, charging: false, low: true });
                }
                self.dirty = true;
            }
        }
    }

    fn on_agent(&mut self, alert: Alert) {
        // A finished turn changes the usage numbers.
        self.usage_asked_ms = 0;
        if !self.s.agent_alerts || (alert.kind == AlertKind::Finished && !self.s.agent_alert_on_finish) {
            return;
        }
        // A finished turn in the window you're already looking at needs no alert.
        // "Needs you" always shows: one app window can hold several sessions.
        let looking = alert.hwnd != 0 && unsafe { GetForegroundWindow() }.0 as isize == alert.hwnd;
        if looking && alert.kind == AlertKind::Finished {
            return;
        }
        self.pending_alert = Some(alert.clone());
        self.show_transient(Transient::Agent(alert));
    }

    /// Bring the window Claude Code runs in to the front.
    fn open_alert(&mut self) {
        if let Some(a) = self.pending_alert.take() {
            if a.hwnd != 0 {
                let h = HWND(a.hwnd as _);
                unsafe {
                    if IsIconic(h).as_bool() {
                        let _ = ShowWindow(h, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(h);
                }
            }
        }
        if matches!(self.transient, Some(Transient::Agent(_))) {
            self.kill_timer(T_TRANSIENT);
            self.transient = None;
        }
        self.expanded = false;
        self.update_targets();
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if !self.hover {
            self.hover = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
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
        } else if !self.expanded && !self.timer_pending(T_HOVER) {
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
        let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
        if !self.expanded && matches!(self.transient, Some(Transient::Agent(_))) {
            self.open_alert();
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
                self.media.send(media::Cmd::Toggle);
            }
            Btn::Next => self.media.send(media::Cmd::Next),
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
            Btn::ClipItem(i) => {
                if self.clip.copy(i, self.owner) {
                    self.clip_flash = self.clip.items().get(i).map(|c| c.id);
                    self.set_timer(T_FLASH, 1100);
                }
            }
            Btn::ClipPin(i) => self.clip.toggle_pin(i),
            Btn::ClipDelete(i) => self.clip.remove(i),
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
        let autostart_on = autostart::is_enabled();
        let claude_on = agent::hooks_installed();
        let title = format!("LWK Notch {}", env!("CARGO_PKG_VERSION"));
        let error = self.settings_error.clone();
        let mut items = vec![tray::Item::Action { id: 1, label: &title, checked: false, enabled: false }];
        if let Some(e) = &error {
            items.push(tray::Item::Action { id: 2, label: e, checked: false, enabled: false });
        }
        items.extend([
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
                    unsafe { MessageBoxW(None, &msg, w!("LWK Notch"), MB_ICONWARNING) };
                }
            }
            Some(ID_OSD) => {
                self.s.hide_system_osd = !self.s.hide_system_osd;
                settings::save(&self.s);
                self.apply_osd();
            }
            Some(ID_SETTINGS) => open_settings_file(),
            Some(ID_QUIT) => unsafe {
                osd::restore();
                self.tray.remove();
                let _ = DestroyWindow(self.hwnd);
            },
            _ => {}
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
        gfx.frame(|f| self.draw(f, &outline, cx, top, w, h, p));
        self.gfx = Some(gfx);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, f: &mut Frame, outline: &[(f32, f32)], cx: f32, top: f32, w: f32, h: f32, p: f32) {
        match self.s.style {
            Style::Glass => {
                // Over an app (peek / pop-up) the glass gets darker so the text
                // behind doesn't compete; over the desktop it stays lighter.
                let tint = if self.covered { self.s.glass_tint.max(0.94) } else { self.s.glass_tint };
                f.fill_polygon(outline, Color::black(tint));
                f.stroke_polygon(outline, Color::white(0.08), 1.0);
            }
            Style::Solid => f.fill_polygon(outline, Color::black(1.0)),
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

    /// "report.pdf · 45.2 MB · 3.1 MB/s" (or a count when several are running).
    fn download_label(&self) -> String {
        match self.downloads.as_slice() {
            [] => String::new(),
            [d] => {
                let speed = if d.speed > 1.0 { format!(" · {}/s", downloads::fmt_bytes(d.speed)) } else { String::new() };
                format!("{} · {}{speed}", d.name, downloads::fmt_bytes(d.size as f64))
            }
            many => {
                let speed: f64 = many.iter().map(|d| d.speed).sum();
                format!("{} downloads · {}/s", many.len(), downloads::fmt_bytes(speed))
            }
        }
    }

    /// Status dots: mic (orange), camera (green), Claude waiting (Claude orange).
    fn indicator_dots(&self) -> Vec<Color> {
        let mut v = Vec::new();
        if self.s.privacy_indicators && self.privacy.mic.is_some() {
            v.push(ORANGE);
        }
        if self.s.privacy_indicators && self.privacy.cam.is_some() {
            v.push(GREEN);
        }
        if self.pending_alert.is_some() {
            v.push(CLAUDE);
        }
        v
    }

    fn draw_collapsed(&mut self, f: &mut Frame, body: Rect, a: f32) {
        let ch = self.s.collapsed_height;
        let pad = (ch - 20.0) / 2.0 + 4.0;
        let dots = self.indicator_dots();
        let dots_w = dots.len() as f32 * 10.0;
        for (i, c) in dots.iter().enumerate() {
            let x = body.right() - pad - 3.5 - i as f32 * 10.0;
            f.fill_circle(x, body.y + ch / 2.0, 3.5, c.with_alpha(a));
        }
        let timer = self.timer.clone().filter(Timer::running);
        if let (Some(t), true, false) = (&timer, self.downloads.is_empty(), self.info.has_session) {
            // Timer only: icon on the left, countdown in the middle.
            let c = if t.mode == Mode::Focus { CLAUDE } else { GREEN };
            let icon = Rect::new(body.x + pad - 2.0, body.y, 20.0, ch);
            f.icon(focus::GLYPH_TIMER, icon, 12.0, c.with_alpha(a));
            let tr = Rect::new(icon.right() + 6.0, body.y, body.right() - pad - dots_w - icon.right() - 10.0, ch);
            let what = if t.mode == Mode::Focus { "Focus" } else { "Break" };
            f.text(&format!("{}  ·  {what}", t.label()), tr, 12.0, Weight::Semibold, Align::Center, Color::white(0.88 * a));
            return;
        }
        if !self.downloads.is_empty() && !self.info.has_session {
            // Download only: arrow on the left, progress text in the middle.
            let icon = Rect::new(body.x + pad - 2.0, body.y, 20.0, ch);
            f.icon(GLYPH_DOWNLOAD, icon, 12.0, GREEN.with_alpha(a));
            let tr = Rect::new(icon.right() + 6.0, body.y, body.right() - pad - dots_w - icon.right() - 10.0, ch);
            f.text(&self.download_label(), tr, 11.5, Weight::Regular, Align::Center, Color::white(0.78 * a));
            return;
        }
        if !self.info.has_session {
            return;
        }
        let pad_right = pad + dots_w;
        let art_size = ch - 12.0;
        let art = Rect::new(body.x + pad, body.y + (ch - art_size) / 2.0, art_size, art_size);
        match &self.info.art {
            Some(img) => f.image(self.info.art_id, img, art, 5.0, a),
            None => f.icon(GLYPH_MUSIC, art, 12.0, Color::white(0.7 * a)),
        }
        // Visualizer bars on the right.
        let accent = self.info.accent.unwrap_or(Color::white(0.9));
        let bars = 4;
        let bw = 3.0;
        let gap = 2.5;
        let total = bars as f32 * bw + (bars - 1) as f32 * gap;
        let bx = body.right() - pad_right - total;
        let mid = body.y + ch / 2.0;
        let t = self.start.elapsed().as_secs_f32();
        for i in 0..bars {
            let hgt = if self.info.playing && self.s.show_visualizer {
                let ph = i as f32 * 1.7;
                let v = 0.55 + 0.45 * ((t * (5.0 + i as f32 * 1.3) + ph).sin() * (t * 2.3 + ph * 0.5).cos());
                (4.0 + v * (ch - 16.0)).max(3.0)
            } else {
                3.0
            };
            let r = Rect::new(bx + i as f32 * (bw + gap), mid - hgt / 2.0, bw, hgt);
            f.fill_round(r, bw / 2.0, accent.with_alpha(a));
        }
        // Title in the middle.
        let tx = art.right() + 8.0;
        let tw = bx - 8.0 - tx;
        if let (true, true, Some(t)) = (tw > 30.0, self.downloads.is_empty(), &timer) {
            let c = if t.mode == Mode::Focus { CLAUDE } else { GREEN };
            f.text(&t.label(), Rect::new(tx, body.y, tw, ch), 12.0, Weight::Semibold, Align::Center, c.with_alpha(a));
        } else if tw > 30.0 && !self.downloads.is_empty() {
            f.text(&format!("↓ {}", self.download_label()), Rect::new(tx, body.y, tw, ch), 11.5, Weight::Regular, Align::Center, GREEN.with_alpha(0.9 * a));
        } else if tw > 30.0 {
            let label = if self.info.artist.is_empty() { self.info.title.clone() } else { format!("{} · {}", self.info.title, self.info.artist) };
            f.text(&label, Rect::new(tx, body.y, tw, ch), 11.5, Weight::Regular, Align::Center, Color::white(0.72 * a));
        }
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
        }
    }

    fn draw_home(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let content_y = r.y + 38.0;
        if !self.info.has_session {
            // Nothing playing: a big clock.
            f.text(&local_time(), Rect::new(r.x, content_y + 2.0, r.w, 56.0), 44.0, Weight::Semibold, Align::Center, Color::white(0.95 * a));
            f.text(&local_date(), Rect::new(r.x, content_y + 60.0, r.w, 20.0), 13.0, Weight::Semibold, Align::Center, Color::white(0.55 * a));
            if let (None, Some(ev)) = (&self.pending_alert, self.next_event()) {
                let now = usage::now_ms();
                let when = if ev.start <= now { "Now".to_string() } else { calendar_view::fmt_clock(ev.start) };
                let label = format!("{when}  ·  {}", ev.title);
                f.text(&label, Rect::new(r.x + 40.0, content_y + 92.0, r.w - 80.0, 20.0), 12.0, Weight::Semibold, Align::Center, CLAUDE.with_alpha(0.9 * a));
            }
            if let Some(alert) = self.pending_alert.clone() {
                let row = Rect::new(r.x + 60.0, content_y + 92.0, r.w - 120.0, 24.0);
                if self.hovered_btn == Some(Btn::Agent) {
                    f.fill_round(row, 12.0, Color::white(0.08 * a));
                }
                let tw = f.measure(&alert.title, 12.0, Weight::Semibold).min(row.w - 30.0);
                let x = row.cx() - (tw + 18.0) / 2.0;
                draw_sparkle(f, x + 6.0, row.cy(), 5.5, CLAUDE.with_alpha(a));
                f.text(&alert.title, Rect::new(x + 18.0, row.y, tw, row.h), 12.0, Weight::Semibold, Align::Left, CLAUDE.with_alpha(a));
                self.buttons.push((row, Btn::Agent));
            }
            return;
        }

        let art_size = (r.h - 38.0 - pad).min(100.0);
        let art = Rect::new(r.x + pad, content_y, art_size, art_size);
        match &self.info.art {
            Some(img) => f.image(self.info.art_id, img, art, 14.0, a),
            None => {
                f.fill_round(art, 14.0, Color::white(0.08 * a));
                f.icon(GLYPH_MUSIC, art, 30.0, Color::white(0.5 * a));
            }
        }

        let col_x = art.right() + 16.0;
        let col_w = r.right() - pad - col_x;
        let title = if self.info.title.is_empty() { "Unknown title" } else { &self.info.title };
        f.text(title, Rect::new(col_x, content_y + 2.0, col_w, 22.0), 15.0, Weight::Semibold, Align::Left, Color::white(0.96 * a));
        f.text(&self.info.artist, Rect::new(col_x, content_y + 24.0, col_w, 18.0), 12.5, Weight::Regular, Align::Left, Color::white(0.58 * a));

        // Progress.
        let accent = self.info.accent.unwrap_or(Color::white(0.9));
        let bar_y = content_y + 52.0;
        if self.info.duration > 0.5 {
            let pos = self.info.position_now();
            let frac = (pos / self.info.duration).clamp(0.0, 1.0) as f32;
            let bar = Rect::new(col_x, bar_y, col_w, 4.0);
            f.fill_round(bar, 2.0, Color::white(0.15 * a));
            f.fill_round(Rect::new(bar.x, bar.y, (bar.w * frac).max(4.0), 4.0), 2.0, accent.with_alpha(a));
            let tr = Rect::new(col_x, bar_y + 6.0, col_w, 16.0);
            f.text(&fmt_time(pos), tr, 10.5, Weight::Regular, Align::Left, Color::white(0.45 * a));
            f.text(&fmt_time(self.info.duration), tr, 10.5, Weight::Regular, Align::Right, Color::white(0.45 * a));
        }

        // Controls.
        let size = 38.0;
        let cy = (bar_y + 26.0).max(art.bottom() - size);
        let mid = col_x + col_w / 2.0;
        let play_glyph = if self.info.playing { GLYPH_PAUSE } else { GLYPH_PLAY };
        self.button(f, Rect::new(mid - size / 2.0 - 52.0, cy, size, size), Btn::Prev, GLYPH_PREV, 15.0, a * if self.info.can_prev { 1.0 } else { 0.4 });
        self.button(f, Rect::new(mid - size / 2.0, cy, size, size), Btn::PlayPause, play_glyph, 20.0, a);
        self.button(f, Rect::new(mid - size / 2.0 + 52.0, cy, size, size), Btn::Next, GLYPH_NEXT, 15.0, a * if self.info.can_next { 1.0 } else { 0.4 });
    }

    fn draw_ai(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let top = r.y + 40.0;
        let u = self.usage_data.clone();
        let dim = Color::white(0.45 * a);
        if !u.ready {
            f.text("Reading Claude Code usage…", Rect::new(r.x, top + 40.0, r.w, 24.0), 13.0, Weight::Regular, Align::Center, dim);
            return;
        }
        if u.month.messages == 0 {
            f.text("No Claude Code usage in the last 30 days", Rect::new(r.x, top + 40.0, r.w, 24.0), 13.0, Weight::Regular, Align::Center, dim);
            return;
        }
        // Three stat cards.
        let gap = 8.0;
        let cw = (r.w - pad * 2.0 - gap * 2.0) / 3.0;
        let window_sub = match &u.window {
            Some((_, left)) => format!("resets in {}", fmt_duration(*left)),
            None => "no active window".into(),
        };
        let window_tokens = u.window.as_ref().map(|w| w.0.tokens()).unwrap_or(0);
        let cards = [
            ("Today", usage::fmt_tokens(u.today.tokens()), format!("≈ ${:.2} API value", u.today.cost)),
            ("5-hour window", usage::fmt_tokens(window_tokens), window_sub),
            ("30 days", usage::fmt_tokens(u.month.tokens()), format!("≈ ${:.0} API value", u.month.cost)),
        ];
        for (i, (title, value, sub)) in cards.iter().enumerate() {
            let card = Rect::new(r.x + pad + i as f32 * (cw + gap), top, cw, 62.0);
            f.fill_round(card, 12.0, Color::white(0.06 * a));
            f.text(title, Rect::new(card.x + 10.0, card.y + 6.0, card.w - 20.0, 16.0), 10.5, Weight::Semibold, Align::Left, dim);
            let vc = if i == 1 { CLAUDE.with_alpha(a) } else { Color::white(0.95 * a) };
            f.text(value, Rect::new(card.x + 10.0, card.y + 21.0, card.w - 20.0, 22.0), 18.0, Weight::Semibold, Align::Left, vc);
            f.text(sub, Rect::new(card.x + 10.0, card.y + 43.0, card.w - 20.0, 14.0), 10.0, Weight::Regular, Align::Left, Color::white(0.4 * a));
        }
        // Last 7 days.
        let chart = Rect::new(r.x + pad, top + 72.0, r.w - pad * 2.0, 56.0);
        let max = u.week.iter().map(|d| d.tokens()).max().unwrap_or(1).max(1) as f32;
        let bw = chart.w / 7.0;
        let today = local_weekday();
        for (i, d) in u.week.iter().enumerate() {
            let hgt = (d.tokens() as f32 / max * (chart.h - 16.0)).max(if d.tokens() > 0 { 3.0 } else { 2.0 });
            let bar = Rect::new(chart.x + i as f32 * bw + bw * 0.22, chart.y + chart.h - 14.0 - hgt, bw * 0.56, hgt);
            let c = if i == 6 { CLAUDE } else { Color::white(if d.tokens() > 0 { 0.32 } else { 0.1 }) };
            f.fill_round(bar, 3.0, c.with_alpha(a));
            let wd = WEEKDAYS[((today + 7 - (6 - i as u32)) % 7) as usize];
            f.text(wd, Rect::new(chart.x + i as f32 * bw, chart.bottom() - 12.0, bw, 12.0), 9.5, Weight::Regular, Align::Center, dim);
        }
        let mut foot = Vec::new();
        if let Some(m) = &u.top_model {
            foot.push(format!("Mostly {m}"));
        }
        foot.push(format!("{} session{} today", u.sessions_today, if u.sessions_today == 1 { "" } else { "s" }));
        foot.push("estimates from local logs".into());
        f.text(&foot.join("  ·  "), Rect::new(r.x + pad, r.bottom() - 24.0, r.w - pad * 2.0, 14.0), 10.0, Weight::Regular, Align::Center, Color::white(0.35 * a));
    }

    fn draw_clipboard(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 14.0;
        let list = Rect::new(r.x + pad, r.y + 38.0, r.w - pad * 2.0, r.h - 38.0 - 34.0);
        let n = self.clip.items().len();
        let dim = Color::white(0.42 * a);
        if n == 0 {
            f.text("Copy something and it shows up here", Rect::new(r.x, list.y + 50.0, r.w, 20.0), 12.5, Weight::Regular, Align::Center, dim);
            f.text("Text and images · pinned items are kept", Rect::new(r.x, list.y + 72.0, r.w, 18.0), 11.0, Weight::Regular, Align::Center, Color::white(0.3 * a));
            return;
        }
        let max_scroll = (n as f32 * CLIP_ROW - list.h).max(0.0);
        self.clip_scroll = self.clip_scroll.clamp(0.0, max_scroll);
        f.push_clip(list);
        let now = usage::now_ms();
        for i in 0..n {
            let y = list.y + i as f32 * CLIP_ROW - self.clip_scroll;
            if y + CLIP_ROW < list.y || y > list.bottom() {
                continue;
            }
            let row = Rect::new(list.x, y + 1.0, list.w, CLIP_ROW - 2.0);
            let hovered = matches!(self.hovered_btn, Some(Btn::ClipItem(j) | Btn::ClipPin(j) | Btn::ClipDelete(j)) if j == i);
            let (pinned, id, is_image, preview, time_ms, thumb) = {
                let c = &self.clip.items()[i];
                (c.pinned, c.id, matches!(c.data, ClipData::Image { .. }), c.preview.clone(), c.time_ms, c.thumb.clone())
            };
            if hovered {
                f.fill_round(row, 9.0, Color::white(0.08 * a));
            }
            let mut tx = row.x + 10.0;
            if is_image {
                let tr = Rect::new(row.x + 6.0, row.cy() - 12.0, 36.0, 24.0);
                match &thumb {
                    Some(img) => {
                        let fit = fit_rect(tr, img.width as f32, img.height as f32);
                        f.image_cached(id, img, fit, 4.0, a);
                    }
                    None => f.icon(GLYPH_IMAGE, tr, 14.0, dim),
                }
                tx = tr.right() + 8.0;
            }
            let right_w = if hovered { 64.0 } else { 44.0 };
            let flash = self.clip_flash == Some(id);
            let label = if flash { "Copied".to_string() } else { preview };
            let tc = if flash { GREEN.with_alpha(a) } else { Color::white(0.88 * a) };
            f.text(&label, Rect::new(tx, row.y, row.right() - right_w - tx, row.h), 12.0, Weight::Regular, Align::Left, tc);
            self.buttons.push((row, Btn::ClipItem(i)));
            if hovered {
                let pin = Rect::new(row.right() - 56.0, row.cy() - 12.0, 24.0, 24.0);
                let del = Rect::new(row.right() - 30.0, row.cy() - 12.0, 24.0, 24.0);
                for (b, g, btn) in [(pin, GLYPH_PIN, Btn::ClipPin(i)), (del, GLYPH_DELETE, Btn::ClipDelete(i))] {
                    if self.hovered_btn == Some(btn) {
                        f.fill_circle(b.cx(), b.cy(), 11.0, Color::white(0.12 * a));
                    }
                    let c = if btn == Btn::ClipPin(i) && pinned { self.accent().with_alpha(a) } else { Color::white(0.8 * a) };
                    f.icon(g, b, 11.0, c);
                    self.buttons.push((b, btn));
                }
            } else if pinned {
                f.icon(GLYPH_PIN, Rect::new(row.right() - 30.0, row.y, 24.0, row.h), 10.5, self.accent().with_alpha(a));
            } else {
                f.text(&fmt_ago(now - time_ms), Rect::new(row.right() - 50.0, row.y, 42.0, row.h), 10.5, Weight::Regular, Align::Right, dim);
            }
        }
        f.pop_clip();
        // Footer.
        let foot = Rect::new(r.x + pad + 6.0, r.bottom() - 30.0, r.w - pad * 2.0 - 12.0, 20.0);
        f.text("Click to copy  ·  scroll for more", foot, 10.5, Weight::Regular, Align::Left, Color::white(0.32 * a));
        let clear = Rect::new(foot.right() - 52.0, foot.y - 2.0, 52.0, 24.0);
        if self.hovered_btn == Some(Btn::ClipClear) {
            f.fill_round(clear, 12.0, Color::white(0.1 * a));
        }
        f.text("Clear", clear, 11.0, Weight::Semibold, Align::Center, Color::white(0.6 * a));
        self.buttons.push((clear, Btn::ClipClear));
    }

    fn draw_github(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let top = r.y + 40.0;
        let dim = Color::white(0.45 * a);
        let editing = self.edit_text(Field::GithubUser).map(str::to_string);
        let user = self.s.github_username.clone();

        // Username field (click to edit).
        let field = Rect::new(r.x + pad, top, 170.0, 26.0);
        let field_hover = self.hovered_btn == Some(Btn::Field(Field::GithubUser));
        if editing.is_some() || user.is_empty() || field_hover {
            f.fill_round(field, 8.0, Color::white(if editing.is_some() { 0.12 } else { 0.07 } * a));
        }
        if editing.is_some() {
            f.stroke_round(field, 8.0, Color::white(0.35 * a), 1.0);
        }
        let shown = editing.clone().unwrap_or_else(|| user.clone());
        let tr = Rect::new(field.x + 10.0, field.y, field.w - 34.0, field.h);
        if shown.is_empty() {
            let hint = if editing.is_some() { "Type a username" } else { "Add your GitHub username" };
            f.text(hint, tr, 12.0, Weight::Regular, Align::Left, Color::white(0.4 * a));
        } else {
            f.text(&format!("@{shown}"), tr, 12.5, Weight::Semibold, Align::Left, Color::white(0.92 * a));
        }
        if editing.is_some() {
            let w = if shown.is_empty() { 0.0 } else { f.measure(&format!("@{shown}"), 12.5, Weight::Semibold) };
            let cx = (tr.x + w + 1.0).min(tr.right());
            f.line(cx, field.y + 6.0, cx, field.bottom() - 6.0, Color::white(0.9 * a), 1.2);
        } else {
            f.icon(GLYPH_EDIT, Rect::new(field.right() - 24.0, field.y, 20.0, field.h), 10.0, dim);
        }
        self.buttons.push((field, Btn::Field(Field::GithubUser)));

        if user.is_empty() {
            f.text("Shows your contribution graph. No login needed.", Rect::new(r.x, top + 60.0, r.w, 20.0), 12.0, Weight::Regular, Align::Center, dim);
            return;
        }
        let Some(gh) = self.gh.clone().filter(|g| g.username.eq_ignore_ascii_case(&user)) else {
            let msg = if let Some(e) = &self.gh_error { e.as_str() } else { "Loading contributions…" };
            f.text(msg, Rect::new(r.x, top + 60.0, r.w, 20.0), 12.0, Weight::Regular, Align::Center, dim);
            return;
        };
        let (current, longest) = gh.streaks();
        let summary = format!("{} contributions  ·  {current}-day streak", fmt_thousands(gh.total));
        f.text(&summary, Rect::new(field.right() + 8.0, field.y, r.right() - pad - field.right() - 8.0 - 28.0, field.h), 12.0, Weight::Semibold, Align::Right, Color::white(0.85 * a));
        let refresh = Rect::new(r.right() - pad - 24.0, field.y + 1.0, 24.0, 24.0);
        self.button(f, refresh, Btn::GithubRefresh, GLYPH_REFRESH, 11.0, a * if self.gh_loading { 0.4 } else { 1.0 });

        // Contribution grid: 53 weeks × 7 days, newest week on the right.
        let pitch = 7.45;
        let cell = 6.1;
        let grid_w = 53.0 * pitch;
        let gx = r.cx() - grid_w / 2.0;
        let gy = top + 46.0;
        let Some(last) = gh.days.last().map(|d| d.day) else { return };
        let weekday = |day: i64| (day + 4).rem_euclid(7); // 0 = Sunday
        let first = last - weekday(last) - 52 * 7;
        let index: std::collections::HashMap<i64, usize> = gh.days.iter().enumerate().map(|(i, d)| (d.day, i)).collect();
        let mut month_seen = 0u32;
        for week in 0..53i64 {
            for dow in 0..7i64 {
                let day = first + week * 7 + dow;
                if day > last {
                    continue;
                }
                let x = gx + week as f32 * pitch;
                let y = gy + dow as f32 * pitch;
                let (level, idx) = match index.get(&day) {
                    Some(&i) => (gh.days[i].level, Some(i)),
                    None => (0, None),
                };
                let c = match level {
                    0 => Color::white(0.08),
                    1 => Color::rgba(0.055, 0.267, 0.161, 1.0),
                    2 => Color::rgba(0.0, 0.427, 0.196, 1.0),
                    3 => Color::rgba(0.149, 0.651, 0.255, 1.0),
                    _ => Color::rgba(0.224, 0.827, 0.325, 1.0),
                };
                let cr = Rect::new(x, y, cell, cell);
                f.fill_round(cr, 1.5, c.with_alpha(a));
                if let Some(i) = idx {
                    if self.gh_hover == Some(i) {
                        f.stroke_round(cr, 1.5, Color::white(0.9 * a), 1.0);
                    }
                    self.buttons.push((Rect::new(x - 0.7, y - 0.7, pitch, pitch), Btn::GithubDay(i)));
                }
                // Month label above the first week that starts a month.
                if dow == 0 {
                    let (_, m, d) = civil(day);
                    if d <= 7 && m != month_seen {
                        month_seen = m;
                        if week < 51 {
                            f.text(MONTHS[(m - 1) as usize], Rect::new(x, gy - 13.0, 30.0, 11.0), 9.0, Weight::Regular, Align::Left, Color::white(0.38 * a));
                        }
                    }
                }
            }
        }
        // Footer: hovered day, or streak info.
        let foot = Rect::new(r.x + pad, gy + 7.0 * pitch + 6.0, r.w - pad * 2.0, 16.0);
        let text = match self.gh_hover.and_then(|i| gh.days.get(i)) {
            Some(d) => {
                let (_, m, dd) = civil(d.day);
                let n = d.count;
                let count = if n == 0 { "No".to_string() } else { n.to_string() };
                format!("{count} contribution{} on {} {dd}", if n == 1 { "" } else { "s" }, MONTHS[(m - 1) as usize])
            }
            None => format!("Longest streak {longest} days  ·  updated {} ago", fmt_ago(usage::now_ms() - gh.fetched_ms)),
        };
        f.text(&text, foot, 10.5, Weight::Regular, Align::Center, Color::white(0.45 * a));
    }

    fn draw_transient(&mut self, f: &mut Frame, t: &Transient, r: Rect, a: f32) {
        if a <= 0.0 {
            return;
        }
        let pad = 16.0;
        let icon = Rect::new(r.x + pad - 2.0, r.y, 24.0, r.h);
        let text_x = icon.right() + 8.0;
        let value_w = 46.0;
        match t {
            Transient::Volume { level, muted } => {
                let glyph = if *muted || *level <= 0.001 { GLYPH_MUTE } else { GLYPH_VOL[((level * 3.0).ceil() as usize).min(3)] };
                f.icon(glyph, icon, 15.0, Color::white(0.95 * a));
                let fill = if *muted { 0.0 } else { *level };
                self.hud_bar(f, r, text_x, value_w, fill, Color::white(if *muted { 0.4 } else { 0.95 }), a);
                let label = if *muted { "Muted".to_string() } else { format!("{}", (level * 100.0).round() as u32) };
                f.text(&label, Rect::new(r.right() - pad - value_w, r.y, value_w, r.h), 12.5, Weight::Semibold, Align::Right, Color::white(0.9 * a));
            }
            Transient::Brightness(b) => {
                f.icon(GLYPH_BRIGHTNESS, icon, 16.0, Color::white(0.95 * a));
                self.hud_bar(f, r, text_x, value_w, *b as f32 / 100.0, Color::rgba(1.0, 0.92, 0.55, 1.0), a);
                f.text(&format!("{b}"), Rect::new(r.right() - pad - value_w, r.y, value_w, r.h), 12.5, Weight::Semibold, Align::Right, Color::white(0.9 * a));
            }
            Transient::Battery { percent, charging, low } => {
                let bat = Rect::new(icon.x, r.cy() - 6.0, 24.0, 12.0);
                draw_battery(f, bat, *percent, *charging, a);
                let (label, color) = if *charging {
                    ("Charging", GREEN)
                } else if *low {
                    ("Battery low", RED)
                } else {
                    ("On battery", Color::white(0.95))
                };
                f.text(label, Rect::new(text_x + 4.0, r.y, r.w - text_x - value_w, r.h), 13.0, Weight::Semibold, Align::Left, color.with_alpha(a));
                f.text(&format!("{percent}%"), Rect::new(r.right() - pad - value_w, r.y, value_w, r.h), 13.0, Weight::Semibold, Align::Right, color.with_alpha(a));
            }
            Transient::Caps(on) => {
                let key = Rect::new(icon.x + 2.0, r.cy() - 10.0, 20.0, 20.0);
                f.stroke_round(key, 5.0, Color::white(0.8 * a), 1.4);
                f.icon(GLYPH_UP, key, 10.0, Color::white(0.95 * a));
                f.text("Caps Lock", Rect::new(text_x, r.y, 150.0, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let (label, c) = if *on { ("On", GREEN) } else { ("Off", Color::white(0.5)) };
                f.text(label, Rect::new(r.right() - pad - value_w, r.y, value_w, r.h), 13.0, Weight::Semibold, Align::Right, c.with_alpha(a));
            }
            Transient::Bluetooth { name, connected } => {
                f.icon(GLYPH_BLUETOOTH, icon, 15.0, BLUE.with_alpha(a));
                let status = if *connected { "Connected" } else { "Disconnected" };
                let sw = 92.0;
                f.text(name, Rect::new(text_x, r.y, r.right() - pad - sw - text_x - 6.0, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let c = if *connected { GREEN } else { Color::white(0.5) };
                f.text(status, Rect::new(r.right() - pad - sw, r.y, sw, r.h), 12.0, Weight::Regular, Align::Right, c.with_alpha(a));
            }
            Transient::Snip => self.draw_snip_preview(f, r, a),
            Transient::TimerDone(mode) => {
                let (c, label, action) = match mode {
                    Mode::Focus => (CLAUDE, "Focus done. Time for a break", "Start"),
                    Mode::Break => (GREEN, "Break's over. Back to focus", "Start"),
                };
                f.icon(focus::GLYPH_TIMER, icon, 15.0, c.with_alpha(a));
                f.text(label, Rect::new(text_x, r.y, r.right() - 70.0 - text_x, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let b = Rect::new(r.right() - 64.0, r.cy() - 12.0, 50.0, 24.0);
                f.fill_round(b, 12.0, c.with_alpha(0.9 * a));
                f.text(action, b, 11.5, Weight::Semibold, Align::Center, Color::white(a));
            }
            Transient::Download { name, path } => {
                let done = path.is_some();
                f.icon(GLYPH_DOWNLOAD, icon, 15.0, if done { GREEN.with_alpha(a) } else { Color::white(0.9 * a) });
                let verb = if done { "Downloaded" } else { "Downloading" };
                let tw = f.measure(verb, 13.0, Weight::Semibold) + 8.0;
                f.text(verb, Rect::new(text_x, r.y, tw, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
                let right = if done { 40.0 } else { 16.0 };
                f.text(name, Rect::new(text_x + tw, r.y, r.right() - right - text_x - tw, r.h), 12.5, Weight::Regular, Align::Left, Color::white(0.6 * a));
                if done {
                    f.icon(GLYPH_FORWARD, Rect::new(r.right() - 36.0, r.y, 24.0, r.h), 11.0, Color::white(0.7 * a));
                }
            }
            Transient::Wifi { connected, ssid } => {
                let c = if *connected { Color::white(0.95) } else { Color::white(0.45) };
                f.icon('\u{E701}', icon, 15.0, c.with_alpha(a));
                let label = if *connected { format!("Connected to {ssid}") } else { "Wi-Fi disconnected".to_string() };
                f.text(&label, Rect::new(text_x, r.y, r.right() - pad - text_x, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
            }
            Transient::Privacy { mic, app } => {
                let (glyph, c, what) = if *mic { (GLYPH_MIC, ORANGE, "microphone") } else { (GLYPH_CAMERA, GREEN, "camera") };
                f.icon(glyph, icon, 15.0, c.with_alpha(a));
                let label = format!("{app} is using your {what}");
                f.text(&label, Rect::new(text_x, r.y, r.right() - pad - text_x, r.h), 12.5, Weight::Semibold, Align::Left, Color::white(0.95 * a));
            }
            Transient::Agent(alert) => {
                let hovered = self.hover;
                draw_sparkle(f, r.x + 34.0, r.cy(), 13.0, CLAUDE.with_alpha(a));
                let tx = r.x + 62.0;
                let tw = r.right() - 44.0 - tx;
                f.text(&alert.title, Rect::new(tx, r.y + 13.0, tw, 22.0), 14.0, Weight::Semibold, Align::Left, Color::white(0.97 * a));
                f.text(&alert.body, Rect::new(tx, r.y + 36.0, tw, 20.0), 12.0, Weight::Regular, Align::Left, Color::white(0.62 * a));
                let go = Rect::new(r.right() - 40.0, r.cy() - 14.0, 28.0, 28.0);
                if hovered {
                    f.fill_circle(go.cx(), go.cy(), 14.0, Color::white(0.12 * a));
                }
                f.icon(GLYPH_FORWARD, go, 12.0, Color::white(0.85 * a));
            }
        }
    }

    fn hud_bar(&self, f: &mut Frame, r: Rect, x: f32, value_w: f32, fill: f32, c: Color, a: f32) {
        let bar = Rect::new(x + 4.0, r.cy() - 3.0, r.right() - 16.0 - value_w - x - 10.0, 6.0);
        f.fill_round(bar, 3.0, Color::white(0.16 * a));
        if fill > 0.0 {
            f.fill_round(Rect::new(bar.x, bar.y, (bar.w * fill.clamp(0.0, 1.0)).max(6.0), bar.h), 3.0, c.with_alpha(a));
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

/// Small battery icon with fill level and a bolt while charging.
fn draw_battery(f: &mut Frame, r: Rect, pct: u32, charging: bool, a: f32) {
    let low = pct <= 20 && !charging;
    let c = if charging { GREEN } else if low { RED } else { Color::white(0.9) };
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
fn draw_sparkle(f: &mut Frame, cx: f32, cy: f32, r: f32, c: Color) {
    for i in 0..4 {
        let ang = i as f32 * std::f32::consts::PI / 4.0;
        let len = if i % 2 == 0 { r } else { r * 0.78 };
        let (dx, dy) = (ang.cos() * len, ang.sin() * len);
        f.line(cx - dx, cy - dy, cx + dx, cy + dy, c, r * 0.28);
    }
    f.fill_circle(cx, cy, r * 0.22, c);
}

const CLIP_TAB_HEIGHT: f32 = 262.0;
const HOTKEY_SNIP: usize = 1;
const HOTKEY_TOGGLE: usize = 2;

/// "#D97757" → Color.
fn parse_hex_color(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    let c = |shift: u32| ((v >> shift) & 0xFF) as f32 / 255.0;
    Some(Color::rgba(c(16), c(8), c(0), 1.0))
}

/// "Alt+Shift+S" → (modifiers, virtual key).
fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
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
const MIN_EXPANDED_W: f32 = 460.0;
/// Height of the quick-launch row under Home.
const LAUNCH_ROW: f32 = 62.0;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Days since 1970-01-01 → (year, month, day).
fn civil(z: i64) -> (i64, u32, u32) {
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
fn local_weekday() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wDayOfWeek as u32 }
}

fn fmt_ago(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

fn fmt_duration(ms: i64) -> String {
    let m = (ms.max(0) / 60_000) as u64;
    if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m}m") }
}

fn fmt_thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Aspect-fit `w × h` into `r`, centered.
fn fit_rect(r: Rect, w: f32, h: f32) -> Rect {
    let s = (r.w / w).min(r.h / h);
    let (fw, fh) = (w * s, h * s);
    Rect::new(r.cx() - fw / 2.0, r.cy() - fh / 2.0, fw, fh)
}

/// "@name", "github.com/name" or "https://github.com/name" → "name".
fn clean_username(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('/');
    let t = t.rsplit('/').next().unwrap_or(t);
    t.trim_start_matches('@').chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(39).collect()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn local_time() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

fn local_date() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, w!("ddd, d MMM"), Some(&mut buf), PCWSTR::null()) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

fn open_settings_file() {
    let path = HSTRING::from(settings::path().as_os_str());
    unsafe {
        let r = ShellExecuteW(None, w!("open"), &path, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if (r.0 as isize) <= 32 {
            ShellExecuteW(None, w!("open"), w!("notepad.exe"), &path, PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

// ---------------------------------------------------------------------------
// Main loop
// ---------------------------------------------------------------------------

pub fn run() -> Result<()> {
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

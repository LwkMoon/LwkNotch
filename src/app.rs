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
use crate::agent::{self, Alert, AlertKind};
use crate::power::Power;
use crate::{audio, autostart, bluetooth, glass, mousehook, osd, power, privacy, shape, tray};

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

#[derive(Debug)]
enum Ev {
    Timer(usize),
    MouseMove(i32, i32),
    MouseLeave,
    Click(i32, i32),
    RightClick,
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
}

thread_local! {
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
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => push(Ev::MouseMove(lo(lp), hi(lp))),
            WM_MOUSELEAVE => push(Ev::MouseLeave),
            WM_LBUTTONUP => push(Ev::Click(lo(lp), hi(lp))),
            WM_RBUTTONUP => push(Ev::RightClick),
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
    Agent(Alert),
}

impl Transient {
    fn size(&self) -> (f32, f32) {
        match self {
            Transient::Agent(_) => (420.0, 74.0),
            _ => (300.0, 44.0),
        }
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
}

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
    last_region: Vec<POINT>,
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
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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
                last_region: Vec::new(),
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
            };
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
        if self.info.has_session { self.s.collapsed_height * 2.4 } else { 0.0 }
    }

    fn collapsed_size(&self) -> (f32, f32) {
        (self.s.collapsed_width + self.media_extra(), self.s.collapsed_height)
    }

    /// Size and place the window at the top-center of the chosen monitor.
    fn layout_window(&mut self) {
        self.mon = pick_monitor(self.s.monitor);
        let sc = self.mon.scale;
        self.win_w = self.s.expanded_width.max(self.s.collapsed_width + self.s.collapsed_height * 2.4).max(420.0) + self.ear() * 2.0 + 8.0;
        self.win_h = self.s.expanded_height.max(self.s.collapsed_height) + 8.0;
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
        self.last_region.clear();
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
        glass::set_blur(self.hwnd, false);
        glass::enable_alpha(self.hwnd);
        self.dirty = true;
    }

    // ----- state machine ----------------------------------------------------

    fn peek_allowed(&self) -> bool {
        self.s.auto_hide && self.covered && (!self.game || self.s.peek_in_games)
    }

    fn should_hide(&self) -> bool {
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
            (self.s.expanded_width, self.s.expanded_height)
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
            Ev::MouseLeave => {
                if matches!(self.transient, Some(Transient::Agent(_))) {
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
            Ev::Timer(T_VIS) | Ev::Timer(T_TICK) => self.dirty = true,
            Ev::Click(x, y) => self.on_click(x, y),
            Ev::RightClick => self.show_menu(),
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
        let over_alert = matches!(self.transient, Some(Transient::Agent(_)));
        if over_alert {
            // Keep the alert while the cursor is on it.
            self.kill_timer(T_TRANSIENT);
        } else if !self.expanded && !self.timer_pending(T_HOVER) {
            self.set_timer(T_HOVER, self.s.hover_expand_delay_ms);
        }
        let (dx, dy) = (x as f32 / self.mon.scale, y as f32 / self.mon.scale);
        let hb = self.buttons.iter().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1);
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
        if !self.expanded {
            self.kill_timer(T_HOVER);
            self.expanded = true;
            self.update_targets();
            return;
        }
        let Some(btn) = self.buttons.iter().find(|(r, _)| r.contains(dx, dy)).map(|b| b.1) else { return };
        self.pressed_btn = Some(btn);
        match btn {
            Btn::PlayPause => {
                // Feel instant: flip locally, the real state follows shortly.
                self.info.playing = !self.info.playing;
                self.media.send(media::Cmd::Toggle);
            }
            Btn::Next => self.media.send(media::Cmd::Next),
            Btn::Prev => self.media.send(media::Cmd::Prev),
            Btn::Settings => self.show_menu(),
            Btn::Agent => self.open_alert(),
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
        let sc = self.mon.scale;
        let cx = self.win_w / 2.0;
        let (w, h, top) = (self.w.pos, self.h.pos, self.top.pos);
        let p = progress(h, self.s.collapsed_height, self.s.expanded_height);
        let radius = lerp(self.s.collapsed_height * 0.5, 24.0, p);
        let outline = shape::outline(cx, top, w, h, radius, self.ear());

        // Window region = notch outline (clickable + blurred area).
        let region: Vec<POINT> = outline.iter().map(|&(x, y)| POINT { x: (x * sc).round() as i32, y: (y * sc).round() as i32 }).collect();
        if region != self.last_region {
            unsafe {
                let rgn = CreatePolygonRgn(&region, WINDING);
                SetWindowRgn(self.hwnd, Some(rgn), true);
            }

            self.last_region = region;
        }

        let mut gfx = self.gfx.take().unwrap();
        gfx.frame(|f| self.draw(f, &outline, cx, top, w, h, p));
        self.gfx = Some(gfx);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, f: &mut Frame, outline: &[(f32, f32)], cx: f32, top: f32, w: f32, h: f32, p: f32) {
        match self.s.style {
            Style::Glass => {
                f.fill_polygon(outline, Color::black(self.s.glass_tint));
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
            let ew = self.s.expanded_width;
            let eh = self.s.expanded_height;
            let r = Rect::new(cx - ew / 2.0, top, ew, eh);
            self.draw_expanded(f, r, expanded_alpha);
        }
        f.pop_clip();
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
        if tw > 30.0 {
            let label = if self.info.artist.is_empty() { self.info.title.clone() } else { format!("{} · {}", self.info.title, self.info.artist) };
            f.text(&label, Rect::new(tx, body.y, tw, ch), 11.5, Weight::Regular, Align::Center, Color::white(0.72 * a));
        }
    }

    fn draw_expanded(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        // Header: date + time on the left, settings on the right.
        let header = Rect::new(r.x + pad, r.y + 8.0, r.w - pad * 2.0, 22.0);
        let gear = Rect::new(r.right() - pad - 24.0, header.y - 1.0, 24.0, 24.0);
        self.button(f, gear, Btn::Settings, GLYPH_SETTINGS, 12.0, a);
        // Battery, left of the gear.
        let mut right = gear.x - 6.0;
        if let (Some(pct), true) = (self.battery, power::has_battery()) {
            let charging = self.on_ac == Some(true);
            let txt = format!("{pct}%");
            let tw = f.measure(&txt, 11.5, Weight::Semibold) + 2.0;
            let icon = Rect::new(right - 24.0, header.cy() - 5.5, 20.0, 11.0);
            draw_battery(f, icon, pct, charging, a);
            f.text(&txt, Rect::new(icon.x - tw - 4.0, header.y, tw, header.h), 11.5, Weight::Semibold, Align::Right, Color::white(0.55 * a));
            right = icon.x - tw - 12.0;
        }
        let left = Rect::new(header.x, header.y, right - header.x, header.h);
        if let Some(alert) = self.pending_alert.clone() {
            // Claude is waiting: the header becomes a button to jump there.
            self.buttons.push((left, Btn::Agent));
            if self.hovered_btn == Some(Btn::Agent) {
                f.fill_round(Rect::new(left.x - 6.0, left.y - 1.0, left.w + 6.0, left.h + 2.0), 8.0, Color::white(0.08 * a));
            }
            draw_sparkle(f, left.x + 7.0, left.cy(), 6.0, CLAUDE.with_alpha(a));
            let tr = Rect::new(left.x + 18.0, left.y, left.w - 18.0, left.h);
            f.text(&alert.title, tr, 12.0, Weight::Semibold, Align::Left, CLAUDE.with_alpha(a));
        } else {
            let clock = format!("{}  ·  {}", local_date(), local_time());
            f.text(&clock, left, 12.0, Weight::Semibold, Align::Left, Color::white(0.55 * a));
        }

        let content_y = r.y + 38.0;
        if !self.info.has_session {
            // Nothing playing: a big clock.
            f.text(&local_time(), Rect::new(r.x, content_y + 4.0, r.w, 56.0), 44.0, Weight::Semibold, Align::Center, Color::white(0.95 * a));
            f.text("Nothing playing", Rect::new(r.x, content_y + 66.0, r.w, 20.0), 12.0, Weight::Regular, Align::Center, Color::white(0.4 * a));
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

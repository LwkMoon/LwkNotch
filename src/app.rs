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
use crate::{autostart, glass, mousehook, shape, tray};

// ---------------------------------------------------------------------------
// Messages, timers, events
// ---------------------------------------------------------------------------

const WM_APP_COVER: u32 = WM_APP + 1;
const WM_APP_EDGE: u32 = WM_APP + 2;
const WM_APP_MEDIA: u32 = WM_APP + 3;
const WM_APP_TRAY: u32 = WM_APP + 4;
const WM_APP_SETTINGS: u32 = WM_APP + 5;

const WM_MOUSELEAVE: u32 = 0x02A3;

const T_COVER: usize = 1; // coalesce window events
const T_DWELL: usize = 2; // cursor resting on the top edge
const T_HIDE: usize = 3; // peeked notch slides away
const T_HOVER: usize = 4; // hover before expanding
const T_COLLAPSE: usize = 5; // leave before collapsing
const T_VIS: usize = 6; // visualizer frames
const T_TICK: usize = 7; // clock / progress bar while expanded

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

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    Prev,
    PlayPause,
    Next,
    Settings,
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
            };
            app.apply_style();
            app.layout_window();
            coverage::install(hwnd, WM_APP_COVER);
            mousehook::start(hwnd, WM_APP_EDGE);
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
        self.win_w = self.s.expanded_width.max(self.s.collapsed_width + self.s.collapsed_height * 2.4) + self.ear() * 2.0 + 8.0;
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
        if self.game && !self.s.peek_in_games {
            return self.covered;
        }
        self.covered && !self.peek
    }

    fn check_cover(&mut self) {
        let was = self.covered;
        self.covered = coverage::is_covered(self.cover_area(), &self.s.ignored_apps);
        self.game = coverage::game_mode();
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
        let (tw, th) = if self.expanded { (self.s.expanded_width, self.s.expanded_height) } else { (cw, ch) };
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
            log!("event {:?} covered={} peek={} expanded={} shown={} game={}", ev, self.covered, self.peek, self.expanded, self.shown, self.game);
        }
        match ev {
            Ev::Cover => {
                if !self.timer_pending(T_COVER) {
                    self.set_timer(T_COVER, 40);
                }
            }
            Ev::Timer(T_COVER) => {
                self.kill_timer(T_COVER);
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
            Ev::Timer(_) => {}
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
            Ev::TaskbarCreated => self.tray.add(),
        }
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
        if !self.expanded && !self.timer_pending(T_HOVER) {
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
        self.layout_window();
        self.check_cover();
        self.update_targets();
    }

    fn show_menu(&mut self) {
        const ID_AUTOHIDE: u32 = 10;
        const ID_GLASS: u32 = 11;
        const ID_STARTUP: u32 = 12;
        const ID_SETTINGS: u32 = 13;
        const ID_QUIT: u32 = 19;
        let autostart_on = autostart::is_enabled();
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
            Some(ID_SETTINGS) => open_settings_file(),
            Some(ID_QUIT) => unsafe {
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

    fn draw_collapsed(&mut self, f: &mut Frame, body: Rect, a: f32) {
        if !self.info.has_session {
            return;
        }
        let ch = self.s.collapsed_height;
        let pad = (ch - 20.0) / 2.0 + 4.0;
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
        let bx = body.right() - pad - total;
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
        let clock = format!("{}  ·  {}", local_date(), local_time());
        f.text(&clock, header, 12.0, Weight::Semibold, Align::Left, Color::white(0.55 * a));
        let gear = Rect::new(r.right() - pad - 24.0, header.y - 1.0, 24.0, 24.0);
        self.button(f, gear, Btn::Settings, GLYPH_SETTINGS, 12.0, a);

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

    fn button(&mut self, f: &mut Frame, r: Rect, btn: Btn, glyph: char, size: f32, a: f32) {
        if self.hovered_btn == Some(btn) {
            f.fill_circle(r.cx(), r.cy(), r.w / 2.0, Color::white(0.12 * a));
        }
        f.icon(glyph, r, size, Color::white(0.92 * a));
        self.buttons.push((r, btn));
    }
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

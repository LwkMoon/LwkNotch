//! Quick Snip overlay: the screen is frozen, dimmed, and you drag a box.
//! The result is copied to the clipboard right away and previewed in the
//! notch, with Save / Copy / Show in folder buttons.
//!
//! The same frozen screen is the colour picker (a magnifier follows the
//! cursor and a click copies the pixel under it) and text from screen (drag
//! over text and it's read with OCR and copied).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::colour::{self, Format};
use crate::gfx::Image;
use crate::snip;

/// What the frozen screen is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum PickMode {
    Snip,
    Colour,
    Text,
}

pub(super) struct SnipSession {
    hwnd: HWND,
    gfx: Gfx,
    shot: Image,
    drag: Option<((i32, i32), (i32, i32))>,
    mouse: (i32, i32),
    mode: PickMode,
    /// Screen position of the overlay's top-left corner.
    origin: (i32, i32),
}

/// Magnifier: this many pixels across, each drawn this big.
const LOUPE_CELLS: i32 = 15;
const LOUPE_CELL: f32 = 9.0;
/// Colours kept in the colour pop-up.
const RECENT_COLOURS: usize = 8;

pub(super) struct Shot {
    pub w: u32,
    pub h: u32,
    pub px: Arc<Vec<u8>>,
    pub thumb: Arc<Image>,
    pub id: u64,
    pub saved: Option<PathBuf>,
    pub copied: bool,
}

static CLASS: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn snip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                push(Ev::SnipDown(lo(lp), hi(lp)));
            }
            WM_MOUSEMOVE => push(Ev::SnipMove(lo(lp), hi(lp))),
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                push(Ev::SnipUp(lo(lp), hi(lp)));
            }
            WM_RBUTTONUP => push(Ev::SnipCancel),
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => push(Ev::SnipCancel),
            WM_KEYDOWN => push(Ev::SnipKey(wp.0 as u16)),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                push(Ev::SnipMove(i32::MIN, i32::MIN));
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn norm(a: (i32, i32), b: (i32, i32)) -> (i32, i32, i32, i32) {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

impl App {
    pub(super) fn start_snip(&mut self) {
        self.start_pick(PickMode::Snip);
    }

    pub(super) fn start_colour_pick(&mut self) {
        self.start_pick(PickMode::Colour);
    }

    pub(super) fn start_text_pick(&mut self) {
        self.start_pick(PickMode::Text);
    }

    fn start_pick(&mut self, mode: PickMode) {
        if self.snip.is_some() {
            return;
        }
        self.end_edit(true);
        self.expanded = false;
        self.transient = None;
        self.kill_timer(T_TRANSIENT);
        // Get the notch off the screen before taking the picture.
        if self.shown {
            self.hide_window();
            unsafe {
                let _ = DwmFlush();
                let _ = DwmFlush();
            }
        }
        let Some(cap) = snip::capture_screen() else {
            self.update_targets();
            return;
        };
        unsafe {
            let Ok(inst) = GetModuleHandleW(None) else { return };
            let class = w!("LwkNotchSnip");
            if !CLASS.swap(true, Ordering::Relaxed) {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(snip_proc),
                    hInstance: inst.into(),
                    lpszClassName: class,
                    hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                    ..Default::default()
                };
                RegisterClassW(&wc);
            }
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class,
                w!("LwkNotch Snip"),
                WS_POPUP,
                cap.x,
                cap.y,
                cap.w as i32,
                cap.h as i32,
                None,
                None,
                Some(inst.into()),
                None,
            ) else {
                return;
            };
            let Ok(mut gfx) = Gfx::new(hwnd) else {
                let _ = DestroyWindow(hwnd);
                return;
            };
            gfx.set_dpi(96.0);
            gfx.resize(cap.w, cap.h);
            let shot = Image { width: cap.w, height: cap.h, pixels: cap.px };
            // Start the magnifier where the cursor already is.
            let mut cur = POINT::default();
            let mouse = if mode == PickMode::Colour && GetCursorPos(&mut cur).is_ok() {
                (cur.x - cap.x, cur.y - cap.y)
            } else {
                (i32::MIN, i32::MIN)
            };
            self.snip = Some(Box::new(SnipSession { hwnd, gfx, shot, drag: None, mouse, mode, origin: (cap.x, cap.y) }));
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        self.render_snip();
    }

    fn render_snip(&mut self) {
        let Some(s) = self.snip.as_mut() else { return };
        let (w, h) = (s.shot.width as f32, s.shot.height as f32);
        let drag = s.drag;
        let mouse = s.mouse;
        let shot = &s.shot;
        let hint =
            if s.mode == PickMode::Text { "Drag over text to copy it  ·  Esc to cancel" } else { "Drag to snip  ·  Esc to cancel" };
        if s.mode == PickMode::Colour {
            let format = Format::from_id(&self.s.colour_format);
            s.gfx.frame(|f| {
                let full = Rect::new(0.0, 0.0, w, h);
                f.image(0x5A1F, shot, full, 0.0, 1.0);
                if mouse.0 != i32::MIN {
                    draw_loupe(f, shot, mouse, format);
                }
                hint_pill(f, w, "Click to pick a colour  ·  Arrows move 1 px  ·  Esc to cancel");
            });
            return;
        }
        s.gfx.frame(|f| {
            let full = Rect::new(0.0, 0.0, w, h);
            f.image(0x5A1F, shot, full, 0.0, 1.0);
            f.fill_rect(full, Color::black(0.55));
            match drag {
                Some((a, b)) => {
                    let (x, y, sw, sh) = norm(a, b);
                    let sel = Rect::new(x as f32, y as f32, sw as f32, sh as f32);
                    f.push_clip(sel);
                    f.image(0x5A1F, shot, full, 0.0, 1.0);
                    f.pop_clip();
                    f.stroke_round(sel, 0.0, Color::white(0.95), 1.5);
                    let label = format!("{sw} × {sh}");
                    let lw = f.measure(&label, 12.0, Weight::Semibold) + 18.0;
                    let ly = if sel.bottom() + 30.0 < h { sel.bottom() + 6.0 } else { (sel.y - 30.0).max(4.0) };
                    let pill = Rect::new(sel.x, ly, lw, 24.0);
                    f.fill_round(pill, 12.0, Color::black(0.75));
                    f.text(&label, pill, 12.0, Weight::Semibold, Align::Center, Color::white(0.95));
                }
                None => {
                    // Crosshair guides through the cursor.
                    if mouse.0 != i32::MIN {
                        f.fill_rect(Rect::new(mouse.0 as f32, 0.0, 1.0, h), Color::white(0.25));
                        f.fill_rect(Rect::new(0.0, mouse.1 as f32, w, 1.0), Color::white(0.25));
                    }
                }
            }
            hint_pill(f, w, hint);
        });
    }

    pub(super) fn on_snip_event(&mut self, ev: Ev) {
        let Some(s) = self.snip.as_mut() else { return };
        if s.mode == PickMode::Colour {
            match ev {
                Ev::SnipMove(x, y) if x != i32::MIN => s.mouse = (x, y),
                Ev::SnipUp(x, y) => return self.finish_colour(x, y),
                Ev::SnipKey(vk) if vk == VK_RETURN.0 || vk == VK_SPACE.0 => {
                    let (x, y) = s.mouse;
                    return self.finish_colour(x, y);
                }
                Ev::SnipKey(vk) => {
                    // Arrows nudge one pixel (ten with Shift), and the cursor follows.
                    let step = if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { 10 } else { 1 };
                    let (dx, dy) = match VIRTUAL_KEY(vk) {
                        VK_LEFT => (-step, 0),
                        VK_RIGHT => (step, 0),
                        VK_UP => (0, -step),
                        VK_DOWN => (0, step),
                        _ => return,
                    };
                    if s.mouse.0 == i32::MIN {
                        s.mouse = (s.shot.width as i32 / 2, s.shot.height as i32 / 2);
                    }
                    let x = (s.mouse.0 + dx).clamp(0, s.shot.width as i32 - 1);
                    let y = (s.mouse.1 + dy).clamp(0, s.shot.height as i32 - 1);
                    s.mouse = (x, y);
                    unsafe {
                        let _ = SetCursorPos(s.origin.0 + x, s.origin.1 + y);
                    }
                }
                Ev::SnipCancel => return self.close_snip(),
                _ => {}
            }
            return self.render_snip();
        }
        match ev {
            Ev::SnipDown(x, y) => s.drag = Some(((x, y), (x, y))),
            Ev::SnipMove(x, y) => {
                if x != i32::MIN {
                    s.mouse = (x, y);
                    if let Some((a, _)) = s.drag {
                        s.drag = Some((a, (x, y)));
                    }
                }
            }
            Ev::SnipUp(x, y) => {
                if let Some((a, _)) = s.drag {
                    let (rx, ry, rw, rh) = norm(a, (x, y));
                    return self.finish_drag(rx, ry, rw, rh);
                }
            }
            Ev::SnipCancel => return self.close_snip(),
            _ => {}
        }
        self.render_snip();
    }

    fn close_snip(&mut self) {
        if let Some(s) = self.snip.take() {
            unsafe {
                let _ = DestroyWindow(s.hwnd);
            }
        }
        self.check_cover();
        self.update_targets();
    }

    /// The drag ended: snip the box, or read the text in it.
    fn finish_drag(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some(s) = self.snip.as_ref() else { return };
        let mode = s.mode;
        let (iw, ih) = (s.shot.width as i32, s.shot.height as i32);
        let x = x.clamp(0, iw - 1);
        let y = y.clamp(0, ih - 1);
        let w = w.min(iw - x);
        let h = h.min(ih - y);
        if w < 4 || h < 4 {
            // A click without a drag: keep the overlay up.
            if let Some(s) = self.snip.as_mut() {
                s.drag = None;
            }
            return self.render_snip();
        }
        let (w, h) = (w as u32, h as u32);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for row in y as u32..y as u32 + h {
            let start = ((row * s.shot.width + x as u32) * 4) as usize;
            px.extend_from_slice(&s.shot.pixels[start..start + (w * 4) as usize]);
        }
        self.close_snip();
        if mode == PickMode::Text {
            crate::ocr::read(w, h, px, self.hwnd, WM_APP_OCR);
            return;
        }
        let copied = crate::clipboard::set_image(self.owner, w, h, &px);
        let thumb = Arc::new(crate::clipboard::thumbnail_fit(w, h, &px, 300, 168));
        let id = usage::now_ms() as u64;
        let auto_save = self.s.snip_auto_save;
        self.shot = Some(Shot { w, h, px: Arc::new(px), thumb, id, saved: None, copied });
        if auto_save {
            self.save_shot();
        }
        self.show_transient(Transient::Snip);
    }

    /// A pixel was picked: copy it in the chosen format and show the pop-up.
    fn finish_colour(&mut self, x: i32, y: i32) {
        let Some(s) = self.snip.as_ref() else { return };
        let (w, h) = (s.shot.width as i32, s.shot.height as i32);
        let rgb = (x >= 0 && y >= 0 && x < w && y < h).then(|| colour::pixel(&s.shot.pixels, s.shot.width, x as u32, y as u32)).flatten();
        self.close_snip();
        let Some(rgb) = rgb else { return };
        self.colours.retain(|c| *c != rgb);
        self.colours.insert(0, rgb);
        self.colours.truncate(RECENT_COLOURS);
        let format = Format::from_id(&self.s.colour_format);
        self.copy_colour(rgb, format);
    }

    /// Copy `rgb` as `format` and show (or update) the colour pop-up.
    pub(super) fn copy_colour(&mut self, rgb: [u8; 3], format: Format) {
        let copied = crate::clipboard::set_text(self.owner, &colour::format(rgb, format));
        let t = Transient::Colour { rgb, format: copied.then_some(format) };
        if matches!(self.transient, Some(Transient::Colour { .. })) {
            // Clicked inside the pop-up: keep it open a little longer.
            self.transient = Some(t);
            self.set_timer(T_TRANSIENT, 8_000);
            self.dirty = true;
        } else {
            self.show_transient(t);
        }
    }

    pub(super) fn draw_colour_popup(&mut self, f: &mut Frame, r: Rect, rgb: [u8; 3], copied: Option<Format>, a: f32) {
        let c = colour_of(rgb);
        let sw = Rect::new(r.x + 16.0, r.y + 16.0, 52.0, r.h - 32.0);
        f.exact(true);
        f.fill_round(sw, 12.0, c.with_alpha(a));
        f.exact(false);
        f.stroke_round(sw, 12.0, Color::white(0.2 * a), 1.0);
        let tx = sw.right() + 14.0;
        let title = if copied.is_some() { "Colour copied" } else { "Couldn't copy the colour" };
        f.text(title, Rect::new(tx, r.y + 12.0, 180.0, 22.0), 13.5, Weight::Semibold, Align::Left, Color::white(0.96 * a));

        // Recent colours, newest on the right: click one to copy it again.
        let colours = self.colours.clone();
        for (i, &rc) in colours.iter().enumerate() {
            let cx = r.right() - 22.0 - i as f32 * 17.0;
            let cy = r.y + 23.0;
            let btn = Btn::ColourRecent(i);
            if rc == rgb {
                f.stroke_round(Rect::new(cx - 8.5, cy - 8.5, 17.0, 17.0), 8.5, Color::white(0.85 * a), 1.2);
            } else if self.hovered_btn == Some(btn) {
                f.fill_circle(cx, cy, 8.5, Color::white(0.16 * a));
            }
            f.exact(true);
            f.fill_circle(cx, cy, 6.0, colour_of(rc).with_alpha(a));
            f.exact(false);
            self.buttons.push((Rect::new(cx - 8.5, cy - 8.5, 17.0, 17.0), btn));
        }

        // HEX / RGB / HSL: the copied one is highlighted, click another to copy it.
        let mut x = tx;
        let y = r.bottom() - 16.0 - 26.0;
        for (i, fmt) in colour::FORMATS.into_iter().enumerate() {
            let text = colour::format(rgb, fmt);
            let bw = f.measure(&text, 11.5, Weight::Semibold) + 20.0;
            let b = Rect::new(x, y, bw, 26.0);
            let btn = Btn::ColourFormat(i);
            let fill = if copied == Some(fmt) {
                self.accent().with_alpha(0.85)
            } else {
                Color::white(if self.hovered_btn == Some(btn) { 0.2 } else { 0.1 })
            };
            f.fill_round(b, 13.0, fill.with_alpha(a));
            f.text(&text, b, 11.5, Weight::Semibold, Align::Center, Color::white(0.96 * a));
            self.buttons.push((b, btn));
            x += bw + 6.0;
        }
    }

    /// OCR finished: copy what it read and say so.
    pub(super) fn on_ocr(&mut self) {
        let Some(outcome) = crate::ocr::take() else { return };
        let t = match outcome {
            Ok(text) if text.is_empty() => TextRead::Empty,
            Ok(text) => {
                if crate::clipboard::set_text(self.owner, &text) {
                    let lines = text.lines().count();
                    let first = text.lines().next().unwrap_or_default();
                    TextRead::Copied { lines, first: ellipsize(first, 60) }
                } else {
                    TextRead::Failed("Couldn't copy the text".into())
                }
            }
            Err(e) => TextRead::Failed(e),
        };
        // Read from a clipboard image: say so on its row while the notch is open.
        if let Some(id) = self.ocr_clip.take()
            && self.expanded
        {
            let note = match &t {
                TextRead::Copied { lines: 1, .. } => "Copied 1 line of text".to_string(),
                TextRead::Copied { lines, .. } => format!("Copied {lines} lines of text"),
                TextRead::Empty => "No text found in this image".to_string(),
                TextRead::Failed(e) => e.clone(),
            };
            self.clip_note = Some((id, note));
            self.set_timer(T_FLASH, 2500);
            self.dirty = true;
            return;
        }
        self.show_transient(Transient::Text(t));
    }

    pub(super) fn draw_text_popup(&mut self, f: &mut Frame, r: Rect, t: &TextRead, a: f32) {
        let pad = 16.0;
        let icon = Rect::new(r.x + pad - 2.0, r.y, 24.0, r.h);
        let text_x = icon.right() + 8.0;
        f.icon('\u{E8C8}', icon, 14.0, Color::white(0.95 * a));
        let (title, detail) = match t {
            TextRead::Copied { lines, first } => {
                let title = if *lines == 1 { "Copied 1 line".to_string() } else { format!("Copied {lines} lines") };
                (title, first.clone())
            }
            TextRead::Empty => ("No text found".to_string(), "Try a bigger box around the text".to_string()),
            TextRead::Failed(e) => ("Couldn't read the text".to_string(), e.clone()),
        };
        let tw = f.measure(&title, 13.0, Weight::Semibold) + 12.0;
        f.text(&title, Rect::new(text_x, r.y, tw, r.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.95 * a));
        f.text(
            &detail,
            Rect::new(text_x + tw, r.y, r.right() - pad - text_x - tw, r.h),
            12.0,
            Weight::Regular,
            Align::Left,
            Color::white(0.55 * a),
        );
    }

    pub(super) fn save_shot(&mut self) {
        let Some(shot) = self.shot.as_mut() else { return };
        if shot.saved.is_none() {
            shot.saved = snip::save_png(shot.w, shot.h, &shot.px);
        }
        self.dirty = true;
    }

    pub(super) fn copy_shot(&mut self) {
        let Some(shot) = self.shot.as_mut() else { return };
        shot.copied = crate::clipboard::set_image(self.owner, shot.w, shot.h, &shot.px);
        self.dirty = true;
    }

    pub(super) fn draw_snip_preview(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let Some(shot) = self.shot.as_ref() else { return };
        let (thumb, id, w, h, saved, copied) = (shot.thumb.clone(), shot.id, shot.w, shot.h, shot.saved.clone(), shot.copied);
        let tr = Rect::new(r.x + 16.0, r.y + 12.0, 150.0, r.h - 24.0);
        let fit = fit_rect(tr, thumb.width as f32, thumb.height as f32);
        f.image(id, &thumb, fit, 8.0, a);
        f.stroke_round(fit, 8.0, Color::white(0.18 * a), 1.0);

        let tx = tr.right() + 16.0;
        let tw = r.right() - 16.0 - tx;
        let title = if saved.is_some() {
            "Saved to Screenshots"
        } else if copied {
            "Screenshot copied"
        } else {
            "Screenshot taken"
        };
        f.text(title, Rect::new(tx, r.y + 14.0, tw, 20.0), 14.0, Weight::Semibold, Align::Left, Color::white(0.96 * a));
        f.text(&format!("{w} × {h}"), Rect::new(tx, r.y + 34.0, tw, 16.0), 11.5, Weight::Regular, Align::Left, Color::white(0.5 * a));

        let mut bx = tx;
        let by = r.bottom() - 40.0;
        let buttons: [(&str, Btn); 2] = if saved.is_some() {
            [("Show in folder", Btn::SnipShow), ("Copy", Btn::SnipCopy)]
        } else {
            [("Save", Btn::SnipSave), ("Copy", Btn::SnipCopy)]
        };
        for (label, btn) in buttons {
            let bw = f.measure(label, 12.0, Weight::Semibold) + 26.0;
            let b = Rect::new(bx, by, bw, 26.0);
            let primary = matches!(btn, Btn::SnipSave | Btn::SnipShow);
            let hovered = self.hovered_btn == Some(btn);
            let fill = if primary {
                self.accent().with_alpha(if hovered { 1.0 } else { 0.85 })
            } else {
                Color::white(if hovered { 0.2 } else { 0.12 })
            };
            f.fill_round(b, 13.0, fill.with_alpha(a));
            f.text(label, b, 12.0, Weight::Semibold, Align::Center, Color::white(0.97 * a));
            self.buttons.push((b, btn));
            bx += bw + 8.0;
        }
    }
}

/// The instructions at the top of the frozen screen.
fn hint_pill(f: &mut Frame, w: f32, hint: &str) {
    let hw = f.measure(hint, 13.0, Weight::Semibold) + 32.0;
    let pill = Rect::new(w / 2.0 - hw / 2.0, 18.0, hw, 34.0);
    f.fill_round(pill, 17.0, Color::black(0.78));
    f.text(hint, pill, 13.0, Weight::Semibold, Align::Center, Color::white(0.92));
}

pub(super) fn colour_of([r, g, b]: [u8; 3]) -> Color {
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// A zoomed grid of the pixels around the cursor, the one under it outlined,
/// and its value underneath. Flips to the other side near the screen edges.
fn draw_loupe(f: &mut Frame, shot: &Image, (mx, my): (i32, i32), format: Format) {
    let size = LOUPE_CELLS as f32 * LOUPE_CELL;
    let (w, h) = (shot.width as f32, shot.height as f32);
    let label_h = 30.0;
    let mut lx = mx as f32 + 24.0;
    let mut ly = my as f32 + 24.0;
    if lx + size + 4.0 > w {
        lx = mx as f32 - 24.0 - size;
    }
    if ly + size + label_h + 4.0 > h {
        ly = my as f32 - 24.0 - size - label_h;
    }
    let lr = Rect::new(lx, ly, size, size);
    f.fill_round(Rect::new(lx - 4.0, ly - 4.0, size + 8.0, size + label_h + 8.0), 10.0, Color::black(0.85));
    let half = LOUPE_CELLS / 2;
    f.push_clip(lr);
    for j in 0..LOUPE_CELLS {
        for i in 0..LOUPE_CELLS {
            let (px, py) = (mx + i - half, my + j - half);
            let c = if px >= 0 && py >= 0 {
                colour::pixel(&shot.pixels, shot.width, px as u32, py as u32).filter(|_| (px as u32) < shot.width)
            } else {
                None
            };
            let cell = Rect::new(lx + i as f32 * LOUPE_CELL, ly + j as f32 * LOUPE_CELL, LOUPE_CELL, LOUPE_CELL);
            f.fill_rect(cell, c.map(colour_of).unwrap_or(Color::black(1.0)));
        }
    }
    f.pop_clip();
    // The picked pixel: dark and light outlines so it shows on any colour.
    let center = Rect::new(lx + half as f32 * LOUPE_CELL, ly + half as f32 * LOUPE_CELL, LOUPE_CELL, LOUPE_CELL);
    f.stroke_round(Rect::new(center.x - 1.0, center.y - 1.0, center.w + 2.0, center.h + 2.0), 0.0, Color::black(0.9), 1.0);
    f.stroke_round(center, 0.0, Color::white(0.95), 1.0);
    f.stroke_round(lr, 2.0, Color::white(0.35), 1.0);

    let rgb =
        if mx >= 0 && my >= 0 && (mx as u32) < shot.width { colour::pixel(&shot.pixels, shot.width, mx as u32, my as u32) } else { None };
    if let Some(rgb) = rgb {
        let row = Rect::new(lx, lr.bottom() + 4.0, size, label_h - 4.0);
        f.fill_round(Rect::new(row.x + 4.0, row.cy() - 7.0, 14.0, 14.0), 4.0, colour_of(rgb));
        f.stroke_round(Rect::new(row.x + 4.0, row.cy() - 7.0, 14.0, 14.0), 4.0, Color::white(0.4), 1.0);
        let text = colour::format(rgb, format);
        f.text(&text, Rect::new(row.x + 24.0, row.y, row.w - 26.0, row.h), 12.0, Weight::Semibold, Align::Left, Color::white(0.95));
    }
}

/// What text from screen found.
#[derive(Clone, Debug)]
pub(super) enum TextRead {
    Copied { lines: usize, first: String },
    Empty,
    Failed(String),
}

/// At most `max` characters, with "…" when cut.
fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

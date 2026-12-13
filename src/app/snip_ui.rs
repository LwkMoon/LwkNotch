//! Quick Snip overlay: the screen is frozen, dimmed, and you drag a box.
//! The result is copied to the clipboard right away and previewed in the
//! notch, with Save / Copy / Show in folder buttons.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::gfx::Image;
use crate::snip;

pub(super) struct SnipSession {
    hwnd: HWND,
    gfx: Gfx,
    shot: Image,
    drag: Option<((i32, i32), (i32, i32))>,
    mouse: (i32, i32),
}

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
                w!("LWK Notch Snip"),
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
            self.snip = Some(Box::new(SnipSession { hwnd, gfx, shot, drag: None, mouse: (i32::MIN, i32::MIN) }));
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
            let hint = "Drag to snip  ·  Esc to cancel";
            let hw = f.measure(hint, 13.0, Weight::Semibold) + 32.0;
            let pill = Rect::new(w / 2.0 - hw / 2.0, 18.0, hw, 34.0);
            f.fill_round(pill, 17.0, Color::black(0.78));
            f.text(hint, pill, 13.0, Weight::Semibold, Align::Center, Color::white(0.92));
        });
    }

    pub(super) fn on_snip_event(&mut self, ev: Ev) {
        let Some(s) = self.snip.as_mut() else { return };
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
                    return self.finish_snip(rx, ry, rw, rh);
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

    fn finish_snip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some(s) = self.snip.as_ref() else { return };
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

//! File shelf: drop files on the notch to park them, drag them out later
//! (into a chat, an email, another folder…). Items are references to the
//! files, never copies, and the list survives restarts.

use super::*;
use crate::{dragdrop, shell};

const ROW: f32 = 34.0;
const GLYPH_FOLDER_OPEN: char = '\u{E838}';
const GLYPH_DROP: char = '\u{E896}';

fn shelf_path() -> std::path::PathBuf {
    crate::settings::dir().join("shelf.json")
}

pub(super) fn load_shelf() -> Vec<String> {
    let list: Vec<String> = std::fs::read_to_string(shelf_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    list.into_iter().filter(|p| std::path::Path::new(p).exists()).collect()
}

fn size_label(path: &str) -> String {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => "Folder".into(),
        Ok(m) => crate::downloads::fmt_bytes(m.len() as f64),
        Err(_) => "Missing".into(),
    }
}

impl App {
    fn save_shelf(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.shelf) {
            let _ = std::fs::write(shelf_path(), json);
        }
    }

    pub(super) fn shelf_add(&mut self, paths: Vec<String>) {
        for p in paths {
            if !self.shelf.iter().any(|s| s.eq_ignore_ascii_case(&p)) {
                self.shelf.insert(0, p);
            }
        }
        self.shelf.truncate(50);
        self.save_shelf();
        self.dirty = true;
    }

    pub(super) fn shelf_remove(&mut self, i: usize) {
        if i < self.shelf.len() {
            self.shelf.remove(i);
            self.save_shelf();
            self.hovered_btn = None;
            self.dirty = true;
        }
    }

    pub(super) fn shelf_clear(&mut self) {
        self.shelf.clear();
        self.save_shelf();
        self.dirty = true;
    }

    /// Start dragging a shelf item out (modal until dropped).
    pub(super) fn shelf_drag_out(&mut self, i: usize) {
        let Some(path) = self.shelf.get(i).cloned() else { return };
        self.shelf_press = None;
        if dragdrop::drag_out(&[path]) {
            // Moved somewhere else: it's no longer where the shelf points.
            self.shelf_remove(i);
        }
    }

    /// Drag-and-drop notifications from the drop target.
    pub(super) fn on_drag(&mut self, kind: usize) {
        match kind {
            dragdrop::DRAG_ENTER => {
                self.drop_hover = true;
                self.kill_timer(T_COLLAPSE);
                self.kill_timer(T_HIDE);
                self.kill_timer(T_HOVER);
                self.transient = None;
                self.tab = Tab::Shelf;
                self.expanded = true;
                self.update_targets();
            }
            dragdrop::DRAG_LEAVE => {
                self.drop_hover = false;
                if self.peek {
                    self.set_timer(T_HIDE, self.s.hide_delay_ms + 400);
                } else {
                    self.set_timer(T_COLLAPSE, self.s.collapse_delay_ms + 400);
                }
                self.dirty = true;
            }
            dragdrop::DROPPED_FILES => {
                self.drop_hover = false;
                let files = dragdrop::take_dropped();
                self.shelf_add(files);
                // Let the user see it landed, then tidy up.
                if self.peek {
                    self.set_timer(T_HIDE, 1600);
                } else {
                    self.set_timer(T_COLLAPSE, 1600);
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_shelf(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 14.0;
        let list = Rect::new(r.x + pad, r.y + 38.0, r.w - pad * 2.0, r.h - 38.0 - 34.0);
        let n = self.shelf.len();
        if n == 0 || self.drop_hover {
            // Drop zone.
            let zone = Rect::new(list.x + 4.0, list.y + 4.0, list.w - 8.0, list.h - 8.0);
            let c = if self.drop_hover { self.accent() } else { Color::white(0.25) };
            f.fill_round(zone, 14.0, c.with_alpha(if self.drop_hover { 0.12 } else { 0.04 } * a));
            f.stroke_round(zone, 14.0, c.with_alpha(0.8 * a), 1.2);
            f.icon(GLYPH_DROP, Rect::new(zone.x, zone.cy() - 30.0, zone.w, 30.0), 20.0, c.with_alpha(a));
            let title = if self.drop_hover { "Drop to add to the shelf" } else { "Drop files here" };
            f.text(title, Rect::new(zone.x, zone.cy() + 2.0, zone.w, 20.0), 13.0, Weight::Semibold, Align::Center, Color::white(0.9 * a));
            f.text(
                "Park files here, then drag them out anywhere",
                Rect::new(zone.x, zone.cy() + 22.0, zone.w, 18.0),
                11.0,
                Weight::Regular,
                Align::Center,
                Color::white(0.42 * a),
            );
            return;
        }
        let max_scroll = (n as f32 * ROW - list.h).max(0.0);
        self.shelf_scroll = self.shelf_scroll.clamp(0.0, max_scroll);
        f.push_clip(list);
        for i in 0..n {
            let y = list.y + i as f32 * ROW - self.shelf_scroll;
            if y + ROW < list.y || y > list.bottom() {
                continue;
            }
            let path = self.shelf[i].clone();
            let row = Rect::new(list.x, y + 1.0, list.w, ROW - 2.0);
            let hovered = matches!(self.hovered_btn, Some(Btn::ShelfItem(j) | Btn::ShelfReveal(j) | Btn::ShelfRemove(j)) if j == i);
            if hovered {
                f.fill_round(row, 9.0, Color::white(0.08 * a));
            }
            let ir = Rect::new(row.x + 8.0, row.cy() - 11.0, 22.0, 22.0);
            match self.file_icon(&path) {
                Some(img) => f.image(file_icon_id(&path), &img, ir, 4.0, a),
                None => f.icon('\u{E7C3}', ir, 14.0, Color::white(0.6 * a)),
            }
            let tx = ir.right() + 10.0;
            let right_w = if hovered { 64.0 } else { 70.0 };
            f.text(
                &shell::display_name(&path),
                Rect::new(tx, row.y, row.right() - right_w - tx, row.h),
                12.0,
                Weight::Regular,
                Align::Left,
                Color::white(0.9 * a),
            );
            self.buttons.push((row, Btn::ShelfItem(i)));
            if hovered {
                let reveal = Rect::new(row.right() - 56.0, row.cy() - 12.0, 24.0, 24.0);
                let del = Rect::new(row.right() - 30.0, row.cy() - 12.0, 24.0, 24.0);
                for (b, g, btn) in [(reveal, GLYPH_FOLDER_OPEN, Btn::ShelfReveal(i)), (del, GLYPH_DELETE, Btn::ShelfRemove(i))] {
                    if self.hovered_btn == Some(btn) {
                        f.fill_circle(b.cx(), b.cy(), 11.0, Color::white(0.12 * a));
                    }
                    f.icon(g, b, 11.0, Color::white(0.8 * a));
                    self.buttons.push((b, btn));
                }
            } else {
                f.text(
                    &size_label(&path),
                    Rect::new(row.right() - 76.0, row.y, 68.0, row.h),
                    10.5,
                    Weight::Regular,
                    Align::Right,
                    Color::white(0.42 * a),
                );
            }
        }
        f.pop_clip();
        let foot = Rect::new(r.x + pad + 6.0, r.bottom() - 30.0, r.w - pad * 2.0 - 12.0, 20.0);
        f.text("Drag out to use  ·  click to open", foot, 10.5, Weight::Regular, Align::Left, Color::white(0.32 * a));
        let clear = Rect::new(foot.right() - 52.0, foot.y - 2.0, 52.0, 24.0);
        if self.hovered_btn == Some(Btn::ShelfClear) {
            f.fill_round(clear, 12.0, Color::white(0.1 * a));
        }
        f.text("Clear", clear, 11.0, Weight::Semibold, Align::Center, Color::white(0.6 * a));
        self.buttons.push((clear, Btn::ShelfClear));
    }
}

fn file_icon_id(path: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("shelf", path).hash(&mut h);
    h.finish()
}

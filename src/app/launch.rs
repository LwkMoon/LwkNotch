//! Quick launch: a row of app shortcuts under the Home tab.
//! Click to open, "+" to add (apps, files or folders), right-click to remove.

use std::sync::Arc;

use super::*;
use crate::gfx::Image;
use crate::shell;

const ICON: f32 = 30.0;
const PITCH: f32 = 44.0;
const GLYPH_ADD: char = '\u{E710}';

fn icon_id(path: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("launch", path).hash(&mut h);
    h.finish()
}

impl App {
    /// Shell icon for any file, cached.
    pub(super) fn file_icon(&mut self, path: &str) -> Option<Arc<Image>> {
        self.launcher_icon(path)
    }

    fn launcher_icon(&mut self, path: &str) -> Option<Arc<Image>> {
        if !self.launch_icons.contains_key(path) {
            let img = shell::icon(path, 48).map(Arc::new);
            self.launch_icons.insert(path.to_string(), img);
        }
        self.launch_icons.get(path).cloned().flatten()
    }

    pub(super) fn draw_launch_row(&mut self, f: &mut Frame, row: Rect, a: f32) {
        f.fill_rect(Rect::new(row.x + 18.0, row.y, row.w - 36.0, 1.0), Color::white(0.07 * a));
        let max = ((row.w - 36.0) / PITCH).floor() as usize - 1;
        let paths: Vec<String> = self.s.launchers.iter().take(max).cloned().collect();
        let n = paths.len() + 1; // + the add button
        let total = n as f32 * PITCH;
        let mut x = row.cx() - total / 2.0;
        let iy = row.y + 8.0;
        for (i, path) in paths.iter().enumerate() {
            let cell = Rect::new(x, iy - 4.0, PITCH, ICON + 8.0);
            let hovered = self.hovered_btn == Some(Btn::Launch(i));
            if hovered {
                f.fill_round(cell, 10.0, Color::white(0.1 * a));
            }
            let ir = Rect::new(cell.cx() - ICON / 2.0, iy, ICON, ICON);
            match self.launcher_icon(path) {
                Some(img) => f.image(icon_id(path), &img, ir, 6.0, a),
                None => f.icon('\u{E7AC}', ir, 18.0, Color::white(0.6 * a)),
            }
            if hovered {
                let name = shell::display_name(path);
                let nw = f.measure(&name, 10.5, Weight::Semibold) + 14.0;
                let pill = Rect::new(cell.cx() - nw / 2.0, cell.bottom() + 1.0, nw, 15.0);
                f.text(&name, pill, 10.5, Weight::Semibold, Align::Center, Color::white(0.75 * a));
            }
            self.buttons.push((cell, Btn::Launch(i)));
            x += PITCH;
        }
        let cell = Rect::new(x, iy - 4.0, PITCH, ICON + 8.0);
        if self.hovered_btn == Some(Btn::LaunchAdd) {
            f.fill_round(cell, 10.0, Color::white(0.1 * a));
            let label = if paths.is_empty() { "Add your favourite apps" } else { "Add an app" };
            let nw = f.measure(label, 10.5, Weight::Semibold) + 14.0;
            f.text(
                label,
                Rect::new(cell.cx() - nw / 2.0, cell.bottom() + 1.0, nw, 15.0),
                10.5,
                Weight::Semibold,
                Align::Center,
                Color::white(0.75 * a),
            );
        }
        let plus = Rect::new(cell.cx() - ICON / 2.0, iy, ICON, ICON);
        f.stroke_round(Rect::new(plus.x + 2.0, plus.y + 2.0, plus.w - 4.0, plus.h - 4.0), 7.0, Color::white(0.25 * a), 1.0);
        f.icon(GLYPH_ADD, plus, 12.0, Color::white(0.7 * a));
        self.buttons.push((cell, Btn::LaunchAdd));
    }

    pub(super) fn add_launchers(&mut self) {
        let start = shell::start_menu_programs();
        let picked = shell::pick_files(
            self.owner,
            "Add to LWK Notch",
            &[("Apps and shortcuts", "*.exe;*.lnk;*.url;*.appref-ms"), ("All files", "*.*")],
            start.as_deref(),
            true,
        );
        self.add_launcher_paths(picked);
    }

    pub(super) fn add_launcher_paths(&mut self, paths: Vec<String>) {
        let mut changed = false;
        for p in paths {
            if !self.s.launchers.iter().any(|l| l.eq_ignore_ascii_case(&p)) {
                self.s.launchers.push(p);
                changed = true;
            }
        }
        if changed {
            settings::save(&self.s);
            self.dirty = true;
        }
    }

    pub(super) fn remove_launcher(&mut self, i: usize) {
        if i < self.s.launchers.len() {
            let p = self.s.launchers.remove(i);
            self.launch_icons.remove(&p);
            settings::save(&self.s);
            self.hovered_btn = None;
            self.dirty = true;
        }
    }
}

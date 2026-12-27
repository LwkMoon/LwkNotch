//! The expanded notch's main tabs: Home, Claude usage, Clipboard, GitHub.

use super::*;
use crate::clipboard::ClipData;
use crate::usage;

impl App {
    pub(super) fn draw_home(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let content_y = r.y + 38.0;
        if !self.info.has_session {
            // Nothing playing: a big clock.
            f.text(
                &local_time(),
                Rect::new(r.x, content_y + 2.0, r.w, 56.0),
                44.0,
                Weight::Semibold,
                Align::Center,
                Color::white(0.95 * a),
            );
            let date = local_date();
            let line = Rect::new(r.x, content_y + 60.0, r.w, 20.0);
            match self
                .weather
                .clone()
                .filter(|w| !self.s.weather_city.trim().is_empty() && w.city.eq_ignore_ascii_case(self.s.weather_city.trim()))
            {
                Some(w) => {
                    // "Mon, 14 Dec   ☀ 18° Clear", centered as one line.
                    let wx = format!("{}  {}", w.temp_label(), w.description());
                    let dw = f.measure(&date, 13.0, Weight::Semibold);
                    let ww = f.measure(&wx, 13.0, Weight::Semibold);
                    let total = dw + 18.0 + 18.0 + ww;
                    let x = line.cx() - total / 2.0;
                    f.text(&date, Rect::new(x, line.y, dw + 2.0, line.h), 13.0, Weight::Semibold, Align::Left, Color::white(0.55 * a));
                    f.icon(w.glyph(), Rect::new(x + dw + 14.0, line.y, 18.0, line.h), 12.0, Color::white(0.75 * a));
                    f.text(
                        &wx,
                        Rect::new(x + dw + 36.0, line.y, ww + 2.0, line.h),
                        13.0,
                        Weight::Semibold,
                        Align::Left,
                        Color::white(0.75 * a),
                    );
                }
                None => f.text(&date, line, 13.0, Weight::Semibold, Align::Center, Color::white(0.55 * a)),
            }
            if let (None, Some(ev)) = (&self.pending_alert, self.next_event()) {
                let now = usage::now_ms();
                let when = if ev.start <= now { "Now".to_string() } else { calendar_view::fmt_clock(ev.start) };
                let label = format!("{when}  ·  {}", ev.title);
                f.text(
                    &label,
                    Rect::new(r.x + 40.0, content_y + 92.0, r.w - 80.0, 20.0),
                    12.0,
                    Weight::Semibold,
                    Align::Center,
                    CLAUDE.with_alpha(0.9 * a),
                );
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
        // The app that's playing, as a small badge on the cover.
        if let Some(path) = self.info.source_path.clone()
            && let Some((img, id)) = self.file_icon(&path, 18.0)
        {
            let (bx, by) = (art.right() - 13.0, art.bottom() - 13.0);
            f.fill_circle(bx, by, 13.0, Color::black(0.75 * a));
            f.image(id, &img, Rect::new(bx - 9.0, by - 9.0, 18.0, 18.0), 0.0, a);
        }

        let col_x = art.right() + 16.0;
        let col_w = r.right() - pad - col_x;
        let title = if self.info.title.is_empty() { "Unknown title" } else { &self.info.title };
        f.text(title, Rect::new(col_x, content_y + 2.0, col_w, 22.0), 15.0, Weight::Semibold, Align::Left, Color::white(0.96 * a));
        let byline = match (self.info.artist.is_empty(), self.info.source.is_empty()) {
            (_, true) => self.info.artist.clone(),
            (true, false) => self.info.source.clone(),
            (false, false) => format!("{}  ·  {}", self.info.artist, self.info.source),
        };
        f.text(&byline, Rect::new(col_x, content_y + 24.0, col_w, 18.0), 12.5, Weight::Regular, Align::Left, Color::white(0.58 * a));

        // Progress.
        let accent = crate::theme::get(&self.s.theme).music_colour().or(self.info.accent).unwrap_or(Color::white(0.9));
        let bar_y = content_y + 52.0;
        if self.info.duration > 0.5 {
            let pos = self.info.position_now();
            let frac = (pos / self.info.duration).clamp(0.0, 1.0) as f32;
            let bar = Rect::new(col_x, bar_y, col_w, 4.0);
            // Click anywhere on the bar to jump there.
            self.buttons.push((Rect::new(bar.x, bar.y - 6.0, bar.w, bar.h + 12.0), Btn::Seek));
            let hot = self.hovered_btn == Some(Btn::Seek);
            let bar = if hot { Rect::new(bar.x, bar.y - 1.0, bar.w, 6.0) } else { bar };
            f.fill_round(bar, bar.h / 2.0, Color::white(0.15 * a));
            f.fill_round(Rect::new(bar.x, bar.y, (bar.w * frac).max(4.0), bar.h), bar.h / 2.0, accent.with_alpha(a));
            let tr = Rect::new(col_x, bar_y + 6.0, col_w, 16.0);
            f.text(&fmt_time(pos), tr, 10.5, Weight::Regular, Align::Left, Color::white(0.45 * a));
            f.text(&fmt_time(self.info.duration), tr, 10.5, Weight::Regular, Align::Right, Color::white(0.45 * a));
        }

        // Controls.
        let size = 38.0;
        let cy = (bar_y + 26.0).max(art.bottom() - size);
        let mid = col_x + col_w / 2.0;
        let play_glyph = if self.info.playing { GLYPH_PAUSE } else { GLYPH_PLAY };
        self.button(
            f,
            Rect::new(mid - size / 2.0 - 52.0, cy, size, size),
            Btn::Prev,
            GLYPH_PREV,
            15.0,
            a * if self.info.can_prev { 1.0 } else { 0.4 },
        );
        self.button(f, Rect::new(mid - size / 2.0, cy, size, size), Btn::PlayPause, play_glyph, 20.0, a);
        self.button(
            f,
            Rect::new(mid - size / 2.0 + 52.0, cy, size, size),
            Btn::Next,
            GLYPH_NEXT,
            15.0,
            a * if self.info.can_next { 1.0 } else { 0.4 },
        );
    }

    pub(super) fn draw_ai(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 18.0;
        let top = r.y + 40.0;
        let u = self.usage_data.clone();
        let dim = Color::white(0.45 * a);
        if !u.ready {
            f.text("Reading Claude Code usage…", Rect::new(r.x, top + 40.0, r.w, 24.0), 13.0, Weight::Regular, Align::Center, dim);
            return;
        }
        if u.month.messages == 0 {
            f.text(
                "No Claude Code usage in the last 30 days",
                Rect::new(r.x, top + 40.0, r.w, 24.0),
                13.0,
                Weight::Regular,
                Align::Center,
                dim,
            );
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
            f.text(
                sub,
                Rect::new(card.x + 10.0, card.y + 43.0, card.w - 20.0, 14.0),
                10.0,
                Weight::Regular,
                Align::Left,
                Color::white(0.4 * a),
            );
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
        f.text(
            &foot.join("  ·  "),
            Rect::new(r.x + pad, r.bottom() - 24.0, r.w - pad * 2.0, 14.0),
            10.0,
            Weight::Regular,
            Align::Center,
            Color::white(0.35 * a),
        );
    }

    pub(super) fn draw_clipboard(&mut self, f: &mut Frame, r: Rect, a: f32) {
        let pad = 14.0;
        let n = self.clip.items().len();
        let dim = Color::white(0.42 * a);
        // Screen tools that put something on the clipboard: pick a colour,
        // copy text from the screen (same as Alt+Shift+C / Alt+Shift+T).
        let tools_y = r.y + 38.0;
        let text_b = Rect::new(r.right() - pad - 26.0, tools_y, 26.0, 26.0);
        let colour_b = Rect::new(text_b.x - 30.0, tools_y, 26.0, 26.0);
        for (b, btn, glyph) in [(colour_b, Btn::ClipColour, GLYPH_EYEDROPPER), (text_b, Btn::ClipScreenText, GLYPH_TEXT)] {
            let fill = if self.hovered_btn == Some(btn) { 0.14 } else { 0.06 };
            f.fill_round(b, 8.0, Color::white(fill * a));
            f.icon(glyph, b, 12.0, Color::white(0.85 * a));
            self.buttons.push((b, btn));
        }
        if n == 0 {
            f.text("Copy something and it shows up here", Rect::new(r.x, r.y + 88.0, r.w, 20.0), 12.5, Weight::Regular, Align::Center, dim);
            f.text(
                "Text and images · pinned items are kept",
                Rect::new(r.x, r.y + 110.0, r.w, 18.0),
                11.0,
                Weight::Regular,
                Align::Center,
                Color::white(0.3 * a),
            );
            return;
        }
        // Search box.
        let search = Rect::new(r.x + pad, tools_y, colour_b.x - 6.0 - r.x - pad, 26.0);
        let editing = self.edit_text(Field::ClipSearch).map(str::to_string);
        let query = editing.clone().unwrap_or_else(|| self.clip_query.clone());
        let btn = Btn::Field(Field::ClipSearch);
        let fill = if editing.is_some() {
            0.12
        } else if self.hovered_btn == Some(btn) {
            0.09
        } else {
            0.06
        };
        f.fill_round(search, 8.0, Color::white(fill * a));
        if editing.is_some() {
            f.stroke_round(search, 8.0, self.accent().with_alpha(0.7 * a), 1.0);
        }
        f.icon('\u{E721}', Rect::new(search.x + 6.0, search.y, 18.0, search.h), 10.5, Color::white(0.5 * a));
        let tr = Rect::new(search.x + 28.0, search.y, search.w - 110.0, search.h);
        if query.is_empty() {
            let hint = if editing.is_some() { "Type to search, Enter copies the top match" } else { "Search clipboard" };
            f.text(hint, tr, 11.5, Weight::Regular, Align::Left, Color::white(0.38 * a));
        } else {
            f.text(&query, tr, 11.5, Weight::Regular, Align::Left, Color::white(0.92 * a));
        }
        if editing.is_some() {
            let w = f.measure(&query, 11.5, Weight::Regular).min(tr.w);
            f.line(tr.x + w + 1.0, search.y + 6.0, tr.x + w + 1.0, search.bottom() - 6.0, Color::white(0.9 * a), 1.2);
        }
        let matches = self.clip_matches();
        if !query.trim().is_empty() {
            let count = format!("{} of {n}", matches.len());
            f.text(&count, Rect::new(search.right() - 80.0, search.y, 72.0, search.h), 10.5, Weight::Regular, Align::Right, dim);
        }
        self.buttons.push((search, btn));

        let list = Rect::new(r.x + pad, search.bottom() + 6.0, r.w - pad * 2.0, r.bottom() - 34.0 - search.bottom() - 6.0);
        if matches.is_empty() {
            f.text("No matches", Rect::new(r.x, list.y + 40.0, r.w, 20.0), 12.5, Weight::Regular, Align::Center, dim);
        }
        let max_scroll = (matches.len() as f32 * CLIP_ROW - list.h).max(0.0);
        self.clip_scroll = self.clip_scroll.clamp(0.0, max_scroll);
        f.push_clip(list);
        let now = usage::now_ms();
        for (row_i, &i) in matches.iter().enumerate() {
            let y = list.y + row_i as f32 * CLIP_ROW - self.clip_scroll;
            if y + CLIP_ROW < list.y || y > list.bottom() {
                continue;
            }
            let row = Rect::new(list.x, y + 1.0, list.w, CLIP_ROW - 2.0);
            let hovered =
                matches!(self.hovered_btn, Some(Btn::ClipItem(j) | Btn::ClipPin(j) | Btn::ClipDelete(j) | Btn::ClipText(j)) if j == i);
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
            let right_w = match (hovered, is_image) {
                (true, true) => 90.0,
                (true, false) => 64.0,
                _ => 44.0,
            };
            let flash = self.clip_flash == Some(id);
            let note = self.clip_note.as_ref().filter(|(nid, _)| *nid == id).map(|(_, t)| t.clone());
            let (label, tc) = match (&note, flash) {
                (Some(t), _) => (t.clone(), Color::white(0.7 * a)),
                (None, true) => ("Copied".to_string(), GREEN.with_alpha(a)),
                (None, false) => (preview, Color::white(0.88 * a)),
            };
            f.text(&label, Rect::new(tx, row.y, row.right() - right_w - tx, row.h), 12.0, Weight::Regular, Align::Left, tc);
            self.buttons.push((row, Btn::ClipItem(i)));
            if hovered {
                let pin = Rect::new(row.right() - 56.0, row.cy() - 12.0, 24.0, 24.0);
                let del = Rect::new(row.right() - 30.0, row.cy() - 12.0, 24.0, 24.0);
                if is_image {
                    // Copy the text in this image.
                    let b = Rect::new(row.right() - 82.0, row.cy() - 12.0, 24.0, 24.0);
                    let btn = Btn::ClipText(i);
                    if self.hovered_btn == Some(btn) {
                        f.fill_circle(b.cx(), b.cy(), 11.0, Color::white(0.12 * a));
                    }
                    f.icon(GLYPH_TEXT, b, 11.0, Color::white(0.8 * a));
                    self.buttons.push((b, btn));
                }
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
                f.text(
                    &fmt_ago(now - time_ms),
                    Rect::new(row.right() - 50.0, row.y, 42.0, row.h),
                    10.5,
                    Weight::Regular,
                    Align::Right,
                    dim,
                );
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

    pub(super) fn draw_github(&mut self, f: &mut Frame, r: Rect, a: f32) {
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
            f.text(
                "Shows your contribution graph. No login needed.",
                Rect::new(r.x, top + 60.0, r.w, 20.0),
                12.0,
                Weight::Regular,
                Align::Center,
                dim,
            );
            return;
        }
        let Some(gh) = self.gh.clone().filter(|g| g.username.eq_ignore_ascii_case(&user)) else {
            let msg = if let Some(e) = &self.gh_error { e.as_str() } else { "Loading contributions…" };
            f.text(msg, Rect::new(r.x, top + 60.0, r.w, 20.0), 12.0, Weight::Regular, Align::Center, dim);
            return;
        };
        let (current, longest) = gh.streaks();
        let summary = format!("{} contributions  ·  {current}-day streak", fmt_thousands(gh.total));
        f.text(
            &summary,
            Rect::new(field.right() + 8.0, field.y, r.right() - pad - field.right() - 8.0 - 28.0, field.h),
            12.0,
            Weight::Semibold,
            Align::Right,
            Color::white(0.85 * a),
        );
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
                            f.text(
                                MONTHS[(m - 1) as usize],
                                Rect::new(x, gy - 13.0, 30.0, 11.0),
                                9.0,
                                Weight::Regular,
                                Align::Left,
                                Color::white(0.38 * a),
                            );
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
}

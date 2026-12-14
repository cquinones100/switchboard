//! Drawing the diff's screen, split from app.rs for its length: the list
//! with its headings, the two sides with their bars and notes,
//! the cover while the story is told and the row of buttons, into a cell
//! buffer, as nvim/lua/plugins/diffview.lua's highlights and winbars drew
//! them.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line as Spans, Span};

use super::StoryLook;
use super::actions::{self, Where};
use super::select::{Pane, Spot};
use super::{
    ADDED, App, Button, COVER_BLANK, Cell, Focus, Line, ListRow, REMOVED, Telling, blend, own,
};
use crate::git::{self, Entry, Section};
use crate::sides::{self, Kind};
use crate::story;
use crate::util;
use switchboard_ui::draw::{BoxLine, BoxSpec, Place, cut, draw_box, put_line, width, wrap};
use switchboard_ui::kit::{self, Surface, Tone};

impl App {
    /// Draws the whole screen into `buf`; gives where the cursor goes.
    /// Nothing is read while it draws (`drawing`): a file of the scroll
    /// not read yet ends what is drawn of it.
    pub fn draw(&mut self, buf: &mut Buffer) -> Option<(u16, u16)> {
        self.drawing = true;
        let area = buf.area;
        let lead = self.lead();
        self.bar.clear();
        let cursor = if lead > 0 && area.height > lead {
            // Alone, the diff is drawn under its header, and alone and in
            // easy mode under its row of buttons: into a buffer of its own
            // that much shorter, put that much down.
            let mut body = Buffer::empty(Rect::new(0, 0, area.width, area.height - lead));
            let cursor = self.draw_now(&mut body);
            for y in 0..body.area.height {
                for x in 0..area.width {
                    buf[(x, y + lead)] = body[(x, y)].clone();
                }
            }
            if self.has_header() {
                self.draw_header(buf);
            }
            if self.has_buttons() {
                self.draw_buttons(buf, u16::from(self.has_header()));
            }
            if self.has_switcher() {
                self.draw_switcher(buf, self.switcher_row());
            }
            cursor.map(|(x, y)| (x, y + lead))
        } else {
            self.draw_now(buf)
        };
        self.drawing = false;
        cursor
    }

    /// Vim's search line, open, in the message's box: where the cursor
    /// goes, at the end of what is typed.
    fn draw_prompt(&self, buf: &mut Buffer) -> Option<(u16, u16)> {
        let (prompt, _) = self.prompt.as_ref()?;
        let line = prompt.line();
        let lines = [BoxLine::text(
            line.clone(),
            Style::new().fg(Color::Indexed(252)),
        )];
        let mut spec = BoxSpec::new("", &lines);
        spec.width = 30;
        spec.place = Place::Center;
        spec.closes = false;
        let drawn = draw_box(buf, &spec, &switchboard_ui::Look::default());
        let &(y, _) = drawn.rows.first()?;
        let x = drawn.inner.x + 1 + width(&line) as u16;
        Some((x.min(drawn.inner.right().saturating_sub(1)), y))
    }

    /// The message in its box over the screen; whether there is one.
    fn draw_message(&self, buf: &mut Buffer) -> bool {
        let Some((text, _)) = &self.message else {
            return false;
        };
        let lines: Vec<BoxLine> = text
            .lines()
            .map(|l| BoxLine::text(l.to_string(), Style::new().fg(Color::Indexed(252))))
            .collect();
        let mut spec = BoxSpec::new("", &lines);
        spec.width = 10;
        spec.place = Place::Center;
        draw_box(buf, &spec, &switchboard_ui::Look::default());
        true
    }

    fn draw_now(&mut self, buf: &mut Buffer) -> Option<(u16, u16)> {
        // The settings view, alone, in the place of the diff and of a
        // commit of the history.
        if self.settings.is_some() {
            self.screen_now(buf.area.width, buf.area.height);
            self.buttons.clear();
            self.spots.clear();
            self.draw_settings(buf);
            self.draw_message(buf);
            return None;
        }
        // A commit of the history draws itself in this one's place.
        if let Some(h) = &mut self.history {
            let cursor = h.app.draw(buf);
            self.out.append(&mut h.app.out);
            // What the branch's diff has to say shows over the commit.
            if self.draw_message(buf) {
                return None;
            }
            return cursor;
        }
        let area = buf.area;
        // A size seen here before its resize event is taken the same way.
        self.screen_now(area.width, area.height);
        self.buttons.clear();
        self.spots.clear();
        self.hits.clear();
        self.diff_bar = None;
        self.body_top = None;
        if let Some(text) = self.failed.clone() {
            self.centred(
                buf,
                &[
                    (text, Style::new().fg(Color::Indexed(203))),
                    (String::new(), Style::new()),
                    ("Press any key to close.".into(), self.faint()),
                ],
            );
            self.draw_message(buf);
            return None;
        }
        if let Some(text) = self.nothing.clone() {
            let mut lines: Vec<(String, Style)> = text
                .lines()
                .map(|l| (l.to_string(), Style::new()))
                .collect();
            lines.push((String::new(), Style::new()));
            lines.push(("Press any key to close.".into(), self.faint()));
            self.centred(buf, &lines);
            self.draw_message(buf);
            return None;
        }
        if let Some(text) = self.loading.clone() {
            let line = format!("{} {text}", self.spinner());
            self.centred(buf, &[(line, Style::new().add_modifier(Modifier::BOLD))]);
            self.draw_message(buf);
            return None;
        }
        if self.cover.is_some() && self.telling == Telling::Waiting {
            self.draw_cover(buf);
            self.draw_message(buf);
            return None;
        }
        let mut cursor = None;
        if self.on_story() {
            // The outline and the column, one of them with the keys.
            self.draw_story(buf);
        } else if self.mode != super::Mode::Diff && self.telling == Telling::Waiting {
            // The story of the change read again, still being told.
            let line = format!("{} {}", self.spinner(), story::telling(Some(&self.reading)));
            self.centred(buf, &[(line, Style::new().add_modifier(Modifier::BOLD))]);
        } else {
            self.draw_list(buf);
            cursor = self.draw_diff(buf);
            // Neither the list nor the file is greyed: the list beside the
            // file stays as readable while the file has the keys.
            self.draw_edge(buf);
        }
        if self.has_footer() {
            let y = self.rows - 1;
            let theme = self.theme();
            // The read stamp at the right (board 211), the keys fitted
            // into what is left, dropped from the start but the last two
            // (the box's key and M-c, board 208), and after what the
            // filter hides, which leads.
            let right = self.put_stamp(buf, y, 0);
            let keys = self.footer_keys();
            let lead = keys
                .iter()
                .take_while(|(_, w)| w == "hidden" || w == "clears")
                .count();
            let mut keys: Vec<(&str, &str)> =
                keys.iter().map(|(k, w)| (k.as_str(), w.as_str())).collect();
            let mut hints = kit::hints(&keys, &theme);
            while keys.len() > lead + 2 && kit::spans_width(&hints) as u16 + 1 > right {
                keys.remove(lead);
                hints = kit::hints(&keys, &theme);
            }
            put_line(buf, 1, y, right.saturating_sub(1), &Spans::from(hints));
        }
        self.read_spots(buf);
        let story_cursor = self.reader.cursor_at.take();
        if self.on_story() {
            cursor = story_cursor;
        }
        if self.focus == Focus::List {
            cursor = None;
        }
        if self.draw_message(buf) {
            cursor = None;
        }
        if self.menu.is_some() {
            self.draw_menu(buf);
            cursor = None;
        }
        if self.menu.is_none()
            && let Some(at) = self.draw_prompt(buf)
        {
            cursor = Some(at);
        }
        cursor
    }

    /// The read stamp (or the out-of-date line) at the right end of row
    /// `y`, its last column one in from the edge, as boards 211 and 212
    /// draw it: the column left of the gap before it, which is what is
    /// left for the rest of the row (the whole row with none). It gives
    /// way to the row's first `keep` columns, drawn not at all where they
    /// would not be left.
    fn put_stamp(&self, buf: &mut Buffer, y: u16, keep: u16) -> u16 {
        let spans = self.stamp(&self.theme());
        let w = kit::spans_width(&spans) as u16;
        if spans.is_empty() || w + 3 + keep >= self.cols {
            return self.cols;
        }
        let x = self.cols - 1 - w;
        put_line(buf, x, y, w, &Spans::from(spans));
        x - 2
    }

    /// How many files the path filter hides from the Diff view's list,
    /// while it hides any.
    pub(super) fn filter_hides(&self) -> Option<usize> {
        let hidden = self.listed_files.saturating_sub(self.left.files);
        (!self.on_story() && !self.path_filter.trim().is_empty() && hidden > 0).then_some(hidden)
    }

    /// The footer's keys: those the table of actions gives the focus
    /// (actions.rs), the menu key that works there among them and the
    /// box's last, then M-c back to Claude in the workspace (boards 201,
    /// 202, 204 and 205). While the path filter hides files, how many it
    /// hides leads (board 203); while it is typed, its own keys, and no
    /// box key, `?` being a letter of the filter.
    pub(super) fn footer_keys(&self) -> Vec<(String, String)> {
        let pair = |(k, w): (&str, &str)| (k.to_string(), w.to_string());
        let hidden = self.filter_hides().unwrap_or(0);
        let hides = hidden > 0;
        let mut keys: Vec<(String, String)> = Vec::new();
        if self.filtering {
            if hides {
                keys.push((hidden.to_string(), "hidden".into()));
            }
            keys.extend(
                [
                    ("↑↓", "move"),
                    ("↵", "keep"),
                    ("esc", "clear"),
                    ("S-F10", "menu"),
                ]
                .map(pair),
            );
        } else if self.switching.is_some() {
            keys.extend(
                [
                    ("←→", "view"),
                    ("↵", "show"),
                    ("tab", "the list"),
                    ("?", "keys"),
                ]
                .map(pair),
            );
        } else {
            if hides && self.focus == Focus::List {
                keys.push((hidden.to_string(), "hidden".into()));
                keys.push(pair(("esc", "clears")));
            }
            let story = self.has_story_view();
            keys.extend(
                actions::footer(self.keys_at())
                    .into_iter()
                    .filter(|(_, w)| story || *w != "chapter")
                    .map(pair),
            );
        }
        if self.opts.server {
            keys.push(pair(("M-c", "Claude")));
        }
        keys
    }

    /// The terminal's background and text, when it said both and its
    /// background agrees with the theme drawn in.
    fn ends(&self) -> Option<(u32, u32)> {
        let rgb = |c: switchboard_ui::terminal::Rgb| {
            (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
        };
        let (bg, fg) = (self.term.bg?, self.term.fg?);
        (self.term.light() == Some(self.opts.light)).then(|| (rgb(bg), rgb(fg)))
    }

    /// Faint text: halfway from the background to the text, as base16's
    /// comments are, else a grey of the palette's.
    fn faint(&self) -> Style {
        Style::new().fg(match self.ends() {
            Some((bg, fg)) => blend(fg, bg, 0.5),
            None => Color::Indexed(if self.opts.light { 246 } else { 243 }),
        })
    }

    fn comment(&self) -> Style {
        let fg = match self.ends() {
            Some((bg, fg)) => blend(fg, bg, 0.6),
            None => Color::Indexed(if self.opts.light { 244 } else { 245 }),
        };
        Style::new().fg(fg).add_modifier(Modifier::ITALIC)
    }

    fn put(buf: &mut Buffer, x: u16, y: u16, cols: u16, text: &str, style: Style) -> u16 {
        if cols == 0 || y >= buf.area.bottom() || x >= buf.area.right() {
            return x;
        }
        let cols = cols.min(buf.area.right() - x);
        buf.set_stringn(x, y, text, cols as usize, style).0
    }

    /// Lines in the middle of the screen, each centred.
    fn centred(&self, buf: &mut Buffer, lines: &[(String, Style)]) {
        let area = buf.area;
        let mut wrapped: Vec<(String, Style)> = Vec::new();
        for (text, style) in lines {
            for line in wrap(text, area.width.saturating_sub(4) as usize) {
                wrapped.push((line, *style));
            }
        }
        let y0 = area.height.saturating_sub(wrapped.len() as u16) / 2;
        for (i, (text, style)) in wrapped.iter().enumerate() {
            let x = area.width.saturating_sub(width(text) as u16) / 2;
            Self::put(buf, x, y0 + i as u16, area.width, text, *style);
        }
    }

    /// The cover while the story is told: blank for its first moments,
    /// then what is read and each page as Haiku names it, or Haiku's
    /// answer so far, centred as one block so its ticks line up.
    fn draw_cover(&self, buf: &mut Buffer) {
        let Some(up) = self.cover else {
            return;
        };
        if up.elapsed() < COVER_BLANK {
            return;
        }
        let area = buf.area;
        let spin = self.spinner();
        let (block, keys): (Vec<String>, &str) = if self.raw {
            let model = story::model_name(self.reading.model);
            let mut block = vec![format!("{spin} {model}'s answer so far")];
            let room = area.width.saturating_sub(8).max(20) as usize;
            let mut wrapped: Vec<String> = Vec::new();
            for line in self
                .progress
                .as_ref()
                .map_or("", |p| p.text.as_str())
                .split('\n')
            {
                let chars: Vec<char> = line.chars().collect();
                if chars.is_empty() {
                    wrapped.push(String::new());
                }
                for piece in chars.chunks(room) {
                    wrapped.push(piece.iter().collect());
                }
            }
            let keep = (area.height as usize).saturating_sub(6).max(1);
            let from = wrapped.len().saturating_sub(keep);
            block.extend(wrapped[from..].iter().cloned());
            (block, "Esc shows the diff now · t shows the chapters")
        } else {
            (
                story::progress(
                    self.progress.as_ref(),
                    Some(&self.reading),
                    spin,
                    util::now_secs(),
                ),
                "Esc shows the diff now · t shows the answer as it comes",
            )
        };
        let wide = block.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
        let x = area.width.saturating_sub(wide) / 2;
        let y0 = area.height.saturating_sub(block.len() as u16 + 2) / 2;
        for (i, line) in block.iter().enumerate() {
            let style = if i == 0 {
                Style::new().add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            Self::put(
                buf,
                x,
                y0 + i as u16,
                area.width.saturating_sub(x),
                line,
                style,
            );
        }
        let kx = area.width.saturating_sub(width(keys) as u16) / 2;
        Self::put(
            buf,
            kx,
            y0 + block.len() as u16 + 1,
            area.width,
            keys,
            self.faint(),
        );
    }

    /// The path filter's line, pinned at the list's top: what is typed and
    /// how many files it leaves of how many.
    fn draw_filter_line(&self, buf: &mut Buffer, w: u16, theme: &switchboard_ui::Theme) {
        let (left, of) = self.filtered_count();
        let count = format!("{left} of {of} files");
        let spans = kit::input_beside(
            &self.path_filter,
            "type to filter paths",
            w as usize,
            vec![Span::styled(count, Tone::Dim.style(theme))],
            theme,
            false,
        );
        put_line(buf, 0, 0, w, &Spans::from(spans));
    }

    fn draw_list(&mut self, buf: &mut Buffer) {
        let w = self.list_width.min(self.cols.saturating_sub(10));
        let h = self.list_height();
        let pinned = self.list_pinned();
        let rows = self.list_rows();
        // How many rows the list has and where its last file is, kept for
        // the pointer's shape over it.
        self.list_drawn = (
            rows.len(),
            rows.iter()
                .rposition(|r| matches!(r, ListRow::File(_)))
                .map(|i| i + 1),
        );
        // The cursor's file in sight, with its heading where there's room,
        // once it has moved (or the story has moved its row): the wheel
        // scrolls the list past it.
        let row = rows.iter().position(|r| *r == ListRow::File(self.at));
        if row != self.list_followed
            && let Some(at) = row
        {
            self.list_followed = row;
            let mut first = at;
            while first > 0
                && matches!(
                    rows[first - 1],
                    ListRow::Heading(..) | ListRow::Label(..) | ListRow::Blank | ListRow::Totals
                )
            {
                first -= 1;
            }
            if self.list_top > at || (self.list_top > first && at - first < h) {
                self.list_top = if at - first < h { first } else { at };
            }
            if at >= self.list_top + h {
                self.list_top = at + 1 - h;
            }
        }
        self.list_top = self.list_top.min(rows.len().saturating_sub(1));
        let entries = self.entries().to_vec();
        let theme = self.theme();
        // The list on the panel, a rule between it and the diff.
        let panel = Surface::Panel.color(&theme);
        for y in 0..self.diff_area().height {
            for x in 0..w {
                buf[(x, y)].set_bg(panel);
            }
            put_line(buf, w, y, 1, &Spans::from(kit::rule_v(&theme)));
        }
        // The rows a column narrower while the scroll bar is beside them.
        let bar = w > 1 && rows.len() > h;
        let full = w;
        let w = w - u16::from(bar);
        if bar {
            kit::draw_scrollbar(
                buf,
                (full - 1, pinned, h as u16),
                (rows.len(), self.list_top, h),
                &theme,
            );
        }
        if pinned > 0 {
            self.draw_filter_line(buf, w, &theme);
        }
        let mut lit: Vec<u16> = Vec::new();
        // The rows of the files the keys selected (v), lit below.
        let selected = self
            .list_visual
            .filter(|_| self.focus == Focus::List)
            .and_then(|from| {
                let place = |k: usize| rows.iter().position(|r| *r == ListRow::File(k));
                let (a, b) = (place(from)?, place(self.at)?);
                Some(a.min(b)..=a.max(b))
            });
        for (i, row) in rows.iter().enumerate().skip(self.list_top).take(h) {
            let y = (i - self.list_top) as u16 + pinned;
            self.spot(Pane::List, Rect::new(0, y, w, 1), 0, i as i64, false);
            if selected.as_ref().is_some_and(|s| s.contains(&i)) {
                lit.push(y);
            }
            match row {
                ListRow::Header(section) => {
                    // What is listed apart under "Not committed yet" counted
                    // there, not here.
                    let apart = self.not_committed_apart();
                    let n = self
                        .order
                        .iter()
                        .filter(|&&i| {
                            entries.get(i).is_some_and(|e| {
                                e.section == *section && !apart.contains(e.path.as_str())
                            })
                        })
                        .count();
                    let spans = match &self.title {
                        Some((title, _)) => vec![
                            Span::raw(" "),
                            Span::styled(title.clone(), Tone::Text.bold(&theme)),
                        ],
                        None => {
                            kit::label(section.heading(), Tone::Dim, Some(n), w as usize, &theme)
                        }
                    };
                    put_line(buf, 0, y, w, &Spans::from(spans));
                }
                ListRow::Label(text, tone, count) => {
                    let spans = kit::label(text, *tone, *count, w as usize, &theme);
                    put_line(buf, 0, y, w, &Spans::from(spans));
                }
                ListRow::Blank => {}
                ListRow::Totals => {
                    let spans = self.totals_row(w as usize);
                    put_line(buf, 0, y, w, &Spans::from(spans));
                }
                ListRow::File(k) => {
                    let Some(e) = self.order.get(*k).and_then(|&i| entries.get(i)) else {
                        continue;
                    };
                    let chosen = *k == self.at;
                    let spans = self.file_row(e, chosen, w as usize);
                    put_line(
                        buf,
                        0,
                        y,
                        w,
                        &Spans::from(kit::row(spans, w as usize, chosen, &theme)),
                    );
                }
                ListRow::Loading => {
                    Self::put(
                        buf,
                        0,
                        y,
                        w,
                        &format!(" {} telling the story", self.spinner()),
                        self.comment(),
                    );
                }
                ListRow::Heading(text, look) => {
                    let style = match look {
                        // The colorscheme's Title, the terminal's blue.
                        StoryLook::Title => Style::new()
                            .fg(Color::Indexed(4))
                            .add_modifier(Modifier::BOLD),
                        StoryLook::Comment => self.comment(),
                    };
                    Self::put(buf, 1, y, w.saturating_sub(1), text, style);
                }
            }
        }
        for y in lit {
            for x in 0..w {
                buf[(x, y)].modifier.insert(Modifier::REVERSED);
            }
        }
        if self.order.is_empty() {
            Self::put(buf, 1, 2, w.saturating_sub(1), "No changes", self.faint());
        }
    }

    /// The totals at the head of the list, as board 105 draws them: the
    /// change's files, its lines added and deleted, and five cells shared
    /// out by them, cut to the list's width; with the path filter set, as
    /// board 106 does, the files left of how many and their lines alone.
    pub(super) fn totals_row(&self, cols: usize) -> Vec<Span<'static>> {
        let theme = self.theme();
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let (t, files) = if self.path_filter.trim().is_empty() {
            let t = self.totals;
            (
                t,
                vec![Span::styled(
                    format!("{} file{}", t.files, plural(t.files)),
                    Tone::Text.bold(&theme),
                )],
            )
        } else {
            let (left, of) = (self.left.files, self.listed_files);
            (
                self.left,
                vec![
                    Span::styled(left.to_string(), Tone::Text.bold(&theme)),
                    Span::styled(
                        format!(" of {of} file{}", plural(of)),
                        Tone::Dim.style(&theme),
                    ),
                ],
            )
        };
        // Two spaces between the parts where they fit, one where they
        // don't; the words then cut before the bar, which keeps its room
        // so its deleted share is never the part cut.
        let words = |gap: &'static str| {
            let mut spans = vec![Span::raw(" ")];
            spans.extend(files.clone());
            spans.extend([
                Span::raw(gap),
                Span::styled(format!("+{}", t.added), Tone::Done.bold(&theme)),
                Span::raw(" "),
                Span::styled(format!("−{}", t.deleted), Tone::Failed.bold(&theme)),
                Span::raw(gap),
            ]);
            spans
        };
        let meter = kit::diff_meter(t.added, t.deleted, 5, &theme);
        let room = cols.saturating_sub(kit::spans_width(&meter));
        let wide = words("  ");
        let mut spans = if kit::spans_width(&wide) <= room {
            wide
        } else {
            let mut narrow = words(" ");
            narrow.pop();
            if kit::spans_width(&narrow) >= room {
                narrow = kit::fit(narrow, room.saturating_sub(1), Style::new());
            }
            narrow.push(Span::raw(" "));
            narrow
        };
        spans.extend(meter);
        kit::fit(spans, cols, Style::new())
    }

    /// A file's row in UX 2.0's list, after the chosen row's bar: a ● in
    /// the needs tone for one with changes not yet committed, its path
    /// (the folders dim, the name bold when chosen), its counts at the
    /// right.
    fn file_row(&self, e: &Entry, chosen: bool, cols: usize) -> Vec<Span<'static>> {
        let theme = self.theme();
        let counts = if e.binary {
            "bin".to_string()
        } else {
            format!("+{} −{}", e.additions, e.deletions)
        };
        let mark = if self.changed_since(e) { "●" } else { " " };
        let (dir, name) = match e.path.rsplit_once('/') {
            Some((d, n)) => (format!("{d}/"), n.to_string()),
            None => (String::new(), e.path.clone()),
        };
        // The bar, the mark and a space before the path, a space and the
        // counts after it, a column short of the edge.
        let room = cols.saturating_sub(1 + 2 + 1 + width(&counts) + 1);
        let name_style = if chosen {
            Tone::Text.bold(&theme)
        } else {
            Tone::Text.style(&theme)
        };
        let mut out = vec![
            Span::styled(mark, Tone::Needs.style(&theme)),
            Span::raw(" "),
        ];
        let mut used = 0;
        if width(&dir) + width(&name) <= room {
            used += width(&dir) + width(&name);
            out.push(Span::styled(dir, Tone::Dim.style(&theme)));
            out.push(Span::styled(name, name_style));
        } else {
            // The name first, then as much of its folders as fits from
            // the end, nearest the name, so two files of the same name in
            // folders that start alike are told apart.
            let name = cut(&name, room);
            used += width(&name);
            out.push(Span::styled(name, name_style));
            if room > used + 1 {
                let dir = cut_left(&dir, room - used - 1);
                used += 1 + width(&dir);
                out.push(Span::raw(" "));
                out.push(Span::styled(dir, Tone::Dim.style(&theme)));
            }
        }
        out.push(Span::raw(" ".repeat(room.saturating_sub(used) + 1)));
        out.push(Span::styled(counts, Tone::Dim.style(&theme)));
        out
    }

    /// UX 2.0's one bar over both sides of a file: its path (the folders
    /// dim, the name bold, where a renamed one came from after it), its
    /// counts, and at the right the two sides compared.
    pub(super) fn bar(&self, entry: &Entry, cols: usize) -> Vec<Span<'static>> {
        let theme = self.theme();
        let (dir, name) = match entry.path.rsplit_once('/') {
            Some((d, n)) => (format!("{d}/"), n.to_string()),
            None => (String::new(), entry.path.clone()),
        };
        // The counts and what happened to the file (which the counts alone
        // don't say for a binary or empty one) always shown, the path cut
        // to the room left, then the sides compared where they fit.
        let counts = if entry.binary {
            "   bin".to_string()
        } else {
            format!("   +{} −{}", entry.additions, entry.deletions)
        };
        let mut tail = vec![Span::styled(counts, Tone::Dim.style(&theme))];
        let status = match entry.status {
            'A' => Some(("added", Tone::Done)),
            'D' => Some(("deleted", Tone::Failed)),
            'R' => Some(("renamed", Tone::Working)),
            'C' => Some(("copied", Tone::Working)),
            'T' => Some(("type changed", Tone::Working)),
            _ => None,
        };
        if let Some((word, tone)) = status {
            tail.push(Span::styled(format!("  {word}"), tone.style(&theme)));
        }
        let tail_w: usize = tail.iter().map(|s| width(&s.content)).sum();
        let base = self.change.as_ref().map_or("", |c| c.base.as_str());
        // A commit of the history compares its parent with it.
        let short = |side: fn(&git::Change) -> &str| -> String {
            self.change
                .as_ref()
                .map(|c| side(c).chars().take(7).collect())
                .unwrap_or_default()
        };
        let parent = short(|c| c.left.as_str());
        let (from, to) = match entry.section {
            Section::Staged => ("HEAD", "index".to_string()),
            Section::Unstaged => ("index", "working tree".to_string()),
            Section::Committed if self.changed_since(entry) => (base, "working tree".into()),
            Section::Committed => match &self.title {
                Some(_) => (parent.as_str(), short(|c| c.right.as_str())),
                None => (base, "HEAD".into()),
            },
        };
        let right = format!("{from}  ⟷  {to} ");
        let right_w = width(&right) + 1;
        let name_w = width(&name);
        let show_right = cols >= 1 + name_w + tail_w + right_w;
        let room = if show_right { cols - right_w } else { cols };
        let path_room = room.saturating_sub(1 + tail_w);
        let renamed = entry
            .old_path
            .as_ref()
            .map(|old| format!(" ← {old}"))
            .unwrap_or_default();
        let mut out = vec![Span::raw(" ")];
        if width(&dir) + name_w + width(&renamed) <= path_room {
            out.push(Span::styled(dir, Tone::Dim.style(&theme)));
            out.push(Span::styled(name, Tone::Text.bold(&theme)));
            out.push(Span::styled(renamed, Tone::Dim.style(&theme)));
        } else if name_w < path_room {
            let dir = cut_left(&dir, path_room - name_w);
            out.push(Span::styled(dir, Tone::Dim.style(&theme)));
            out.push(Span::styled(name, Tone::Text.bold(&theme)));
        } else {
            out.push(Span::styled(cut(&name, path_room), Tone::Text.bold(&theme)));
        }
        out.extend(tail);
        let mut out = kit::fit(out, room, Style::new());
        if show_right {
            out.push(Span::raw(" "));
            out.push(Span::styled(right, Tone::Dim.style(&theme)));
        }
        out
    }

    /// The diff, and its scroll bar in the column kept for it.
    fn draw_diff(&mut self, buf: &mut Buffer) -> Option<(u16, u16)> {
        let cursor = self.draw_diff_body(buf);
        self.body_top = Some(self.diff_area().y + self.head_height() as u16);
        if self.current().is_some() {
            let area = self.diff_area();
            let h = self.body_height();
            let (total, top) = self.diff_extent();
            let y = area.y + self.head_height() as u16;
            let x = area.right().saturating_sub(1);
            if kit::draw_scrollbar(buf, (x, y, h as u16), (total, top, h), &self.theme()) {
                self.diff_bar = Some((x, y, h));
            }
        }
        cursor
    }

    fn draw_diff_body(&mut self, buf: &mut Buffer) -> Option<(u16, u16)> {
        let area = self.diff_area();
        if self.current().is_none() {
            if let Some(change) = &self.change {
                let text = if !self.path_filter.trim().is_empty() {
                    // Kept, Esc goes to the Story view: / reopens it.
                    let widens = if self.filtering {
                        "Backspace or esc widens it"
                    } else {
                        "/ edits it"
                    };
                    format!(
                        "No file's path matches “{}”. {widens}.",
                        self.path_filter.trim()
                    )
                } else if change.working() {
                    "No changes in the working tree.".to_string()
                } else if change.to_work_tree() {
                    format!("No changes between {} and the working tree.", change.base)
                } else if self.title.is_some() {
                    "This commit changes no files.".to_string()
                } else {
                    format!("No changes between {} and this branch.", change.base)
                };
                Self::put(buf, area.x + 1, 1, area.width, &text, self.faint());
            }
            return None;
        }
        let bar_y = area.y;
        let body_y = bar_y + 1;
        // The heading and the bar, which stay as the diff scrolls.
        for y in area.y..body_y {
            let row = Rect::new(area.x, y, area.width, 1);
            self.spot(Pane::Head, row, area.x, i64::from(y), false);
        }
        let h = self.body_height();
        self.draw_scroll(buf, bar_y, body_y, h)
    }

    /// The files read as one scroll (UX 2.0): from the view's first line
    /// on, each file's lines, then a rule and the next file's bar, the bar
    /// of the file at the top kept over them all.
    fn draw_scroll(
        &mut self,
        buf: &mut Buffer,
        bar_y: u16,
        body_y: u16,
        h: usize,
    ) -> Option<(u16, u16)> {
        let area = self.diff_area();
        let n = self.screen_lines().len();
        self.cur = self.cur.min(n.saturating_sub(1));
        self.keep_cursor();
        let len = self.stream_len(self.view);
        self.top = self.top.min(len.saturating_sub(1));
        let theme = self.theme();
        let bar_of = |app: &Self, k: usize| {
            app.order
                .get(k)
                .and_then(|&i| app.entry(i))
                .map(|e| app.bar(e, area.width as usize))
                .unwrap_or_default()
        };
        put_line(
            buf,
            area.x,
            bar_y,
            area.width,
            &Spans::from(bar_of(self, self.view)),
        );
        let (mut k, mut t) = (self.view, self.top);
        self.diff_moved((k, t), body_y);
        let across = Rect::new(area.x, 0, self.body_width(), 1);
        let mut y = body_y;
        let bottom = body_y + h as u16;
        let mut cursor = None;
        while y < bottom && self.is_read(k) {
            let n = self.lines_of(k).len();
            if t < n {
                let take = (n - t).min((bottom - y) as usize);
                if let Some(c) = self.draw_rows(buf, k, t, take, y) {
                    cursor = Some(c);
                }
                y += take as u16;
                t += take;
            } else if k + 1 >= self.order.len() {
                break;
            } else if t == n {
                put_line(
                    buf,
                    area.x,
                    y,
                    area.width,
                    &Spans::from(kit::rule(area.width as usize, &theme)),
                );
                y += 1;
                t += 1;
            } else {
                put_line(
                    buf,
                    area.x,
                    y,
                    area.width,
                    &Spans::from(bar_of(self, k + 1)),
                );
                let row = Rect { y, ..across };
                self.spot(
                    Pane::Wide,
                    row,
                    area.x,
                    self.diff_base + i64::from(y),
                    false,
                );
                y += 1;
                k += 1;
                t = 0;
            }
        }
        cursor
    }

    /// Lines `from` to `from + count` of the list's file `k`, drawn from
    /// row `y0`; where the cursor goes when it is among them.
    fn draw_rows(
        &mut self,
        buf: &mut Buffer,
        k: usize,
        from: usize,
        count: usize,
        y0: u16,
    ) -> Option<(u16, u16)> {
        let area = self.diff_area();
        let entry = self.order.get(k).and_then(|&i| self.entry(i)).cloned()?;
        let lines = self.lines_of(k).to_vec();
        let shown = k == self.at;
        let (ow, nw) = self.widths_of(&entry);
        let old_x = area.x;
        let new_x = if ow > 0 { area.x + ow + 1 } else { area.x };
        let palette = self.palette();
        let across = Rect::new(area.x, 0, self.body_width(), 1);
        let base = self.diff_base;
        let mut spots: Vec<Spot> = Vec::new();
        let s = self.files.get(&entry.key())?;
        let mut cursor = None;
        for (k, line) in lines.iter().skip(from).take(count).enumerate() {
            let y = y0 + k as u16;
            let place = base + i64::from(y);
            match line {
                Line::Fold { .. } | Line::Card(_) => {
                    let whole = Rect { y, ..across };
                    spots.push(Spot::new(Pane::Wide, whole, area.x, place, false));
                }
                Line::Pair { .. } => {}
            }
            match line {
                Line::Fold { count, .. } => {
                    let text = format!(" ⋯ {count} unchanged lines");
                    for x in area.x..area.right() {
                        buf[(x, y)].set_bg(Color::Indexed(if self.opts.light { 254 } else { 235 }));
                    }
                    Self::put(
                        buf,
                        area.x,
                        y,
                        area.width,
                        &text,
                        self.faint()
                            .bg(Color::Indexed(if self.opts.light { 254 } else { 235 })),
                    );
                }
                Line::Card(spans) => {
                    put_line(buf, area.x, y, area.width, &Spans::from(spans.clone()));
                }
                Line::Pair { row, old, new } => {
                    let r = &s.rows[*row];
                    for (new_side, cell, x, w) in [(false, old, old_x, ow), (true, new, new_x, nw)]
                    {
                        if w == 0 {
                            continue;
                        }
                        let Cell::Text { line, range } = cell else {
                            continue;
                        };
                        let (text, hl, words) = if new_side {
                            (
                                &s.new[*line],
                                s.new_hl.as_ref().and_then(|h| h.get(*line)),
                                &r.new_words,
                            )
                        } else {
                            (
                                &s.old[*line],
                                s.old_hl.as_ref().and_then(|h| h.get(*line)),
                                &r.old_words,
                            )
                        };
                        let tinted = match (new_side, r.kind) {
                            (false, Kind::Changed | Kind::Removed) => Some((palette.0, palette.1)),
                            (true, Kind::Changed | Kind::Added) => Some((palette.2, palette.3)),
                            _ => None,
                        };
                        if let Some((line_bg, _)) = tinted {
                            for cx in x..x + w {
                                buf[(cx, y)].set_bg(line_bg);
                            }
                        }
                        // The line's number on its first screen line, faint,
                        // at the right of the gutter.
                        let gutter = s.gutter(w as usize) as u16;
                        if w > gutter {
                            // The piece's own cells: a line wrapped at a
                            // space ends short of the side's width.
                            let used: usize =
                                text[range.clone()].chars().map(sides::char_width).sum();
                            spots.push(
                                Spot::new(
                                    if new_side { Pane::New } else { Pane::Old },
                                    Rect::new(x + gutter, y, w - gutter, 1),
                                    x,
                                    place,
                                    range.start > 0,
                                )
                                .fitted(used as u16),
                            );
                        }
                        if gutter > 0 && range.start == 0 {
                            let number = (*line + 1).to_string();
                            let nx = x + gutter - 1 - width(&number) as u16;
                            let mut style = self.faint();
                            if let Some((line_bg, _)) = tinted {
                                style = style.bg(line_bg);
                            }
                            Self::put(buf, nx, y, gutter, &number, style);
                        }
                        let (x, w) = (x + gutter, w - gutter);
                        let mut cx = x;
                        for (i, c) in text[range.clone()].char_indices() {
                            let at = range.start + i;
                            let cw = sides::char_width(c) as u16;
                            if cw == 0 || cx + cw > x + w {
                                continue;
                            }
                            let mut style = Style::new();
                            if let Some(hl) =
                                hl.and_then(|runs| runs.iter().find(|h| h.range.contains(&at)))
                            {
                                style = style.fg(hl.color);
                            }
                            if let Some((line_bg, word_bg)) = tinted {
                                let in_word = words.iter().any(|w| w.contains(&at));
                                style = style.bg(if in_word { word_bg } else { line_bg });
                            }
                            buf[(cx, y)].set_char(c).set_style(style);
                            cx += cw;
                        }
                    }
                }
            }
            // The lines selected, on the side with the focus, reversed as
            // Visual mode's highlight.
            if let Some(start) = self.visual
                && shown
                && self.focus != Focus::List
                && (start.min(self.cur)..=start.max(self.cur)).contains(&(from + k))
            {
                let (x, w) = if self.focus == Focus::Old {
                    (old_x, ow)
                } else {
                    (new_x, nw)
                };
                for cx in x..x + w {
                    buf[(cx, y)].modifier.insert(Modifier::REVERSED);
                }
            }
            let at_cursor = shown && from + k == self.cur;
            if at_cursor && self.focus != Focus::List {
                let (x, w) = if self.focus == Focus::Old {
                    (old_x, ow)
                } else {
                    (new_x, nw)
                };
                let gutter = s.gutter(w as usize) as u16;
                let (x, w) = (x + gutter, w - gutter);
                cursor = Some((x + (self.col as u16).min(w.saturating_sub(1)), y));
            }
        }
        self.spots.append(&mut spots);
        cursor
    }

    /// The columns the diff's rows take, less the scroll bar's.
    fn body_width(&self) -> u16 {
        let (ow, nw) = self.widths_of_alone(None);
        ow + 1 + nw
    }

    /// The old side's line and word shades, then the new side's, mixed over
    /// the terminal's own background as diffview.lua mixed them over
    /// Ghostty's, else over a white or Tomorrow Night's.
    pub(super) fn palette(&self) -> (Color, Color, Color, Color) {
        let normal = match self.ends() {
            Some((bg, _)) => bg,
            None if self.opts.light => 0xffffff,
            None => 0x1d1f21,
        };
        (
            blend(REMOVED, normal, 0.14),
            blend(REMOVED, normal, 0.55),
            blend(ADDED, normal, 0.14),
            blend(ADDED, normal, 0.55),
        )
    }

    /// The row of buttons over the diff, at row `y` (easy mode's, and the
    /// diff alone's), drawn as the kit draws Switchboard's own buttons
    /// (board 118): back and forward first, then each pressing its keys in
    /// the list, the one under the mouse on the chosen surface, and alone a
    /// Settings button before Close, lit while the settings view is open.
    /// After them, the keys named; at its right, the read stamp (boards
    /// 211 and 212), the buttons fitted into what it leaves.
    pub(super) fn draw_buttons(&mut self, buf: &mut Buffer, y: u16) {
        let theme = self.theme();
        // Back and forward lead the row, faint with nowhere to go.
        let mut lead_x = 1;
        for (button, label, forward) in [(Button::Back, "←", false), (Button::Forward, "→", true)]
        {
            let w = width(label) as u16 + 2;
            let spans = if self.can_go(forward) {
                own::button(label, self.hover == Some(button), false, self.round, &theme)
            } else {
                vec![Span::styled(format!(" {label} "), self.faint())]
            };
            put_line(buf, lead_x, y, w, &Spans::from(spans));
            self.bar.push((button, Rect::new(lead_x, y, w, 1)));
            lead_x += w + 1;
        }
        // Alone, Settings and Close are always there: on a screen too
        // narrow for the row, the buttons before them give way.
        let bar = self.bar_buttons();
        let kept = if self.opts.alone { 2.min(bar.len()) } else { 0 };
        let tail: u16 = bar[bar.len() - kept..]
            .iter()
            .map(|(_, label)| width(label) as u16 + 3)
            .sum();
        // The read stamp gives way to them too.
        let right = self.put_stamp(buf, y, if kept > 0 { lead_x + tail } else { 0 });
        let mut x = lead_x;
        let mut full = false;
        for (i, (button, label)) in bar.iter().copied().enumerate() {
            let w = width(label) as u16 + 2;
            let last = i + kept >= bar.len();
            full |= !last && x + w + tail >= right;
            if !last && full {
                continue;
            }
            if last && x + w > right {
                break;
            }
            let lit = button == Button::Settings && self.settings.is_some();
            let spans = own::button(label, self.hover == Some(button), lit, self.round, &theme);
            put_line(buf, x, y, w, &Spans::from(spans));
            self.bar.push((button, Rect::new(x, y, w, 1)));
            x += w + 1;
        }
        let help = if self.settings.is_some() {
            "Esc back to the diff".to_string()
        } else if let Some(hidden) = self.filter_hides() {
            // With no footer, the row says what the filter hides, and how
            // to clear it where Esc does.
            if self.focus == Focus::List {
                format!("{hidden} hidden · esc clears")
            } else {
                format!("{hidden} hidden")
            }
        } else if self.filtering {
            // No box key while ? is a letter of the filter.
            "↑↓ move · Enter keep · Esc clear".to_string()
        } else if self.opts.easy && self.opts.key_help {
            // The keys of where the keys are: in a side and the column a
            // reader's, F1 the box where ? is Vim's search and E Vim's too.
            let mut help = match self.keys_at() {
                Where::Side | Where::Column => {
                    "↑↓ move · Enter menu · m view actions · R refresh · F1 every key".to_string()
                }
                Where::List | Where::Outline => {
                    "↑↓ choose a file · Enter open it · E widen · R refresh · ? every key"
                        .to_string()
                }
            };
            if self.opts.alone {
                help.push_str(" · M-m settings");
            }
            help.push_str(" · q close");
            help
        } else if self.opts.alone {
            "M-m settings".to_string()
        } else {
            return;
        };
        Self::put(
            buf,
            x + 1,
            y,
            right.saturating_sub(x + 1),
            &help,
            self.faint(),
        );
    }
}

/// Text cut to `cols` columns from its start, an ellipsis in place of what
/// went, so its end stays.
fn cut_left(text: &str, cols: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if width(text) <= cols {
        return text.to_string();
    }
    if cols == 0 {
        return String::new();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut used = 0;
    for g in text.graphemes(true).rev() {
        let w = width(g);
        if used + w > cols - 1 {
            break;
        }
        kept.push(g);
        used += w;
    }
    kept.reverse();
    format!("…{}", kept.concat())
}

#[cfg(test)]
mod tests {
    use super::cut_left;

    #[test]
    fn a_path_cut_from_its_start_keeps_the_folders_nearest_its_name() {
        assert_eq!(cut_left("src/components/alpha/", 8), "…/alpha/");
        assert_eq!(cut_left("src/", 8), "src/");
    }
}

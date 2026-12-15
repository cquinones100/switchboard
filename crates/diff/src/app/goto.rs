//! `gd` and `gr`, in the file view and the Story view's column: the name
//! under the cursor, where a file of the diff defines it and where the
//! diff's files use it. Each file is read on the side its change shows (the
//! new, or the old for a file the change deletes), every file of the diff
//! at once, off the screen's thread, the first time either key asks, since
//! the diff reads a file only as it is shown; the definitions come from its
//! grammar (`switchboard_highlight::definitions`), the uses are its whole
//! words. One place goes there, several open a picker (`ui`'s menu, `/`
//! searching it), and the jump goes on the back-and-forward trail
//! (trail.rs), which Ctrl-O goes back along.

use std::path::PathBuf;

use switchboard_highlight::{Def, definitions};
use switchboard_ui::draw::width;
use switchboard_ui::{Menu, MenuOption};

use super::reading::Does;
use super::{App, Cell, Focus, Line, Msg};
use crate::git;
use crate::sides;

/// A file of the diff as `gd` and `gr` read it: its key (`Entry::key`),
/// its path, whether its lines are the new side's, its lines and what it
/// defines.
#[derive(Clone, Debug)]
pub struct Source {
    key: String,
    path: String,
    new_side: bool,
    lines: Vec<String>,
    defs: Vec<Def>,
}

/// A place in a file of the diff: a line (from 0) and a byte of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    key: String,
    path: String,
    new_side: bool,
    line: usize,
    col: usize,
    text: String,
    /// In the Story view's column, which use of the name on its line the
    /// cursor is on, counted from the line's end (a row side by side shows
    /// the old side before the new), the byte being unknown there.
    from_end: Option<usize>,
}

/// A file to read: its key, path, commit and side, and its text if
/// already read.
type ToRead = (String, String, String, bool, Option<String>);

/// Which key asked, for the name it was on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Definition(String),
    Uses(String, Option<Spot>),
}

/// Whether a character is part of a name.
fn named(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The name around byte `at` of `line`, and its first byte.
fn name_at(line: &str, at: usize) -> Option<(String, usize)> {
    let at = at.min(line.len());
    let start = line[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| named(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = line[at..]
        .char_indices()
        .find(|(_, c)| !named(*c))
        .map_or(line.len(), |(i, _)| at + i);
    let name = &line[start..end];
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| (name.to_string(), start))
}

/// Each byte `name` starts at in `line` as a whole word.
fn words_in(line: &str, name: &str) -> Vec<usize> {
    line.match_indices(name)
        .filter(|(i, _)| {
            let before = line[..*i].chars().next_back().is_none_or(|c| !named(c));
            let after = line[i + name.len()..]
                .chars()
                .next()
                .is_none_or(|c| !named(c));
            before && after
        })
        .map(|(i, _)| i)
        .collect()
}

/// Whether a use found (`s`) is the one under the cursor (`h`): the same
/// place on the same side, or in the Story view's column the same use of
/// the name counted from the line's end.
fn is_here(h: &Spot, s: &Spot, name: &str) -> bool {
    if h.path != s.path || h.new_side != s.new_side || h.line != s.line {
        return false;
    }
    match h.from_end {
        None => h.col == s.col,
        Some(n) => {
            let uses = words_in(&s.text, name);
            uses.len()
                .checked_sub(n + 1)
                .is_some_and(|i| uses[i] == s.col)
        }
    }
}

/// The byte of `line` at display column `col`, its end past it.
fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices()
        .find(|(i, _)| width(&line[..*i]) >= col)
        .map_or(line.len(), |(i, _)| i)
}

/// Every file of the diff read as `Source`s, on the thread this runs on:
/// each its key, path, commit and side, and its text where the diff has
/// already read it.
fn read_sources(top: PathBuf, files: Vec<ToRead>) -> Vec<Source> {
    files
        .into_iter()
        .filter_map(|(key, path, commit, new_side, text)| {
            let text = text.or_else(|| git::text_at(&top, &commit, &path))?;
            let lines = sides::lines_of(&text);
            let defs = definitions(&path, &lines);
            Some(Source {
                key,
                path,
                new_side,
                lines,
                defs,
            })
        })
        .collect()
}

impl App {
    /// `gd` (`definition`) or `gr` on the name under the cursor.
    pub(super) fn go_to_name(&mut self, definition: bool) {
        let Some((name, here)) = self.name_under_cursor() else {
            return self.say("No name under the cursor");
        };
        let ask = if definition {
            Ask::Definition(name)
        } else {
            Ask::Uses(name, here)
        };
        if self.sources.is_some() {
            return self.answer(ask);
        }
        let first = self.asked.is_none();
        self.asked = Some(ask);
        if first {
            self.read_all_files();
        }
        self.say("Reading the diff's files…");
    }

    /// The diff's files read off the screen's thread, each on the side
    /// its change shows, in reading order.
    fn read_all_files(&mut self) {
        let Some(change) = &self.change else {
            return;
        };
        let mut order: Vec<usize> = self.order.clone();
        order.extend((0..change.entries.len()).filter(|i| !self.order.contains(i)));
        let mut seen = std::collections::HashSet::new();
        let files: Vec<ToRead> = order
            .into_iter()
            .filter_map(|i| change.entries.get(i))
            .filter(|e| !e.binary && seen.insert(e.path.clone()))
            .map(|e| {
                let (left, right) = change.sides(e);
                let (path, commit, new_side) = if e.status == 'D' {
                    (e.old().to_string(), left, false)
                } else {
                    (e.path.clone(), right, true)
                };
                let text = self
                    .texts
                    .get(&(commit.clone(), path.clone()))
                    .cloned()
                    .flatten();
                (e.key(), path, commit, new_side, text)
            })
            .collect();
        let (top, tx, reading) = (change.top.clone(), self.tx.clone(), self.sources_read);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Sources(reading, read_sources(top, files)));
        });
    }

    /// The diff's files read, for the reading of the change they were
    /// asked in: what gd or gr asked answered.
    pub(super) fn take_sources(&mut self, reading: u64, sources: Vec<Source>) {
        if reading != self.sources_read {
            return;
        }
        self.sources = Some(sources);
        if self
            .message
            .as_ref()
            .is_some_and(|(m, _)| m == "Reading the diff's files…")
        {
            self.message = None;
        }
        // Answered only while nothing else has the keys: a box, the list's
        // filter or the search line opened while the files were read keeps them.
        self.answer_held();
    }

    /// What gd or gr asked answered, once the files are read and nothing
    /// else has the keys; held until then, through the keys typed meanwhile.
    pub(super) fn answer_held(&mut self) {
        let free = self.prompt.is_none()
            && !self.filtering
            && self.menu.is_none()
            && self.settings.is_none()
            && self.history.is_none();
        if free
            && self.sources.is_some()
            && let Some(ask) = self.asked.take()
        {
            self.answer(ask);
            // Kept on the trail already, after the key or click's own.
            self.jumped = false;
        }
    }

    /// The files read for gd and gr forgotten, once the change is read
    /// again.
    pub(super) fn forget_sources(&mut self) {
        self.sources = None;
        self.asked = None;
        self.sources_read += 1;
    }

    fn answer(&mut self, ask: Ask) {
        let sources = self.sources.clone().unwrap_or_default();
        let spot = |s: &Source, line: usize, col: usize| Spot {
            key: s.key.clone(),
            path: s.path.clone(),
            new_side: s.new_side,
            line,
            col,
            text: s.lines.get(line).cloned().unwrap_or_default(),
            from_end: None,
        };
        match ask {
            Ask::Definition(name) => {
                let found: Vec<Spot> = sources
                    .iter()
                    .flat_map(|s| {
                        s.defs
                            .iter()
                            .filter(|d| d.name == name)
                            .map(|d| spot(s, d.line, d.col))
                    })
                    .collect();
                match found.len() {
                    0 => self.say(format!("{name} isn't defined in this diff")),
                    1 => self.jump_to_spot(&found[0]),
                    _ => self.pick(format!("Definitions of {name}"), found),
                }
            }
            Ask::Uses(name, here) => {
                let found: Vec<Spot> = sources
                    .iter()
                    .flat_map(|s| {
                        let name = &name;
                        s.lines.iter().enumerate().flat_map(move |(i, l)| {
                            words_in(l, name).into_iter().map(move |c| (s, i, c))
                        })
                    })
                    .map(|(s, i, c)| spot(s, i, c))
                    .filter(|s| here.as_ref().is_none_or(|h| !is_here(h, s, &name)))
                    .collect();
                if found.is_empty() {
                    self.say(format!("No other uses of {name} in this diff"));
                } else {
                    self.pick(format!("Uses of {name}"), found);
                }
            }
        }
    }

    /// A picker of places, `path:line` and the line's text, Enter going
    /// there.
    fn pick(&mut self, title: String, spots: Vec<Spot>) {
        self.pending = None;
        self.selection = None;
        self.count = None;
        let options = spots
            .iter()
            .map(|s| MenuOption::new(format!("{}:{}  {}", s.path, s.line + 1, s.text.trim())))
            .collect();
        let choices = (0..spots.len()).map(super::own::Choice::Go).collect();
        self.picks = spots;
        self.open_box(Menu::new(&title, options), choices);
    }

    /// A pick from gd's or gr's picker gone to.
    pub(super) fn go_to_pick(&mut self, i: usize) {
        if let Some(spot) = self.picks.get(i).cloned() {
            self.jump_to_spot(&spot);
        }
    }

    /// The name under the cursor, in the file view or the Story view's
    /// column, and where it is (for gr to leave out), where that is known.
    pub(super) fn name_under_cursor(&mut self) -> Option<(String, Option<Spot>)> {
        if self.on_story() {
            let row = self.row_at_cur()?;
            let text = self.column_text(self.reader.cur);
            let (name, start) = name_at(&text, byte_at(&text, self.reader.col))?;
            let uses = words_in(&text, &name);
            let from_end = uses.iter().rev().position(|&b| b == start);
            // A line too long for the column goes on over several rows,
            // where the cursor's use can't be told from the others.
            let cols = self.column_cols();
            let wrapped = {
                let cur = self.reader.cur;
                let rows = self.column(cols);
                let same = |i: Option<usize>| {
                    i.and_then(|i| rows.get(i))
                        .is_some_and(|r| r.does == row.does)
                };
                same(cur.checked_sub(1)) || same(Some(cur + 1))
            };
            if wrapped {
                return Some((name, None));
            }
            let here = match row.does {
                Does::Change { path, new, old, .. } => {
                    let (line, new_side) = match (new, old) {
                        (Some(n), _) => (n, true),
                        (None, Some(o)) => (o, false),
                        _ => return Some((name, None)),
                    };
                    Some(Spot {
                        key: String::new(),
                        path,
                        new_side,
                        line: line.saturating_sub(1),
                        col: 0,
                        text: String::new(),
                        from_end,
                    })
                }
                _ => None,
            };
            return Some((name, here));
        }
        if self.focus == Focus::List {
            return None;
        }
        let new_side = self.focus == Focus::New;
        let lines = self.screen_lines().to_vec();
        let Some(Line::Pair { old, new, .. }) = lines.get(self.cur) else {
            let text = self.side_text(new_side).get(self.cur).cloned()?;
            return name_at(&text, byte_at(&text, self.col)).map(|(n, _)| (n, None));
        };
        let Cell::Text { line, range } = (if new_side { new } else { old }) else {
            return None;
        };
        let entry = self.current()?.clone();
        let sides = self.files.get(&entry.key())?;
        let full = if new_side { &sides.new } else { &sides.old }.get(*line)?;
        let piece = &full[range.clone()];
        let (name, start) = name_at(full, range.start + byte_at(piece, self.col))?;
        let path = if new_side {
            entry.path.clone()
        } else {
            entry.old().to_string()
        };
        let here = Spot {
            key: entry.key(),
            path,
            new_side,
            line: *line,
            col: start,
            text: String::new(),
            from_end: None,
        };
        Some((name, Some(here)))
    }

    /// The cursor on a place of a file of the diff, as a jump the trail
    /// keeps: in the Story view's column where a change there shows its
    /// line, else in the files.
    fn jump_to_spot(&mut self, spot: &Spot) {
        self.trail_jump();
        if self.on_story() && self.story_line_to(spot) {
            return;
        }
        if self.mode != super::Mode::Diff {
            self.files_place = Some(self.place());
        }
        let shown = |app: &App| {
            app.order
                .iter()
                .position(|&i| app.entries().get(i).is_some_and(|e| e.key() == spot.key))
        };
        let at = match shown(self) {
            Some(at) if self.mode == super::Mode::Diff => Some(at),
            _ => {
                self.whole_files();
                shown(self)
            }
        };
        let Some(at) = at else {
            return self.say(format!("{} isn't among the files listed", spot.path));
        };
        self.moved = true;
        self.focus = Focus::List;
        self.show_at(at);
        let one = (spot.line + 1, 1);
        let found = if spot.new_side {
            self.at_line(one, (0, 0))
        } else {
            self.at_line((0, 0), one)
        };
        if !found {
            return self.say(format!("Couldn't show {}:{}", spot.path, spot.line + 1));
        }
        self.focus = if spot.new_side || self.side_widths().0 == 0 {
            self.main_side()
        } else {
            Focus::Old
        };
        // The line's piece holding the name, where a long line wraps.
        let lines = self.screen_lines().to_vec();
        let new_side = self.focus == Focus::New;
        while let Some(Line::Pair { old, new, .. }) = lines.get(self.cur + 1)
            && let Cell::Text { line, range } = if new_side { new } else { old }
            && *line == spot.line
            && range.start <= spot.col
        {
            self.cur += 1;
        }
        if let Some(Line::Pair { old, new, .. }) = lines.get(self.cur)
            && let Cell::Text { range, .. } = if new_side { new } else { old }
        {
            let from = range.start.min(spot.col);
            self.col = width(spot.text.get(from..spot.col).unwrap_or_default());
        }
        self.keep_cursor();
    }

    /// The column's cursor on the line of a change that shows `spot`, in
    /// the chapter holding it; whether one does.
    fn story_line_to(&mut self, spot: &Spot) -> bool {
        let line = Some(spot.line + 1);
        let found = self.open_line(|r| {
            matches!(&r.does, Does::Change { path, new, old, .. }
                if *path == spot.path && if spot.new_side { *new == line } else { new.is_none() && *old == line })
        });
        if !found {
            return false;
        }
        self.focus = Focus::New;
        let text = self.column_text(self.reader.cur);
        let name_col = name_at(&spot.text, spot.col)
            .and_then(|(name, _)| words_in(&text, &name).first().copied());
        self.reader.col = name_col.map_or(0, |b| width(&text[..b]));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_around_the_cursor_and_its_whole_words_only() {
        assert_eq!(name_at("let x = limit(3);", 9), Some(("limit".into(), 8)));
        assert_eq!(name_at("a + b", 2), None);
        assert_eq!(
            words_in("limit(limits, a_limit, limit)", "limit"),
            vec![0, 23]
        );
    }

    #[test]
    fn a_jump_opens_the_chapter_holding_its_target_at_its_line() {
        use crate::app::tests::{press, screen, story_app};
        let mut app = story_app();
        app.resize(120, 12);
        app.go_to_section(2);
        app.focus = Focus::New;
        // As gd and a pick from gr go, to store_outline where it is defined.
        app.jump_to_spot(&Spot {
            key: String::new(),
            path: "src/store.rs".into(),
            new_side: true,
            line: 0,
            col: 7,
            text: "pub fn store_outline(zip: &str) {".into(),
            from_end: None,
        });
        assert_eq!(app.section(), 4);
        let line = app.column_text(app.reader.cur);
        assert!(line.contains("pub fn store_outline"), "{line}");
        let shown = screen(&mut app);
        assert!(shown.iter().any(|l| l.contains("pub fn store_outline")));
        press(&mut app, "H");
        assert_eq!(app.section(), 2);
    }
}

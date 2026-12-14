//! The file's sides read with the shared Vim (`switchboard_vim`), read-only,
//! and with only the keys a reader uses (`reader_takes`): its motions,
//! counts, search and `y` over the shown file's screen lines on the side
//! with the focus. Insert, Replace and the command line, marks, registers,
//! macros, `.`, `p` and every key that edits are left out and do nothing,
//! the diff being for reading a change; `m` is the view's menu. The
//! diff's own keys come first: the table's (actions.rs: `{` `}` `[` `]`,
//! `^]`, `m`, `R`, `c`, `q`...), the pairs `gd`, `gr` and the folds'
//! `z`, `y` on a selection, `v` and `V`, Left and Right, Enter, Ctrl-E
//! and Ctrl-Y.
//!
//! The Story view's column reads with a Vim of its own the same way, over
//! the column's lines (`story_vim_keys`). `/` and `?` open the shared
//! prompt (`switchboard_vim::Prompt`) on the message line, searching the
//! text with the cursor: the shown file's side, or the column.

use switchboard_ui::draw::width;
use switchboard_ui::input::{Key, KeyCode as KC};
use switchboard_ui::kit::nav::{self, Move};
use switchboard_vim::{Editor, Effect, Mode, Prompt, Text, Typed};

use super::{Act, App, Cell, Focus, Line};

impl App {
    /// The shown file's screen lines on one side, as Vim reads them: a
    /// pair's piece of its line, a gap or a fold empty, a card or an "also
    /// in" line its words.
    pub(super) fn side_text(&mut self, new_side: bool) -> Vec<String> {
        let lines = self.screen_lines().to_vec();
        let Some(sides) = self.current().and_then(|e| self.files.get(&e.key())) else {
            return Vec::new();
        };
        let side = if new_side { &sides.new } else { &sides.old };
        let text = |l: &Line| match l {
            Line::Pair { old, new, .. } => match if new_side { new } else { old } {
                Cell::Text { line, range } => side[*line][range.clone()].to_string(),
                Cell::Gap => String::new(),
            },
            Line::Fold { .. } => String::new(),
            Line::Card(spans) => spans.iter().map(|s| s.content.as_ref()).collect(),
        };
        lines.iter().map(text).collect()
    }

    /// Whether the side with the focus has a Vim command half typed (`y`
    /// waiting for its motion), which takes the next key whatever it is.
    pub(super) fn vim_waiting(&self) -> bool {
        let vim = if self.on_story() {
            &self.story_vim
        } else {
            &self.vim
        };
        self.focus != Focus::List && vim.pending()
    }

    /// A key typed on the open prompt: Enter searches with the Vim it was
    /// opened from.
    pub(super) fn prompt_key(&mut self, key: &crossterm::event::KeyEvent) -> Act {
        let (Some((prompt, _)), Some(key)) = (self.prompt.as_mut(), Key::of_crossterm(key)) else {
            return Act::Same;
        };
        match prompt.key(key) {
            Typed::Open => {}
            Typed::Closed => self.prompt = None,
            Typed::Run => {
                if let Some((prompt, story)) = self.prompt.take() {
                    return if story {
                        self.story_vim_run(None, |vim| prompt.run(vim))
                    } else {
                        self.vim_run(None, None, |vim| prompt.run(vim))
                    };
                }
            }
        }
        Act::Redraw
    }

    /// The Story view's column: `keys` with the count typed before them,
    /// on the column's lines, the cursor where Vim takes it.
    pub(super) fn story_vim_keys(&mut self, keys: &[Key], count: Option<usize>) -> Act {
        self.story_vim_run(count, |vim| keys.iter().for_each(|k| vim.key(*k)))
    }

    fn story_vim_run(&mut self, count: Option<usize>, keys: impl FnOnce(&mut Editor)) -> Act {
        let text = self.column_lines();
        let Some(last) = text.len().checked_sub(1) else {
            return Act::Same;
        };
        let row = self.reader.cur.min(last);
        let byte = byte_at(&text[row], self.reader.col);
        let text = Text::from_lines(&text);
        if self.story_vim.doc.text != text {
            self.story_vim.change_outside(|doc| doc.text = text);
        }
        if (row, byte) != (self.story_vim.row(), self.story_vim.col()) {
            self.story_vim.go_to(row, byte);
        }
        // The screen as Vim's H, M and L see it starts under the pinned rows.
        let pinned = self.pinned_rows();
        self.story_vim.top = self.reader.top + pinned;
        self.story_vim.height = usize::from(self.column_rect().height)
            .saturating_sub(pinned)
            .max(1);
        self.story_vim.begin();
        if let Some(count) = count {
            count
                .to_string()
                .chars()
                .for_each(|d| self.story_vim.key(ch(d)));
        }
        keys(&mut self.story_vim);
        self.story_vim.end();
        let mut yanked = None;
        for effect in self.story_vim.effects() {
            match effect {
                Effect::Message(words) => self.say(words),
                Effect::Prompt(c) => self.prompt = Some((Prompt::new(c), true)),
                Effect::Copy(text) => yanked = Some(text),
                _ => {}
            }
        }
        // The column's own v selects its lines.
        if matches!(self.story_vim.mode, Mode::Visual { .. }) {
            self.story_vim.leave_visual();
        }
        self.story_vim.center = false;
        let (to, byte) = (self.story_vim.row(), self.story_vim.col());
        let line = self.story_vim.line();
        self.reader.cur = to;
        self.reader.col = width(&line[..byte.min(line.len())]);
        self.follow_column();
        if let Some(text) = yanked {
            let linewise = self.story_vim.register.linewise;
            self.copy_yanked(&text, linewise, true);
        }
        Act::Redraw
    }

    /// A screen of the shown file from the list (Ctrl-F, Ctrl-B and the
    /// page keys), moved on its side as there, the list keeping the keys.
    pub(super) fn page_from_list(&mut self, key: &crossterm::event::KeyEvent) -> Act {
        let Some(key) = Key::of_crossterm(key) else {
            return Act::Same;
        };
        self.focus = self.main_side();
        let act = self.vim_keys(&[key], None);
        self.focus = Focus::List;
        act
    }

    /// `keys` on the side with the focus, with the count typed before them: the cursor goes
    /// where Vim takes it and the view follows.
    pub(super) fn vim_keys(&mut self, keys: &[Key], count: Option<usize>) -> Act {
        self.vim_run(count, keys.last().copied(), |vim| {
            keys.iter().for_each(|k| vim.key(*k))
        })
    }

    /// What `keys` does to the side with the focus's Vim, `last` the key
    /// typed last, if one was.
    fn vim_run(
        &mut self,
        count: Option<usize>,
        last_key: Option<Key>,
        keys: impl FnOnce(&mut Editor),
    ) -> Act {
        let text = self.side_text(self.focus == Focus::New);
        let Some(last) = text.len().checked_sub(1) else {
            return Act::Same;
        };
        let at_end = self.cur >= last && self.at + 1 < self.order.len();
        let row = self.cur.min(last);
        let byte = byte_at(&text[row], self.col);
        let text = Text::from_lines(&text);
        if self.vim.doc.text != text {
            self.vim.change_outside(|doc| doc.text = text);
        }
        // Re-seated only where the diff moved the cursor itself, so Vim
        // keeps the column j and k aim for.
        if (row, byte) != (self.vim.row(), self.vim.col()) {
            self.vim.go_to(row, byte);
        }
        self.vim.top = if self.view == self.at { self.top } else { 0 };
        self.vim.height = self.body_height().max(1);
        self.vim.begin();
        if let Some(count) = count {
            count.to_string().chars().for_each(|d| self.vim.key(ch(d)));
        }
        keys(&mut self.vim);
        self.vim.end();
        let mut yanked = None;
        for effect in self.vim.effects() {
            match effect {
                Effect::Message(words) => self.say(words),
                Effect::Prompt(c) => self.prompt = Some((Prompt::new(c), false)),
                Effect::Copy(text) => yanked = Some(text),
                _ => {}
            }
        }
        // The diff's own `v` selects; Vim's would show nowhere.
        if matches!(self.vim.mode, Mode::Visual { .. }) {
            self.vim.leave_visual();
        }
        self.vim.center = false;
        let (to, byte) = (self.vim.row(), self.vim.col());
        let line = self.vim.line();
        let down = last_key.is_some_and(|k| {
            let pages = matches!(k.code, KC::PageDown)
                || k.mods.ctrl && matches!(k.code, KC::Char('d' | 'f'));
            pages || nav::step(k) == Some(Move::Down)
        });
        if down && to == row && at_end && !self.said_end {
            self.said_end = true;
            let path = self.current().map(|e| e.path.clone()).unwrap_or_default();
            let name = path.rsplit('/').next().unwrap_or_default();
            self.say(format!("End of {name} · esc, then ↓ for the next file"));
        }
        self.adrift = false;
        self.cur = to;
        self.col = width(&line[..byte.min(line.len())]);
        self.moved = true;
        self.keep_cursor();
        if let Some(text) = yanked {
            let linewise = self.vim.register.linewise;
            self.copy_yanked(&text, linewise, false);
        }
        Act::Redraw
    }

    /// A `y` waiting for its motion forgotten, as a click or a menu
    /// takes the cursor elsewhere.
    pub(super) fn drop_pending_yank(&mut self) {
        for vim in [&mut self.vim, &mut self.story_vim] {
            if vim.pending() {
                vim.key(Key::plain(KC::Esc));
            }
        }
    }

    /// A yank copied as `v` and `y` copy: a linewise one (`yy`, `yj`) the
    /// lines its screen lines cover, from the cursor's down, as the file
    /// has them (a wrapped line whole, a tab a tab) or the column's
    /// lines copy; any other its text.
    fn copy_yanked(&mut self, text: &str, linewise: bool, story: bool) {
        if !linewise {
            return self.copy_text(text);
        }
        let n = text.lines().count().max(1);
        if story {
            self.reader.visual = Some(self.reader.cur + n - 1);
            self.copy_reading();
        } else {
            // Only the rows holding a line of this side (not a fold, nor
            // the gap facing the other side's line).
            let new_side = self.focus == Focus::New;
            let lines = self.screen_lines().to_vec();
            let holds = |r: &usize| {
                matches!(lines.get(*r), Some(Line::Pair { old, new, .. })
                    if matches!(if new_side { new } else { old }, Cell::Text { .. }))
            };
            let rows: Vec<usize> = (self.cur..self.cur + n).filter(holds).collect();
            let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else {
                return self.copy_text(text.trim_end_matches('\n'));
            };
            let cur = self.cur;
            self.cur = first;
            self.visual = Some(last);
            self.copy_visual();
            self.cur = cur;
            // Lines it can't map to the file's (a binary file's card): Vim's
            // text, and no selection left behind.
            if self.visual.take().is_some() {
                self.copy_text(text.trim_end_matches('\n'));
            }
        }
    }
}

/// The byte of `line` at display column `col`, its end past it.
fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices()
        .find(|(i, _)| width(&line[..*i]) >= col)
        .map_or(line.len(), |(i, _)| i)
}

/// A reader's Vim: read-only, its yanks (`yy`, `y` with a motion)
/// copied as the diff copies.
pub(super) fn reader() -> Editor {
    let mut vim = Editor::reader(Text::default());
    vim.clipboard = true;
    vim
}

/// Whether a reader's Vim takes `key` as the first of a command: moving
/// (`h j k l`, `w b e` and their WORD forms, `0 ^ $`, `G`, `M`, `%`, `{ }`
/// where no views take them, the screen's Ctrl keys, the arrows and the
/// page keys), searching (`/ ? n N * #`) and `y`, which waits for its
/// motion. The diff takes `gg`, `H`, `L`, `v`, `V` and the rest of its own
/// keys before Vim sees them; any other key is left out and does nothing.
pub(super) fn reader_takes(key: &Key) -> bool {
    if key.mods.alt {
        return false;
    }
    match key.code {
        KC::Char(c) if key.mods.ctrl => matches!(c, 'd' | 'u' | 'f' | 'b' | 'e' | 'y'),
        KC::Char(c) => "hjklwbeWBE0^$GM%{}/?nN*#y".contains(c),
        KC::Left | KC::Right | KC::Up | KC::Down => true,
        KC::PageUp | KC::PageDown | KC::Home | KC::End => true,
        _ => false,
    }
}

/// A character typed alone, as the shared Vim's keys name it.
pub(super) fn ch(c: char) -> Key {
    Key::plain(KC::Char(c))
}

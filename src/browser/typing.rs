//! The address bar's text while it is edited: one line in the shared Vim
//! editor (`switchboard_vim`), so its motions, operators, Visual mode,
//! registers and undo work there as they do in Notes and the diff, kept
//! here to the one line an address is.
//!
//! An edit starts in Insert mode with the whole address chosen, so what is
//! typed or pasted replaces it, as a browser's address bar does; Esc goes
//! to Normal mode (`cc`, `S`, `ciW`, `V` and the rest), and Esc there gives
//! the keys back to the page. Enter, Tab and the clicks are the header's.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use switchboard_vim::{Editor, Effect, Mode, Text};

use crate::mux::input::Key;
use crate::ui::field::Field;

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Changed,
    /// The cursor moved, or the mode or what is chosen changed.
    Moved,
    Same,
    /// Esc in Normal mode: done editing.
    Leave,
}

pub struct Typing {
    vim: Editor,
    /// Whether the address it started with is still chosen whole, so the
    /// first character typed or pasted replaces it.
    pub fresh: bool,
}

impl std::fmt::Debug for Typing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Typing")
            .field("text", &self.text())
            .field("mode", &self.vim.mode)
            .field("fresh", &self.fresh)
            .finish()
    }
}

impl Clone for Typing {
    fn clone(&self) -> Typing {
        let mut copy = Typing::new(&self.text());
        copy.fresh = self.fresh;
        copy
    }
}

impl Typing {
    /// Typing at the end of `text`, all of it chosen.
    pub fn new(text: &str) -> Typing {
        let mut vim = Editor::new(Text::from_lines(&[text]));
        vim.clipboard = true;
        vim.paste_from = crate::platform::paste;
        vim.insert_at(text.len());
        Typing {
            vim,
            fresh: !text.is_empty(),
        }
    }

    pub fn text(&self) -> String {
        self.vim.doc.line(0)
    }

    fn state(&self) -> (String, usize, Mode, Option<(usize, usize)>) {
        let chosen = self.vim.selection().map(|s| (s.start.1, s.end.1));
        (self.text(), self.vim.col(), self.vim.mode, chosen)
    }

    /// The mode's name, for the keys line.
    pub fn mode(&self) -> &'static str {
        match self.vim.mode {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual { line: true, .. } => "VISUAL LINE",
            Mode::Visual { block: true, .. } => "VISUAL BLOCK",
            Mode::Visual { .. } => "VISUAL",
        }
    }

    pub fn is_typing(&self) -> bool {
        self.vim.is_typing()
    }

    pub fn is_visual(&self) -> bool {
        matches!(self.vim.mode, Mode::Visual { .. })
    }

    /// A key, but Enter and Tab, which are the header's.
    pub fn key(&mut self, key: KeyEvent) -> Did {
        let Some(k) = Key::of_crossterm(&key) else {
            return Did::Same;
        };
        if key.code == KeyCode::Esc && self.vim.idle() {
            return Did::Leave;
        }
        let before = self.state();
        let types = self.vim.is_typing()
            && matches!(key.code, KeyCode::Char(_))
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let was_fresh = std::mem::take(&mut self.fresh);
        if was_fresh && types {
            self.clear();
        }
        self.vim.begin();
        self.vim.key(k);
        self.vim.end();
        self.one_line();
        for effect in self.vim.effects() {
            // A yank or a delete reaches the clipboard; a prompt (`/`, `:`)
            // has no line to be typed on here, so none opens.
            if let Effect::Copy(text) = effect {
                let _ = crate::platform::copy(&text);
            }
        }
        let after = self.state();
        if after.0 != before.0 {
            Did::Changed
        } else if after != before {
            Did::Moved
        } else {
            // A key nothing came of keeps the address chosen.
            self.fresh = was_fresh;
            Did::Same
        }
    }

    fn clear(&mut self) {
        self.vim.begin_any();
        self.vim.doc.set_line(0, "");
        self.vim.doc.col = 0;
    }

    /// Text pasted: in place of the address while it is chosen whole, of
    /// what Visual mode chose, else at the cursor.
    pub fn paste(&mut self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if std::mem::take(&mut self.fresh) {
            self.clear();
        } else if self.is_visual() {
            self.vim.cut_to_type();
        }
        self.vim.begin_any();
        self.vim.paste_text(&text);
        self.vim.end();
        self.one_line();
    }

    /// A click at column `col` of the row drawn `room` columns wide.
    pub fn click(&mut self, room: usize, col: usize) {
        let mut field = self.field();
        field.click_one_row(room, col);
        self.fresh = false;
        self.vim.go_to(0, field.cursor());
        self.vim.clamp();
    }

    /// The line as the kit's input atom draws it, the cursor where Vim's
    /// is.
    pub fn field(&self) -> Field {
        let mut field = Field::new().with_text(self.text());
        field.set_cursor(self.vim.col());
        field
    }

    /// The bytes drawn chosen: all of it while fresh, else Visual mode's.
    pub fn chosen(&self) -> std::ops::Range<usize> {
        if self.fresh {
            return 0..self.text().len();
        }
        match self.vim.selection() {
            Some(s) if s.linewise => 0..self.text().len(),
            Some(s) => s.start.1..s.end.1,
            None => 0..0,
        }
    }

    /// A key that broke the line (`o`, a put of whole lines, Enter typed
    /// some other way) joins it back: an address is one line.
    fn one_line(&mut self) {
        if self.vim.doc.text.len() <= 1 {
            return;
        }
        let row = self.vim.row();
        let before: usize = (0..row).map(|r| self.vim.doc.line(r).len()).sum();
        let joined: String = self.vim.doc.text.lines().concat();
        self.vim.doc.text = Text::from_lines(&[joined]);
        self.vim.doc.row = 0;
        self.vim.doc.col += before;
        self.vim.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(t: &mut Typing, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            };
            t.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
    }

    #[test]
    fn typing_replaces_the_address_chosen_whole() {
        let mut t = Typing::new("https://example.com/");
        assert_eq!(t.chosen(), 0..20);
        press(&mut t, "rust");
        assert_eq!(t.text(), "rust");
        assert!(!t.fresh);
    }

    #[test]
    fn esc_goes_to_normal_mode_and_esc_there_leaves() {
        let mut t = Typing::new("https://example.com/");
        assert_eq!(
            t.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Did::Moved
        );
        assert_eq!(t.mode(), "NORMAL");
        assert_eq!(t.text(), "https://example.com/", "Esc keeps the address");
        assert_eq!(
            t.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Did::Leave
        );
    }

    #[test]
    fn normal_mode_replaces_the_whole_address_or_a_word() {
        let mut t = Typing::new("https://example.com/a");
        press(&mut t, "\x1bccdocs.rs");
        assert_eq!(t.text(), "docs.rs");
        press(&mut t, "\x1b0cwcrates");
        assert_eq!(t.text(), "crates.rs");
        press(&mut t, "\x1bu");
        assert_eq!(t.text(), "docs.rs", "u undoes");
    }

    #[test]
    fn visual_mode_chooses_and_a_paste_replaces_it() {
        let mut t = Typing::new("https://example.com/a");
        press(&mut t, "\x1b0vt:");
        assert_eq!(t.chosen(), 0..5);
        t.paste("http");
        assert_eq!(t.text(), "http://example.com/a");
    }

    #[test]
    fn a_key_that_would_break_the_line_keeps_it_one() {
        let mut t = Typing::new("example.com");
        press(&mut t, "\x1boa");
        assert_eq!(t.text(), "example.coma");
    }
}

//! The line Vim types a search or an Ex command on: `/`, `?` or `:` and
//! what is typed after it, which an app opens on `Effect::Prompt` and
//! draws on its message line. One prompt for every reader of the shared
//! Vim (the code viewer and the diff), as a mode is kept here once. It
//! moved here from the code viewer (src/code/view.rs) unchanged.

use switchboard_ui::input::{Key, KeyCode};

use crate::doc::Note;
use crate::editor::Editor;

/// `/`, `?` or `:` and what is typed after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub kind: char,
    pub typed: String,
}

/// What a key did to the prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Still open.
    Open,
    /// Closed with nothing run: Esc, Ctrl-C, Backspace on an empty line.
    Closed,
    /// Enter: the line to run.
    Run,
}

impl Prompt {
    pub fn new(kind: char) -> Prompt {
        Prompt {
            kind,
            typed: String::new(),
        }
    }

    /// A key typed on the line.
    pub fn key(&mut self, key: Key) -> Typed {
        match key.code {
            KeyCode::Esc => Typed::Closed,
            KeyCode::Char('c') if key.mods.ctrl => Typed::Closed,
            KeyCode::Backspace if self.typed.is_empty() => Typed::Closed,
            KeyCode::Backspace => {
                self.typed.pop();
                Typed::Open
            }
            KeyCode::Char('u') if key.mods.ctrl => {
                self.typed.clear();
                Typed::Open
            }
            KeyCode::Char(c) if !key.mods.ctrl && !key.mods.alt => {
                self.typed.push(c);
                Typed::Open
            }
            KeyCode::Enter => Typed::Run,
            _ => Typed::Open,
        }
    }

    /// The line as the message line shows it.
    pub fn line(&self) -> String {
        format!("{}{}", self.kind, self.typed)
    }

    /// The line run in `editor`: an Ex command, or a search forward (`/`)
    /// or back (`?`); the prompt is done either way.
    pub fn run<N: Note>(&self, editor: &mut Editor<N>) {
        match self.kind {
            ':' => editor.ex(&self.typed),
            _ => editor.search_for(&self.typed, self.kind == '/'),
        }
        editor.prompt_done();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Effect;
    use crate::text::Text;
    use switchboard_ui::input::Mods;

    fn ch(c: char) -> Key {
        Key::plain(KeyCode::Char(c))
    }

    fn ctrl(c: char) -> Key {
        Key {
            code: KeyCode::Char(c),
            mods: Mods {
                ctrl: true,
                ..Mods::NONE
            },
        }
    }

    #[test]
    fn typing_backspace_and_ctrl_u_edit_the_line() {
        let mut p = Prompt::new('/');
        for c in "limt".chars() {
            assert_eq!(p.key(ch(c)), Typed::Open);
        }
        p.key(Key::plain(KeyCode::Backspace));
        p.key(ch('i'));
        p.key(ch('t'));
        assert_eq!(p.line(), "/limit");
        p.key(ctrl('u'));
        assert_eq!(p.line(), "/");
        assert_eq!(p.key(Key::plain(KeyCode::Backspace)), Typed::Closed);
    }

    #[test]
    fn esc_and_ctrl_c_close_it_and_enter_runs_it() {
        let mut p = Prompt::new('/');
        p.key(ch('a'));
        assert_eq!(p.key(Key::plain(KeyCode::Esc)), Typed::Closed);
        assert_eq!(p.key(ctrl('c')), Typed::Closed);
        assert_eq!(p.key(Key::plain(KeyCode::Enter)), Typed::Run);
    }

    #[test]
    fn enter_searches_and_a_word_not_there_says_e486() {
        let mut e: Editor = Editor::reader(Text::from_lines(&["one", "two limit", "three"]));
        let mut p = Prompt::new('/');
        "limit".chars().for_each(|c| {
            p.key(ch(c));
        });
        p.run(&mut e);
        assert_eq!((e.row(), e.col()), (1, 4));
        let mut p = Prompt::new('?');
        "nowhere".chars().for_each(|c| {
            p.key(ch(c));
        });
        p.run(&mut e);
        assert!(
            e.effects()
                .contains(&Effect::Message("E486: Pattern not found: nowhere".into()))
        );
    }
}

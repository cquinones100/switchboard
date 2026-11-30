//! Back and forward, as a browser's: where the reader was before each jump
//! (a view switched, a page read from the outline or the map, `]` and `[`,
//! a change shown in the files, a click that lands elsewhere), kept so `H`
//! and the bar's ← go back to it and `L` and → forward again. Stepping
//! (`j` and `k`, scrolling, the wheel, Tab between panes) is no jump, so
//! moving down a list or a column leaves nothing to go back through.
//! `gd` and a pick from `gr`'s picker are jumps too, within a file as
//! well (goto.rs), and Ctrl-O goes back along the trail as `H` does, as
//! Vim's jump list does; Ctrl-I, which a terminal sends as Tab, stays Tab.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::map::Mapper;
use super::reading::{Mode, Place_};
use super::talk::Talker;
use super::{App, Focus};

/// How many places back are kept.
const KEPT: usize = 100;

/// A place to go back to: the view, and where each view was in it.
#[derive(Clone, Debug)]
pub(super) struct Spot {
    mode: Mode,
    files: Place_,
    reader: (usize, usize, usize, usize),
    mapper: Mapper,
    talker: Talker,
    focus: Focus,
}

/// Where the reader is, to tell a jump: the view, its file, page or box,
/// and in the Story view whether the column is being read.
type Where = (Mode, usize, Option<usize>, usize, bool);

impl App {
    fn where_now(&mut self) -> Where {
        match self.mode {
            Mode::Files => (Mode::Files, self.at, self.alone, 0, false),
            Mode::Story => {
                let reading = self.focus != Focus::List;
                (Mode::Story, self.section(), None, 0, reading)
            }
            Mode::Map => (Mode::Map, self.mapper.at, None, self.mapper.chapter, false),
            // A slide or a zoom is a jump; a step chosen on the flow isn't.
            Mode::Talk => (
                Mode::Talk,
                self.talker.slide,
                None,
                self.talker.zoom as usize,
                false,
            ),
        }
    }

    fn trail_spot(&mut self) -> Spot {
        Spot {
            mode: self.mode,
            files: self.place(),
            reader: (
                self.reader.item,
                self.reader.cur,
                self.reader.top,
                self.reader.col,
            ),
            mapper: self.mapper.clone(),
            talker: self.talker.clone(),
            focus: self.focus,
        }
    }

    /// Whether a key only steps: moving down a list or a column, or
    /// scrolling, which is no jump.
    fn steps(key: &KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        matches!(
            key.code,
            KeyCode::Char('j' | 'k' | 'J' | 'K' | 'h' | 'l' | 'G')
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Tab
                | KeyCode::BackTab
        ) || (ctrl && matches!(key.code, KeyCode::Char('d' | 'u' | 'e' | 'y' | 'f' | 'b')))
    }

    /// Where the reader is before a key that may jump.
    pub(super) fn before_key(&mut self, key: &KeyEvent) -> Option<(Where, Spot)> {
        // In the talk the arrows and h and l turn slides, a jump each.
        // Vim's keys in the Story view's column only step down it, and so
        // does what is typed on its search line; ] [ and a pair are jumps.
        let column_vim = self.on_story()
            && self.focus != Focus::List
            && self.pending.is_none()
            && (self.prompt.is_some()
                || !matches!(
                    key.code,
                    KeyCode::Char(']' | '[' | 'g' | 'o' | ' ') | KeyCode::Enter
                ));
        let jumps = (!Self::steps(key) && !column_vim) || self.on_talk();
        (jumps && self.change.is_some()).then(|| (self.where_now(), self.trail_spot()))
    }

    /// Where the reader is before a click, which may jump.
    pub(super) fn before_click(&mut self, m: &MouseEvent) -> Option<(Where, Spot)> {
        let click = matches!(m.kind, MouseEventKind::Down(MouseButton::Left));
        (click && self.change.is_some()).then(|| (self.where_now(), self.trail_spot()))
    }

    /// After a key or a click: a jump keeps where it left, and nothing
    /// forward any more.
    pub(super) fn after(&mut self, before: Option<(Where, Spot)>) {
        // A gd or gr held while a box or a filter had the keys, which the
        // key or click may have closed.
        self.answer_held();
        let kept = std::mem::take(&mut self.jumped);
        let Some((was, spot)) = before else {
            return;
        };
        if kept {
            return;
        }
        if was != self.where_now() {
            self.back.push(spot);
            if self.back.len() > KEPT {
                self.back.remove(0);
            }
            self.ahead.clear();
        }
    }

    /// Where the reader is kept on the trail before a jump the key makes
    /// itself (gd, gr), which needn't leave the file.
    pub(super) fn trail_jump(&mut self) {
        if self.change.is_none() {
            return;
        }
        let spot = self.trail_spot();
        self.back.push(spot);
        if self.back.len() > KEPT {
            self.back.remove(0);
        }
        self.ahead.clear();
        self.jumped = true;
    }

    /// `H` and `L` on the diff itself, not typed into a box or a filter,
    /// and Ctrl-O, back as `H`.
    pub(super) fn trail_key(&self, key: &KeyEvent) -> Option<bool> {
        let plain = key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT;
        let free = self.menu.is_none()
            && self.settings.is_none()
            && self.history.is_none()
            && !self.filtering
            && self.pending.is_none()
            && self.prompt.is_none()
            && !self.vim_waiting();
        let ctrl_o = key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('o');
        match key.code {
            _ if ctrl_o && free => Some(false),
            KeyCode::Char('H') if plain && free => Some(false),
            KeyCode::Char('L') if plain && free => Some(true),
            _ => None,
        }
    }

    /// Back where the reader was before the last jump (`forward` false),
    /// or forward again.
    pub(super) fn go_along(&mut self, forward: bool) {
        let to = if forward {
            self.ahead.pop()
        } else {
            self.back.pop()
        };
        let Some(to) = to else {
            return self.say(if forward {
                "Nothing to go forward to."
            } else {
                "Nothing to go back to."
            });
        };
        let here = self.trail_spot();
        if forward {
            self.back.push(here);
        } else {
            self.ahead.push(here);
        }
        self.put_back(to);
    }

    pub(super) fn can_go(&self, forward: bool) -> bool {
        if forward {
            !self.ahead.is_empty()
        } else {
            !self.back.is_empty()
        }
    }

    fn put_back(&mut self, spot: Spot) {
        self.menu = None;
        match spot.mode {
            Mode::Files => {
                if self.mode != Mode::Files {
                    self.mode = Mode::Files;
                    self.keep_mode();
                }
                self.files_back(spot.files);
            }
            Mode::Story => {
                if self.mode != Mode::Story {
                    self.open_story_view();
                }
                if self.mode == Mode::Story {
                    let (item, cur, top, col) = spot.reader;
                    self.reader.item = item;
                    self.reader.cur = cur;
                    self.reader.top = top;
                    self.reader.col = col;
                    self.focus = spot.focus;
                }
            }
            Mode::Talk => {
                if self.mode != Mode::Talk {
                    self.open_talk_view();
                }
                if self.mode == Mode::Talk {
                    self.talker = spot.talker;
                    self.focus = spot.focus;
                }
            }
            Mode::Map => {
                if self.mode != Mode::Map {
                    self.open_map_view();
                }
                if self.mode == Mode::Map {
                    self.mapper = spot.mapper;
                    self.focus = spot.focus;
                }
            }
        }
    }
}

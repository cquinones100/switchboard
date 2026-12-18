//! The browser view's link hints, as Vimium has them: `f` (when no field
//! of the page has the keys) or M-; label everything on the page that can
//! be clicked and is in sight, and typing a label clicks it.
//!
//! The page says where each thing takes a click (`cdp::Update::Hints`, in
//! CSS pixels); each gets a label of home-row letters, all of one length so
//! none is the start of another, drawn as a chip over the page's cell at
//! that point. Each letter typed leaves the labels it starts; Backspace
//! takes one back, Esc, a click or the wheel puts them away.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use switchboard_ui::kit::{self, Tone};

/// The letters labels are made of, the easiest to reach first.
const LETTERS: &[char] = &[
    's', 'a', 'd', 'f', 'j', 'k', 'l', 'e', 'w', 'c', 'm', 'p', 'g', 'h',
];

/// What the address bar says while the labels are up.
pub const NOTE: &str = "Type a label to click it · Esc puts them away";

/// One thing that can be clicked: its label, the point it takes a click
/// at (CSS pixels), and the page's cell its label is drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub label: String,
    pub at: (f64, f64),
    pub cell: (u16, u16),
}

/// The labels over the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Hints {
    pub targets: Vec<Target>,
    pub typed: String,
}

/// What came of a key while the labels are up.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// The labels left changed.
    Narrowed,
    /// The labels go, with nothing clicked.
    Gone,
    /// The labels go, and this point is clicked.
    Click(f64, f64),
    Same,
}

/// `n` labels of one length, from the letters.
pub fn labels(n: usize) -> Vec<String> {
    let mut len = 1;
    while LETTERS.len().pow(len) < n {
        len += 1;
    }
    (0..n)
        .map(|mut i| {
            let mut s = String::new();
            for _ in 0..len {
                s.push(LETTERS[i % LETTERS.len()]);
                i /= LETTERS.len();
            }
            s
        })
        .collect()
}

impl Hints {
    /// The labels for these points (where each takes a click, and the
    /// corner its label is drawn at), on a page of `cols` by `rows` cells,
    /// `cell` device pixels each, `scale` device pixels to a CSS pixel;
    /// none when nothing on the page can be clicked.
    pub fn new(
        at: &[super::cdp::Clickable],
        cell: (u16, u16),
        scale: f64,
        cols: u16,
        rows: u16,
    ) -> Option<Hints> {
        let cells: Vec<_> = at
            .iter()
            .filter_map(|&((x, y), (left, top))| {
                let col = (left * scale / f64::from(cell.0.max(1))).floor();
                let row = (top * scale / f64::from(cell.1.max(1))).floor();
                let inside =
                    col >= 0.0 && row >= 0.0 && col < f64::from(cols) && row < f64::from(rows);
                inside.then_some(((x, y), (col as u16, row as u16)))
            })
            .collect();
        if cells.is_empty() {
            return None;
        }
        let targets = labels(cells.len())
            .into_iter()
            .zip(cells)
            .map(|(label, (at, cell))| Target { label, at, cell })
            .collect();
        Some(Hints {
            targets,
            typed: String::new(),
        })
    }

    fn left(&self) -> impl Iterator<Item = &Target> {
        self.targets
            .iter()
            .filter(|t| t.label.starts_with(&self.typed))
    }

    pub fn key(&mut self, key: KeyEvent) -> Did {
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        match key.code {
            KeyCode::Esc => Did::Gone,
            KeyCode::Backspace if self.typed.pop().is_some() => Did::Narrowed,
            KeyCode::Backspace => Did::Same,
            KeyCode::Char(c) if plain => {
                self.typed.push(c.to_ascii_lowercase());
                let left: Vec<_> = self.left().collect();
                match left.as_slice() {
                    [] => Did::Gone,
                    [t] if t.label == self.typed => Did::Click(t.at.0, t.at.1),
                    _ => Did::Narrowed,
                }
            }
            _ => Did::Same,
        }
    }

    /// The labels left, as escapes that draw each over its cell, the page
    /// starting on the terminal's second row; the letters typed dim.
    pub fn draw(&self, cols: u16) -> String {
        let theme = switchboard_ui::theme::theme();
        let mut out = String::new();
        for Target {
            label,
            cell: (col, row),
            ..
        } in self.left()
        {
            let rest = &label[self.typed.len()..];
            let mut spans = kit::chip(rest, Tone::Needs, false, &theme);
            spans.pop();
            let width = (rest.len() as u16 + 2).min(cols.saturating_sub(*col));
            if width == 0 {
                continue;
            }
            let area = Rect::new(*col, row + 1, width, 1);
            let mut buf = Buffer::empty(area);
            buf.set_line(area.x, area.y, &Line::from(spans), width);
            out.push_str(&crate::views::menu::ansi(&buf, area));
        }
        out.push_str("\x1b[0m");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn labels_are_of_one_length_so_none_starts_another() {
        assert_eq!(labels(3), ["s", "a", "d"]);
        let many = labels(20);
        assert!(many.iter().all(|l| l.len() == 2));
        let unique: std::collections::HashSet<_> = many.iter().collect();
        assert_eq!(unique.len(), 20);
    }

    #[test]
    fn points_land_on_their_cells_and_those_off_the_page_are_left_out() {
        // 16 by 32 device pixels a cell, 2 to a CSS pixel: 8 by 16 CSS; a
        // label goes at its corner, a click at its point.
        let h = Hints::new(
            &[
                ((10.0, 10.0), (4.0, 4.0)),
                ((30.0, 50.0), (20.0, 40.0)),
                ((910.0, 10.0), (900.0, 4.0)),
            ],
            (16, 32),
            2.0,
            80,
            24,
        )
        .unwrap();
        assert_eq!(h.targets.len(), 2);
        assert_eq!(h.targets[0].cell, (0, 0));
        assert_eq!(h.targets[0].at, (10.0, 10.0));
        assert_eq!(h.targets[1].cell, (2, 2));
        assert!(Hints::new(&[], (16, 32), 2.0, 80, 24).is_none());
    }

    #[test]
    fn typing_a_label_clicks_it_and_a_wrong_letter_puts_them_away() {
        let at: Vec<_> = (0..20)
            .map(|i| ((f64::from(i) * 8.0 + 2.0, 6.0), (f64::from(i) * 8.0, 4.0)))
            .collect();
        let mut h = Hints::new(&at, (8, 16), 1.0, 200, 24).unwrap();
        let Target {
            label, at: (x, y), ..
        } = h.targets[15].clone();
        let mut chars = label.chars();
        assert_eq!(h.key(press(chars.next().unwrap())), Did::Narrowed);
        assert_eq!(
            h.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
            Did::Narrowed
        );
        assert!(h.typed.is_empty());
        let mut last = Did::Same;
        for c in label.chars() {
            last = h.key(press(c));
        }
        assert_eq!(last, Did::Click(x, y));
        let mut h = Hints::new(&at, (8, 16), 1.0, 200, 24).unwrap();
        assert_eq!(h.key(press('z')), Did::Gone);
        assert_eq!(
            h.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Did::Gone
        );
    }
}

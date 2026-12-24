//! A pane's screen, and the rows of its history. The live screen is sent,
//! whatever a terminal has the pane scrolled back to, since each frontend
//! scrolls for itself (`Wanted::History`). A frontend on the computer has the
//! pictures in it placed, each asked for by its id (`Wanted::Picture`,
//! src/mux/native/pictures.rs); the phone gets their cells blank.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use ratatui::buffer::Buffer;
use switchboard_protocol::grid::{Color, Cursor, CursorShape, Grid, GridChange, Row, Run, Style};
use switchboard_protocol::server::Reply;
use switchboard_protocol::state::Part as Followed;

use super::held::Kept;
use super::limits::Audience;
use super::state::{self, pane_id};
use super::{FRAME, Frontends, FrontendsEvent};
use crate::mux::PaneId;
use crate::mux::compose::Links;
use crate::mux::input::MouseReporting;
use crate::mux::native;
use crate::mux::pane::Pane;
use crate::mux::server::{Event, Server};
use crate::mux::sixel::Sixel;

/// The most rows of history one request reads.
const MOST_ROWS: u32 = 1000;

/// A followed screen whose pane has drawn since it was sent.
struct Behind {
    audience: Audience,
    pane: PaneId,
    /// The pane's version now (`Pane::version`).
    version: u64,
}

pub(super) fn same_size(a: &Grid, b: &Grid) -> bool {
    (&a.pane, a.cols, a.rows) == (&b.pane, b.cols, b.rows)
}

/// What takes a screen to the next of its size.
pub(super) fn change(was: &Grid, is: &Grid) -> GridChange {
    let at: BTreeSet<u32> = was.lines.iter().chain(&is.lines).map(|r| r.row).collect();
    let row = |of: &Grid, row: u32| -> Row {
        let found = of.lines.iter().find(|r| r.row == row).cloned();
        found.unwrap_or(Row {
            row,
            runs: Vec::new(),
            wraps: false,
        })
    };
    GridChange {
        pane: is.pane.clone(),
        lines: at
            .into_iter()
            .filter(|n| row(was, *n) != row(is, *n))
            .map(|n| row(is, n))
            .collect(),
        cursor: is.cursor,
        pictures: is.pictures.clone(),
        takes_mouse: is.takes_mouse,
        wheel_as_arrows: is.wheel_as_arrows,
        history: is.history,
    }
}

fn color(color: native::wire::Color) -> Color {
    match color {
        native::wire::Color::Default => Color::Default,
        native::wire::Color::Index(n) => Color::Index(n),
        native::wire::Color::Rgb(rgb) => Color::Rgb(rgb),
    }
}

fn styles(attrs: u16) -> Vec<Style> {
    use ratatui::style::Modifier as M;
    let has = M::from_bits_truncate(attrs);
    [
        (M::BOLD, Style::Bold),
        (M::DIM, Style::Dim),
        (M::ITALIC, Style::Italic),
        (M::UNDERLINED, Style::Underlined),
        (M::SLOW_BLINK | M::RAPID_BLINK, Style::Blinking),
        (M::REVERSED, Style::Reversed),
        (M::HIDDEN, Style::Hidden),
        (M::CROSSED_OUT, Style::CrossedOut),
    ]
    .into_iter()
    .filter(|(bits, _)| has.intersects(*bits))
    .map(|(_, style)| style)
    .collect()
}

/// `rows` of a pane from the line `first`, numbered from `number`, any
/// picture's cells blank.
fn rows_from(pane: &Pane, first: usize, rows: usize, number: u32) -> Vec<Row> {
    let (mut cells, links) = pane.lines(first, rows);
    crate::mux::sixel::place::blank(&mut cells);
    rows_in(pane, first, &cells, &links, number)
}

/// Cells drawn from a pane's line `first` on, as rows numbered from `number`.
fn rows_in(pane: &Pane, first: usize, cells: &Buffer, links: &Links, number: u32) -> Vec<Row> {
    native::rows_of(&native::drawn_cells(cells), links, None, number)
        .into_iter()
        .map(|row| Row {
            row: row.y,
            wraps: pane.wraps(first + (row.y - number) as usize),
            runs: row
                .runs
                .into_iter()
                .map(|run| Run {
                    col: run.x,
                    cells: run.cells,
                    foreground: color(run.fg),
                    background: color(run.bg),
                    styles: styles(run.attrs),
                    link: run.link,
                })
                .collect(),
        })
        .collect()
}

fn cursor_of(pane: &Pane) -> Option<Cursor> {
    use crossterm::cursor::SetCursorStyle as Drawn;
    let (col, row) = pane.live_cursor()?;
    let (shape, blinks) = match pane.cursor_style() {
        Drawn::DefaultUserShape => (CursorShape::Default, false),
        Drawn::BlinkingBlock => (CursorShape::Block, true),
        Drawn::SteadyBlock => (CursorShape::Block, false),
        Drawn::BlinkingUnderScore => (CursorShape::Underline, true),
        Drawn::SteadyUnderScore => (CursorShape::Underline, false),
        Drawn::BlinkingBar => (CursorShape::Bar, true),
        Drawn::SteadyBar => (CursorShape::Bar, false),
    };
    Some(Cursor {
        col,
        row,
        shape,
        blinks,
    })
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Server {
    pub(super) fn pane_grid(&self, audience: Audience, id: PaneId) -> Option<Grid> {
        let pane = &self.panes.get(&id)?.pane;
        let (cols, rows) = pane.size();
        let (total, _, visible) = pane.scroll_extent();
        let history = total - visible;
        let modes = pane.modes();
        let takes_mouse = modes.mouse != MouseReporting::Off;
        let (mut cells, links) = pane.lines(history, visible);
        let pictures = match audience {
            Audience::Full => self.pane_pictures(id, &mut cells),
            Audience::Phone => {
                crate::mux::sixel::place::blank(&mut cells);
                Vec::new()
            }
        };
        Some(Grid {
            pane: pane_id(id),
            cols,
            rows,
            lines: rows_in(pane, history, &cells, &links, 0),
            cursor: cursor_of(pane),
            pictures,
            takes_mouse,
            wheel_as_arrows: !takes_mouse && modes.alt_screen && modes.alternate_scroll,
            history: match audience {
                Audience::Full => count(history),
                Audience::Phone => 0,
            },
        })
    }

    pub(super) fn pane_history(
        &self,
        audience: Audience,
        id: PaneId,
        first: u32,
        rows: u32,
    ) -> Result<Option<Reply>, String> {
        // Its screen commands show it the live screen alone: above it may be
        // what the shell printed before Claude started.
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let grid = Followed::Grid { pane: pane_id(id) };
        self.may_follow(audience, &grid)?;
        let pane = &self.panes[&id].pane;
        let (total, _, visible) = pane.scroll_extent();
        let history = count(total - visible);
        let first = first.min(history);
        let rows = rows.min(MOST_ROWS).min(history - first);
        Ok(Some(Reply::History {
            pane: pane_id(id),
            total: history,
            rows: rows_from(pane, first as usize, rows as usize, first),
        }))
    }

    /// A pane's picture is known by its id now: the screens showing any are
    /// drawn with them.
    pub(crate) fn frontends_pictures_named(&mut self) {
        let mut kept = std::mem::take(&mut self.part_mut::<Frontends>().kept);
        for k in &mut kept {
            if let Followed::Grid { pane } = &k.part
                && self.part::<Sixel>().images.contains_key(&PaneId(pane.0))
            {
                k.draw_again();
            }
        }
        self.part_mut::<Frontends>().kept = kept;
        self.frontends_screens();
    }

    /// Has the followed screens drawn again, called as the server draws its
    /// clients: at once when the last was `FRAME` ago, else once it is, but
    /// for a key's echo, sent meanwhile without moving when the rest go.
    pub(in crate::mux) fn frontends_screens(&mut self) {
        let behind = self.screens_behind();
        if behind.is_empty() {
            return;
        }
        let f = self.part::<Frontends>();
        let since = f.screens_at.map_or(FRAME, |at| at.elapsed());
        if !f.screens_due && since >= FRAME {
            self.frontends_draw();
            return;
        }
        let now = Instant::now();
        let is_echo = |s: &Behind| f.typed.is_echo(s.pane, s.version, now);
        let (echoes, held): (Vec<_>, Vec<_>) = behind.into_iter().partition(is_echo);
        let is_due = f.screens_due;
        self.frontends_send_screens(echoes);
        if is_due || held.is_empty() {
            return;
        }
        self.part_mut::<Frontends>().screens_due = true;
        self.send_later(
            FRAME - since,
            Event::to::<Frontends>(FrontendsEvent::Screens),
        );
    }

    /// Sends the followed screens that changed. One whose program holds a
    /// frame back (synchronized output) waits for the whole of it.
    pub(super) fn frontends_draw(&mut self) {
        let behind = self.screens_behind();
        self.frontends_send_screens(behind);
        self.part_mut::<Frontends>().screens_at = Some(Instant::now());
    }

    fn screens_behind(&self) -> Vec<Behind> {
        let kept = self.part::<Frontends>().kept.iter();
        kept.filter(Kept::is_behind(self))
            .filter_map(|k| {
                let Followed::Grid { pane } = &k.part else {
                    return None;
                };
                let pane = PaneId(pane.0);
                Some(Behind {
                    audience: k.audience,
                    pane,
                    version: self.panes.get(&pane)?.pane.version(),
                })
            })
            .collect()
    }

    fn frontends_send_screens(&mut self, screens: Vec<Behind>) {
        let mut now = state::Now::default();
        for screen in &screens {
            let pane = pane_id(screen.pane);
            self.frontends_work_out(screen.audience, &Followed::Grid { pane }, &mut now);
        }
        // Once for a pane sent to two audiences.
        let sent: BTreeMap<PaneId, u64> = screens.iter().map(|s| (s.pane, s.version)).collect();
        let typed = &mut self.part_mut::<Frontends>().typed;
        for (pane, version) in sent {
            typed.sent(pane, version, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_protocol::PaneId as Id;

    fn row(row: u32, text: &str) -> Row {
        Row {
            row,
            runs: vec![Run {
                col: 0,
                cells: text.chars().map(String::from).collect(),
                foreground: Color::Default,
                background: Color::Default,
                styles: Vec::new(),
                link: None,
            }],
            wraps: false,
        }
    }

    fn grid(lines: Vec<Row>) -> Grid {
        Grid {
            pane: Id(1),
            cols: 10,
            rows: 3,
            lines,
            cursor: None,
            pictures: Vec::new(),
            takes_mouse: false,
            wheel_as_arrows: false,
            history: 0,
        }
    }

    #[test]
    fn a_change_has_the_rows_that_differ_whole_and_an_emptied_one_with_nothing() {
        let was = grid(vec![row(0, "same"), row(1, "old"), row(2, "gone")]);
        let is = grid(vec![row(0, "same"), row(1, "new")]);
        let emptied = Row {
            row: 2,
            runs: Vec::new(),
            wraps: false,
        };
        assert_eq!(change(&was, &is).lines, [row(1, "new"), emptied]);
    }

    #[test]
    fn a_cells_attributes_are_named() {
        use ratatui::style::Modifier;
        let attrs = (Modifier::BOLD | Modifier::RAPID_BLINK).bits();
        assert_eq!(styles(attrs), [Style::Bold, Style::Blinking]);
    }
}

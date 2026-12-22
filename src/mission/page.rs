//! C-d and C-u in mission control: half a page where the keys are.
//!
//! A pane beside a board's list with more than it shows, while it or the
//! list has the keys, or a detail drawn in the list's place, scrolls half
//! the rows it was drawn with. A list with no such pane beside, or a panel,
//! takes its own step
//! (`j` or `k`, through the view's own keys) until the steps have crossed
//! half its rows, each counted by the rows between where its stops were
//! laid out, so each list's rules for headings and nested rows hold. A
//! board says how it laid them out as it draws (`Paged`, in hit boxes no
//! click lands on): its rows, and the row of every stop, those past its
//! edges included, so nothing is guessed from what happened to show. A
//! board that says nothing is measured from its hit boxes instead: its rows
//! from its first drawn row down to a pane stacked under it or the footer,
//! and a step past its drawn rows at the middle distance between those
//! drawn.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::serve::{move_to, row_step};
use super::{HitBox, Mission, Pane, Spot, mission_view};
use crate::mux::input::{Key, KeyCode, Mods};

/// How a board laid out what C-d and C-u page through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paged {
    /// The rows the list (`panel` false) or the panel at its left was
    /// drawn with.
    Rows { panel: bool, rows: u16 },
    /// A stop's first row, counted from the list's (or panel's) first row
    /// shown, past either edge when it isn't shown.
    Stop { stop: Stop, row: i32 },
}

/// What the keys rest on in a list or panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stop {
    /// A row, by its place in the view.
    Row(isize),
    /// A failed check under its PR in the CI view.
    Check(isize, usize),
    /// A day of the Reminders view's month.
    Day(Date),
    /// A stop of the panel, by the place its step gives the cursor (a
    /// Settings category's first option, a Slack section's newest message).
    Panel(isize),
}

/// The mark of `paged`, drawn on row `y`; empty, so nothing lands on it.
pub fn mark(y: usize, paged: Paged) -> HitBox {
    HitBox {
        y: y as u16,
        x0: 1,
        x1: 0,
        spot: Spot::Paged(paged),
    }
}

/// The marks of a list (or with `panel` a panel) drawn with `rows` from
/// row `y`, of lines each owned by the stop at its place in the view (a
/// panel's by the place its step gives the cursor), `scroll` of them
/// scrolled past.
pub fn mark_lines(
    hits: &mut Vec<HitBox>,
    y: usize,
    rows: usize,
    (owners, scroll): (&[Option<usize>], usize),
    panel: bool,
) {
    let rows = rows as u16;
    hits.push(mark(y, Paged::Rows { panel, rows }));
    let mut seen = BTreeSet::new();
    for (line, owner) in owners.iter().enumerate() {
        let Some(n) = owner.filter(|n| seen.insert(*n)) else {
            continue;
        };
        let at = n as isize;
        let stop = if panel {
            Stop::Panel(at)
        } else {
            Stop::Row(at)
        };
        let row = line as i32 - scroll as i32;
        hits.push(mark(y, Paged::Stop { stop, row }));
    }
}

/// The marks of a list drawn with `rows` from row `y`, its rows
/// `heights` rows tall each, from row `first` shown.
pub fn mark_heights(
    hits: &mut Vec<HitBox>,
    y: usize,
    rows: usize,
    heights: &[usize],
    first: usize,
) {
    hits.push(mark(
        y,
        Paged::Rows {
            panel: false,
            rows: rows as u16,
        },
    ));
    let mut row = -(heights[..first.min(heights.len())].iter().sum::<usize>() as i32);
    for (i, h) in heights.iter().enumerate() {
        let stop = Stop::Row(i as isize);
        hits.push(mark(y, Paged::Stop { stop, row }));
        row += *h as i32;
    }
}

/// How a native client laid out the pane beside, whose text takes other
/// room in its own look than in cells: for which view's item, the most its
/// first line shown can be, and the lines it shows.
#[derive(Clone, Debug)]
pub struct Fits {
    of: (usize, Option<String>),
    last: usize,
    rows: usize,
}

impl Mission {
    /// The most the first line shown of the pane beside can be, while one
    /// is shown.
    pub fn side_last(&self) -> Option<usize> {
        let drawn = self.side_drawn_last()?;
        let Some(fits) = self.side_fits() else {
            return Some(drawn);
        };
        // Of what is drawn here the client has only the lines drawn, which
        // may be fewer than it has room for.
        Some(match super::render::description_beside(self) {
            Some(_) => fits.last,
            None => fits.last.max(drawn),
        })
    }

    /// The same as its cells were drawn, whatever a native client shows.
    pub(super) fn side_drawn_last(&self) -> Option<usize> {
        self.hits.iter().find_map(|h| match h.spot {
            Spot::Side(last) => Some(last),
            _ => None,
        })
    }

    fn side_fits(&self) -> Option<&Fits> {
        let of = (self.view, self.side_key());
        self.fits.as_ref().filter(|f| f.of == of)
    }

    /// Takes how a native client laid the pane beside out.
    pub(super) fn lay_side(&mut self, last: usize, rows: usize) {
        let of = (self.view, self.side_key());
        self.fits = Some(Fits { of, last, rows });
    }
}

/// C-d (`dir` 1) and C-u (-1). A detail drawn in the list's place,
/// whatever pane has the focus, or a pane beside the list with more than it
/// shows, while it or the list has the focus, scrolls half the rows the last draw gave it, as `J`
/// and `K` scroll it from the list; a list with none beside, or a panel,
/// takes its own step (`own` for a list's, the view's `j` and `k`) until the steps have
/// crossed half its rows, one step at least, stopping at its ends.
pub fn half_page(m: &mut Mission, dir: isize, mut own: impl FnMut(&mut Mission, Key) -> bool) {
    let in_place = m.hits.iter().any(|h| h.spot == Spot::InPlace);
    let side_last = m.side_last();
    let scrolls_beside_the_list =
        side_last.is_some_and(|last| last > 0) && m.pane_now() == Pane::List;
    if in_place || scrolls_beside_the_list || m.pane_now() == Pane::Beside {
        if let Some(last) = side_last {
            let drawn = drawn_rows(m, |s| matches!(s, Spot::Side(_))).len();
            let rows = m.side_fits().map_or(drawn, |f| f.rows);
            m.scroll_side(dir * (rows / 2).max(1) as isize, last);
        }
        return;
    }
    let panel = m.pane_now() == Pane::Panel;
    // Built once a press: the walk below looks a stop up at each step.
    let laid = laid(m);
    let half = (height(m, panel, &laid) / 2).max(1);
    let pitch = pitch(m, panel, &laid);
    let step = Key::new(KeyCode::Char(if dir > 0 { 'j' } else { 'k' }), Mods::NONE);
    let mut crossed = 0;
    // Steps between stops laid on one row (the Calendar's all-day chips)
    // cross none, so the stops a list holds bound the walk too.
    let rows = m.current().map_or(m.order().len(), |v| v.data.items.len());
    let stops = rows + laid.len() + half;
    for _ in 0..=stops {
        if crossed >= half {
            break;
        }
        let was = place(m);
        let from = row_of(m, panel, &laid);
        if panel {
            if let Some(view) = m.current()
                && let Some(own) = mission_view::of(view.id)
            {
                m.cursor = own.panel_step(view, m.cursor, dir);
            }
        } else if !own(m, step) {
            let count = match m.current() {
                Some(v) => v.data.items.len(),
                None => m.order().len(),
            } as isize;
            let to = row_step(m, dir);
            // A list that comes round past its end (the Notifications
            // view's) stops there instead.
            if (to - m.cursor) * dir <= 0 {
                break;
            }
            move_to(m, to, count);
        }
        let now = place(m);
        let came_round = now.2 == was.2 && (now.0 - was.0) * dir < 0;
        if now == was || came_round {
            break;
        }
        crossed += match (from, row_of(m, panel, &laid)) {
            (Some(a), Some(b)) => a.abs_diff(b) as usize,
            _ => pitch,
        };
    }
}

/// Where a step has left the keys: the cursor, the chosen failed check and
/// the Reminders view's chosen day, any of which a view's own `j` moves.
fn place(m: &Mission) -> (isize, Option<usize>, Option<Date>) {
    let day = m.current().filter(|v| v.id == super::reminders::ID);
    (
        m.cursor,
        m.chosen_check(),
        day.map(|_| super::reminders::chosen_day(m)),
    )
}

/// The stop the keys rest on.
fn chosen(m: &Mission, panel: bool) -> Stop {
    match place(m) {
        // The panel's stop the cursor is in: a Settings category's first
        // option, a Slack section's newest message.
        _ if panel => Stop::Panel(
            m.current()
                .and_then(|v| Some(mission_view::of(v.id)?.panel_step(v, m.cursor, 0)))
                .unwrap_or(m.cursor),
        ),
        (at, Some(n), _) => Stop::Check(at, n),
        (_, _, Some(day)) => Stop::Day(day),
        (at, ..) => Stop::Row(at),
    }
}

/// The stops the board laid out, each by its first row on the screen (a
/// CI PR's title before its facts line), offscreen ones past its edges.
fn laid(m: &Mission) -> BTreeMap<Stop, i64> {
    let mut laid = BTreeMap::new();
    for h in &m.hits {
        if let Spot::Paged(Paged::Stop { stop, row }) = h.spot {
            let row = i64::from(h.y) + i64::from(row);
            laid.entry(stop)
                .and_modify(|at: &mut i64| *at = (*at).min(row))
                .or_insert(row);
        }
    }
    laid
}

/// The screen row the chosen stop was laid out at, as the board said,
/// else as its hit boxes were drawn (Usage's requests under its marked
/// tabs); None when neither shows it.
fn row_of(m: &Mission, panel: bool, laid: &BTreeMap<Stop, i64>) -> Option<i64> {
    let stop = chosen(m, panel);
    if let Some(row) = laid.get(&stop) {
        return Some(*row);
    }
    let spot = match stop {
        Stop::Row(at) => Spot::Index(at),
        Stop::Check(at, n) => Spot::Check(at, n),
        Stop::Day(_) | Stop::Panel(_) => return None,
    };
    drawn_rows(m, |s| *s == spot).first().map(|&y| i64::from(y))
}

/// The rows the list or panel was drawn with, as its board said (the
/// part holding the chosen stop, where it said several, as Resources'
/// queue over its tabs), else from its hit boxes.
fn height(m: &Mission, panel: bool, laid: &BTreeMap<Stop, i64>) -> usize {
    let parts: Vec<(u16, u16)> = m
        .hits
        .iter()
        .filter_map(|h| match h.spot {
            Spot::Paged(Paged::Rows { panel: p, rows }) if p == panel => Some((h.y, rows)),
            _ => None,
        })
        .collect();
    // The part the chosen stop was marked with, else the one its row is in.
    let stop = chosen(m, panel);
    let anchor = m.hits.iter().find_map(|h| match h.spot {
        Spot::Paged(Paged::Stop { stop: s, .. }) if s == stop => Some(h.y),
        _ => None,
    });
    let at = row_of(m, panel, laid);
    let holds = |(y, rows): &(u16, u16)| {
        at.is_some_and(|r| (i64::from(*y)..i64::from(*y) + i64::from(*rows)).contains(&r))
    };
    let said = (parts.iter().find(|(y, _)| Some(*y) == anchor))
        .or(parts.iter().find(|p| holds(p)))
        .or(parts.first())
        .copied();
    if let Some((y, rows)) = said {
        // A pane beside starts at or above the list's first row; one that
        // starts under it is stacked there (a board's chosen card's
        // description), and takes the rows from it on.
        let side = m.hits.iter().filter(|h| matches!(h.spot, Spot::Side(_)));
        return match side.map(|h| h.y).min() {
            // Less the rule over it.
            Some(under) if under > y => rows.min((under - y).saturating_sub(1)),
            _ => rows,
        }
        .into();
    }
    if panel {
        return height(m, false, laid);
    }
    pane_height(m, |h| matches!(h.spot, Spot::Index(_) | Spot::Check(..)))
}

/// What a step past the rows the board laid out counts: the middle
/// distance between the stops laid out, or drawn; one at least.
fn pitch(m: &Mission, panel: bool, laid: &BTreeMap<Stop, i64>) -> usize {
    let mine: BTreeSet<i64> = laid
        .iter()
        .filter(|(k, _)| matches!(k, Stop::Panel(_)) == panel)
        .map(|(_, row)| *row)
        .collect();
    let rows: BTreeSet<i64> = if mine.is_empty() {
        let mut firsts = BTreeMap::new();
        for h in &m.hits {
            let stop = match h.spot {
                Spot::Index(i) if !panel => (i, None),
                Spot::Check(i, n) if !panel => (i, Some(n)),
                _ => continue,
            };
            let y = firsts.entry(stop).or_insert(h.y);
            *y = (*y).min(h.y);
        }
        firsts.into_values().map(i64::from).collect()
    } else {
        mine
    };
    let rows: Vec<i64> = rows.into_iter().collect();
    let mut gaps: Vec<i64> = rows.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();
    gaps.get(gaps.len() / 2).map_or(1, |g| (*g as usize).max(1))
}

/// The rows of the last draw holding a hit box `is` picks, top first.
fn drawn_rows(m: &Mission, is: impl Fn(&Spot) -> bool) -> Vec<u16> {
    let mut rows: Vec<u16> = m.hits.iter().filter(|h| is(&h.spot)).map(|h| h.y).collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The rows the last draw gave a list whose hit boxes `is` picks, for a
/// board that doesn't say: from its first row (or the pane beside's, when
/// that starts higher) down to the pane drawn under it or else the view's
/// end over the footer; 0 when none is drawn.
fn pane_height(m: &Mission, is: impl Fn(&HitBox) -> bool) -> usize {
    let mine: Vec<&HitBox> = m.hits.iter().filter(|h| is(h)).collect();
    let (Some(first), Some(left)) = (
        mine.iter().map(|h| h.y).min(),
        mine.iter().map(|h| h.x0).min(),
    ) else {
        return 0;
    };
    let side = |h: &&HitBox| matches!(h.spot, Spot::Side(_));
    let top = m
        .hits
        .iter()
        .filter(side)
        .filter(|h| h.x0 > left)
        .map(|h| h.y)
        .min()
        .map_or(first, |y| y.min(first));
    let view_end = match (&m.grid, m.cell_front) {
        (Some(_), Some((_, y, _, rows))) => y + rows,
        _ => m.size.1.saturating_sub(1),
    };
    let under = m
        .hits
        .iter()
        .filter(side)
        .filter(|h| h.y > top && h.x0 <= left)
        .map(|h| h.y)
        .min();
    usize::from(under.unwrap_or(view_end).saturating_sub(top)).max(1)
}

//! Mission control's screen (lib/sidebar/render.js's `missionLines`,
//! `missionGrid`, `card` and `boardLines`): a plain function from what a
//! client's mission control holds to the lines to draw, each exactly the
//! screen's width, and where a click on each part lands, so the tests can
//! read it as text.
//!
//! At the top a bar naming the views (the tabs, then each view, with how
//! many items each has), the counts of tabs waiting, finished and working,
//! and the filter; two rows and a rule (`grouped_bar`), the
//! groups of views by feature over the views of the one in front; at the
//! bottom the keys, or what the last action did. In
//! between, the view in front:
//!
//! - the tabs as cards in stages (`grid`): each row of the screen a shelf
//!   of stage boxes side by side, a stage that doesn't fit in the room left
//!   starting the next shelf, each card the tab's badge, number and name in
//!   its top edge, what it is doing, and its latest turn: your prompt, then
//!   the end of what Claude said or the tool call it is stopped on;
//! - a board (the PR and ticket boards): a column for each place, side by
//!   side, each item two lines;
//! - the Autopilot view as a board of cards (`pilot_board`),
//!   each with a meter placed as an image over the lines (`Image`);
//! - a table (Resources): its columns' names, its rows, and a totals row;
//!   with room, the Resources view's own board (`usage::resources_view`);
//! - any other view, one row per item, a heading over each group, Settings'
//!   rows as name, value and what the option does; with room,
//!   Settings as the board `settings_view` draws.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use super::tabs_view::*;
use super::views::{self, View};
use super::{Focus, HitBox, Mission, Spot};
use crate::items::{Item, State};
use crate::mux::input::{Key, KeyCode, Mods};
use crate::settings;
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, width};
use crate::ui::Theme;
use crate::ui::kit::{self, Tone};
use crate::ui::when::{self, Said};
use crate::views::markdown::{Images, PictureRow};

/// The edge of mission control's boxes and its name.
pub(crate) const ACCENT: Color = Color::Indexed(81);
const YELLOW: Color = Color::Indexed(220);
/// An error, or why a view has nothing.
pub(crate) const RED: Color = Color::Indexed(167);
/// Easy mode's close button in the bar.
const CLOSE: &str = " × ";

pub(crate) fn fg(c: Color) -> Style {
    Style::new().fg(c)
}

pub(crate) fn bold(c: Color) -> Style {
    fg(c).add_modifier(Modifier::BOLD)
}

/// Spans being put together into a line.
#[derive(Default)]
pub(crate) struct Row {
    spans: Vec<Span<'static>>,
}

impl Row {
    pub(crate) fn put(&mut self, text: impl Into<String>, style: Style) -> &mut Row {
        let text = text.into();
        if !text.is_empty() {
            self.spans.push(Span::styled(text, style));
        }
        self
    }

    fn width(&self) -> usize {
        text::spans_width(&self.spans)
    }

    /// The spans cut to `cols` (an ellipsis in place of what didn't fit) and
    /// padded with spaces in `pad` to fill them.
    pub(crate) fn fitted(self, cols: usize, pad: Style) -> Vec<Span<'static>> {
        text::fit_spans(self.spans, cols, pad)
    }

    pub(crate) fn line(self, cols: usize, fill: Option<Color>) -> Line {
        Line {
            spans: self.fitted(cols, Style::new()),
            fill,
        }
    }
}

/// An item's mark: needing you yellow, under way blue, the rest faint.
fn item_mark(item: &Item, theme: &Theme) -> Span<'static> {
    match item.state {
        State::Attention => Span::styled("●", bold(YELLOW)),
        State::Active => Span::styled("●", bold(Color::Indexed(67))),
        State::Idle => Span::styled("○", fg(theme.faint)),
    }
}

// ── Boards, tables and lists ────────────────────────────────────────────────

/// How many rows the pane under a board needs at the least to be shown.
const UNDER_MIN: usize = 6;

/// The chosen item's pane beside a board's `rows`, `side_w` wide after a
/// rule, on each of the `body` rows: the part of it its height has room
/// for, from where it was scrolled to; the diagrams it places come back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pane_beside(
    about: Option<About>,
    rows: &mut Vec<Vec<Span<'static>>>,
    body: usize,
    board_w: usize,
    side_w: usize,
    m: &Mission,
    top_row: usize,
    hits: &mut Vec<HitBox>,
    theme: &Theme,
) -> Vec<Picture> {
    rows.resize(body, Vec::new());
    let Some(about) = about.filter(|_| side_w > 0) else {
        return Vec::new();
    };
    // Its edge, which a drag moves, lit under the mouse and while dragged.
    let resizable = crate::settings::is_on(settings::Key::RESIZE_SIDE_PANES);
    hits.extend((0..body).filter(|_| resizable).map(|i| HitBox {
        y: (top_row + i) as u16,
        x0: board_w as u16,
        x1: board_w as u16,
        spot: Spot::SideEdge(side_w),
    }));
    let edge_lit = m.side_drag.is_some() || matches!(m.hover, Some(Spot::SideEdge(_)));
    let edge = if edge_lit {
        fg(ACCENT)
    } else {
        fg(theme.faint)
    };
    side_hits(
        about.last_top(body),
        board_w + 2,
        side_w - 2,
        top_row,
        body,
        hits,
    );
    let top = m.side_top().min(about.last_top(body));
    let total = about.lines.len();
    let about = about.window(top, body);
    let bar_x = board_w + side_w - 1;
    let bar = pane_bar((total, top, body), (bar_x, top_row), hits, m);
    let inner = side_w - 2 - usize::from(!bar.is_empty());
    for (i, row) in rows.iter_mut().enumerate() {
        let mut spans = text::fit_spans(std::mem::take(row), board_w, Style::new());
        spans.push(Span::styled("│ ", edge));
        spans.extend(text::fit_spans(
            about.lines.get(i).cloned().unwrap_or_default(),
            inner,
            Style::new(),
        ));
        spans.extend(bar.get(i).cloned());
        *row = spans;
    }
    about
        .pictures
        .iter()
        .map(|p| Picture {
            x: p.x + (board_w + 2) as u16,
            y: p.y + top_row as u16,
            ..p.clone()
        })
        .collect()
}

/// The chosen item's pane under a board's `rows` (board 45, below
/// `SIDE_AT`): a rule, then as much of it as the rest of the `body` rows
/// hold, when that is `UNDER_MIN` or more; the diagrams it places come
/// back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pane_under(
    about: Option<About>,
    rows: &mut Vec<Vec<Span<'static>>>,
    body: usize,
    cols: usize,
    m: &Mission,
    top_row: usize,
    hits: &mut Vec<HitBox>,
    theme: &Theme,
) -> Vec<Picture> {
    rows.truncate(body);
    let room = body.saturating_sub(rows.len() + 1);
    let Some(about) = about.filter(|_| room >= UNDER_MIN) else {
        rows.resize(body, Vec::new());
        return Vec::new();
    };
    rows.push(vec![kit::rule(cols, theme)]);
    let at = top_row + rows.len();
    side_hits(about.last_top(room), 0, cols, at, room, hits);
    let top = m.side_top().min(about.last_top(room));
    let total = about.lines.len();
    let about = about.window(top, room);
    let bar = pane_bar((total, top, room), (cols.saturating_sub(1), at), hits, m);
    let inner = cols - usize::from(!bar.is_empty());
    for i in 0..room {
        let mut spans = text::fit_spans(
            about.lines.get(i).cloned().unwrap_or_default(),
            inner,
            Style::new(),
        );
        spans.extend(bar.get(i).cloned());
        rows.push(spans);
    }
    about
        .pictures
        .iter()
        .map(|p| Picture {
            y: p.y + at as u16,
            ..p.clone()
        })
        .collect()
}

/// The scroll bar of a pane beside or under a board, for `total` lines of
/// which `body` show from `top`, down column `x` from screen row `y`:
/// a span a row, none while it fits or Settings' `scroll_bars` is off
/// (the snapshot's rules);
/// its rows' hits go before the pane's own, so a press there pages the
/// pane and a drag moves it (`Spot::PaneBar`).
pub(crate) fn pane_bar(
    (total, top, body): (usize, usize, usize),
    (x, y): (usize, usize),
    hits: &mut Vec<HitBox>,
    m: &Mission,
) -> Vec<Span<'static>> {
    let theme = &m.snap.theme;
    if !m.snap.rules.scroll_bars {
        return Vec::new();
    }
    let bar = kit::scrollbar(total, top, body, body, theme);
    if !bar.is_empty() {
        let rows = (0..body).map(|row| HitBox {
            y: (y + row) as u16,
            x0: x as u16,
            x1: x as u16,
            spot: Spot::PaneBar { row, body, total },
        });
        hits.splice(0..0, rows);
    }
    bar
}

/// Whether a board's "‹ more" and "more ›" markers are lit: under the
/// mouse or Tab's focus.
pub(crate) fn more_lit(m: &Mission) -> [bool; 2] {
    [KeyCode::Left, KeyCode::Right].map(|code| {
        let k = Key::new(code, Mods::NONE);
        m.hover == Some(Spot::Key(k)) || m.focus == Some(Focus::Key(k))
    })
}

/// A drawn board's hit boxes from `top_row`: each card it shows, by the
/// item `index` gives for its column and place, and its "more" markers,
/// which press ← and →, moving a column.
pub(crate) fn board_hits(
    drawn: &kit::Board,
    top_row: usize,
    hits: &mut Vec<HitBox>,
    index: impl Fn(usize, usize) -> usize,
) {
    for p in &drawn.placed {
        for dy in 0..p.h {
            hits.push(HitBox {
                y: (top_row + p.y + dy) as u16,
                x0: p.x as u16,
                x1: (p.x + p.w).saturating_sub(1) as u16,
                spot: Spot::Index(index(p.column, p.card) as isize),
            });
        }
    }
    for (more, code) in [
        (drawn.more_left, KeyCode::Left),
        (drawn.more_right, KeyCode::Right),
    ] {
        if let Some((x, w)) = more {
            hits.push(HitBox {
                y: top_row as u16,
                x0: x as u16,
                x1: (x + w).saturating_sub(1) as u16,
                spot: Spot::Key(Key::new(code, Mods::NONE)),
            });
        }
    }
}

/// The diagrams ready to draw as pictures in the pane beside a board,
/// where the client draws them.
pub(crate) fn ready_diagrams(m: &Mission) -> Option<Images> {
    m.snap
        .cell
        .filter(|_| !m.snap.diagrams.is_empty())
        .map(|cell| Images {
            cell: (cell.0 as u32, cell.1 as u32),
            rows: crate::ui::images::MARKS.len(),
            ready: m
                .snap
                .diagrams
                .iter()
                .map(|(key, diagram)| {
                    let id = crate::ui::images::id_of(&format!("mission/diagram/{key}"));
                    (key.clone(), (id, diagram.image.dimensions()))
                })
                .collect(),
        })
}

/// How wide a screen shows the chosen item's description beside the board,
/// and how many columns it takes there at 160, its share of a screen of
/// any width (board 45).
pub const SIDE_AT: usize = 140;
pub(crate) const SIDE_W: usize = 50;
/// The columns a diagram in the description is drawn for: the pane's at
/// 160, which a wider pane shows as drawn.
pub const ABOUT_COLS: usize = SIDE_W - 3;

/// The pane beside a board on a screen `cols` wide: none under `at`, else
/// its share `share` of 160 scaled to the screen, never under 34.
fn beside_w(cols: usize, at: usize, share: usize) -> usize {
    if cols < at {
        0
    } else {
        kit::beside(cols, share, 34, 0)
    }
}

/// The fewest columns a pane beside a board is resized to.
pub const SIDE_MIN: usize = 30;
/// The fewest columns resizing the pane leaves the PR and ticket boards.
pub(crate) const BOARD_MIN: usize = 90;

/// The columns the pane beside the board of the view `key` takes on a
/// screen `cols` wide (its `View::key`): none where the board has it
/// under its columns (or has none), else the width it was resized to
/// (`Mission::side_widths`, by the pane resize keys or a drag of its
/// edge), kept between `SIDE_MIN` and what leaves the board its narrowest,
/// else, and with Settings' `resize_side_panes` off, its share of the
/// screen.
pub fn side_width(m: &Mission, key: &str, cols: usize) -> usize {
    let own = super::mission_view::all()
        .iter()
        .find(|own| own.id().key() == key)
        .and_then(|own| own.beside());
    let Some(b) = own else {
        return 0;
    };
    let (at, share, board_min) = (b.at, b.share, b.board_min);
    if cols < at {
        return 0;
    }
    match m.side_widths.get(key) {
        Some(&w) if crate::settings::is_on(settings::Key::RESIZE_SIDE_PANES) => {
            w.min(cols.saturating_sub(board_min)).max(SIDE_MIN)
        }
        _ => beside_w(cols, at, share),
    }
}

/// A diagram the pane beside a board places as an image once its lines are
/// drawn (`ui::images::picture_cut`): its key among the snapshot's
/// diagrams, the id its layout gave it, where the corner of what shows of
/// it is, its size in cells, the first of its rows that shows (past those
/// scrolled above the pane's top), and how many show above the pane's
/// bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub key: String,
    pub id: u32,
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub rows: u16,
    pub from: u16,
    pub shown: u16,
}

/// The matching lines under a row of M-j's picker found by what its
/// tab's panes show: each cut around its match to the row's width, dim,
/// the match in the accent, the last saying how many more the tab holds.
fn found_lines(item: &Item, needle: &str, cols: usize, theme: &Theme) -> Vec<Vec<Span<'static>>> {
    let (found, more) = super::pane_search::shown_lines(item);
    let indent = "      ";
    let last = found.len().saturating_sub(1);
    found
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let more = if at == last && more > 0 {
                format!("  {more} more in this tab")
            } else {
                String::new()
            };
            let room = cols.saturating_sub(width(indent) + width(&more) + 1);
            let (before, hit, after) = super::pane_search::cut(line, needle, room);
            vec![
                Span::raw(indent),
                Span::styled(before, Tone::Dim.style(theme)),
                Span::styled(hit, Tone::Accent.bold(theme)),
                Span::styled(after, Tone::Dim.style(theme)),
                Span::styled(more, Tone::Faint.style(theme)),
            ]
        })
        .collect()
}

/// The pane beside a board: its lines, and the diagrams placed over them,
/// each by its place among the lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct About {
    pub(crate) lines: Vec<Vec<Span<'static>>>,
    pub(crate) pictures: Vec<Picture>,
}

impl About {
    /// The `body` lines from `top` that the pane shows, scrolled there by
    /// `J` and `K` (`Mission::side_top`), each picture cut at the pane's
    /// top and bottom to the rows of it that show.
    pub(crate) fn window(self, top: usize, body: usize) -> About {
        let end = top + body;
        let pictures = self
            .pictures
            .into_iter()
            .filter_map(|p| {
                let (start, stop) = (p.y as usize, p.y as usize + p.rows as usize);
                let (first, last) = (start.max(top), stop.min(end));
                (first < last).then(|| Picture {
                    y: (first - top) as u16,
                    from: (first - start) as u16,
                    shown: (last - first) as u16,
                    ..p
                })
            })
            .collect();
        About {
            lines: self.lines.into_iter().skip(top).take(body).collect(),
            pictures,
        }
    }

    /// The most the pane's first line shown can be, its last line then at
    /// its bottom.
    pub(crate) fn last_top(&self, body: usize) -> usize {
        self.lines.len().saturating_sub(body)
    }
}

/// The description the board draws beside its columns now, and the place
/// its Markdown is read for (`Markdown::parse`): the chosen PR's or
/// ticket's, or the plan of the Autopilot board's chosen item, whose pane
/// sits beside the board or under it.
pub fn description_beside(m: &Mission) -> Option<(&str, &'static str)> {
    let (item, field, place) = item_beside(m)?;
    Some((item.data[field].as_str()?, place))
}

/// The item the board in front shows in its pane, beside the board or
/// under it, whether or not it has a description, with the field its
/// description is in and the place its Markdown is read for.
pub fn item_beside(m: &Mission) -> Option<(&Item, &'static str, &'static str)> {
    let view = m.current()?;
    let b = super::mission_view::of(view.id)?.beside()?;
    let board_with_the_pane =
        view.data.setup.is_none() && view.loaded && m.laid().0 as usize >= b.board_at;
    if !board_with_the_pane {
        return None;
    }
    Some((m.chosen_item()?, b.field, b.place))
}

/// Markdown laid out `cols` wide for the pane beside a board, as the PR
/// and ticket views lay it out but without their margin or the blank lines
/// at its ends. Each Mermaid diagram `images` has ready is the rows its
/// picture takes at the pane's width, blank for the frame to place it
/// over, however tall, since the pane cuts it as it cuts the text; one not
/// ready, and every one without `images`, is its text drawing.
pub(super) fn markdown_lines(
    text: &str,
    place: &str,
    cols: usize,
    theme: &Theme,
    images: Option<&Images>,
) -> About {
    type Row = (Vec<Span<'static>>, Option<PictureRow>);
    let doc = crate::views::markdown::Markdown::parse(text, place).layout_with(cols + 4, images);
    let mut rows: Vec<Row> = doc
        .lines
        .iter()
        .map(|l| {
            let mut margin = 2;
            let mut spans = Vec::new();
            for s in &l.spans {
                let mut t = s.text.as_str();
                while margin > 0 && t.starts_with(' ') {
                    t = &t[1..];
                    margin -= 1;
                }
                if !t.is_empty() {
                    let mut style = s.style.ratatui();
                    // Its plain text in the theme's, so a light terminal reads it.
                    if style.fg == Some(Color::Indexed(crate::views::markdown::TEXT)) {
                        style.fg = Some(theme.text);
                    }
                    spans.push(Span::styled(t.to_string(), style));
                }
            }
            (spans, l.picture)
        })
        .collect();
    let blank = |(spans, picture): &Row| {
        picture.is_none() && spans.iter().all(|s| s.content.trim().is_empty())
    };
    let first = rows.iter().position(|r| !blank(r)).unwrap_or(rows.len());
    rows.drain(..first);
    while rows.last().is_some_and(blank) {
        rows.pop();
    }
    let mut about = About::default();
    for (y, (mut spans, picture)) in rows.into_iter().enumerate() {
        if let Some(row) = picture {
            let x: usize = spans.iter().map(|s| width(&s.content)).sum();
            if row.row == 0
                && let Some(placed) = doc.placed.iter().find(|p| p.id == row.id)
            {
                about.pictures.push(Picture {
                    key: placed.key.clone(),
                    id: row.id,
                    x: x as u16,
                    y: y as u16,
                    cols: row.cols,
                    rows: placed.rows,
                    from: 0,
                    shown: placed.rows,
                });
            }
            spans.push(Span::raw(" ".repeat(row.cols as usize)));
        }
        about.lines.push(spans);
    }
    about
}

/// The pane beside a board's rows, `body` of them from `top_row`, `w`
/// wide from `x`, for the wheel over it to scroll it, each holding the
/// most its first line shown can be.
pub(crate) fn side_hits(
    last: usize,
    x: usize,
    w: usize,
    top_row: usize,
    body: usize,
    hits: &mut Vec<HitBox>,
) {
    hits.extend((0..body).map(|i| HitBox {
        y: (top_row + i) as u16,
        x0: x as u16,
        x1: (x + w).saturating_sub(1) as u16,
        spot: Spot::Side(last),
    }));
}

/// A description under the pane's head, or a faint line saying it has
/// none, a picture with it, whole: the board shows the part of it its
/// height has room for (`About::window`).
pub(crate) fn with_description(
    head: Vec<Vec<Span<'static>>>,
    description: &str,
    place: &str,
    inner: usize,
    theme: &Theme,
    images: Option<&Images>,
) -> About {
    let described = if description.trim().is_empty() {
        About {
            lines: vec![vec![Span::styled("No description.", fg(theme.faint))]],
            pictures: Vec::new(),
        }
    } else {
        markdown_lines(description, place, inner, theme, images)
    };
    let under = head.len();
    let mut lines = head;
    lines.extend(described.lines);
    let pictures = described
        .pictures
        .into_iter()
        .map(|p| Picture {
            y: p.y + under as u16,
            ..p
        })
        .collect();
    About { lines, pictures }
}

/// When an item happened, shortly, for the column at a row's end; nothing
/// for one still to come (a meeting), whose time its detail says.
fn when(item: &Item, now_secs: i64) -> String {
    match item.time {
        Some(ms) if ms.div_euclid(1000) <= now_secs => {
            when::ago(Some(ms.div_euclid(1000)), now_secs, Said::Short)
        }
        _ => String::new(),
    }
}

/// A list: an error or how to set it up, whole; else its rows (a table's
/// with its columns' names over them and its totals under them), scrolled to
/// keep the chosen row in sight.
pub(crate) fn list(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    top_row: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let snap = &m.snap;
    let theme = &snap.theme;
    let data = &view.data;
    if let Some(setup) = &data.setup {
        for w in text::wrap(setup, cols.saturating_sub(4)) {
            lines.push(
                Row::default()
                    .put(format!("  {w}"), fg(theme.text))
                    .take()
                    .line(cols, None),
            );
        }
        return;
    }
    if let Some(error) = &data.error {
        for w in text::wrap(error, cols.saturating_sub(4)) {
            lines.push(
                Row::default()
                    .put(format!("  {w}"), fg(RED))
                    .take()
                    .line(cols, None),
            );
        }
    }
    // The Slack view's line on what your own sign-in would add.
    if let Some(note) = data
        .head
        .get("note")
        .and_then(serde_json::Value::as_str)
        .filter(|_| view.id == crate::day::slack_view::ID)
    {
        for w in text::wrap(note, cols.saturating_sub(4)) {
            lines.push(
                Row::default()
                    .put(format!("  {w}"), fg(theme.dim))
                    .take()
                    .line(cols, None),
            );
        }
    }
    if !view.loaded {
        lines.push(
            Row::default()
                .put("  Loading…", fg(theme.dim))
                .take()
                .line(cols, None),
        );
        return;
    }
    // A view's own rows, even with none where it says so.
    let own = super::mission_view::of(view.id);
    if let Some(own) = own.filter(|own| own.rows_when_empty())
        && own.rows_in_list(view, m, cols, rows, top_row, lines, hits)
    {
        return;
    }
    if data.items.is_empty() {
        if data.error.is_none() {
            let empty = data.empty.clone().unwrap_or_else(|| "Nothing here.".into());
            for w in text::wrap(&empty, cols.saturating_sub(4)) {
                lines.push(
                    Row::default()
                        .put(format!("  {w}"), fg(theme.dim))
                        .take()
                        .line(cols, None),
                );
            }
        }
        return;
    }
    if let Some(own) = own.filter(|own| !own.rows_when_empty())
        && own.rows_in_list(view, m, cols, rows, top_row, lines, hits)
    {
        return;
    }
    let table = view.table();
    let footer = table && !data.footer.is_empty();
    let body = rows.saturating_sub(1 + lines.len());
    let room = body
        .saturating_sub(usize::from(table))
        .saturating_sub(if footer { 2 } else { 0 })
        .max(1);
    let cursor = m.cursor.max(0) as usize;
    // M-j's picker's rows found by what their panes show take a row for
    // each matching line under them.
    let heights: Vec<usize> = data.items.iter().map(super::pane_search::height).collect();
    let (first, count) = if heights.iter().any(|h| *h > 1) {
        super::pane_search::window(&heights, cursor, room)
    } else {
        ((cursor + 1).saturating_sub(room), room)
    };
    let shown: Vec<(usize, &Item)> = data
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(count)
        .collect();
    // The scroll bar counts rows, so it shows what the matching lines push
    // out of sight.
    let total_rows: usize = heights.iter().sum();
    let rows_above: usize = heights.iter().take(first).sum();
    // A table's columns are as wide as their widest cell or name; the first,
    // the name, takes no more than it needs, leaving the chosen row room for
    // its `more` after the figures.
    let more_room = shown
        .iter()
        .map(|(_, i)| i.more.first().map_or(0, |m| width(m) + 2))
        .max()
        .unwrap_or(0)
        .min(40);
    let mut table_widths: Vec<usize> = Vec::new();
    if table {
        table_widths = data
            .columns
            .iter()
            .enumerate()
            .map(|(c, column)| {
                shown
                    .iter()
                    .map(|(_, i)| i.cells.get(c).map_or(0, |x| width(x)))
                    .chain(std::iter::once(data.footer.get(c).map_or(0, |x| width(x))))
                    .chain(std::iter::once(width(&column.heading)))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let rest: usize = table_widths.iter().skip(1).map(|w| w + 2).sum();
        if let Some(w0) = table_widths.first_mut() {
            *w0 = 8.max((*w0).min(cols.saturating_sub(4 + more_room + rest)));
        }
    }
    let table_row = |cells: &[String], style: &dyn Fn(usize) -> Style| -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        for (c, w) in table_widths.iter().enumerate() {
            if c > 0 {
                spans.push(Span::raw("  "));
            }
            let cell = text::cut(cells.get(c).map_or("", String::as_str), *w);
            let gap = " ".repeat(w.saturating_sub(width(&cell)));
            let right = data.columns.get(c).is_some_and(|col| col.right);
            let text = if right {
                format!("{gap}{cell}")
            } else {
                format!("{cell}{gap}")
            };
            spans.push(Span::styled(text, style(c)));
        }
        spans
    };
    if table {
        let headings: Vec<String> = data.columns.iter().map(|c| c.heading.clone()).collect();
        let mut row = Row::default();
        row.put("   ", Style::new());
        row.spans.extend(table_row(&headings, &|_| bold(theme.dim)));
        lines.push(row.line(cols, None));
    }
    // Rows with cells (the Work map) line up in columns, each as wide as its
    // widest cell on the screen, up to a cap; the title takes what is left.
    let caps = [12usize, usize::MAX, 7, 28, 14];
    let mut widths: Vec<usize> = caps
        .iter()
        .enumerate()
        .map(|(c, cap)| {
            shown
                .iter()
                .filter(|(_, i)| !i.cells.is_empty() && !table)
                .map(|(_, i)| i.cells.get(c).map_or(0, |x| width(x)))
                .max()
                .unwrap_or(0)
                .min(*cap)
        })
        .collect();
    let others: usize = widths
        .iter()
        .enumerate()
        .filter(|(c, _)| *c != 1)
        .map(|(_, w)| w + 2)
        .sum();
    widths[1] = 10.max(widths[1].min(cols.saturating_sub(12 + others)));
    // A row with a value beside its label (a setting, a file of yours): the labels as wide as the widest, and the
    // values too (up to 40), never under 13 so Settings' stay where they were.
    fn valued(i: &Item) -> Option<&str> {
        i.data.get("value").and_then(serde_json::Value::as_str)
    }
    let label_width = shown
        .iter()
        .filter(|(_, i)| {
            i.data.get("setting").is_some() || i.data.get("own").is_some() || valued(i).is_some()
        })
        .map(|(_, i)| width(&i.title))
        .max()
        .unwrap_or(0)
        // Whole up to 40, never past half the row.
        .min(40)
        .min(cols / 2);
    let value_width = shown
        .iter()
        .filter_map(|(_, i)| valued(i))
        .map(width)
        .max()
        .unwrap_or(0)
        .clamp(13, 40);
    // Keys (the Keys view) line up as the key, what it does, then its tags,
    // the key column as wide as the widest key, so none is cut.
    let key_width = shown
        .iter()
        .filter_map(|(_, i)| super::keymap::key_of(i))
        .map(width)
        .max()
        .unwrap_or(0);
    // The Notifications view says when each came, its column as wide as
    // the longest it shows; every other view, how long ago, in five.
    let now = jiff::Timestamp::from_second(snap.now_secs)
        .unwrap_or_default()
        .to_zoned(snap.tz.clone());
    let own = super::mission_view::of(view.id);
    let row_when = |item: &Item| own.and_then(|own| own.row_when(item, &now, cols));
    let when_w = shown
        .iter()
        .filter_map(|(_, i)| row_when(i))
        .map(|w| width(&w))
        .max()
        .unwrap_or(0)
        .max(5);
    // The rows a column narrower while the scroll bar is beside them.
    let full = cols;
    let cols = if snap.rules.scroll_bars && total_rows > room && cols > 1 {
        cols - 1
    } else {
        cols
    };
    let rows_from = lines.len();
    for (index, item) in shown {
        let chosen = index == cursor && m.cursor >= 0;
        let fill = if chosen {
            Some(theme.highlight)
        } else if m.hover == Some(Spot::Index(index as isize)) {
            Some(theme.panel)
        } else {
            None
        };
        let name = if chosen {
            bold(theme.bright)
        } else {
            fg(theme.text)
        };
        hits.push(HitBox {
            y: (top_row + lines.len()) as u16,
            x0: 0,
            x1: cols.saturating_sub(1) as u16,
            spot: Spot::Index(index as isize),
        });
        let mut row = Row::default();
        // A source's heading in the Notifications view, open or folded,
        // and a sub-heading under one.
        if super::history::group_heading(item).is_some() || super::history::is_part(item) {
            let count = item
                .data
                .get("count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if super::history::is_part(item) {
                row.put(format!("   {}", item.title), fg(theme.dim));
            } else {
                let folded = super::history::folded(item);
                row.put(if folded { " ▸ " } else { " ▾ " }, fg(theme.dim))
                    .put(item.title.to_uppercase(), bold(theme.dim));
            }
            // Under a filter its rows are the matches, not its count.
            if !super::history::under_filter(item) {
                row.put(format!(" {count}"), fg(theme.faint));
            }
            if super::history::folded(item) {
                row.put("   folded", fg(theme.faint));
            }
            lines.push(row.line(cols, fill));
            continue;
        }
        if views::is_header(item) {
            let count = item
                .data
                .get("count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            row.put(format!(" {}", item.title.to_uppercase()), bold(theme.dim))
                .put(format!(" {count}"), fg(theme.faint));
            lines.push(row.line(cols, fill));
            continue;
        }
        if let Some(key) = super::keymap::key_of(item) {
            row.put("   ", Style::new())
                .put(text::pad(key, key_width), bold(theme.bright))
                .put("  ", Style::new())
                .put(item.title.clone(), name)
                .put("  ", Style::new());
            // A key keys.json bound is yours.
            if super::keymap::yours_of(item) {
                for s in kit::chip("yours", Tone::Needs, m.snap.caps, theme) {
                    row.put(s.content.into_owned(), s.style);
                }
            }
            row.put(item.detail.clone(), fg(theme.faint));
            lines.push(row.line(cols, fill));
            continue;
        }
        row.put(" ", Style::new());
        row.spans.push(item_mark(item, theme));
        row.put(" ", Style::new());
        if let Some(value) = item.data.get("value").and_then(serde_json::Value::as_str) {
            let value_style = if item.state == State::Active {
                fg(theme.bright)
            } else {
                fg(theme.dim)
            };
            row.put(text::pad(&item.title, label_width), name)
                .put("  ", Style::new())
                .put(text::pad(value, value_width), value_style)
                .put(" ", Style::new());
            if item.data["computer"] == true {
                row.spans.extend(kit::chip(
                    super::settings_view::COMPUTER_CHIP,
                    Tone::Dim,
                    snap.caps,
                    theme,
                ));
                row.put(" ", Style::new());
            }
            if item.data["changed"] == true {
                row.spans
                    .extend(kit::chip("changed", Tone::Needs, snap.caps, theme));
            }
            row.put(item.detail.clone(), fg(theme.dim));
            lines.push(row.line(cols, fill));
            continue;
        }
        if table {
            row.spans.extend(table_row(&item.cells, &|c| {
                if c == 0 { name } else { fg(theme.text) }
            }));
            if chosen && let Some(more) = item.more.first() {
                row.put(format!("  {more}"), fg(theme.dim));
            }
            lines.push(row.line(cols, fill));
            continue;
        }
        if !item.cells.is_empty() {
            for (c, cell) in item.cells.iter().enumerate().take(widths.len()) {
                if c > 0 {
                    row.put("  ", Style::new());
                }
                let style = match c {
                    1 => name,
                    0 => fg(theme.text),
                    _ => fg(theme.dim),
                };
                row.put(text::pad(cell, widths[c]), style);
            }
            if chosen && let Some(more) = item.more.first() {
                row.put(format!("  {more}"), fg(theme.dim));
            }
            lines.push(row.line(cols, fill));
            let needle = m
                .filter
                .as_ref()
                .map(|f| f.typed().trim().to_lowercase())
                .unwrap_or_default();
            for found in found_lines(item, &needle, cols, theme) {
                hits.push(HitBox {
                    y: (top_row + lines.len()) as u16,
                    x0: 0,
                    x1: cols.saturating_sub(1) as u16,
                    spot: Spot::Index(index as isize),
                });
                lines.push(Line {
                    spans: kit::fit(found, cols, Style::new()),
                    fill,
                });
            }
            continue;
        }
        // A kept notification says what it led to and whether the sidebar
        // still shows it in its detail's place.
        let detail = match super::history::notice_of(item) {
            Some((sidebar, led_to)) => [led_to, sidebar]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            None => item.detail.clone(),
        };
        row.put(item.title.clone(), name)
            .put("  ", Style::new())
            .put(detail, fg(theme.dim));
        let at = row_when(item).unwrap_or_else(|| when(item, snap.now_secs));
        let mut spans = row.fitted(cols.saturating_sub(when_w + 1), Style::new());
        spans.push(Span::styled(format!("{at:>when_w$} "), fg(theme.faint)));
        lines.push(Line { spans, fill });
    }
    rows_bar(
        &mut lines[rows_from..],
        (total_rows, rows_above, room),
        full,
        m,
    );
    let cols = full;
    if footer {
        while lines.len() + 3 < rows {
            lines.push(Row::default().line(cols, None));
        }
        lines.push(
            Row::default()
                .put(
                    format!(" {}", "─".repeat(cols.saturating_sub(2))),
                    fg(theme.faint),
                )
                .take()
                .line(cols, None),
        );
        let mut row = Row::default();
        row.put("   ", Style::new());
        row.spans
            .extend(table_row(&data.footer, &|_| bold(theme.text)));
        lines.push(row.line(cols, None));
    }
}

/// A tone by the name src/mission/views.rs gives it.
pub(crate) fn tone_named(name: &str) -> Tone {
    match name {
        "needs" => Tone::Needs,
        "working" => Tone::Working,
        "landing" => Tone::Landing,
        "done" => Tone::Done,
        "failed" => Tone::Failed,
        "dim" => Tone::Dim,
        "text" => Tone::Text,
        _ => Tone::Faint,
    }
}

/// An image atom (src/ui/images.rs) a board places once its lines are
/// drawn: its name, which the next draw replaces in place, where it starts,
/// how wide and tall, and what it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub name: String,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub shape: Shape,
}

/// What an image atom draws: a meter (`images::meter`) how full, in what
/// color, with a tick; a series of bars (`images::series`) scaled to
/// `max`, what is past `over` red, with its `marks` (a chart's outlined
/// part, grid and "now" edge), which one row tall is a sparkline; a
/// setting's switch (`images::switch`), on or off; or the keyboard as a heatmap (`images::keyboard`), how often each key was
/// pressed, with the keys of a group outlined; or someone's avatar
/// (`images::avatar`), their photo from the snapshot's `photos` once it
/// has loaded, else the initial of `label` on `color`.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Meter {
        frac: f32,
        color: Color,
        tick: Option<f32>,
    },
    Series {
        bars: Vec<crate::ui::images::Bar>,
        max: f32,
        over: Option<f32>,
        marks: crate::ui::images::Marks,
    },
    Switch {
        on: bool,
    },
    Keyboard {
        heat: crate::ui::images::Heat,
        outlined: crate::ui::images::Outlined,
    },
    Avatar {
        who: Option<crate::photos::Who>,
        label: String,
        color: Color,
    },
    /// A Slack file's picture (`images::picture_shared`), from the
    /// snapshot's `slack_pictures` by its file ID.
    Picture {
        key: String,
    },
    /// A Slack workspace's own emoji (`images::emoji`), from the
    /// snapshot's `slack_emoji` by its name.
    Emoji {
        name: String,
    },
    /// A closed tab's last screen (`images::screen`), the Reopen view's.
    Screen {
        shot: std::sync::Arc<crate::usage::shots::Shot>,
    },
}

impl Image {
    /// A meter one row tall.
    pub(crate) fn meter(
        name: String,
        x: usize,
        y: usize,
        width: usize,
        frac: f32,
        color: Color,
    ) -> Image {
        Image {
            name,
            x: x as u16,
            y: y as u16,
            width: width as u16,
            height: 1,
            shape: Shape::Meter {
                frac,
                color,
                tick: None,
            },
        }
    }

    /// Someone's avatar at `x`, `y`, as large as `size` (`kit::avatar`,
    /// board 0d): their photo over the kit's text form, else that text, its
    /// color from their name whatever service `who` is from.
    pub fn avatar(
        name: String,
        (x, y): (usize, usize),
        who: Option<crate::photos::Who>,
        person: &str,
        size: kit::AvatarSize,
    ) -> Image {
        Image {
            name,
            x: x as u16,
            y: y as u16,
            width: size.cols() as u16,
            height: size.rows() as u16,
            shape: Shape::Avatar {
                who,
                label: person.to_string(),
                color: Color::Indexed(kit::avatar_color(person)),
            },
        }
    }

    /// How full a meter is; `None` for any other shape.
    pub fn frac(&self) -> Option<f32> {
        match self.shape {
            Shape::Meter { frac, .. } => Some(frac),
            Shape::Series { .. }
            | Shape::Switch { .. }
            | Shape::Keyboard { .. }
            | Shape::Avatar { .. }
            | Shape::Picture { .. }
            | Shape::Emoji { .. }
            | Shape::Screen { .. } => None,
        }
    }
}

/// The spans lit under the mouse, on the panel's surface.
pub(super) fn lit(spans: Vec<Span<'static>>, theme: &Theme) -> Vec<Span<'static>> {
    spans
        .into_iter()
        .map(|s| {
            let style = s.style.bg(theme.panel);
            Span::styled(s.content, style)
        })
        .collect()
}

impl Row {
    /// The row as built so far, taken out of a chain of `put`s.
    pub(crate) fn take(&mut self) -> Row {
        Row {
            spans: std::mem::take(&mut self.spans),
        }
    }
}

// ── The whole screen ────────────────────────────────────────────────────────

/// The keys the footer names for the view in front, each a key and what it
/// does (a pair with no key is words of its own).
pub(crate) fn hints(
    m: &Mission,
    view: Option<&View>,
    beside: bool,
    resizes: bool,
) -> Vec<(String, String)> {
    let pairs = |p: &[(&str, &str)]| -> Vec<(String, String)> {
        p.iter()
            .map(|(k, w)| (k.to_string(), w.to_string()))
            .collect()
    };
    // After `C-w`, its second key.
    if m.window_waits(crate::util::now_ms()) {
        let mut out = pairs(&[
            ("C-w", ""),
            ("h l", "left, right pane"),
            ("w W", "next, last pane"),
        ]);
        if !m.sections().is_empty() {
            out.extend(pairs(&[("j k", "next, last section")]));
        }
        return out;
    }
    // Several views at once: Tab goes between them, Esc back to one; the
    // focused view's pane beside, when it has the focus, scrolls.
    let grid_moves = if m.pane_now() == super::Pane::Beside {
        ("jk", "scroll")
    } else {
        ("jk", "move")
    };
    if m.grid.is_some() && !m.filter.as_ref().is_some_and(|f| f.is_open()) && m.jump.is_none() {
        let mut out = pairs(&[
            ("tab", "next view"),
            grid_moves,
            ("Enter", "actions"),
            ("m", "view actions"),
        ]);
        if beside && crate::settings::is_on(settings::Key::CTRL_W_PANES) {
            out.extend(pairs(&[("C-w h l", "panes")]));
        }
        if resizes && !m.snap.side_keys.is_empty() {
            out.push((m.snap.side_keys.clone(), "width".to_string()));
        }
        out.extend(pairs(&[("esc", "one view")]));
        return out;
    }
    if m.jump.is_some() {
        return pairs(&[
            ("", "type a view's name"),
            ("Enter", "go there"),
            ("esc", "cancel"),
        ]);
    }
    // While a filter types, letters are the filter's, not keys, and what
    // is typed leads the line: the bar it ends may be too wide to show it.
    if let Some(f) = m.filter.as_ref().filter(|f| f.is_open()) {
        let typed: String = f
            .spans(Style::new(), Style::new())
            .into_iter()
            .map(|s| s.content)
            .collect();
        let mut out = vec![(typed, String::new())];
        out.extend(pairs(&[("↑↓", "move")]));
        out.extend(if m.picker {
            pairs(&[("Enter", "actions"), ("esc", "close")])
        } else {
            pairs(&[("Enter", "keep it"), ("esc", "clear")])
        });
        return out;
    }
    // The bar names the keys through its groups and views.
    let next: &[(&str, &str)] = if m.snap.tab_focus {
        &[("tab", "focus")]
    } else {
        &[("tab", "next view")]
    };
    let close: &[(&str, &str)] = &[("?", "keys"), ("esc", "close")];
    let panel = view
        .and_then(|v| super::mission_view::of(v.id))
        .is_some_and(|own| own.panel_hint(m));
    let with = |first: &[(&str, &str)]| {
        let mut out = pairs(first);
        if beside {
            out.extend(pairs(&[("J K", "scroll")]));
        }
        if (beside || panel) && crate::settings::is_on(settings::Key::CTRL_W_PANES) {
            out.extend(pairs(&[("C-w h l", "panes")]));
        }
        if resizes && !m.snap.side_keys.is_empty() {
            out.push((m.snap.side_keys.clone(), "width".to_string()));
        }
        out.extend(pairs(next));
        out.extend(pairs(close));
        out
    };
    // Every view: Enter the chosen item's actions, `m` the view's, after
    // the keys that move, in the canvas's words where it words them for
    // the view.
    let with_acts = |moves: &[(&str, &str)], enter: &str, view: &str, rest: &[(&str, &str)]| {
        let mut first = moves.to_vec();
        first.extend([("Enter", enter), ("m", view)]);
        first.extend_from_slice(rest);
        with(&first)
    };
    const ACTS: &str = "actions";
    const VIEW: &str = "view actions";
    let filter: &[(&str, &str)] = &[("/", "filter")];
    match m.pane_now() {
        super::Pane::Panel => {
            return with(
                view.and_then(|v| super::mission_view::of(v.id))
                    .map_or(&[("jk", "category"), ("Enter", "its options")], |own| {
                        own.panel_hints()
                    }),
            );
        }
        super::Pane::Beside => {
            return with(&[
                ("jk", "scroll"),
                ("g G", "top, end"),
                ("Enter", ACTS),
                ("m", VIEW),
            ]);
        }
        super::Pane::List => {}
    }
    let Some(view) = view else {
        return with_acts(&[("hjkl", "move")], ACTS, VIEW, filter);
    };
    if let Some(own) = super::mission_view::of(view.id) {
        let h = own.hints(view, m);
        return with_acts(h.moves, h.enter, h.menu, h.rest);
    }
    with_acts(&[("jk", "move")], ACTS, VIEW, filter)
}

/// The key a footer's label names: its arrows and words as the keys
/// they are, a single key as it is written; none for a pair (`jk`, `J K`),
/// whose rows and pane take the click themselves.
pub(crate) fn footer_key(label: &str) -> Option<crate::mux::input::Key> {
    let name = match label {
        "↵" | "Enter" => "Enter",
        "esc" => "Escape",
        "tab" => "Tab",
        l if l.chars().count() == 1 || l.starts_with("M-") || l == "C-w" => l,
        _ => return None,
    };
    crate::mux::input::Key::parse(name)
}

/// The footer, whose keys take a click and a Tab stop: the kit's hints,
/// each key that names one a spot (`Spot::Key`) at row `y`, lit under the
/// mouse.
pub(crate) fn key_footer(
    pairs: &[(String, String)],
    m: &Mission,
    theme: &Theme,
    (y, cols): (u16, usize),
    hits: &mut Vec<HitBox>,
) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut x = 1;
    for (key, what) in pairs {
        let p: [(&str, &str); 1] = [(key.as_str(), what.as_str())];
        // The kit's hints, each key in the accent.
        let mut spans = kit::hints(&p, theme);
        if !out.is_empty() {
            out.push(Span::raw("  "));
            x += 2;
        }
        // Only a key the line shows whole takes a click and a Tab stop: one
        // past the screen's edge, cut off, is no control to reach, though
        // what it does may run past it.
        let shown = |end: usize| x + end < cols;
        // The keys it names, each with the byte it starts at and its length
        // in bytes: the label's one key, or each key of a group (`jk`,
        // `H L`, `[ ]`, `↑↓`), as long as every one of them is a key. Words
        // with nothing said of them (a filter being typed) are no keys.
        let keys: Vec<(crate::mux::input::Key, usize, usize)> = match footer_key(key) {
            _ if what.is_empty() => Vec::new(),
            // Keys whole, one or a space apart (`C-h`, `M-h M-l`, the pane
            // resize keys as keys.json binds them), each a control of its
            // own; a group of single keys (`J K`, `C-w h l`) is no such.
            None if key.split(' ').all(|t| t.chars().count() > 1)
                && key
                    .split(' ')
                    .all(|t| crate::mux::input::Key::parse(t).is_some()) =>
            {
                let mut at = 0;
                key.split(' ')
                    .filter_map(|t| {
                        let start = at;
                        at += t.len() + 1;
                        crate::mux::input::Key::parse(t).map(|k| (k, start, t.len()))
                    })
                    .collect()
            }
            // `C-w` and its directions are a sequence, no key each.
            None if key.starts_with("C-") => Vec::new(),
            Some(k) => vec![(k, 0, key.len())],
            None => {
                let named = |c: char| {
                    let name = match c {
                        '↑' => "Up".to_string(),
                        '↓' => "Down".to_string(),
                        c => c.to_string(),
                    };
                    crate::mux::input::Key::parse(&name)
                };
                let each: Vec<_> = key
                    .char_indices()
                    .filter(|(_, c)| *c != ' ')
                    .map(|(at, c)| named(c).map(|k| (k, at, c.len_utf8())))
                    .collect();
                if each.iter().all(Option::is_some) {
                    each.into_iter().flatten().collect()
                } else {
                    Vec::new()
                }
            }
        };
        let keys: Vec<_> = keys
            .into_iter()
            .filter(|&(_, at, w)| shown(width(&key[..at + w])))
            .collect();
        if !keys.is_empty() {
            let style = spans[0].style;
            let lit = |k| m.hover == Some(Spot::Key(k)) || m.focus == Some(Focus::Key(k));
            // A group's letters are spans of their own, so the one a click
            // or Tab's focus is on lights alone.
            let mut parts: Vec<Span<'static>> = Vec::new();
            let mut done = 0;
            for &(k, at, w) in &keys {
                if at > done {
                    parts.push(Span::styled(key[done..at].to_string(), style));
                }
                let mut part_style = style;
                // Lit under the mouse, and with Tab's focus on it, so Enter
                // and Space show what they press.
                if lit(k) {
                    part_style = part_style.add_modifier(Modifier::REVERSED);
                }
                parts.push(Span::styled(key[at..at + w].to_string(), part_style));
                // Its columns: what is before it, then its own width.
                let from = x + width(&key[..at]);
                hits.push(HitBox {
                    y,
                    x0: from as u16,
                    x1: (from + width(&key[at..at + w])).saturating_sub(1) as u16,
                    spot: Spot::Key(k),
                });
                done = at + w;
            }
            if done < key.len() {
                parts.push(Span::styled(key[done..].to_string(), style));
            }
            spans.splice(0..1, parts);
        }
        x += text::spans_width(&spans);
        out.extend(spans);
    }
    out
}

/// The bar's first row, with easy mode's × at its right end when it has
/// one, and `right` flush against that end, a column in, where the row
/// leaves it room two columns clear of what is before it.
fn with_close(
    mut head: Row,
    right: Vec<Span<'static>>,
    m: &Mission,
    cols: usize,
    hits: &mut Vec<HitBox>,
) -> Line {
    let closes = m.snap.close && cols > 8;
    let room = if closes {
        cols - width(CLOSE) - 1
    } else {
        cols
    };
    let right_w = text::spans_width(&right);
    if right_w > 0 && head.width() + 2 + right_w < room {
        head.put(" ".repeat(room - 1 - right_w - head.width()), Style::new());
        head.spans.extend(right);
    }
    if !closes {
        return head.line(cols, None);
    }
    let mut spans = head.fitted(room, Style::new());
    let lit = m.focus == Some(Focus::Close) || m.hover == Some(Spot::Close);
    let mut style = bold(m.snap.theme.bright);
    if lit {
        style = style.add_modifier(Modifier::REVERSED);
    }
    spans.push(Span::styled(CLOSE, style));
    spans.push(Span::raw(" "));
    hits.insert(
        0,
        HitBox {
            y: 0,
            x0: (cols - width(CLOSE) - 1) as u16,
            x1: (cols - 2) as u16,
            spot: Spot::Close,
        },
    );
    Line { spans, fill: None }
}

/// What the header shows besides the view's name: the view's facts (the
/// Reminders' or the Routines' words; on Tabs, how many tabs there are and
/// how many need you, at its right end), the filter, and whether the
/// filter takes a click.
struct Bar {
    counts: Vec<Span<'static>>,
    /// Whether the counts are the view's own words, said after its name.
    own_counts: bool,
    filter: Vec<Span<'static>>,
    filter_hit: bool,
}

/// The header over the view in front (board 64), since its
/// groups and views are listed down the side (src/mission/nav.rs): the
/// view's name, its group and its facts (the Reminders' or the Routines'
/// words, with several views at once how many), then the filter, and on
/// Tabs how many tabs there are and how many need you at its right end
/// (board 3); a rule under it and a line clear, so the view starts where
/// it did under the two-row bar.
fn header(m: &Mission, mut bar: Bar, cols: usize, lines: &mut Vec<Line>, hits: &mut Vec<HitBox>) {
    let theme = &m.snap.theme;
    let gridded = m.grid_shown().len();
    let (name, group) = super::nav::header_words(m, m.view);
    let mut head = Row::default();
    head.put(" ", Style::new())
        .put(name, Tone::Text.bold(theme));
    if !group.is_empty() {
        head.put(format!("   {group}"), Tone::Dim.style(theme));
    }
    if let Some(repo) = m.snap.repo_filter.as_ref().filter(|_| m.view == 0) {
        head.put(format!("   Filtered to {repo}"), Tone::Dim.style(theme));
    }
    if gridded > 0 {
        head.put(
            format!(" · {gridded} views at once"),
            Tone::Dim.style(theme),
        );
    } else if !bar.counts.is_empty() && bar.own_counts {
        head.put("   ", Style::new());
        head.spans.extend(std::mem::take(&mut bar.counts));
    }
    let right = if gridded == 0 && m.current().is_none() {
        std::mem::take(&mut bar.counts)
    } else {
        Vec::new()
    };
    if !bar.filter.is_empty() && bar.filter_hit {
        let x = head.width() + 2;
        hits.push(HitBox {
            y: 0,
            x0: x as u16,
            x1: (head.width() + text::spans_width(&bar.filter)).saturating_sub(1) as u16,
            spot: Spot::Filter,
        });
    }
    head.spans.extend(bar.filter);
    lines.push(with_close(head, right, m, cols, hits));
    lines.push(Line {
        spans: vec![kit::rule(cols, theme)],
        fill: None,
    });
    lines.push(Line {
        spans: vec![Span::raw(" ".repeat(cols))],
        fill: None,
    });
}

/// Mission control's lines for a screen `cols` by `rows`, and where a click
/// on each part lands.
pub fn screen(m: &Mission, cols: usize, rows: usize) -> (Vec<Line>, Vec<HitBox>) {
    let (lines, hits, _, _) = drawn(m, cols, rows);
    (lines, hits)
}

/// The screen as `screen` draws it, with what is placed over it as images:
/// the meters, charts and sparklines (the Autopilot, Resources and Usage
/// boards') and the pictures (the diagrams of the
/// description beside the PR and ticket boards, and of the plan beside the
/// Autopilot board).
pub fn drawn(
    m: &Mission,
    cols: usize,
    rows: usize,
) -> (Vec<Line>, Vec<HitBox>, Vec<Image>, Vec<Picture>) {
    let mut hits = Vec::new();
    let mut meters = Vec::new();
    let mut lines = bar(m, cols, &mut hits);
    let view = m.view.checked_sub(1).and_then(|i| m.snap.views.get(i));
    let pictures = body(m, view, cols, rows, &mut lines, &mut hits, &mut meters);
    let (lines, hits, meters) = finish(m, view, cols, rows, lines, hits, meters);
    (lines, hits, meters, pictures)
}

/// The bar: the header over the view in front (`header`),
/// else one row naming every view.
pub(super) fn bar(m: &Mission, cols: usize, hits: &mut Vec<HitBox>) -> Vec<Line> {
    let snap = &m.snap;
    let theme = &snap.theme;
    // The filter, a view's name being typed, or, with Tab moving focus, a
    // stop of its own even while empty on a view that filters.
    let view = m.view.checked_sub(1).and_then(|i| snap.views.get(i));
    let on_board = view.is_some_and(|v| v.columns().is_some());
    let filter_lit = m.focus == Some(Focus::Filter) || m.hover == Some(Spot::Filter);
    let reverse = |s: Style, on: bool| {
        if on {
            s.add_modifier(Modifier::REVERSED)
        } else {
            s
        }
    };
    let filter_stop = snap.tab_focus && m.jump.is_none() && !on_board;
    let mut filter: Vec<Span<'static>> = Vec::new();
    if let Some(j) = &m.jump {
        filter.push(Span::raw("  "));
        filter.push(Span::styled(format!("view: {}", j.text), fg(YELLOW)));
        filter.push(Span::styled("▏", fg(theme.dim)));
    } else if let Some(f) = &m.filter {
        filter.push(Span::raw("  "));
        filter.extend(f.spans(reverse(fg(YELLOW), filter_lit), fg(theme.dim)));
    } else if filter_stop {
        filter.push(Span::raw("  "));
        filter.push(Span::styled(
            " / filter ",
            reverse(fg(theme.dim), filter_lit),
        ));
    }
    // A view says its own words at the bar's right, else the tabs' counts.
    let own_words = view.and_then(|v| super::mission_view::of(v.id)?.header_words(v, m));
    let own_counts = own_words.is_some();
    let counts = match own_words {
        Some(words) => vec![Span::styled(words, fg(theme.dim))],
        None => vec![Span::styled(
            tabs_words(&snap.tabs, &snap.rules),
            Tone::Dim.style(theme),
        )],
    };
    let mut lines = Vec::new();
    let bar = Bar {
        counts,
        own_counts,
        filter,
        filter_hit: filter_stop || (m.filter.is_some() && snap.tab_focus),
    };
    header(m, bar, cols, &mut lines, hits);
    lines
}

/// What is under the bar for view `view` (`None` the tabs) on a screen
/// `cols` by `rows`, after the `lines` already there, and the pictures
/// placed over it.
pub(super) fn body(
    m: &Mission,
    view: Option<&View>,
    cols: usize,
    rows: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
    meters: &mut Vec<Image>,
) -> Vec<Picture> {
    let mut pictures = Vec::new();
    match view {
        None => super::tabs_view::draw(m, cols, rows, lines, hits),
        Some(v) => {
            if let Some(own) = super::mission_view::of(v.id) {
                let canvas = super::mission_view::Canvas {
                    cols,
                    rows,
                    lines,
                    hits,
                    meters,
                    pictures: &mut pictures,
                };
                own.draw(v, m, canvas);
            } else {
                list(v, cols, rows, m, 0, lines, hits);
            }
        }
    }
    pictures
}

/// With the pane beside a list focused (`C-w l`, a click in it), the rule
/// between them in the accent along the pane's rows: the rule a few
/// columns left of where each row's pane starts, whichever board drew it
/// (alone, or with the space after it, as the PR and ticket boards draw it).
fn light_divider(lines: &mut [Line], hits: &[HitBox], theme: &Theme) {
    let accent = Tone::Accent.style(theme);
    for h in hits.iter().filter(|h| matches!(h.spot, Spot::Side(_))) {
        let Some(line) = lines.get_mut(h.y as usize) else {
            continue;
        };
        let from = (h.x0 as usize).saturating_sub(super::RULE_ROOM as usize);
        let mut x = 0;
        for span in line.spans.iter_mut() {
            let w = width(&span.content);
            if span.content.trim() == "│" && x >= from && x < h.x0 as usize {
                span.style = span.style.patch(accent);
            }
            x += w;
            if x >= h.x0 as usize {
                break;
            }
        }
    }
}

/// The lines cut or padded to the screen's rows, and the footer: the keys,
/// or what the last action did.
pub(super) fn finish(
    m: &Mission,
    view: Option<&View>,
    cols: usize,
    rows: usize,
    mut lines: Vec<Line>,
    mut hits: Vec<HitBox>,
    mut meters: Vec<Image>,
) -> (Vec<Line>, Vec<HitBox>, Vec<Image>) {
    let snap = &m.snap;
    let theme = &snap.theme;
    lines.truncate(rows.saturating_sub(1));
    while lines.len() < rows.saturating_sub(1) {
        lines.push(Row::default().line(cols, None));
    }
    let mut keys_hit = Vec::new();
    let foot = match &m.note {
        Some(note) => Row::default()
            .put(format!(" {note}"), fg(theme.bright))
            .take(),
        None => {
            let mut row = Row::default();
            row.put(" ", Style::new());
            let beside = hits.iter().any(|h| matches!(h.spot, Spot::Side(_)));
            let resizes = hits.iter().any(|h| matches!(h.spot, Spot::SideEdge(_)));
            let pairs = hints(m, view, beside, resizes);
            // Every footer's keys take a click and a Tab stop,
            // or without.
            let y = rows.saturating_sub(1) as u16;
            row.spans
                .extend(key_footer(&pairs, m, theme, (y, cols), &mut keys_hit));
            row
        }
    };
    lines.push(foot.line(cols, None));
    if m.pane_now() == super::Pane::Beside {
        light_divider(&mut lines, &hits, theme);
    }
    hits.retain(|h| (h.y as usize) < rows.saturating_sub(1));
    hits.extend(keys_hit);
    meters.retain(|image| (image.y + image.height) as usize <= rows.saturating_sub(1));
    (lines, hits, meters)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sidebar::model::TabModel;

    use crate::items::ViewData;
    use crate::mission::Snapshot;
    use crate::mux::TabId;
    use crate::sidebar::claude::SessionRef;
    use crate::sidebar::model::tests::rules;

    #[test]
    fn a_focused_pane_beside_lights_the_rule_before_it_alone_or_with_its_space() {
        let theme = Mission::new().snap.theme;
        let accent = Tone::Accent.style(&theme).fg;
        for rule in ["│", "│ "] {
            let mut lines = vec![Line {
                spans: vec![Span::raw("list"), Span::raw(rule), Span::raw("pane")],
                fill: None,
            }];
            let x0 = 4 + width(rule) as u16;
            let hits = [HitBox {
                y: 0,
                x0,
                x1: 20,
                spot: Spot::Side(3),
            }];
            light_divider(&mut lines, &hits, &theme);
            assert_eq!(lines[0].spans[1].style.fg, accent, "{rule:?}");
            assert_ne!(lines[0].spans[2].style.fg, accent);
        }
    }

    pub(crate) fn tab(n: u32, name: &str) -> TabModel {
        let mut t = TabModel::new(TabId(n), n as usize, name);
        t.claude = Some(SessionRef {
            session_id: "s".into(),
            ..SessionRef::default()
        });
        t.path = Some("/work".into());
        t
    }

    pub(crate) fn mission(tabs: Vec<TabModel>, views: Vec<View>) -> Mission {
        let mut m = Mission::new();
        m.snap = Snapshot {
            tabs,
            views,
            rules: rules(),
            theme: Theme::DARK,
            tab_focus: true,
            nav_follow: false,
            side_keys: String::new(),
            close: false,
            now_secs: rules().now_secs(),
            tz: jiff::tz::TimeZone::UTC,
            frame: 0,
            screens: Default::default(),
            pilot: None,
            all_tabs: Vec::new(),
            repo_filter: None,
            caps: false,
            cell: None,
            diagrams: Default::default(),
            notice_counts: None,
            notices_grouped: false,
            photos: Default::default(),
            calendar_next: None,
            calendar_notes: Vec::new(),
            inbox_ticket: None,
            inbox_links: Default::default(),
            slack_thread: None,
            slack_pictures: Default::default(),
            slack_emoji: Default::default(),
            slack_work: Vec::new(),
            slack_thread_failed: None,
            slack_files_failed: Default::default(),
            slack_files_kept: Default::default(),
            reopen_shot: None,
        };
        m
    }

    pub(crate) fn texts(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.text().trim_end().to_string())
            .collect()
    }

    #[test]
    fn a_filter_being_typed_leads_the_keys_line() {
        let mut m = mission(vec![tab(1, "one"), tab(2, "two")], Vec::new());
        m.filter = Some(crate::ui::menu::Filter::of("tw", true));
        let (lines, _) = screen(&m, 60, 20);
        let keys = texts(&lines).last().cloned().unwrap();
        assert!(
            keys.starts_with(" /tw▏  ↑↓ move  Enter keep it"),
            "{keys:?}"
        );
        m.picker = true;
        let (lines, _) = screen(&m, 60, 20);
        let keys = texts(&lines).last().cloned().unwrap();
        assert!(keys.contains("Enter actions  esc close"), "{keys:?}");
        assert!(!keys.contains("jk"), "j and k are typed: {keys:?}");
    }

    #[test]
    fn every_line_is_the_screens_width() {
        let m = mission(
            vec![
                tab(1, "one"),
                tab(2, "a very long name ".repeat(9).as_str()),
            ],
            Vec::new(),
        );
        let (lines, _) = screen(&m, 100, 30);
        assert_eq!(lines.len(), 30);
        for l in &lines {
            assert_eq!(width(&l.text()), 100, "{:?}", l.text());
        }
    }

    // test/tmux-sidebar.test.js's "while a note is worked continuously,
    // mission control's Tabs view leads with its line, which the cursor and
    // a click reach above the cards".
    #[test]
    fn the_note_worked_continuously_leads_the_tabs_above_the_cards() {
        let mut m = mission(vec![tab(1, "one"), tab(2, "two")], Vec::new());
        m.snap.pilot = Some(crate::autopilot::Summary {
            note: "Work".into(),
            busy: 2,
            open: 4,
            slots: 3,
            cap: 5,
            next: "Next thing".into(),
            paused: false,
            away: false,
            ready_only: false,
            skipped: 1,
            spend_limit: 0.0,
            spent: 0.0,
            weekly_limit: 0,
            weekly: None,
            lands_alone: false,
            hands_free: false,
            drained: false,
            way: None,
        });
        m.cursor = -1;
        let (lines, hits) = screen(&m, 120, 30);
        assert_eq!(lines.len(), 30);
        for l in &lines {
            assert_eq!(width(&l.text()), 120, "{:?}", l.text());
        }
        let text = texts(&lines);
        assert!(
            text[3].starts_with(
                " AUTO Work  2 of 3 working · 4 of 5 open · next: Next thing · 1 skipped"
            ),
            "{}",
            text[3]
        );
        assert_eq!(lines[3].fill, Some(Theme::DARK.highlight), "chosen");
        assert!(
            hits.contains(&HitBox {
                y: 3,
                x0: 0,
                x1: 119,
                spot: Spot::Index(-1)
            }),
            "a click on it chooses it"
        );
        assert!(
            hits.iter()
                .filter(|h| matches!(h.spot, Spot::Index(i) if i >= 0))
                .all(|h| h.y >= 4),
            "the cards under it"
        );
    }

    #[test]
    fn the_reminders_view_draws_a_month_with_its_pane_and_the_months_ahead() {
        let now = rules().now_secs();
        let mut api = tab(1, "api");
        api.remind_at = Some(now + 3 * 86_400);
        api.remind_note = Some("pick the handoff back up".into());
        let mut web = tab(2, "web");
        web.remind_at = Some(now - 600);
        let mut far = tab(3, "far");
        far.remind_at = Some(now + 60 * 86_400);
        let tabs = vec![api, web, far];
        let items = crate::mission::reminders::items(&tabs, &rules());
        let view = list_view(crate::mission::reminders::ID, "Reminders", items);
        let draw_at = |cols: usize, rows: usize| {
            let mut m = mission(tabs.clone(), vec![view.clone()]);
            m.snap.all_tabs = tabs.clone();
            m.view = 1;
            m.size = (cols as u16, rows as u16);
            // Monday the 18th, api's day; today is Friday the 15th.
            m.reminders_day = Some(jiff::civil::date(2027, 1, 18));
            let (lines, hits, _, _) = drawn(&m, cols, rows);
            (lines, hits)
        };
        let draw = |cols: usize| draw_at(cols, 44);
        let (lines, hits) = draw(240);
        let text = texts(&lines).join("\n");
        assert!(text.contains("JANUARY 2027"), "{text}");
        assert!(text.contains("3 reminders · 1 came due"), "{text}");
        assert!(text.contains("1 api"), "{text}");
        assert!(text.contains("Monday, January 18"), "{text}");
        assert!(text.contains("in 3 days"), "{text}");
        assert!(text.contains("pick the handoff back up"), "{text}");
        assert!(text.contains("Go there, change or clear it"), "{text}");
        assert!(
            text.contains("THIS MONTH") && text.contains("LATER"),
            "{text}"
        );
        assert!(text.contains("due"), "{text}");
        assert!(text.contains("THE MONTHS AHEAD"), "{text}");
        assert!(text.contains("Jan 2") && text.contains("Mar 1"), "{text}");
        assert!(
            text.contains("› │"),
            "the › at the month's right edge: {text}"
        );
        let today_red = lines
            .iter()
            .flat_map(|l| &l.spans)
            .any(|s| s.content == "15" && s.style.fg == Some(Color::Indexed(196)));
        assert!(today_red, "today's number is red");
        assert!(hits.iter().any(|h| matches!(h.spot, Spot::Day(_))));
        assert!(hits.iter().any(|h| matches!(h.spot, Spot::Index(0))));

        let (lines, _) = draw(120);
        let text = texts(&lines).join("\n");
        assert!(
            !text.contains("this month and later"),
            "no letter keys: {text}"
        );
        assert!(!text.contains("LATER"), "the lists wait behind i: {text}");
        assert!(
            text.contains("▌1") && !text.contains("▌1 api"),
            "a narrow day leaves the name out: {text}"
        );
        assert!(text.contains("Monday, January 18"), "{text}");

        // A short screen keeps the chosen reminder's keys, showing its week.
        let (lines, _) = draw_at(120, 24);
        let text = texts(&lines).join("\n");
        assert!(
            text.contains("Go there") && text.contains("clear"),
            "{text}"
        );
        assert!(text.contains("▌1"), "the chosen day's week: {text}");
    }

    #[test]
    fn a_footer_key_with_tabs_focus_is_lit() {
        let mut m = mission(vec![tab(1, "one")], Vec::new());
        let menu = crate::mux::input::Key::parse("m").unwrap();
        let lit = |m: &Mission| {
            let (lines, _) = screen(m, 120, 20);
            lines.last().unwrap().spans.iter().any(|s| {
                s.content.trim() == "m" && s.style.add_modifier.contains(Modifier::REVERSED)
            })
        };
        assert!(!lit(&m));
        m.focus = Some(Focus::Key(menu));
        assert!(lit(&m));
        // A click.
        let (_, hits) = screen(&m, 120, 20);
        assert!(hits.iter().any(|h| h.spot == Spot::Key(menu)));
        // A filter being typed is no key, whatever its letters.
        m.filter = Some(crate::ui::menu::Filter::of("queue", true));
        let (_, typed) = screen(&m, 120, 20);
        let q = crate::mux::input::Key::parse("q").unwrap();
        assert!(!typed.iter().any(|h| h.spot == Spot::Key(q)));
        m.filter = None;
        let (_, hits) = screen(&m, 120, 20);
        for c in ["h", "j", "k", "l"] {
            let k = crate::mux::input::Key::parse(c).unwrap();
            assert_eq!(
                hits.iter().filter(|h| h.spot == Spot::Key(k)).count(),
                1,
                "{c}"
            );
        }
        // A key cut off at the screen's edge is no click or Tab stop.
        let esc = crate::mux::input::Key::parse("Escape").unwrap();
        let (_, hits) = screen(&m, 60, 20);
        assert!(!hits.iter().any(|h| h.spot == Spot::Key(esc)));
        assert!(hits.iter().any(|h| h.spot == Spot::Key(menu)));
    }

    #[test]
    fn every_views_footer_names_its_actions_and_the_views() {
        let has = |pairs: &[(String, String)], key: &str, what: &str| {
            pairs.iter().any(|(k, w)| k == key && w == what)
        };
        {
            let m = mission(vec![tab(1, "one")], Vec::new());
            let pairs = hints(&m, None, false, false);
            assert!(has(&pairs, "Enter", "actions") && has(&pairs, "m", "view actions"));
            for id in [
                crate::usage::reopen_view::ID,
                crate::day::calendar_view::ID,
                crate::mission::settings_view::ID,
                crate::mission::keys_view::ID,
                crate::mission::notifications_view::ID,
                crate::mission::inbox_view::ID,
                crate::mission::landing_view::ID,
                crate::usage::resources_view::ID,
                crate::usage::usage_view::ID,
                crate::mission::work_map_view::ID,
                crate::mission::ci_view::ID,
                crate::mission::board_view::PRS,
                crate::day::slack_view::ID,
                crate::mission::reminders::ID,
            ] {
                let mut m = mission(vec![tab(1, "one")], vec![list_view(id, "V", Vec::new())]);
                m.view = 1;
                let pairs = hints(&m, m.current(), false, false);
                let enter = pairs
                    .iter()
                    .any(|(k, w)| k == "Enter" && w.starts_with("actions"))
                    || (id == crate::mission::settings_view::ID
                        && has(&pairs, "Enter", "its choices"));
                assert!(
                    enter
                        && pairs
                            .iter()
                            .any(|(k, w)| k == "m" && w.starts_with("view actions")),
                    "{id:?}: {pairs:?}"
                );
                for gone in [
                    "=", "o", "x", "e", "s", "w", "z", "t", "M-r", "y n m", "1-7", "g", "↵",
                ] {
                    assert!(
                        !pairs.iter().any(|(k, _)| k == gone),
                        "{id:?} names {gone}: {pairs:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn reopen_s_worktrees_are_a_line_each_the_merged_ones_folded() {
        let (mut m, now) = reopen_mission();
        let row = |tree: &str, pr: Option<&str>, standing: &str, merged: bool| {
            Item::new(tree, tree)
                .target(crate::items::Target::Dir(tree.into()))
                .data(serde_json::json!({
                    "worktree": tree.trim_start_matches("/w/"),
                    "repo": "/code/web-app",
                    "branch": tree.trim_start_matches("/w/"),
                    "pr": pr,
                    "standing": standing,
                    "standingTone": "done",
                    "merged": merged,
                    "when": now / 1000 - 3600,
                    "prompt": "draw the condensed sidebar",
                    "counts": if merged { serde_json::Value::Null } else {
                        serde_json::json!({ "default": "main", "ahead": 4, "toPush": 0 })
                    },
                }))
        };
        let map = vec![
            row("/w/condensed", None, "no PR", false),
            row("/w/rate-limits", Some("#12345"), "Approved", false),
            row("/w/retry", Some("#12345"), "Merged", true),
        ];
        let mut items = m.snap.views[0].data.items.clone();
        items.extend(crate::usage::reopen::worktrees(&map));
        crate::usage::reopen::fold_merged(&mut items, false);
        crate::usage::reopen::keep(&mut items, crate::usage::reopen::Kind::Both);
        let chosen = items.iter().position(|i| i.title == "condensed").unwrap();
        m.snap.views[0].data.items = items;
        m.cursor = chosen as isize;
        let t = texts(&drawn(&m, 160, 40).0);
        let at = t
            .iter()
            .position(|l| l.contains("condensed") && l.contains("web-app"))
            .unwrap();
        assert!(
            t[at].contains("no PR")
                && t[at].contains("4 commits ahead")
                && t[at].ends_with("1h ago"),
            "{:?}",
            t[at]
        );
        assert_eq!(width(&t[at]), 160, "{:?}", t[at]);
        assert!(t[at + 1].contains("rate-limits") && t[at + 1].contains("PR 12345 · approved"));
        assert!(
            t[at + 2].contains("▸ 1 merged worktree, folded"),
            "{:?}",
            t[at + 2]
        );
        assert!(!t.iter().any(|l| l.contains("retry")));
        assert!(
            t.iter()
                .any(|l| l.contains("Branch condensed · 4 commits ahead of main"))
        );
        assert!(t.iter().any(|l| l.contains("> draw the condensed sidebar")));
    }

    #[test]
    fn reopen_rows_and_the_chosen_one_s_pane_fill_any_width() {
        let (mut m, _) = reopen_mission();
        for cols in [240, 160] {
            let (lines, _, images, _) = drawn(&m, cols, 40);
            let t = texts(&lines);
            let row = t
                .iter()
                .position(|l| l.contains("api") && l.contains("tab"))
                .unwrap();
            assert!(
                t[row].contains("/w/api") && t[row].contains("✓ landed a3f1c2e"),
                "{t:#?}"
            );
            assert!(
                t[row].ends_with("1m ago"),
                "when at the right edge: {:?}",
                t[row]
            );
            assert_eq!(width(&t[row]), cols, "{:?}", t[row]);
            assert!(t[row + 1].contains("> make the api answer faster"));
            assert!(
                t.iter()
                    .any(|l| l.contains("closed 1m ago · 2 panes · Claude session s1…"))
            );
            assert!(t.iter().any(|l| l.contains(
                "Reopening brings back a tab in /w/api, named as it was, with its Claude resumed."
            )));
            let shot = images
                .iter()
                .find(|i| matches!(i.shape, Shape::Screen { .. }))
                .expect("the last screen");
            assert!(
                shot.width as usize > cols / 2,
                "the picture stretches: {shot:?}"
            );
            let facts = t.iter().position(|l| l.contains("41 turns")).unwrap();
            assert!(
                (shot.y as usize..(shot.y + shot.height) as usize).contains(&facts),
                "the facts beside the picture at {cols}"
            );
        }
        // At 120: the facts, the directory and the outcome's words gone,
        // and the pane behind `i`.
        let (lines, _, images, _) = drawn(&m, 120, 40);
        let t = texts(&lines);
        let row = t
            .iter()
            .position(|l| l.contains("api") && l.contains("tab"))
            .unwrap();
        assert!(
            !t[row].contains("/w/api") && !t[row].contains("landed"),
            "{:?}",
            t[row]
        );
        assert!(
            t[row].contains('✓') && t[row].ends_with("1m ago"),
            "{:?}",
            t[row]
        );
        assert!(!t.iter().any(|l| l.contains("Reopening brings back")));
        assert!(images.is_empty());
        assert!(
            !t.last().unwrap().contains("i what it brings back"),
            "no letter keys: {:?}",
            t.last()
        );
        m.alone.insert(crate::usage::reopen_view::ID);
        let (lines, _, images, _) = drawn(&m, 120, 40);
        let t = texts(&lines);
        assert!(t.iter().any(|l| l.contains("Reopening brings back")));
        let shot = images
            .iter()
            .find(|i| matches!(i.shape, Shape::Screen { .. }))
            .unwrap();
        let facts = t.iter().position(|l| l.contains("41 turns")).unwrap();
        assert!(
            facts >= (shot.y + shot.height) as usize,
            "the facts under the picture"
        );
        // With no row chosen (a view beside it has the focus), the rows.
        m.cursor = -100;
        let t = texts(&drawn(&m, 120, 40).0);
        assert!(
            t.iter().any(|l| l.contains("api") && l.contains("tab")),
            "{t:#?}"
        );
    }

    /// The Reopen view: a closed tab that landed, chosen, with
    /// its last screen and 41 turns, and a past session.
    fn reopen_mission() -> (Mission, i64) {
        use crate::usage::closed::Closing;
        use crate::usage::shots::{Shot, ShotLine};
        let now = 1_700_000_000_000;
        let closing = Closing {
            at: now - 60_000,
            name: "api".into(),
            kind: "closed".into(),
            path: Some("/w/api".into()),
            session: Some("s1".into()),
            lived: 3_600_000,
            prompt: "make the api answer faster".into(),
            outcome: "landed a3f1c2e".into(),
            panes: 2,
            screen: Some("1-1.json".into()),
            ..Closing::default()
        };
        let sessions = vec![crate::cmd::wt_revive::SessionRow {
            id: "s1".into(),
            dir: "/w/api".into(),
            when: (now - 120_000) / 1000,
            prompt: String::new(),
            turns: 41,
            resume: String::new(),
        }];
        let items = crate::usage::reopen::items(
            &[("s1".into(), closing)],
            &sessions,
            &Default::default(),
            &Default::default(),
            now,
            &|_| "today".into(),
        );
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::usage::reopen_view::ID, "Reopen", items)],
        );
        m.snap.now_secs = now / 1000;
        m.snap.reopen_shot = Some(std::sync::Arc::new(Shot {
            lines: vec![ShotLine {
                text: "$ cargo test".into(),
            }],
        }));
        m.view = 1;
        m.cursor = 1;
        (m, now)
    }

    pub(crate) fn list_view(
        id: crate::mission::views::ViewId,
        title: &str,
        items: Vec<Item>,
    ) -> View {
        View {
            id,
            title: title.into(),
            data: ViewData {
                items,
                at: Some(1),
                ..ViewData::default()
            },
            loaded: true,
        }
    }

    /// The CI view as the source and `views::ci_sections` give it: #27
    /// failing two checks, each with its failing step read, #19
    /// running and #13 passing.
    fn ci_view() -> View {
        let step = |first: u64, lines: &[&str], why_at: u64| {
            serde_json::json!({ "name": "cargo test", "first": first, "lines": lines,
                "whyAt": why_at, "why": lines[why_at as usize] })
        };
        let failing = Item::new("f", "#27 Cache the images").data(serde_json::json!({ "ci": {
            "number": 27, "repo": "acme/app", "branch": "cache", "state": "failing",
            "failed": 2, "total": 9,
            "checks": [
                { "name": "test (ubuntu)", "job": "11", "run": "8812", "secs": 252,
                  "why": "test result: FAILED", "url": "https://github.com/acme/app/actions/runs/8812/job/11",
                  "step": step(40, &["Run cargo test", "running 3 tests", "test result: FAILED", "Error: exit 101"], 2) },
                { "name": "clippy", "job": "12", "run": "8812", "secs": 30,
                  "why": "error: unused variable", "url": "https://github.com/acme/app/actions/runs/8812/job/12",
                  "step": step(7, &["Run cargo clippy", "error: unused variable"], 1) },
            ],
        } }));
        let progress = |id: &str, title: &str, state: &str, detail: &str, n: u64| {
            Item::new(id, title)
                .detail(detail)
                .data(serde_json::json!({ "ci": {
                "number": n, "repo": "acme/app", "state": state } }))
        };
        let items = views::ci_sections(&[
            failing,
            progress(
                "r",
                "#19 Image cache",
                "running",
                "4 of 5 passed, 1 running",
                19,
            ),
            progress("p", "#13 Docs", "passing", "9/9", 13),
        ]);
        list_view(crate::mission::ci_view::ID, "CI", items)
    }

    #[test]
    fn a_train_is_a_run_of_its_own_and_each_run_says_what_it_means_for_landing() {
        let failing = Item::new("f", "#2027 sidebar header").data(serde_json::json!({ "ci": {
            "number": 2027, "repo": "acme/switchboard", "state": "failing",
            "failed": 2, "total": 9,
            "landing": "Switchboard's merge queue, 3rd in Switchboard's queue",
        } }));
        let github = Item::new("g", "#208 billing page")
            .detail("4 of 5 passed, 1 running")
            .data(serde_json::json!({ "ci": {
                "number": 208, "repo": "acme/web-app", "state": "running",
                "landing": "GitHub's merge queue, 3rd",
            } }));
        let train = Item::new("train:/r:ci/train-3", "train 3 #2040 + #219")
            .detail("testing")
            .data(serde_json::json!({ "ci": {
                "number": 0, "repo": "acme/switchboard", "state": "running", "train": true,
                "landing": "Switchboard's merge queue",
            } }));
        let stuck = Item::new("train:/r:ci/train-5", "train 5 #31")
            .detail("passed, merge failed 2 times")
            .data(serde_json::json!({ "ci": {
                "number": 0, "repo": "acme/switchboard", "state": "failing", "train": true,
                "branch": "ci/train-5", "landing": "Switchboard's merge queue",
            } }));
        let items = views::ci_sections(&[failing, github, train, stuck]);
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::ci_view::ID, "CI", items)],
        );
        m.view = 1;
        let text = texts(&screen(&m, 200, 30).0);
        let line = |words: &str| {
            text.iter()
                .position(|l| l.contains(words))
                .unwrap_or_else(|| panic!("{words}: {text:#?}"))
        };
        assert!(
            text[line("#2027 sidebar header") + 1]
                .contains("2 of 9 failed · Switchboard's merge queue, 3rd")
        );
        assert!(
            text[line("#208 billing page") + 1]
                .contains("web-app · GitHub's merge queue, 3rd · 4 of 5 passed")
        );
        assert!(
            text[line("train 5 #31") + 1].contains("passed, merge failed 2 times"),
            "{text:#?}"
        );
        let at = line("train 3 #2040 + #219");
        assert!(
            text[at + 1].contains("switchboard · Switchboard's merge queue · testing"),
            "{text:#?}"
        );
    }

    #[test]
    fn a_footer_label_clicks_the_key_it_names() {
        let key = |k: &str| crate::mux::input::Key::parse(k);
        assert_eq!(footer_key("↵"), key("Enter"));
        assert_eq!(footer_key("esc"), key("Escape"));
        assert_eq!(footer_key("M-r"), key("M-r"));
        assert_eq!(footer_key("l"), key("l"));
        assert_eq!(footer_key("jk"), None);
        assert_eq!(footer_key("J K"), None);
    }

    #[test]
    fn the_ci_view_heads_its_sections_and_shows_the_chosen_check_s_step_beside() {
        let mut working = tab(6, "cache");
        working.pr = Some(27);
        working.pr_repo = Some("acme/app".into());
        let mut m = mission(vec![working], vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        super::super::ci_view::ci_rows(&m.snap.views[0], 160, 21, &m, &mut lines, &mut hits);
        let text = texts(&lines);
        assert!(
            text[0].starts_with(" FAILING") && text[0].contains("1 │"),
            "{}",
            text[0]
        );
        assert!(
            text[1].contains("✕ #27 Cache the images") && text[1].contains("tab 6 │"),
            "{}",
            text[1]
        );
        assert!(
            text[2].contains("acme/app · cache · 2 of 9 failed"),
            "{}",
            text[2]
        );
        assert!(
            text[3].contains("✕ test (ubuntu)  test result: FAILED"),
            "{}",
            text[3]
        );
        assert!(
            text[4].contains("✕ clippy  error: unused variable"),
            "{}",
            text[4]
        );
        assert!(text[6].starts_with(" RUNNING"), "{}", text[6]);
        assert!(
            text[7].contains("#19 Image cache")
                && text[7].contains("4 of 5 passed, 1 running  no tab"),
            "{}",
            text[7]
        );
        assert!(text[7].contains("no tab"), "{}", text[7]);
        assert!(
            text[9].starts_with(" PASSING")
                && text[10].contains("✓ #13 Docs")
                && text[10].contains("9/9  no tab")
        );
        // The pane: the first check's step, numbered as in its log, the
        // line that says why marked, then the other check's line.
        assert!(text[0].contains("│ test (ubuntu)"), "{}", text[0]);
        assert!(
            text[1].contains("#27 · run 8812 · 4m 12s · the failing step, cargo test"),
            "{}",
            text[1]
        );
        assert!(text[3].contains("│  40 Run cargo test"), "{}", text[3]);
        assert!(text[5].contains("│ ▶42 test result: FAILED"), "{}", text[5]);
        let marked = lines[5].spans.iter().find(|s| s.content == "▶").unwrap();
        assert_eq!(marked.style.bg, Some(Tone::Failed.tint(&Theme::DARK)));
        assert!(text[8].contains("┄┄┄"), "{}", text[8]);
        assert!(text[9].contains("✕ clippy"), "{}", text[9]);
        assert!(
            text[10].contains("▶8 error: unused variable"),
            "{}",
            text[10]
        );
        assert!(
            hits.iter().any(|h| h.y == 4 && h.spot == Spot::Check(1, 1)),
            "a failed check's line is a click"
        );
    }

    #[test]
    fn the_ci_view_draws_on_a_screen_with_room_for_almost_nothing() {
        let mut m = mission(Vec::new(), vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        for rows in 0..4 {
            let mut lines = Vec::new();
            let mut hits = Vec::new();
            super::super::ci_view::ci_rows(&m.snap.views[0], 100, rows, &m, &mut lines, &mut hits);
        }
    }

    #[test]
    fn the_chosen_check_is_the_one_beside_and_a_narrow_screen_puts_it_under() {
        let mut m = mission(Vec::new(), vec![ci_view()]);
        m.view = 1;
        m.cursor = 1;
        m.ci_check = Some((
            "f".into(),
            "clippy\thttps://github.com/acme/app/actions/runs/8812/job/12".into(),
        ));
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        super::super::ci_view::ci_rows(&m.snap.views[0], 100, 30, &m, &mut lines, &mut hits);
        let text = texts(&lines);
        assert!(text[1].contains("no tab"), "{}", text[1]);
        let under = text
            .iter()
            .position(|l| l.contains("  clippy"))
            .expect("its pane");
        assert!(under > 10, "under the list: {text:?}");
        assert!(text[under + 1].contains("#27 · run 8812 · 30s"), "{text:?}");
        assert!(
            text.iter().any(|l| l.contains("▶8 error: unused variable")),
            "{text:?}"
        );
        assert!(
            text.iter().any(|l| l.contains("▶42 test result: FAILED")),
            "the other check's line under it: {text:?}"
        );
    }

    #[test]
    fn the_header_names_the_view_and_its_group_over_a_rule() {
        let mut m = mission(
            vec![tab(1, "api")],
            vec![
                list_view(crate::mission::work_map_view::ID, "Work map", vec![]),
                list_view(crate::mission::board_view::PRS, "PRs", vec![]),
                list_view(crate::mission::settings_view::ID, "Settings", vec![]),
            ],
        );
        m.view = 2;
        let (lines, hits) = screen(&m, 100, 12);
        let t = texts(&lines);
        assert!(t[0].starts_with(" PRs   Code"), "{:?}", t[0]);
        assert_eq!(t[1], "─".repeat(100));
        assert_eq!(t[2].trim(), "");
        let name = lines[0].spans.iter().find(|s| s.content == "PRs").unwrap();
        assert!(name.style.add_modifier.contains(Modifier::BOLD));
        assert!(
            hits.iter()
                .all(|h| !matches!(h.spot, Spot::Group(_) | Spot::View(_))),
            "the groups and views are listed down the side"
        );
        m.view = 1;
        let t = texts(&screen(&m, 100, 12).0);
        assert!(t[0].starts_with(" Map   Work"), "{:?}", t[0]);
        m.view = 0;
        let t = texts(&screen(&m, 100, 12).0);
        assert!(t[0].starts_with(" Tabs   Work"), "{:?}", t[0]);
    }

    fn work_views() -> Vec<View> {
        vec![
            list_view(crate::mission::landing_view::ID, "Landing", vec![]),
            list_view(crate::autopilot::mission_view::ID, "Autopilot", vec![]),
            #[cfg(feature = "routines")]
            list_view(crate::routines::mission_view::ID, "Routines", vec![]),
            list_view(crate::mission::work_map_view::ID, "Work map", vec![]),
            list_view(crate::usage::reopen_view::ID, "Reopen", vec![]),
        ]
    }

    #[test]
    fn the_list_of_views_scrolls_to_keep_the_chosen_one_in_sight() {
        let mut m = mission(
            vec![tab(1, "api")],
            vec![
                list_view(crate::mission::work_map_view::ID, "Work map", vec![]),
                list_view(crate::mission::board_view::PRS, "PRs", vec![]),
                list_view(crate::mission::settings_view::ID, "Settings", vec![]),
                list_view(crate::mission::keys_view::ID, "Keys", vec![]),
            ],
        );
        let text = |m: &Mission| {
            let (lines, hits, top) = super::super::nav::lines(m, 34, 10, false);
            (texts(&lines).join("\n"), hits, top)
        };
        let (all, _, top) = text(&m);
        assert_eq!(top, 0);
        assert!(all.contains("Tabs") && !all.contains("Keys"), "{all}");
        // Keys in front: the list moves to keep its row in sight, a click
        // on it landing there.
        m.view = 4;
        let (all, hits, top) = text(&m);
        assert!(top > 0 && all.contains("Keys"), "{all}");
        let keys = hits.iter().find(|h| h.spot == Spot::View(4)).unwrap();
        assert!(
            texts(&super::super::nav::lines(&m, 34, 10, false).0)[keys.y as usize].contains("Keys")
        );
        // Scrolled back up by the wheel, it stays there.
        m.nav_top = 0;
        m.nav_scrolled = true;
        assert_eq!(text(&m).2, 0);
    }

    #[test]
    fn tabs_focus_on_the_filter_is_on_the_header() {
        let mut m = mission(vec![tab(1, "api")], work_views());
        m.snap.tab_focus = true;
        m.focus = Some(Focus::Filter);
        let (lines, hits) = screen(&m, 48, 12);
        let t = texts(&lines);
        assert!(
            t[0].contains(" / filter") && t[0].ends_with("1 tab"),
            "{:?}",
            t[0]
        );
        let filter = hits.iter().find(|h| h.spot == Spot::Filter).unwrap();
        assert_eq!(filter.y, 0);
        assert!(filter.x1 < 48, "{filter:?}");
    }

    #[test]
    fn settings_rows_line_up_as_name_value_and_what_it_does() {
        let items = views::settings_items(&[]);
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::settings_view::ID,
                "Settings",
                items,
            )],
        );
        m.view = 1;
        let (lines, _) = screen(&m, 100, 20);
        let text = texts(&lines);
        assert!(text[3].starts_with(" THIS COMPUTER"), "{text:#?}");
        assert!(
            text[4].contains("GitHub")
                && text[4].contains("this computer")
                && (text[4].contains(" on ") || text[4].contains(" off ")),
            "{}",
            text[4]
        );
    }

    #[test]
    fn settings_is_a_board_of_categories_and_the_options_of_the_one_in_front() {
        let mut all = crate::settings::schema();
        let changed = all
            .iter_mut()
            .find(|o| o.category == "Sidebar" && o.choices.is_none())
            .unwrap();
        changed.value = serde_json::Value::Bool(!crate::util::truthy(&changed.default));
        let (key, label) = (changed.key.clone(), changed.label.clone());
        let items = views::settings_items_of(&all, &[]);
        let at = items
            .iter()
            .position(|i| i.id == format!("setting:{key}"))
            .unwrap();
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::settings_view::ID,
                "Settings",
                items.clone(),
            )],
        );
        m.view = 1;
        m.size = (160, 48);
        m.cursor = at as isize;
        let (lines, hits, images, _) = drawn(&m, 160, 48);
        let text = texts(&lines);
        let all_text = text.join("\n");
        // The panel: the Sidebar's chip of 1 before its count, the
        // category in front resting while its options have the focus.
        let sidebar = text
            .iter()
            .find(|l| l.starts_with("  Sidebar ") && !l.starts_with("  Sidebar layout"))
            .unwrap_or_else(|| panic!("{all_text}"));
        let count = items
            .iter()
            .find(|i| i.id == "header:Sidebar")
            .unwrap()
            .data["count"]
            .to_string();
        assert!(
            sidebar[..sidebar.find('│').unwrap()]
                .trim_end()
                .ends_with(&format!(" 1  {count}")),
            "{sidebar}"
        );
        assert!(all_text.contains("Tabs and header"), "{all_text}");
        assert!(all_text.contains("YOUR FILES"), "{all_text}");
        // The pane: the category's heading, the changed option with its
        // chip and key, and what Enter does.
        assert!(
            all_text.contains("1 changed from its default"),
            "{all_text}"
        );
        let row = text
            .iter()
            .find(|l| l.contains(&format!(" {label} ")) && l.contains(&key))
            .unwrap_or_else(|| panic!("{all_text}"));
        assert!(row.contains(" changed "), "{row}");
        assert!(all_text.contains("· Enter turns it back"), "{all_text}");
        // A switch an on/off option in front, flipped by a click on it.
        let switches: Vec<&Image> = images
            .iter()
            .filter(|i| i.name.starts_with("settings/switch/"))
            .collect();
        let options = items
            .iter()
            .filter(|i| i.id.starts_with("setting:") && i.data["choice"] == false)
            .filter(|i| views::search_text(i).contains("sidebar"))
            .count();
        assert!(!switches.is_empty() && switches.len() <= options);
        assert!(hits.iter().any(|h| h.spot == Spot::Menu(at as isize)));
        // A click on a category chooses its first row without changing it.
        let sidebar_first = items.iter().position(|i| i.id == "header:Sidebar").unwrap() + 1;
        assert!(
            hits.iter()
                .any(|h| h.x0 == 0 && h.spot == Spot::Category(sidebar_first as isize))
        );
        assert!(
            !hits
                .iter()
                .any(|h| h.x0 == 0 && matches!(h.spot, Spot::Index(_)))
        );
        assert!(
            text.last().unwrap().contains("hl category"),
            "{:?}",
            text.last()
        );

        // A search lists the matches of every category.
        m.filter = Some(crate::ui::menu::Filter::of("notif", false));
        let shown = views::shown(&m.snap.views[0], "notif", None, &views::Folds::default());
        m.snap.views[0] = shown;
        m.cursor = 1;
        let text = texts(&drawn(&m, 160, 40).0).join("\n");
        assert!(text.contains("Matching “notif”"), "{text}");
        let labels = m.snap.views[0]
            .data
            .items
            .iter()
            .filter(|i| views::is_header(i))
            .count();
        assert!(labels >= 2, "{text}");

        // Narrower, the plain list.
        m.size = (120, 40);
        let text = texts(&drawn(&m, 120, 40).0).join("\n");
        assert!(!text.contains("CATEGORIES"), "{text}");
    }

    #[test]
    fn the_pr_board_draws_each_pr_as_a_card() {
        let item = |n: u32, column: &str, checks: &str| {
            Item::new(
                n.to_string(),
                format!("#{n} PR {n} lays the settings view out"),
            )
            .detail("w")
            .group(column)
            .data(serde_json::json!({
                "pr": { "number": n }, "checks": checks, "meta": "w · queue 1",
            }))
        };
        let items = vec![
            item(1, "In review", "success"),
            item(2, "In review", "failure"),
            item(3, "Approved", "pending"),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::board_view::PRS, "PRs", items)],
        );
        m.view = 1;
        m.cursor = 1;
        let (lines, hits) = screen(&m, 180, 30);
        let text = texts(&lines);
        assert!(
            text[3].contains("IN REVIEW 2") && text[3].contains("APPROVED 1"),
            "each count right after its name: {}",
            text[3]
        );
        assert!(
            text[3].contains("DRAFT 0") && text[6].contains("nothing here"),
            "an empty column keeps its head and a dashed slot: {}",
            text[6]
        );
        assert!(
            text[5].contains("╭ #1 ─") && text[5].contains(" ✓ ─╮") && text[5].contains(" ◌ ─╮"),
            "{}",
            text[5]
        );
        assert!(
            text[6].contains("│ PR 1 lays the") && !text[6].contains("#1"),
            "the title's first line: {}",
            text[6]
        );
        assert!(
            text[7].contains("│ settings view out"),
            "its second: {}",
            text[7]
        );
        assert!(text[8].contains("│ w · queue 1"), "{}", text[8]);
        assert!(text[9].contains("╰──"), "no footer: {}", text[9]);
        assert!(
            text[11].contains("╭ #2  ") && text[11].contains(" ✕  ╮"),
            "a row between cards: {}",
            text[11]
        );
        let edge = lines[11].spans.iter().find(|s| s.content == "╭").unwrap();
        assert_eq!(
            edge.style.fg,
            Some(Tone::Accent.fg(&Theme::DARK)),
            "the chosen card's edge"
        );
        let title = lines[12]
            .spans
            .iter()
            .find(|s| s.content.contains("PR 2"))
            .unwrap();
        assert!(title.style.add_modifier.contains(Modifier::BOLD));
        assert!(hits.iter().any(|h| h.spot == Spot::Index(1) && h.y == 12));
    }

    #[test]
    fn a_resized_pane_beside_a_board_keeps_its_width_within_bounds() {
        let mut m = Mission::new();
        assert_eq!(side_width(&m, "prs", 160), 50, "its share, unresized");
        assert_eq!(side_width(&m, "slack", 160), 0, "no board of these");
        m.side_widths.insert("prs".into(), 65);
        assert_eq!(side_width(&m, "prs", 160), 65);
        assert_eq!(side_width(&m, "tickets", 160), 50, "each board its own");
        assert_eq!(side_width(&m, "prs", 120), 0, "under the board there");
        m.side_widths.insert("prs".into(), 10);
        assert_eq!(side_width(&m, "prs", 160), SIDE_MIN);
        m.side_widths.insert("prs".into(), 150);
        assert_eq!(side_width(&m, "prs", 160), 160 - BOARD_MIN);
        m.side_widths.insert("autopilot".into(), 150);
        assert_eq!(
            side_width(&m, "autopilot", 220),
            220 - crate::autopilot::mission_view::PILOT_BOARD_AT
        );
    }

    #[test]
    fn a_pane_beside_a_board_keeps_its_share_of_any_screen() {
        assert_eq!(beside_w(120, SIDE_AT, SIDE_W), 0);
        assert_eq!(beside_w(160, SIDE_AT, SIDE_W), 50);
        assert_eq!(beside_w(240, SIDE_AT, SIDE_W), 75);
        assert_eq!(
            beside_w(
                160,
                crate::autopilot::mission_view::PILOT_SIDE_AT,
                crate::autopilot::mission_view::PILOT_SIDE_W
            ),
            0,
            "under it"
        );
        assert_eq!(
            beside_w(
                200,
                crate::autopilot::mission_view::PILOT_SIDE_AT,
                crate::autopilot::mission_view::PILOT_SIDE_W
            ),
            55
        );
        assert_eq!(
            beside_w(
                240,
                crate::autopilot::mission_view::PILOT_SIDE_AT,
                crate::autopilot::mission_view::PILOT_SIDE_W
            ),
            66
        );
    }

    #[test]
    fn a_table_heads_its_columns_and_totals_them_at_the_bottom() {
        let mut row = Item::new("@1", "1 build").target(crate::items::Target::Tab(TabId(1)));
        row.cells = vec!["1 build".into(), "93.0".into(), "1.2G".into(), "14".into()];
        let mut view = list_view(crate::usage::resources_view::ID, "Resources", vec![row]);
        view.data.columns = crate::usage::resources::columns();
        view.data.footer = vec!["All tabs".into(), "93.0".into(), "1.2G".into(), "14".into()];
        let mut m = mission(Vec::new(), vec![view]);
        m.view = 1;
        let (lines, _) = screen(&m, 100, 12);
        let text = texts(&lines);
        assert!(
            text[3].contains("Tab") && text[3].contains("% CPU"),
            "{}",
            text[3]
        );
        assert!(text[4].contains("1 build") && text[4].contains("93.0"));
        assert!(text[10].contains("All tabs"), "{text:#?}");
    }

    pub(crate) fn pilot_summary() -> crate::autopilot::Summary {
        crate::autopilot::Summary {
            drained: false,
            way: None,
            note: "Switchboard".into(),
            busy: 1,
            open: 2,
            slots: 2,
            cap: 5,
            next: "Third".into(),
            paused: false,
            away: false,
            ready_only: false,
            skipped: 1,
            spend_limit: 20.0,
            spent: 5.0,
            weekly_limit: 0,
            weekly: None,
            lands_alone: true,
            hands_free: false,
        }
    }

    pub(crate) fn pilot_row(
        tab: u32,
        item: &str,
        state: crate::sidebar::model::TabState,
    ) -> crate::autopilot::view::Row {
        crate::autopilot::view::Row {
            tab: TabId(tab),
            index: tab as usize,
            item: item.into(),
            state,
            was_in: true,
            loop_skill: None,
            phase: None,
            landing: None,
            left: false,
            autoland: false,
            closed: None,
            in_note: true,
            started: None,
            ended: None,
            phases: Vec::new(),
            now: 0,
            leak_checked: true,
        }
    }

    #[test]
    fn notifications_say_when_they_came_at_their_rows_end() {
        // 2027-01-15 08:00 UTC, a Friday.
        let now = rules().now_ms;
        let at = |ms: i64, id: &str, title: &str| {
            let mut i = Item::new(format!("prs\t{id}"), title);
            i.time = Some(ms);
            i
        };
        let items = vec![
            at(now - 18 * 60_000, "a", "Checks passed"),
            at(now - 4 * 86_400_000, "b", "Review asked"),
            at(now + 7 * 3_600_000, "c", "Standup"),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::notifications_view::ID,
                "Notifications",
                items,
            )],
        );
        m.view = 1;
        let text = texts(&screen(&m, 80, 12).0);
        let row = |title: &str| {
            text.iter()
                .find(|l| l.contains(title))
                .cloned()
                .unwrap_or_default()
        };
        assert!(row("Checks passed").ends_with(" 7:42 AM"), "{text:?}");
        assert!(row("Review asked").ends_with(" Mon 8:00 AM"), "{text:?}");
        assert!(row("Standup").ends_with(" Starts 3:00 PM"), "{text:?}");
    }

    #[test]
    fn notifications_are_a_history_by_day_with_their_kinds() {
        use crate::sidebar::history::{Entry, Kind, Sidebar};
        const DAY: i64 = 86_400_000;
        let now = rules().now_ms;
        let entry = |source: &str, id: &str, title: &str, at: i64, sidebar: Sidebar| Entry {
            source: source.into(),
            id: id.into(),
            at,
            item: Item::new(id, title),
            sidebar,
            led_to: None,
            replaced: false,
        };
        let a = entry("slack", "a", "DM Ada", now, Sidebar::Shown);
        let mut b = entry(
            "prs",
            "b",
            "PR 12345 merged, widgets",
            now - DAY,
            Sidebar::Dismissed,
        );
        b.led_to = Some(("you went to tab 5".into(), now));
        let c = entry(
            "inbox",
            "c",
            "A ticket assigned to you",
            now - 4 * DAY,
            Sidebar::Older,
        );
        let all = [&a, &b, &c];
        let tz = jiff::tz::TimeZone::UTC;
        let today = crate::util::local_at_ms(now)
            .with_time_zone(tz.clone())
            .date();
        let rows = |kind: Option<Kind>| {
            crate::mission::history::rows(&all, kind, &Default::default(), today, &tz, 3)
        };
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::notifications_view::ID,
                "Notifications",
                rows(None),
            )],
        );
        m.snap.notice_counts = Some(crate::mission::history::counts(&all, today, &tz));
        m.view = 1;
        let (lines, hits) = screen(&m, 140, 30);
        let text = texts(&lines).join("\n");
        for want in [
            "All 3",
            "PRs 1",
            "Slack 1",
            "Inbox 1",
            "Landed 0",
            "3 this week · 1 in the sidebar",
            "WHEN",
            "WHAT IT LED TO",
            "SIDEBAR",
            "TODAY",
            "YESTERDAY",
            "you went to tab 5",
            "dismissed",
            "shown",
            "more, folded",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        assert!(
            !text.contains("A ticket assigned to you"),
            "its day is folded: {text}"
        );
        assert!(hits.iter().any(|h| h.spot == Spot::Kind(3)));
        // 3 leaves only the PRs.
        m.snap.views[0].data.items = rows(Some(Kind::Prs));
        m.notice_kind = 3;
        let text = texts(&screen(&m, 140, 30).0).join("\n");
        assert!(text.contains("PR 12345 merged"), "{text}");
        assert!(!text.contains("DM Ada"), "{text}");
    }

    // Board 115: a heading per source in place of the keycaps and the days.
    #[test]
    fn notifications_grouped_are_under_their_sources_headings() {
        use crate::sidebar::history::{Entry, Sidebar};
        const DAY: i64 = 86_400_000;
        let now = rules().now_ms;
        let entry = |source: &str, id: &str, title: &str, at: i64, place: &str| Entry {
            source: source.into(),
            id: id.into(),
            at,
            item: Item::new(id, title).data(serde_json::json!({ "where": place })),
            sidebar: Sidebar::Shown,
            led_to: None,
            replaced: false,
        };
        let mut all: Vec<Entry> = (0..4)
            .map(|i| {
                entry(
                    "slack",
                    &format!("g{i}"),
                    "In general",
                    now - DAY - i,
                    "#general",
                )
            })
            .collect();
        all.push(entry("slack", "d1", "DM Ada", now - 2 * DAY, "Ada"));
        all.push(entry("slack", "d2", "DM Ada again", now - 9 * DAY, "Ada"));
        all.push(entry("landed", "l", "Landed abc1234", now, ""));
        all.push(entry(
            "inbox",
            "i",
            "A ticket assigned to you",
            now - 3 * DAY,
            "",
        ));
        let refs: Vec<&Entry> = all.iter().collect();
        let tz = jiff::tz::TimeZone::UTC;
        let today = crate::util::local_at_ms(now)
            .with_time_zone(tz.clone())
            .date();
        let rows = |folded: &[&str]| {
            crate::mission::history::grouped(
                all.iter().map(crate::mission::history::row_of).collect(),
                &folded.iter().map(|f| f.to_string()).collect(),
                false,
            )
        };
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::notifications_view::ID,
                "Notifications",
                rows(&["Inbox"]),
            )],
        );
        m.snap.notices_grouped = true;
        m.snap.notice_counts = Some(crate::mission::history::counts(&refs, today, &tz));
        m.view = 1;
        let (lines, hits) = screen(&m, 140, 30);
        let text = texts(&lines);
        let all_text = text.join("\n");
        let at = |want: &str| {
            text.iter()
                .position(|l| l.contains(want))
                .unwrap_or_else(|| panic!("{want}: {all_text}"))
        };
        // The sources by their newest, Slack split by channel and DM.
        let order = [
            "▾ AUTOPILOT 1",
            "Landed abc1234",
            "▾ SLACK 6",
            "#general  4",
            "In general",
            "Ada  2",
            "DM Ada",
            "▸ INBOX 1   folded",
        ];
        let places: Vec<usize> = order.iter().map(|w| at(w)).collect();
        assert!(places.windows(2).all(|w| w[0] < w[1]), "{all_text}");
        assert!(!all_text.contains("A ticket assigned to you"), "{all_text}");
        // No keycaps and no days; the week's count stays.
        assert!(!hits.iter().any(|h| matches!(h.spot, Spot::Kind(_))));
        for gone in ["All 8", "TODAY", "YESTERDAY"] {
            assert!(!all_text.contains(gone), "{gone}: {all_text}");
        }
        assert!(all_text.contains("in the sidebar"), "{all_text}");
        // A row says its day once it isn't today's.
        assert!(text[at("In general")].contains("Yest "), "{all_text}");
        assert!(text[at("DM Ada again")].contains("Jan 6 "), "{all_text}");
        // A narrow cell keeps the title its room: the day alone.
        let narrow = texts(&screen(&m, 60, 30).0);
        let general = narrow
            .iter()
            .find(|l| l.contains("In general"))
            .cloned()
            .unwrap_or_default();
        assert!(general.contains("Yest "), "{narrow:?}");
        assert!(
            !general.contains(" AM") && !general.contains(" PM"),
            "{narrow:?}"
        );
        for l in &lines {
            assert_eq!(width(&l.text()), 140, "{:?}", l.text());
        }
    }

    /// A description of `n` paragraphs, "Line 1" to "Line <n>".
    pub(crate) fn long_description(n: usize) -> String {
        (1..=n)
            .map(|i| format!("Line {i}"))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    #[test]
    fn the_pane_beside_a_board_scrolls_to_its_later_lines_and_stops_at_its_end() {
        let item = Item::new("menu", "Fix the menu")
            .group("Todo")
            .data(serde_json::json!({
                "ticket": "menu", "state": "Todo", "description": long_description(30),
            }));
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::board_view::TICKETS,
                "Tickets",
                vec![item],
            )],
        );
        m.view = 1;
        m.size = (160, 20);
        let pane = |m: &Mission| texts(&drawn(m, 160, 20).0).join("\n");
        let (_, hits, _, _) = drawn(&m, 160, 20);
        m.hits = hits;
        let last = m.side_last().expect("the pane is shown");
        assert!(last > 0, "longer than the pane");
        let first = pane(&m);
        assert!(first.contains("Line 1\n"), "{first}");
        assert!(!first.contains("Line 30"), "{first}");
        assert!(first.contains("J K scroll"), "the footer: {first}");

        assert!(m.scroll_side(4, last));
        assert_eq!(m.side_top(), 4);
        let scrolled = pane(&m);
        assert!(!scrolled.contains("Line 1\n"), "{scrolled}");
        assert!(scrolled.contains("Line 3\n"), "{scrolled}");

        // Past its end it stops with its last line at the bottom.
        m.scroll_side(1000, last);
        assert_eq!(m.side_top(), last);
        let end = pane(&m);
        assert!(end.contains("Line 30"), "{end}");
        assert!(!m.scroll_side(1, last), "nothing further");
        m.scroll_side(-1000, last);
        assert_eq!(m.side_top(), 0);
    }

    #[test]
    fn the_pane_beside_a_board_has_a_scroll_bar_that_pages_and_drags_it() {
        let item = Item::new("menu", "Fix the menu")
            .group("Todo")
            .data(serde_json::json!({
                "ticket": "menu", "state": "Todo", "description": long_description(30),
            }));
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::board_view::TICKETS,
                "Tickets",
                vec![item],
            )],
        );
        m.snap.rules.scroll_bars = true;
        m.view = 1;
        m.size = (160, 20);
        let (lines, hits, _, _) = drawn(&m, 160, 20);
        let bar: Vec<(u16, usize, usize, usize)> = hits
            .iter()
            .filter_map(|h| match h.spot {
                Spot::PaneBar { row, body, total } => Some((h.x0, row, body, total)),
                _ => None,
            })
            .collect();
        assert!(!bar.is_empty(), "the bar's rows are hits");
        assert!(
            bar.iter().all(|b| b.0 == 159),
            "in the last column: {bar:?}"
        );
        let text = texts(&lines);
        assert!(
            text.iter().any(|l| l.ends_with('┃')),
            "the thumb: {text:#?}"
        );
        m.hits = hits;
        let (_, _, body, total) = bar[0];
        assert!(m.side_bar_to((body - 1, body, total), None), "a page down");
        assert_eq!(m.side_top(), body);
        m.side_bar_to((0, body, total), Some((body - 1, body)));
        assert_eq!(m.side_top(), 0, "dragged to the top");
        m.snap.rules.scroll_bars = false;
        let (_, hits, _, _) = drawn(&m, 160, 20);
        assert!(!hits.iter().any(|h| matches!(h.spot, Spot::PaneBar { .. })));
    }

    #[test]
    fn a_window_of_the_pane_cuts_a_picture_at_its_top_and_bottom() {
        let about = About {
            lines: vec![Vec::new(); 30],
            pictures: vec![Picture {
                key: "k".into(),
                id: 1,
                x: 0,
                y: 5,
                cols: 10,
                rows: 10,
                from: 0,
                shown: 10,
            }],
        };
        let window = about.clone().window(8, 4);
        assert_eq!(window.lines.len(), 4);
        let [p] = &window.pictures[..] else {
            panic!("{:?}", window.pictures);
        };
        assert_eq!((p.y, p.from, p.shown), (0, 3, 4));
        let window = about.clone().window(0, 8);
        assert_eq!(
            (
                window.pictures[0].y,
                window.pictures[0].from,
                window.pictures[0].shown
            ),
            (5, 0, 3)
        );
        assert!(about.window(15, 5).pictures.is_empty(), "scrolled past it");
    }

    #[test]
    fn the_usage_view_is_a_board_of_charts_tabs_limits_and_requests() {
        use crate::requests::{ServiceCount, Tally};
        use crate::usage::charts::{self, Limit, Model, ModelSpend, SpanSpend, TabSpend};
        let now = rules().now_secs();
        let start = now * 1000 - 2 * charts::QUARTER_MS;
        let tab = |key: &str, index: usize, name: &str, spent: f64, share: f64| TabSpend {
            key: key.into(),
            tab: Some(index as u32),
            index,
            name: name.into(),
            color: Some("23ef59".into()),
            spent,
            share,
            first_ms: Some(start),
            rate: Some(1.21),
        };
        let span = SpanSpend {
            total: 4.0,
            start_ms: start,
            bin_ms: charts::QUARTER_MS,
            bins: vec![vec![1.0, 0.0], vec![0.0, 1.0], vec![2.0, 0.0]],
            tabs: vec![
                tab("tab:7", 7, "api", 3.0, 0.75),
                tab("tab:3", 3, "docs", 1.0, 0.25),
            ],
        };
        let github = ServiceCount {
            service: "GitHub".into(),
            total: 30,
            protocols: [("GraphQL".to_string(), 30)].into_iter().collect(),
            by_time: vec![1; 24],
            sources: [("PR board".to_string(), 20), ("CI".to_string(), 10)]
                .into_iter()
                .collect(),
        };
        let linear = ServiceCount {
            service: "Linear".into(),
            total: 10,
            protocols: [("GraphQL".to_string(), 10)].into_iter().collect(),
            by_time: vec![0; 24],
            sources: [("ticket view".to_string(), 10)].into_iter().collect(),
        };
        let day = Tally {
            total: 40,
            services: vec![github, linear],
            protocols: [("GraphQL".to_string(), 40)].into_iter().collect(),
        };
        let model = Model {
            today: span.clone(),
            week: {
                // A tab that spent yesterday, nothing today.
                let mut week = span;
                week.tabs.push(tab("tab:9", 9, "notes", 2.0, 0.33));
                week.bins = week
                    .bins
                    .iter()
                    .map(|b| [b.clone(), vec![0.0]].concat())
                    .collect();
                week
            },
            by_model: vec![
                ModelSpend {
                    name: "Fable 5.2".into(),
                    spent: 3.0,
                    share: 0.75,
                },
                ModelSpend {
                    name: "Haiku 5.5".into(),
                    spent: 1.0,
                    share: 0.25,
                },
            ],
            limits: vec![
                Limit {
                    key: "five_hour".into(),
                    name: "5-hour".into(),
                    used: 29.0,
                    resets_at: now + 3 * 3600,
                    pace: Some(58.0),
                    detail: None,
                },
                Limit {
                    key: "seven_day".into(),
                    name: "Week".into(),
                    used: 40.0,
                    resets_at: now + 86400,
                    pace: None,
                    detail: None,
                },
                Limit {
                    key: "spend_limit".into(),
                    name: "Spend".into(),
                    used: 86.0,
                    resets_at: now + 9 * 86400,
                    pace: None,
                    detail: Some("$430.00 of $500 a month".into()),
                },
            ],
            limits_at: Some(now * 1000 - 12_000),
            requests: Some((day.clone(), {
                // Slack had requests this week, none today.
                let mut week = day.clone();
                week.services.push(ServiceCount {
                    service: "Slack".into(),
                    total: 4,
                    protocols: [("REST".to_string(), 4)].into_iter().collect(),
                    by_time: vec![0, 0, 0, 0, 4, 0, 0],
                    sources: [("relay".to_string(), 4)].into_iter().collect(),
                });
                week
            })),
            requests_file: "requests/today.tsv".into(),
        };
        let mut base = vec![Item::new("spent", "Spent today $4.00")];
        base.extend(crate::usage::sessions::request_items(&day));
        let items = charts::items(base, &model);
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::usage::usage_view::ID,
                "Usage",
                items.clone(),
            )],
        );
        m.view = 1;
        m.size = (160, 40);
        // The cursor on the first tab's row.
        let first_tab = items.iter().position(|i| i.id == "tab:tab:7").unwrap();
        m.cursor = first_tab as isize;
        let (lines, hits, images, _) = drawn(&m, 160, 40);
        let text = texts(&lines).join("\n");
        assert!(text.contains("Today $4.00"), "{text}");
        assert!(text.contains(" 7 api"), "{text}");
        assert!(text.contains("75%"), "{text}");
        assert!(text.contains("tab 7 since"), "{text}");
        assert!(text.contains("$1.21 an hour"), "{text}");
        assert!(text.contains("at this pace, 58% by then"), "{text}");
        assert!(text.contains("just now"), "{text}");
        assert!(text.contains("40 today to 2 services"), "{text}");
        assert!(text.contains("jk tab or service"), "{text}");
        // One chart, with the chosen tab outlined; a meter a limit, the
        // 5-hour one with its pace as a tick; a sparkline a service.
        let charts: Vec<&Image> = images.iter().filter(|i| i.name == "usage/chart").collect();
        assert_eq!(charts.len(), 1);
        match &charts[0].shape {
            Shape::Series { marks, bars, .. } => {
                assert_eq!(marks.outline, Some(0));
                assert_eq!(bars.len(), 3);
            }
            other => panic!("{other:?}"),
        }
        let ticks = images
            .iter()
            .filter(|i| matches!(i.shape, Shape::Meter { tick: Some(_), .. }))
            .count();
        assert_eq!(ticks, 1);
        let named = |prefix: &str| images.iter().filter(|i| i.name.starts_with(prefix)).count();
        assert_eq!(named("usage/limit/"), 3);
        // A gateway's spend limit, its dollars of the month's and its reset.
        let spend = texts(&lines)
            .into_iter()
            .find(|l| l.contains("Spend"))
            .expect("the spend limit's row");
        assert!(
            spend.contains("86%") && spend.contains("$430.00 of $500 a month · resets "),
            "{spend}"
        );
        // Today's spend by model under the limits, a meter of its share each.
        let models_at = text.find("BY MODEL").expect("the models' block");
        assert!(models_at > text.find("LIMITS").unwrap(), "{text}");
        assert!(models_at < text.find("REQUESTS").unwrap(), "{text}");
        let fable = texts(&lines)
            .into_iter()
            .find(|l| l.contains("Fable 5.2"))
            .expect("a row a model");
        assert!(fable.contains("75%") && fable.contains("$3.00"), "{fable}");
        assert_eq!(named("usage/model/"), 2);
        // Slack, with requests this week and none today, has no row today.
        assert_eq!(named("usage/spark/"), 2);
        assert!(!text.contains("Slack"), "{text}");
        // An unchosen service's meter is filled in the dim text color.
        let meter = images
            .iter()
            .find(|i| i.name == "usage/share/Linear")
            .unwrap();
        assert!(
            matches!(meter.shape, Shape::Meter { color, .. } if color == m.snap.theme.dim),
            "{:?}",
            meter.shape
        );
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::Index(first_tab as isize))
        );
        // A tab's row lights under the mouse.
        let docs = items.iter().position(|i| i.id == "tab:tab:3").unwrap();
        m.hover = Some(Spot::Index(docs as isize));
        let (lines, _, _, _) = drawn(&m, 160, 40);
        let row = lines.iter().find(|l| l.text().contains(" 3 docs")).unwrap();
        assert!(
            row.spans
                .iter()
                .any(|s| s.content.contains("docs") && s.style.bg == Some(m.snap.theme.panel))
        );
        m.hover = None;
        // Each service shows what made its requests on its second line,
        // under headings over its sparkline and meter.
        let service = items
            .iter()
            .position(|i| i.id == "requests:GitHub")
            .unwrap();
        m.cursor = service as isize;
        let text = texts(&drawn(&m, 160, 40).0).join("\n");
        assert!(text.contains("made by PR board 20 · CI 10"), "{text}");
        assert!(text.contains("made by ticket view 10"), "{text}");
        assert!(text.contains("by hour"), "{text}");
        assert!(text.contains("share of today"), "{text}");
        // At any width the chart reaches By tab, whose share ends at the
        // right edge, and a service's sparkline and meter fill its row up
        // to the count at the right edge.
        for cols in [136, 160, 240] {
            m.size = (cols as u16, 40);
            let (lines, _, images, _) = drawn(&m, cols, 40);
            let image = |name: &str| images.iter().find(|i| i.name == name).unwrap();
            let chart = image("usage/chart");
            let heading = lines
                .iter()
                .map(|l| l.text())
                .find(|t| t.contains("BY TAB"))
                .unwrap();
            let by_tab = heading.find("BY TAB").unwrap();
            let chart_end = (chart.x + chart.width) as usize;
            assert!(
                by_tab - chart_end <= 6,
                "at {cols}: chart ends {chart_end}, By tab at {by_tab}"
            );
            assert_eq!(width(heading.trim_end()), cols - 2, "at {cols}: {heading}");
            let spark = image("usage/spark/GitHub");
            let meter = image("usage/share/GitHub");
            assert_eq!(spark.height, 2);
            let meter_end = (meter.x + meter.width) as usize;
            assert!(cols - meter_end <= 11, "at {cols}: meter ends {meter_end}");
            assert!(spark.width >= 24 && meter.width >= 20, "at {cols}");
        }
        m.size = (160, 40);
        // A tab of the week alone is drawn today at none, and can be chosen.
        let notes = items.iter().position(|i| i.id == "tab:tab:9").unwrap();
        m.cursor = notes as isize;
        let (lines, hits, _, _) = drawn(&m, 160, 40);
        let text = texts(&lines).join("\n");
        assert!(text.contains(" 9 notes"), "{text}");
        assert!(hits.iter().any(|h| h.spot == Spot::Index(notes as isize)));
        // A service of the week alone is passed over today, and in the
        // week's board can be chosen; on a short screen the board scrolls
        // to it.
        let slack = items.iter().position(|i| i.id == "requests:Slack").unwrap();
        assert!(m.week_only_hidden());
        // The plain list shows it, so a narrow screen lets the cursor reach it.
        m.size = (120, 40);
        assert!(!m.week_only_hidden());
        m.size = (160, 40);
        assert!(crate::mission::views::passed_over(&items[slack], true));
        assert!(!crate::mission::views::passed_over(&items[slack], false));
        m.cursor = slack as isize;
        m.size = (160, 24);
        m.usage_week = true;
        let (lines, hits, images, _) = drawn(&m, 160, 24);
        let text = texts(&lines).join("\n");
        assert!(text.contains("made by relay 4"), "{text}");
        assert!(hits.iter().any(|h| h.spot == Spot::Index(slack as isize)));
        assert!(images.iter().all(|i| ((i.y + i.height) as usize) < 24));
        assert!(
            !text.contains("This week $"),
            "scrolled past the heading: {text}"
        );
        m.usage_week = false;
        m.size = (160, 40);
        // Too narrow for the board: the list.
        let text = texts(&drawn(&m, 120, 40).0).join("\n");
        assert!(!text.contains("SPEND BY QUARTER HOUR"), "{text}");
    }

    #[test]
    fn the_keys_view_is_a_board_of_groups_a_heatmap_the_chosen_key_and_its_table() {
        use crate::mission::keymap::{self, Shown};
        let mut bindings = crate::mux::keys::Bindings::default();
        bindings.apply(&serde_json::json!({ "root": { "M-g": "new-tab" } }));
        let counts: std::collections::HashMap<String, u64> =
            [("M-j".to_string(), 212), ("M-t".to_string(), 3)]
                .into_iter()
                .collect();
        let shown = Shown {
            github: true,
            linear: true,
            easy: false,
        };
        let items = keymap::items(&bindings, shown, &counts);
        let mut view = list_view(crate::mission::keys_view::ID, "Keys", items.clone());
        view.data.head = keymap::head(&counts, true);
        let mut m = mission(Vec::new(), vec![view]);
        m.view = 1;
        m.size = (160, 44);
        let find = items
            .iter()
            .position(|i| keymap::press_of(i) == Some(crate::mux::keys::Action::FindTab))
            .unwrap();
        m.cursor = find as isize;
        let (lines, hits, images, _) = drawn(&m, 160, 44);
        let text = texts(&lines).join("\n");
        assert!(text.contains("WORKSPACE"), "{text}");
        assert!(text.contains("#tabs"), "{text}");
        assert!(text.contains("EACH APP'S OWN"), "{text}");
        assert!(text.contains("THROUGH M-P ONLY"), "{text}");
        assert!(text.contains("212 this week · your most used"), "{text}");
        assert!(text.contains("the outlined ones are #tabs"), "{text}");
        assert!(text.contains("WHAT IT DOES"), "{text}");
        assert!(text.contains("hl group"), "{text}");
        // The keyboard, with #tabs' Alt keys outlined and M-j's presses.
        let [keyboard] = &images[..] else {
            panic!("{images:?}");
        };
        match &keyboard.shape {
            Shape::Keyboard { heat, outlined } => {
                assert_eq!(heat.get(&'J'), Some(&212));
                assert!(outlined.contains(&'J'));
                assert!(outlined.contains(&'1'), "M-1 goes to a tab");
            }
            other => panic!("{other:?}"),
        }
        // A click on a table row chooses it (and a second presses it); one
        // on a group or a key of the keyboard only chooses, never pressing.
        assert!(hits.iter().any(|h| h.spot == Spot::Index(find as isize)));
        let panel_hits: Vec<_> = hits.iter().filter(|h| h.x0 == 0 && h.y > 2).collect();
        assert!(!panel_hits.is_empty());
        assert!(panel_hits.iter().all(|h| matches!(h.spot, Spot::Choose(_))));
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::Choose(find as isize) && h.x0 > 0)
        );
        // M-g, bound in keys.json, is yours in its group's table.
        let new_tab = items
            .iter()
            .position(|i| keymap::press_of(i) == Some(crate::mux::keys::Action::NewTab))
            .unwrap();
        m.cursor = new_tab as isize;
        let text = texts(&drawn(&m, 160, 44).0).join("\n");
        let row = text.lines().find(|l| l.contains("▌M-g")).unwrap_or("");
        assert!(row.contains("yours"), "{text}");
        // With habits off, what turns the counts on in the keyboard's place.
        m.snap.views[0].data.head = keymap::head(&Default::default(), false);
        let (lines, _, images, _) = drawn(&m, 160, 44);
        assert!(images.is_empty());
        assert!(texts(&lines).join("\n").contains("Turn on Suggestions"));
        // Too narrow for the board: the list.
        let text = texts(&drawn(&m, 90, 44).0).join("\n");
        assert!(!text.contains("WHAT IT DOES"), "{text}");
    }

    #[test]
    fn the_keys_board_lays_out_from_the_screens_width() {
        use crate::mission::keymap::{self, Shown};
        let bindings = crate::mux::keys::Bindings::default();
        let counts: std::collections::HashMap<String, u64> =
            [("M-j".to_string(), 212)].into_iter().collect();
        let shown = Shown {
            github: true,
            linear: true,
            easy: false,
        };
        let items = keymap::items(&bindings, shown, &counts);
        let mut view = list_view(crate::mission::keys_view::ID, "Keys", items.clone());
        view.data.head = keymap::head(&counts, true);
        let mut m = mission(Vec::new(), vec![view]);
        m.view = 1;
        m.cursor = items
            .iter()
            .position(|i| keymap::press_of(i) == Some(crate::mux::keys::Action::FindTab))
            .unwrap() as isize;
        let lines_at = |m: &mut Mission, cols: usize| {
            m.size = (cols as u16, 45);
            let (lines, _, images, _) = drawn(m, cols, 45);
            (texts(&lines), images)
        };
        let mut right_edges = Vec::new();
        for cols in [120, 160, 240] {
            let (text, images) = lines_at(&mut m, cols);
            let all = text.join("\n");
            assert!(text.iter().all(|l| width(l) <= cols), "{cols}: {all}");
            assert_eq!(images.len(), 1, "{cols}: the keyboard");
            assert!(all.contains("Search and jump to a tab"), "{cols}: {all}");
            // The table's From column ends at the right edge.
            let row = text.iter().find(|l| l.contains("▌M-j")).unwrap();
            assert!(row.trim_end().ends_with("default"), "{cols}: {row}");
            right_edges.push(width(row.trim_end()));
            // The chosen key beside the keyboard at every width here; at
            // 120 the tags column, less important, has given way.
            assert!(all.contains("212 this week"), "{cols}: {all}");
            assert_eq!(all.contains("TAGS"), cols > 120, "{cols}: {all}");
        }
        assert!(
            right_edges.windows(2).all(|w| w[0] < w[1]),
            "{right_edges:?}"
        );
        // Too short for the panel of groups: the list, which reaches them all.
        m.size = (160, 24);
        let (lines, _, _, _) = drawn(&m, 160, 24);
        assert!(!texts(&lines).join("\n").contains("WHAT IT DOES"));
        // Narrower, the chosen key beside gives way too.
        let (text, _) = lines_at(&mut m, 104);
        let all = text.join("\n");
        assert!(!all.contains("TAGS"), "{all}");
        assert!(!all.contains("212 this week"), "{all}");
        assert!(all.contains("WHAT IT DOES"), "{all}");
    }
}

//! A pane's lines as cells: drawing any of them, on the screen or in its
//! history, into a buffer.

use std::sync::Arc;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point as GridPoint};
use alacritty_terminal::term::cell::{Flags, Hyperlink};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::super::compose::Links;
use super::{Pane, modifiers, to_color};

impl Pane {
    /// Draws `rows` lines from the line `top` (0 the live screen's first,
    /// the history's before it) into `area` of `buf`, the selection shown
    /// reversed, and what is past them blank.
    pub(super) fn draw_lines(
        &self,
        buf: &mut Buffer,
        area: Rect,
        top: i32,
        rows: usize,
        dim: bool,
    ) {
        let visible = area.intersection(buf.area);
        let grid = self.term.grid();
        let cols = self.term.columns();
        let colors = self.term.colors();
        let selection = self
            .term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.term));
        let mut symbol = String::new();

        for y in visible.top()..visible.bottom() {
            let row = usize::from(y - area.y);
            // Whether the cell just drawn was a wide character, whose second
            // half ratatui leaves blank for it.
            let mut wide_before = false;
            for x in visible.left()..visible.right() {
                let col = usize::from(x - area.x);
                let Some(out) = buf.cell_mut((x, y)) else {
                    continue;
                };
                out.reset();
                if row >= rows || col >= cols {
                    wide_before = false;
                    continue;
                }
                let point = GridPoint::new(Line(top + row as i32), Column(col));
                let cell = &grid[point];

                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) && wide_before {
                    wide_before = false;
                    continue;
                }
                let wide = cell.flags.contains(Flags::WIDE_CHAR);
                // A wide character with no room for its second half here, or
                // the gap at a line's end where one didn't fit, is a blank.
                let fits = !wide || x + 1 < visible.right();
                let blank = !fits
                    || cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                symbol.clear();
                if blank || cell.c == '\t' || cell.c.is_control() {
                    symbol.push(' ');
                } else {
                    symbol.push(cell.c);
                    if let Some(marks) = cell.zerowidth() {
                        symbol.extend(marks);
                    }
                }
                out.set_symbol(&symbol);
                out.fg = to_color(cell.fg, colors);
                out.bg = to_color(cell.bg, colors);
                let mut modifier = modifiers(cell);
                let selected = selection.is_some_and(|range| {
                    range.contains(point)
                        || (wide && range.contains(GridPoint::new(point.line, point.column + 1)))
                });
                if selected {
                    modifier.toggle(Modifier::REVERSED);
                }
                if dim {
                    modifier.insert(Modifier::DIM);
                }
                out.modifier = modifier;
                wide_before = wide && fits;
            }
        }
    }

    /// The hyperlinks on the lines `draw_lines` draws, put in `links`.
    pub(super) fn link_lines(
        &self,
        area: Rect,
        frame_area: Rect,
        top: i32,
        rows: usize,
        links: &mut Links,
    ) {
        let visible = area.intersection(frame_area);
        let grid = self.term.grid();
        let cols = self.term.columns();
        // The address last seen, kept whole for the cells after it.
        let mut last: Option<(Hyperlink, Option<Arc<str>>)> = None;
        for y in visible.top()..visible.bottom() {
            let row = usize::from(y - area.y);
            if row >= rows {
                break;
            }
            for x in visible.left()..visible.right() {
                let col = usize::from(x - area.x);
                if col >= cols {
                    break;
                }
                let cell = &grid[GridPoint::new(Line(top + row as i32), Column(col))];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let Some(link) = cell.hyperlink() else {
                    continue;
                };
                let uri = match &last {
                    Some((seen, uri)) if *seen == link => uri.clone(),
                    _ => {
                        let uri = Links::safe(link.uri()).then(|| Arc::from(link.uri()));
                        last = Some((link, uri.clone()));
                        uri
                    }
                };
                if let Some(uri) = uri {
                    links.set(x, y, uri);
                }
            }
        }
    }

    /// `rows` lines from the line `first`, numbered from the oldest kept
    /// (`scroll_extent`), as wide as the pane.
    pub fn lines(&self, first: usize, rows: usize) -> (Buffer, Links) {
        let top = first as i32 - self.term.grid().history_size() as i32;
        let height = u16::try_from(rows).unwrap_or(u16::MAX);
        let area = Rect::new(0, 0, self.term.columns() as u16, height);
        let mut buf = Buffer::empty(area);
        let mut links = Links::default();
        self.draw_lines(&mut buf, area, top, rows, false);
        self.link_lines(area, area, top, rows, &mut links);
        (buf, links)
    }

    /// Whether the line at `row`, counted as `lines` does, goes on in the
    /// next, too long for the width.
    pub fn wraps(&self, row: usize) -> bool {
        let grid = self.term.grid();
        let line = Line(row as i32 - grid.history_size() as i32);
        let last = Column(self.term.columns() - 1);
        line <= self.term.bottommost_line() && grid[line][last].flags.contains(Flags::WRAPLINE)
    }
}

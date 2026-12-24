//! A pane's screen as its program draws it: the one part of the protocol
//! with colors and places in it, which are the program's own.

use serde::{Deserialize, Serialize};

use crate::{PaneId, PictureId};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid {
    pub pane: PaneId,
    pub cols: u16,
    pub rows: u16,
    /// The rows with anything in them.
    pub lines: Vec<Row>,
    pub cursor: Option<Cursor>,
    pub pictures: Vec<Placed>,
    /// Whether the program takes the mouse, the wheel among it. Else a
    /// frontend scrolls the pane's history itself (`Wanted::History`).
    pub takes_mouse: bool,
    /// Whether the wheel is for the program as the arrow keys: it shows the
    /// alternate screen, takes no mouse and has alternate scroll on.
    pub wheel_as_arrows: bool,
    /// How many rows of history are above the grid.
    pub history: u32,
}

/// What changed in a pane's grid. One that changed size is sent whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridChange {
    pub pane: PaneId,
    /// Each changed row, whole.
    pub lines: Vec<Row>,
    pub cursor: Option<Cursor>,
    /// Every picture showing.
    pub pictures: Vec<Placed>,
    pub takes_mouse: bool,
    pub wheel_as_arrows: bool,
    pub history: u32,
}

/// A row: of a grid, from 0 at its top, or of a pane's history, from 0 at
/// its oldest. A cell in no run is blank.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub row: u32,
    pub runs: Vec<Run>,
    /// Whether its line goes on in the next row, too long for the width, so
    /// that the two are copied as one.
    pub wraps: bool,
}

/// Cells side by side that look alike.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub col: u16,
    /// Each cell's text, empty for one the wide character before it covers.
    pub cells: Vec<String>,
    pub foreground: Color,
    pub background: Color,
    pub styles: Vec<Style>,
    /// The address its cells link to.
    pub link: Option<String>,
}

/// Null for the frontend's own text or background, a number for one of the
/// terminal's 256, or red, green and blue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Color {
    #[default]
    Default,
    Index(u8),
    Rgb([u8; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Bold,
    Dim,
    Italic,
    Underlined,
    Blinking,
    Reversed,
    Hidden,
    CrossedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub shape: CursorShape,
    pub blinks: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    /// The frontend's own.
    Default,
    Block,
    Underline,
    Bar,
}

/// A part of a picture. The whole picture fills `of_cols` by `of_rows` cells,
/// of which the part from `from_col`, `from_row` shows at `col`, `row`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub picture: PictureId,
    pub col: u16,
    pub row: u16,
    pub cols: u16,
    pub rows: u16,
    pub from_col: u16,
    pub from_row: u16,
    pub of_cols: u32,
    pub of_rows: u32,
    /// Stretched to its cells, else as large as fits with its shape kept.
    pub stretched: bool,
}

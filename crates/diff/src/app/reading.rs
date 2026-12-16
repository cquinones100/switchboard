//! The Story view, as board 204 draws it, beside the plain Diff view: the
//! diff's case and its chapters, one at a time in a column, with the
//! outline at the left where the Diff view's file list is.
//!
//! The column holds the section the outline lights alone (the case, a
//! chapter, Also changed or Tests), from its heading to its last line, so
//! moving, scrolling and searching stop at its ends. The story is laid
//! out whole once (`Reader`'s `laid`), and `column` gives that section's
//! rows, which the cursor and the view's first line count from.
//!
//! The column opens on the case (board 220: the change in a sentence and
//! its size on a header bar, then the problem, Before and After for the
//! person using it, the example, the plan and the Decision: Why, Instead
//! of what and what to Watch), the plan drawn as one figure where the
//! change has a flow (plan.rs) and its chapters numbered where not. Then
//! each chapter, outside in (boards 217, 219 and 216): its number and
//! title on a header bar with its count at the right, the strip of the
//! chapters with this one lit (with the figure), its claim, How and Why,
//! its Decision and its schema (schema.rs) each in a box of its own, then
//! its hunks under a Files bar, each file's in a border of their own with
//! its note. A part that draws boxes of its own goes under a header bar
//! instead, so no box holds another, and a box's top edge (the Files bar
//! and the file's header for the files) stays at the column's top while
//! what is under it scrolls. Also changed and Tests come last, and the
//! outline names the generated files under Left out, which Enter shows in
//! the Diff view.
//!
//! The chapters are placed against the diff M-d shows (place.rs), so every
//! hunk of the diff but a generated file's is in exactly one of them. Enter
//! on a hunk opens its menu: Go to its test, where a test covers it, shown
//! in the Diff view, or its place copied. `t` goes to a chapter's test from
//! the outline, where Vim isn't reading keys. The column is laid out from
//! the story and the diff's own text alone, reading and starting nothing,
//! again only when its width changes. The view used last is kept in the
//! state folder.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as Spans, Span};

use super::hunk_sides::side_by_side;
use super::runs::RUNS;
use super::select::Pane;
use super::{Act, App, Cell, Focus, Line, Msg};
use crate::git::Entry;
use crate::highlight::{self, Hl};
use crate::plan::{self, Figure};
use crate::story::{self, Count, Kind, Story, hunk_lines};
use crate::{paths, util};
use switchboard_ui::Theme;
use switchboard_ui::draw::{put_line, width, wrap};
use switchboard_ui::input::Key;
use switchboard_ui::kit::{self, Surface, Tone};

pub(super) use crate::story::HunkLine;

/// The diff's two views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The case, the outline and the column read down.
    Story,
    /// The file list in reading order with the file beside it.
    #[default]
    Diff,
}

impl Mode {
    fn word(self) -> &'static str {
        match self {
            Mode::Story => "story",
            Mode::Diff => "diff",
        }
    }
}

/// The options of the menu that switch views, in the switch's order.
pub(super) const MENU: [(&str, Mode); 2] = [("Story", Mode::Story), ("Diff", Mode::Diff)];

/// Something of the Story view a click lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    /// An entry of the outline, by its place among them.
    Item(usize),
    /// A line of the column that does something, by its place.
    Line(usize),
    /// A chapter named on the strip under a chapter's title, by its number.
    Chapter(usize),
}

/// Where the Diff view was when the Story view took its place: the file
/// under the list's cursor and the view's file by their keys, the diff's
/// cursor and view, and which pane had the keys.
#[derive(Clone, Debug)]
pub(super) struct Place_ {
    file: Option<String>,
    view: Option<String>,
    cur: usize,
    col: usize,
    top: usize,
    focus: Focus,
    /// The path filter, which is the file list's and never the story's.
    filter: String,
    /// Whether the view was scrolled off the cursor's file.
    adrift: bool,
    /// The list's first row on the screen, and the row it last followed
    /// the cursor to.
    list_top: usize,
    list_followed: Option<usize>,
    /// The cursor and the view's first line by what they are on, so the
    /// place comes back to the same lines after the list's width changed
    /// in the other view (width.rs).
    anchors: Option<super::width::Anchors>,
    /// The list's place by its rows, for the same reason.
    list_place: super::width::ListPlace,
}

/// An entry of the outline: the case, a chapter by its number, or a
/// generated file left out, by its place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Case,
    /// What the change does when it runs, once it has run (runs.rs).
    Runs,
    Chapter(usize),
    LeftOut(usize),
}

impl Item {
    /// The section of the column it opens; none for a generated file.
    fn section(self) -> Option<usize> {
        match self {
            Item::Case => Some(0),
            Item::Runs => Some(RUNS),
            Item::Chapter(n) => Some(n),
            Item::LeftOut(_) => None,
        }
    }
}

/// What a line of the column does: nothing, or what Enter and a click
/// on it do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Does {
    Nothing,
    /// A file's header: shown in the Diff view.
    File {
        path: String,
        run: usize,
    },
    /// A line of a hunk (`hunk`, its id), at its line on the new side or
    /// the old.
    Change {
        path: String,
        run: usize,
        hunk: String,
        new: Option<usize>,
        old: Option<usize>,
    },
    /// A place a finding of the story's habits names: that file at that
    /// line, opened in the workspace's code view beside the diff.
    Open {
        path: String,
        line: usize,
    },
    /// A pair of images a run made, by their places: its menu shows them.
    Images {
        run: usize,
        pair: usize,
    },
}

/// A line of the column: what it shows, the section it is in (0 for the
/// case, `RUNS` for When it runs, else a chapter's number), and what it
/// does.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) spans: Vec<Span<'static>>,
    pub(super) section: usize,
    pub(super) does: Does,
    /// The chapters named on it (the strip), each with the columns it takes.
    pub(super) chips: Vec<(usize, Range<usize>)>,
    /// Drawn on a surface of its own (a change's lines), between the
    /// sides of its box.
    pub(super) bg: Option<ratatui::style::Color>,
    /// A line of a change's code, and whether its sides are laid side by
    /// side, the old at the left (what the cursor is on, here.rs); `None`
    /// for any other line, a hunk's note among them.
    pub(super) code: Option<bool>,
    /// The rows kept at the column's top while this one is under them,
    /// outermost first (a box's top edge; the Files bar, the file's top
    /// edge and its header), each by how many rows above this one it is.
    pub(super) pins: Vec<usize>,
    /// Inside a box, this many columns in from each side: what is copied
    /// leaves the sides and the padding out.
    pub(super) frame: Option<usize>,
    /// A box's top or bottom edge, which a copy leaves out.
    pub(super) edge: bool,
}

/// `row` as a box's edge.
pub(super) fn edge_of(row: Row) -> Row {
    Row { edge: true, ..row }
}

impl Row {
    /// A row of section `section` that only says something.
    pub(super) fn plain(section: usize, spans: Vec<Span<'static>>) -> Row {
        Row {
            spans,
            section,
            does: Does::Nothing,
            chips: Vec::new(),
            bg: None,
            code: None,
            pins: Vec::new(),
            frame: None,
            edge: false,
        }
    }

    /// What the row shows, as text.
    pub(super) fn text(&self) -> String {
        self.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    /// What the row says, as Vim reads it: a box's sides as spaces and
    /// its padding at the end left off, so each word keeps its column and
    /// `$` ends on the line's last word.
    fn read(&self) -> String {
        let text = self.text();
        let Some(pad) = self.frame else {
            return text;
        };
        let chars: Vec<char> = text.chars().collect();
        let inner: String = chars
            .get(1 + pad..chars.len().saturating_sub(1 + pad))
            .unwrap_or(&[])
            .iter()
            .collect();
        format!("{}{}", " ".repeat(1 + pad), inner.trim_end())
    }

    /// What the row says, as copied: its text without a box's sides; a
    /// box's edge only for the words on it (its title, its count), and
    /// nothing for one with none.
    fn copied(&self) -> Option<String> {
        let text = self.text();
        if self.edge {
            let words: Vec<&str> = text
                .split(|c| "╭╮╰╯─│".contains(c))
                .map(str::trim)
                .filter(|w| !w.is_empty())
                .collect();
            return (!words.is_empty()).then(|| words.join("  "));
        }
        let Some(pad) = self.frame else {
            return Some(text.trim_end().to_string());
        };
        let chars: Vec<char> = text.chars().collect();
        let inner = chars
            .get(1 + pad..chars.len().saturating_sub(1 + pad))
            .unwrap_or(&[]);
        Some(inner.iter().collect::<String>().trim_end().to_string())
    }
}

/// The Story view's own state: the outline's chosen entry, the section the
/// column shows with the cursor line and first line in it, the line a
/// change's menu was opened on, and the whole story as last laid out with
/// the width it was laid out for.
#[derive(Clone, Debug, Default)]
pub(super) struct Reader {
    pub(super) item: usize,
    /// The section the column shows: 0 for the case, else a chapter's number.
    pub(super) section: usize,
    pub(super) cur: usize,
    /// The cursor's display column on its line, which Vim's motions move.
    pub(super) col: usize,
    pub(super) top: usize,
    /// The outline's first row on the screen, past what a long one hides.
    outline_top: usize,
    pub(super) target: Option<Does>,
    /// Where the column's cursor was drawn, while the column has the keys.
    pub(super) cursor_at: Option<(u16, u16)>,
    /// Where a selection of the column's lines started (`v`).
    pub(super) visual: Option<usize>,
    laid: Option<(u16, Vec<Row>)>,
    /// Each hunk's colors by `hunk_key`, `None` while they are asked
    /// for or where no grammar knows the file.
    pub(super) colors: HashMap<u64, Option<HunkColors>>,
    /// The story to lay out again on the column's next draw.
    stale: bool,
}

/// A row of the outline, and the entry it is, where it is one.
type OutlineRow = (Vec<Span<'static>>, Option<usize>);

/// The column's width from which a change is shown side by side: each
/// side about 60 columns, between the file's border.
pub(super) const SIDE_BY_SIDE: usize = 121;
/// The widest the case's and a chapter's prose is laid out, its changes
/// under it taking the column's whole width.
pub(super) const PROSE: usize = 88;

/// What is said where no test covers a hunk, a file or a chapter.
pub(super) const NO_TEST: &str = "No test covers it";

/// `n` of something, by its name: "1 file", "3 files".
pub(super) fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The rows pinned at the column's top while `top` is its first, by
/// their places among the rows: each screen row's, from the first, while
/// the row scrolled under it keeps one there (Row's `pins`).
pub(super) fn stuck(rows: &[Row], top: usize) -> Vec<usize> {
    let mut out = Vec::new();
    while let Some(back) = rows
        .get(top + out.len())
        .and_then(|row| row.pins.get(out.len()))
    {
        out.push(top + out.len() - back);
    }
    // A box's pinned edge (and a file's header with it) only over a line
    // of its own: near its end, the row under the pins holds fewer, and
    // the pins it doesn't hold let go together, so a file's edge never
    // stands without its header nor an edge over its bottom edge.
    while !out.is_empty() {
        let held = rows.get(top + out.len()).map_or(0, |row| row.pins.len());
        if held >= out.len() {
            break;
        }
        out.truncate(held);
    }
    out
}

/// Where the view used last is kept.
fn mode_file() -> PathBuf {
    paths::state_dir().join("diff-mode")
}

/// A count as the outline shows it beside a chapter, its hunks and its
/// lines added and removed, none removed left unsaid: "3 · +46 −12".
fn short_count(c: Count) -> String {
    let removed = if c.deleted > 0 {
        format!(" −{}", c.deleted)
    } else {
        String::new()
    };
    format!("{} · +{}{removed}", c.hunks, c.added)
}

/// The plan as rows of cells: the figure's boxes, each a chapter's number
/// and title (the person's, "You"), the arrows between with what they
/// say; `None` where it is wider than `cols`.
pub(super) fn figure_rows(
    story: &Story,
    figure: &Figure,
    cols: usize,
    theme: &Theme,
) -> Option<Vec<Vec<Span<'static>>>> {
    let edge = Style::new().fg(kit::border(theme));
    let faint = Tone::Faint.style(theme);
    let name = |n: usize| match n {
        0 => ("".to_string(), "You".to_string()),
        n => (
            format!("{n} "),
            story.chapter(n).map_or(String::new(), |c| c.title.clone()),
        ),
    };
    let box_w = |n: usize| {
        let (num, title) = name(n);
        width(&num) + width(&title) + 4
    };
    let arrow = |says: &str| -> String {
        if says.is_empty() {
            " ◀── ".to_string()
        } else {
            format!(" ◀ {says} ─ ")
        }
    };
    // The top row's boxes and arrows, left to right.
    let mut xs: Vec<usize> = Vec::new();
    let mut x = 0;
    for (i, top) in figure.top.iter().enumerate() {
        xs.push(x);
        x += box_w(top.chapter);
        if i + 1 < figure.top.len() {
            x += width(&arrow(&top.says));
        }
    }
    // The row under: each box after its arrow from the box it feeds.
    let mut unders: Vec<(usize, usize, String)> = Vec::new();
    let mut next = 0;
    for u in &figure.under {
        let cx = xs[u.into] + box_w(figure.top[u.into].chapter) / 2;
        // A connector rising from under a box already drawn in the row
        // under (two feeding one box, or one left of the last) would
        // cross it: the plan is a list instead.
        if cx < next {
            return None;
        }
        let says = if u.says.is_empty() {
            "╰──".to_string()
        } else {
            format!("╰─ {} ─", u.says)
        };
        let at = xs
            .get(u.column)
            .copied()
            .unwrap_or(x + 2)
            .max(cx + width(&says) + 1)
            .max(next);
        next = at + box_w(u.chapter) + 2;
        unders.push((cx, at, says));
        x = x.max(next);
    }
    if x > cols {
        return None;
    }
    let mut grid: Vec<Vec<(char, Style)>> = vec![Vec::new(); if unders.is_empty() { 3 } else { 7 }];
    let put = |grid: &mut Vec<Vec<(char, Style)>>, y: usize, x: usize, text: &str, style: Style| {
        let row = &mut grid[y];
        let mut at = x;
        for c in text.chars() {
            while row.len() <= at {
                row.push((' ', Style::new()));
            }
            row[at] = (c, style);
            at += width(c.encode_utf8(&mut [0; 4])).max(1);
        }
    };
    let draw_box = |grid: &mut Vec<Vec<(char, Style)>>, y: usize, x: usize, n: usize| {
        let (num, title) = name(n);
        let w = box_w(n);
        put(grid, y, x, &format!("╭{}╮", "─".repeat(w - 2)), edge);
        put(grid, y + 1, x, "│ ", edge);
        put(grid, y + 1, x + 2, &num, Tone::Accent.bold(theme));
        put(
            grid,
            y + 1,
            x + 2 + width(&num),
            &title,
            Tone::Text.bold(theme),
        );
        put(grid, y + 1, x + w - 2, " │", edge);
        put(grid, y + 2, x, &format!("╰{}╯", "─".repeat(w - 2)), edge);
    };
    for (i, top) in figure.top.iter().enumerate() {
        draw_box(&mut grid, 0, xs[i], top.chapter);
        if i + 1 < figure.top.len() {
            put(
                &mut grid,
                1,
                xs[i] + box_w(top.chapter),
                &arrow(&top.says),
                faint,
            );
        }
    }
    for ((cx, at, says), u) in unders.iter().zip(&figure.under) {
        put(&mut grid, 3, *cx, "▲", faint);
        put(&mut grid, 4, *cx, "│", faint);
        put(&mut grid, 5, *cx, says, faint);
        let from = cx + width(says);
        put(
            &mut grid,
            5,
            from,
            &"─".repeat(at.saturating_sub(from)),
            faint,
        );
        draw_box(&mut grid, 4, *at, u.chapter);
    }
    Some(
        grid.into_iter()
            .map(|row| {
                let mut spans: Vec<Span<'static>> = Vec::new();
                for (c, style) in row {
                    match spans.last_mut() {
                        Some(last) if last.style == style => last.content.to_mut().push(c),
                        _ => spans.push(Span::styled(c.to_string(), style)),
                    }
                }
                spans
            })
            .collect(),
    )
}

/// The strip under a chapter's title: the chapters told, `lit` on the
/// chosen surface, "◀" where one feeds the one before it, else "·"; by
/// their numbers alone where their titles don't fit; and the columns each
/// chapter's name takes.
pub(super) fn strip_row(
    story: &Story,
    lit: usize,
    cols: usize,
    theme: &Theme,
) -> (Vec<Span<'static>>, Vec<(usize, Range<usize>)>) {
    let chips = plan::strip(story, lit);
    let build = |titled: bool| {
        let mut spans = Vec::new();
        let mut places = Vec::new();
        for chip in &chips {
            if !chip.before.is_empty() {
                spans.push(Span::styled(
                    format!(" {} ", chip.before),
                    Tone::Faint.style(theme),
                ));
            }
            let title = story.chapter(chip.chapter).map_or("", |c| c.title.as_str());
            let text = if titled {
                format!(" {} {title} ", chip.chapter)
            } else {
                format!(" {} ", chip.chapter)
            };
            let from = kit::spans_width(&spans);
            places.push((chip.chapter, from..from + width(&text)));
            spans.push(if chip.lit {
                Span::styled(
                    text,
                    Tone::Text.bold(theme).bg(Surface::Chosen.color(theme)),
                )
            } else {
                Span::styled(text, Tone::Dim.style(theme))
            });
        }
        (spans, places)
    };
    let titled = build(true);
    if kit::spans_width(&titled.0) <= cols {
        titled
    } else {
        let (spans, places) = build(false);
        (kit::fit(spans, cols, Style::new()), places)
    }
}

impl App {
    // ── What is shown ───────────────────────────────────────────────────────

    /// Whether the diff has a Story view: a story told, in the branch's
    /// own diff.
    pub(super) fn has_story_view(&self) -> bool {
        self.opts.story && !self.in_history && self.story.is_some()
    }

    /// Whether the Story view is on the screen.
    pub(super) fn on_story(&self) -> bool {
        self.has_story_view() && self.mode == Mode::Story
    }

    pub(super) fn told_story(&self) -> Option<&Story> {
        self.story.as_ref().filter(|_| self.has_story_view())
    }

    // ── The views ───────────────────────────────────────────────────────────

    /// The story told has just come: the diff opens in the view used
    /// last, the Story view the first time, on the case; where someone
    /// has already moved through the files, it stays on them.
    pub(super) fn enter_story(&mut self) {
        // Where the Diff view was left is kept while the Story view stays
        // shown across a story told again: its file is found again by its key.
        if self.mode == Mode::Diff {
            self.files_place = None;
        }
        self.reader = Reader::default();
        if !self.has_story_view() {
            if self.mode != Mode::Diff {
                self.files_again();
            }
            self.mode = Mode::Diff;
            return;
        }
        self.mode = if self.mode != Mode::Diff {
            self.mode
        } else if self.moved || self.focus != Focus::List {
            Mode::Diff
        } else {
            self.kept_mode()
        };
        if self.mode != Mode::Diff {
            // The outline has the keys: typing the file list's filter ends.
            self.filtering = false;
            self.focus = Focus::List;
        }
    }

    pub(super) fn kept_mode(&self) -> Mode {
        let kept = self
            .opts
            .keep
            .then(|| util::read_text(mode_file()))
            .flatten();
        match kept.as_deref().map(str::trim) {
            Some("diff" | "files") => Mode::Diff,
            _ => Mode::Story,
        }
    }

    pub(super) fn keep_mode(&self) {
        if self.opts.keep {
            let _ = util::write_atomic(mode_file(), format!("{}\n", self.mode.word()));
        }
    }

    /// Why this diff has no Story view, said when one is asked for.
    pub(super) fn no_story_view(&mut self) {
        if self.in_history {
            return self.say(
                "A commit of the history has no story view.\nc goes back to the whole branch's.",
            );
        }
        self.no_story();
    }

    /// Story in the switch and the menu: the Story view, from the Diff
    /// view, where it was left. The Diff view keeps its place for the way
    /// back.
    pub(super) fn open_story_view(&mut self) {
        if !self.has_story_view() {
            return self.no_story_view();
        }
        if self.mode == Mode::Diff {
            self.files_place = Some(self.place());
        }
        self.mode = Mode::Story;
        self.keep_mode();
        // The filter is the file list's: kept with its place, and its
        // typing ended, so the outline has the keys.
        self.filtering = false;
        self.path_filter.clear();
        self.list_visual = None;
        self.visual = None;
        self.reader.visual = None;
        self.focus = Focus::List;
    }

    /// The outline's entry the story gives the file list's chosen row: a
    /// generated file's own, else the first chapter holding one of its
    /// hunks (of its own diff where a file is listed twice), else the
    /// chapter naming a file without hunks; `None` with no row chosen or
    /// a file the story doesn't place.
    fn item_of_chosen(&self) -> Option<usize> {
        let story = self.told_story()?;
        let entry = self.current()?;
        let run = self.run_of(entry);
        let item = if let Some(j) = story.left_out.iter().position(|l| l.path == entry.path) {
            Item::LeftOut(j)
        } else {
            let first = story.hunks.get(&entry.path).and_then(|hunks| {
                hunks
                    .iter()
                    .filter(|h| h.chapter > 0 && run.is_none_or(|r| h.run == r))
                    .map(|h| h.chapter)
                    .min()
            });
            Item::Chapter(first.or_else(|| story.home.get(&entry.path).copied())?)
        };
        self.items().iter().position(|it| *it == item)
    }

    /// Esc in the file list: the Story view at the chosen row's entry,
    /// else at the top of the outline.
    pub(super) fn story_at_chosen(&mut self) {
        let item = self.item_of_chosen().unwrap_or(0);
        self.open_story_view();
        if self.mode == Mode::Story {
            self.choose_item(item);
        }
    }

    // ── The Diff view, and the way between ──────────────────────────────────

    pub(super) fn place(&mut self) -> Place_ {
        let anchors = self.anchors();
        let list_place = self.list_row();
        let key = |k: usize| {
            self.order
                .get(k)
                .and_then(|&i| self.entry(i))
                .map(Entry::key)
        };
        Place_ {
            file: key(self.at),
            view: key(self.view),
            cur: self.cur,
            col: self.col,
            top: self.top,
            focus: self.focus,
            filter: self.path_filter.clone(),
            adrift: self.adrift,
            list_top: self.list_top,
            list_followed: self.list_followed,
            anchors,
            list_place,
        }
    }

    /// The story gone from under the reader: the Diff view where it was
    /// left, its filter back and its file found again by its key.
    pub(super) fn files_again(&mut self) {
        self.mode = Mode::Diff;
        let Some(place) = self.files_place.take() else {
            self.filtering = false;
            self.path_filter.clear();
            self.lines.clear();
            self.sort();
            return self.show_at(self.at);
        };
        self.restore_place(place);
    }

    /// The Diff view put back where a place was (back and forward, trail.rs).
    pub(super) fn files_back(&mut self, place: Place_) {
        self.restore_place(place);
    }

    /// A place put back on the list as it is now: its filter, file,
    /// cursor, scroll and focus.
    pub(super) fn restore_place(&mut self, place: Place_) {
        self.filtering = false;
        self.path_filter = place.filter.clone();
        self.lines.clear();
        self.sort();
        let at_key = |app: &App, key: &Option<String>| {
            key.as_ref().and_then(|key| {
                app.order
                    .iter()
                    .position(|&i| app.entries()[i].key() == *key)
            })
        };
        let Some(at) = at_key(self, &place.file) else {
            return self.show_at(0);
        };
        self.show_at(at);
        // Restored: the story arriving doesn't move it to its first file.
        self.moved = true;
        self.view = at_key(self, &place.view).unwrap_or(self.at);
        self.cur = place.cur;
        self.col = place.col;
        self.top = place.top;
        self.focus = place.focus;
        self.adrift = place.adrift;
        self.list_top = place.list_top;
        self.list_followed = place.list_followed;
        self.list_rewrapped(place.list_place.clone());
        if let Some(anchors) = place.anchors {
            self.anchor_back(anchors);
        }
        self.keep_side();
        self.fit_view();
        let n = self.screen_lines().len();
        self.cur = self.cur.min(n.saturating_sub(1));
    }

    /// Diff in the switch and the menu: the Diff view where it was left.
    pub(super) fn show_files(&mut self) {
        if self.mode == Mode::Diff {
            return self.keep_mode();
        }
        self.mode = Mode::Diff;
        self.keep_mode();
        self.visual = None;
        match self.files_place.take() {
            Some(place) => self.restore_place(place),
            None => {
                self.filtering = false;
                self.path_filter.clear();
                self.lines.clear();
                self.sort();
                let first = self.first_written();
                self.focus = Focus::List;
                self.show_at(first);
            }
        }
    }

    /// The whole diff in the Diff view, for a line gone to wherever it is.
    pub(super) fn whole_files(&mut self) {
        if self.mode != Mode::Diff {
            self.files_place = Some(self.place());
        }
        self.mode = Mode::Diff;
        self.keep_mode();
        self.visual = None;
        // A filter typed in the list would hide the line's file.
        self.filtering = false;
        self.path_filter.clear();
        self.lines.clear();
        self.sort();
    }

    /// The Diff view on `path`, the entry of diff `run` where a file is
    /// listed twice; whether it is listed.
    fn show_path(&mut self, path: &str, run: Option<usize>) -> bool {
        self.whole_files();
        let at = self
            .order
            .iter()
            .position(|&i| {
                let entry = &self.entries()[i];
                entry.path == path && run.is_none_or(|r| self.run_of(entry).is_none_or(|e| e == r))
            })
            .or_else(|| {
                self.order
                    .iter()
                    .position(|&i| self.entries()[i].path == path)
            });
        let Some(at) = at else {
            self.say(format!("{path} isn't among the files listed"));
            return false;
        };
        self.moved = true;
        self.focus = Focus::List;
        self.show_at(at);
        true
    }

    /// The cursor on a hunk's first changed line, on the side that has it:
    /// the old for a line only taken out, whatever context is around it.
    /// Whether a row of the hunk was found to stand on.
    pub(super) fn at_hunk(&mut self, new_line: (usize, usize), old_line: (usize, usize)) -> bool {
        self.at_hunk_changed(new_line, old_line, false)
    }

    /// As `at_hunk`, a row with no change refused with `changed`: a line
    /// added or taken out is found only where it is still a change.
    fn at_hunk_changed(
        &mut self,
        new_line: (usize, usize),
        old_line: (usize, usize),
        changed_only: bool,
    ) -> bool {
        self.at_rows(new_line, old_line, changed_only, true)
    }

    /// The cursor on a line of the shown file, changed or not, on the side
    /// that has it, its fold opened: where gd and gr go. Whether it was
    /// found.
    pub(super) fn at_line(&mut self, new_line: (usize, usize), old_line: (usize, usize)) -> bool {
        self.at_rows(new_line, old_line, false, false)
    }

    fn at_rows(
        &mut self,
        new_line: (usize, usize),
        old_line: (usize, usize),
        changed_only: bool,
        hunk: bool,
    ) -> bool {
        let Some((changed, rows)) =
            self.current()
                .and_then(|e| self.files.get(&e.key()))
                .map(|s| {
                    (
                        s.rows.iter().map(|r| r.changes()).collect::<Vec<bool>>(),
                        s.rows.iter().map(|r| (r.old, r.new)).collect::<Vec<_>>(),
                    )
                })
        else {
            return false;
        };
        // A hunk inside a fold (its lines show no difference): the fold
        // opened first, so its lines are there to stand on.
        let held = |(old, new): (Option<usize>, Option<usize>)| {
            let has = |line: Option<usize>, (start, count): (usize, usize)| {
                line.is_some_and(|l| l + 1 >= start && l + 1 < start + count.max(1))
            };
            has(old, old_line) || has(new, new_line)
        };
        let fold = self.screen_lines().iter().position(|l| {
            matches!(l, Line::Fold { first, count }
                if rows.get(*first..*first + *count).is_some_and(|r| r.iter().any(|&x| held(x))))
        });
        if let Some(i) = fold {
            self.cur = i;
            self.open_fold();
        }
        let lines = self.screen_lines().to_vec();
        let within = |cell: &Cell, (start, count): (usize, usize)| {
            matches!(cell, Cell::Text { line, range }
                if *line + 1 >= start && *line + 1 < start + count.max(1) && range.start == 0)
        };
        let inside = |l: &Line| matches!(l, Line::Pair { old, new, .. } if within(old, old_line) || within(new, new_line));
        let changed_row =
            |l: &Line| matches!(l, Line::Pair { row, .. } if changed.get(*row) == Some(&true));
        let found = lines.iter().position(|l| inside(l) && changed_row(l));
        if changed_only && found.is_none() {
            return false;
        }
        let Some(i) = found.or_else(|| lines.iter().position(inside)) else {
            return false;
        };
        if found.is_none() && hunk {
            self.say("Its change shows no difference here (only spacing): shown at its lines.");
        }
        if let Line::Pair { old, new, .. } = &lines[i] {
            let only_old = matches!(new, Cell::Gap) && matches!(old, Cell::Text { .. });
            self.focus = if only_old && self.side_widths().0 > 0 {
                Focus::Old
            } else {
                self.main_side()
            };
        }
        self.cur = i;
        self.col = 0;
        self.top = i.saturating_sub(self.body_height() / 3);
        true
    }

    /// One of the two views chosen, in the menu or the switch.
    pub(super) fn choose_mode(&mut self, mode: Mode) {
        self.menu = None;
        match mode {
            Mode::Story if self.mode == Mode::Story => self.keep_mode(),
            // From the Diff view with a row chosen: where Esc goes.
            Mode::Story if self.current().is_some() => self.story_at_chosen(),
            Mode::Story => self.open_story_view(),
            Mode::Diff => self.show_files(),
        }
    }

    /// The views the diff is shown in, in the switch's order: Story and
    /// Diff with a story told, Diff alone without.
    pub(super) fn views(&self) -> Vec<(&'static str, Mode)> {
        MENU.into_iter()
            .filter(|(_, mode)| *mode == Mode::Diff || self.has_story_view())
            .collect()
    }

    /// The first file someone wrote among those listed, else the first.
    pub(super) fn first_written(&self) -> usize {
        self.order
            .iter()
            .position(|&i| !self.is_generated(&self.entries()[i].path))
            .unwrap_or(0)
    }

    /// Whether a tool wrote `path`, as the change decided it once.
    pub(super) fn is_generated(&self, path: &str) -> bool {
        self.change
            .as_ref()
            .map_or_else(|| crate::order::generated(path), |c| c.generated(path))
    }

    // ── Go to its test ──────────────────────────────────────────────────────

    /// The test covering hunk `id` of `path`: its path and id.
    pub(super) fn test_of_hunk(&self, path: &str, id: &str) -> Option<(String, String)> {
        let (p, h) = self.told_story()?.test_of(path, id)?;
        Some((p.to_string(), h.id.clone()))
    }

    /// The test covering the first hunk of chapter `n` a test covers.
    pub(super) fn test_of_chapter(&self, n: usize) -> Option<(String, String)> {
        let story = self.told_story()?;
        let (path, hunk) = story.first_tested(n)?;
        self.test_of_hunk(path, &hunk.id)
    }

    /// The test covering the first hunk of a file a test covers, of the
    /// entry's own diff where a file is listed twice.
    pub(super) fn test_of_file(&self, entry: &Entry) -> Option<(String, String)> {
        let run = self.run_of(entry);
        let story = self.told_story()?;
        story
            .hunks
            .get(&entry.path)?
            .iter()
            .filter(|h| run.is_none_or(|r| h.run == r))
            .find_map(|h| self.test_of_hunk(&entry.path, &h.id))
    }

    /// The test covering the hunk under the cursor of a side of the Diff
    /// view.
    pub(super) fn test_at_cursor(&mut self) -> Option<(String, String)> {
        let entry = self.current()?.clone();
        let cur = self.cur;
        let row = match self.screen_lines().get(cur)? {
            Line::Pair { row, .. } => *row,
            _ => return None,
        };
        let (old, new) = {
            {
                let r = self.files.get(&entry.key())?.rows.get(row)?;
                (r.old, r.new)
            }
        };
        let run = self.run_of(&entry);
        let within = |line: Option<usize>, start: usize, count: usize| {
            line.is_some_and(|l| l + 1 >= start && l + 1 < start + count.max(1))
        };
        let hunk = self
            .told_story()?
            .hunks
            .get(&entry.path)?
            .iter()
            .filter(|h| run.is_none_or(|r| h.run == r))
            .find(|h| {
                within(new, h.new_start, h.new_count) || within(old, h.old_start, h.old_count)
            })?
            .id
            .clone();
        self.test_of_hunk(&entry.path, &hunk)
    }

    /// The test covering what the menu opens over: the chosen chapter of
    /// the outline or the hunk under the column's cursor in the Story
    /// view; the file under the list's cursor or the hunk under a side's
    /// in the Diff view.
    pub(super) fn test_here(&mut self) -> Option<(String, String)> {
        if self.on_story() {
            if self.focus == Focus::List {
                return match self.items().get(self.reader.item) {
                    Some(Item::Chapter(n)) => self.test_of_chapter(*n),
                    _ => None,
                };
            }
            return match self.row_at_cur()?.does {
                Does::Change { path, hunk, .. } => self.test_of_hunk(&path, &hunk),
                _ => None,
            };
        }
        if self.focus == Focus::List {
            let entry = self.current()?.clone();
            return self.test_of_file(&entry);
        }
        self.test_at_cursor()
    }

    /// The test hunk `id` of `path` gone to: in the Story view, its lines
    /// in the column's Tests; in the Diff view, its file at its lines.
    pub(super) fn go_to_test(&mut self, (path, id): (String, String)) {
        self.trail_jump();
        if self.on_story() {
            let found =
                self.open_line(|r| matches!(&r.does, Does::Change { hunk, .. } if *hunk == id));
            if found {
                self.focus = Focus::New;
                self.reader.top = self.reader.cur.saturating_sub(2);
                self.reader.col = 0;
                return;
            }
        }
        let Some(hunk) = self.told_story().and_then(|s| s.hunk(&path, &id)).cloned() else {
            return self.say(NO_TEST);
        };
        if self.show_path(&path, Some(hunk.run)) {
            let _ = self.at_hunk(
                (hunk.new_start, hunk.new_count),
                (hunk.old_start, hunk.old_count),
            );
        }
    }

    /// `t`: the test of the chosen chapter in the outline, or of the file
    /// under the Diff view's list cursor; said when none covers it.
    pub(super) fn test_key(&mut self) {
        let test = if self.on_story() {
            match self.items().get(self.reader.item) {
                Some(Item::Chapter(n)) => self.test_of_chapter(*n),
                _ => None,
            }
        } else {
            self.current().cloned().and_then(|e| self.test_of_file(&e))
        };
        match test {
            Some(test) => self.go_to_test(test),
            None if self.on_story() && self.told_story().is_none() => self.no_story(),
            None => self.say(NO_TEST),
        }
    }

    // ── The outline ─────────────────────────────────────────────────────────

    /// The outline's entries in its order: the case, each chapter, then
    /// each generated file left out.
    pub(super) fn items(&self) -> Vec<Item> {
        let Some(story) = self.told_story() else {
            return Vec::new();
        };
        let mut items = vec![Item::Case];
        items.extend(self.shown_runs().map(|_| Item::Runs));
        items.extend((1..=story.chapters.len()).map(Item::Chapter));
        items.extend((0..story.left_out.len()).map(Item::LeftOut));
        items
    }

    /// The path of the generated file the outline has chosen, if one is,
    /// which its place among the entries doesn't keep once a chapter comes
    /// or goes.
    pub(super) fn left_out_chosen(&self) -> Option<String> {
        match self.items().get(self.reader.item)? {
            Item::LeftOut(i) => Some(self.told_story()?.left_out.get(*i)?.path.clone()),
            _ => None,
        }
    }

    /// The outline on the generated file `path` again, where it is listed.
    pub(super) fn choose_left_out(&mut self, path: Option<&str>) {
        let at = self.told_story().and_then(|s| {
            let i = s
                .left_out
                .iter()
                .position(|l| Some(l.path.as_str()) == path)?;
            self.items().iter().position(|it| *it == Item::LeftOut(i))
        });
        if let Some(at) = at {
            self.reader.item = at;
        }
    }

    /// The section the column shows: 0 for the case, `RUNS` for When it
    /// runs, else a chapter's number.
    pub(super) fn section(&self) -> usize {
        self.reader.section
    }

    /// The column's row under the cursor.
    pub(super) fn row_at_cur(&mut self) -> Option<Row> {
        let (cols, cur) = (self.column_cols(), self.reader.cur);
        self.column(cols).get(cur).cloned()
    }

    /// How many rows are pinned at the column's top where it is now.
    pub(super) fn pinned_rows(&mut self) -> usize {
        let top = self.reader.top;
        stuck(self.column(self.column_cols()), top).len()
    }

    /// The column's lines as Vim reads them: each row's words.
    pub(super) fn column_lines(&mut self) -> Vec<String> {
        let cols = self.column_cols();
        self.column(cols).iter().map(Row::read).collect()
    }

    /// The words of the column's row `i`.
    pub(super) fn column_text(&mut self, i: usize) -> String {
        let cols = self.column_cols();
        self.column(cols).get(i).map(Row::read).unwrap_or_default()
    }

    /// The outline's entry for where the column is, after Vim moved the
    /// cursor there.
    pub(super) fn follow_column(&mut self) {
        self.keep_reading();
        self.follow();
    }

    /// The outline's entry for where the column is.
    pub(super) fn follow(&mut self) {
        let section = self.section();
        let item = match section {
            0 => Item::Case,
            RUNS => Item::Runs,
            n => Item::Chapter(n),
        };
        if let Some(i) = self.items().iter().position(|it| *it == item) {
            self.reader.item = i;
        }
    }

    /// A selection of the column's lines is the column's alone: let go
    /// once the outline has the keys.
    pub(super) fn read_if_reading(&mut self) {
        if self.focus == Focus::List {
            self.reader.visual = None;
        }
    }

    /// The column showing section `n`, its heading under the cursor at the
    /// top of the column.
    pub(super) fn go_to_section(&mut self, n: usize) {
        let there = match n {
            0 => true,
            RUNS => self.shown_runs().is_some(),
            n => self.told_story().is_some_and(|s| s.chapter(n).is_some()),
        };
        if !there {
            return;
        }
        self.show_section(n);
        self.reader.cur = 0;
        self.reader.top = 0;
        self.follow();
    }

    /// The column's rows section `n`'s: what was selected in another is let
    /// go.
    fn show_section(&mut self, n: usize) {
        if self.reader.section == n {
            return;
        }
        self.reader.section = n;
        self.reader.visual = None;
        self.selection = None;
    }

    /// The section holding the story's first line that `is` one gone to,
    /// shown with the cursor on that line; whether there is one.
    pub(super) fn open_line(&mut self, is: impl Fn(&Row) -> bool) -> bool {
        let rows = self.whole_column();
        let Some(i) = rows.iter().position(is) else {
            return false;
        };
        let section = rows[i].section;
        let at = i - rows.partition_point(|r| r.section < section);
        if section != self.reader.section {
            self.show_section(section);
            self.reader.top = at.saturating_sub(2);
        }
        self.reader.cur = at;
        self.follow_column();
        true
    }

    /// The outline's entry `i` chosen: the column shows where it is.
    pub(super) fn choose_item(&mut self, i: usize) {
        let items = self.items();
        let Some(item) = items.get(i).copied() else {
            return;
        };
        match item {
            Item::Case => self.go_to_section(0),
            Item::Runs => self.go_to_section(RUNS),
            Item::Chapter(n) => self.go_to_section(n),
            Item::LeftOut(_) => {}
        }
        self.reader.item = i;
    }

    /// Enter on the outline: read from the chosen entry, the column taking
    /// the keys; on a file left out, the Diff view on it.
    fn read_from_here(&mut self) {
        match self.items().get(self.reader.item).copied() {
            Some(Item::LeftOut(i)) => {
                let Some(path) = self
                    .told_story()
                    .and_then(|s| s.left_out.get(i))
                    .map(|l| l.path.clone())
                else {
                    return;
                };
                self.trail_jump();
                self.show_path(&path, None);
            }
            Some(_) => {
                self.choose_item(self.reader.item);
                self.focus = Focus::New;
            }
            None => {}
        }
    }

    /// ] and [ in the Story view: the next chapter at its heading, or the
    /// one before, When it runs between the case and the first chapter once
    /// the change has run; past the last, nothing.
    pub(super) fn chapter_step(&mut self, step: i32) {
        let items = self.items();
        let sections: Vec<usize> = items.iter().filter_map(|item| item.section()).collect();
        let here = sections.iter().position(|n| *n == self.reader.section);
        let to = (here.unwrap_or(0) as i32 + step.signum()).max(0) as usize;
        if let Some(n) = sections.get(to) {
            self.go_to_section(*n);
        }
    }

    // ── The column ──────────────────────────────────────────────────────────

    /// The column's width, inside its margins.
    pub(super) fn column_cols(&self) -> usize {
        (self.diff_area().width as usize).saturating_sub(3).max(10)
    }

    /// The column's rows on the screen.
    pub(super) fn column_rect(&self) -> Rect {
        self.diff_area()
    }

    /// The rows of the section shown, laid out for `cols`, again only when
    /// the width has changed or the story or the colors have; the whole
    /// story's on a page of its own (page.rs).
    pub(super) fn column(&mut self, cols: usize) -> &[Row] {
        let (section, page) = (self.reader.section, self.page);
        let rows = self.laid_out(cols);
        if page {
            return rows;
        }
        let from = rows.partition_point(|r| r.section < section);
        let to = rows.partition_point(|r| r.section <= section);
        &rows[from..to]
    }

    /// The whole story's rows, section after section.
    pub(super) fn whole_column(&mut self) -> &[Row] {
        self.laid_out(self.column_cols())
    }

    fn laid_out(&mut self, cols: usize) -> &[Row] {
        let fresh = self
            .reader
            .laid
            .as_ref()
            .is_some_and(|(w, _)| *w as usize == cols && !self.reader.stale);
        if !fresh {
            self.lay_out(cols);
        }
        self.reader
            .laid
            .as_ref()
            .map_or(&[], |(_, rows)| rows.as_slice())
    }

    /// The story laid out again: the cursor and the view stay as far into
    /// their section, as far as it now goes.
    fn lay_out(&mut self, cols: usize) {
        self.ask_hunk_colors();
        let rows = self.lay_column(cols);
        let r = &mut self.reader;
        // A chapter gone shows the last there is; the runs gone, the case.
        if !rows.iter().any(|row| row.section == r.section) {
            let chapters = rows.iter().map(|row| row.section).filter(|n| *n != RUNS);
            let last = chapters.max().unwrap_or(0);
            r.section = if r.section == RUNS { 0 } else { last };
        }
        let len = rows.iter().filter(|row| row.section == r.section).count();
        r.cur = r.cur.min(len.saturating_sub(1));
        r.top = r.top.min(len.saturating_sub(1));
        r.laid = Some((cols as u16, rows));
        r.stale = false;
    }

    /// Asks for the colors of the diff's hunks not colored yet, in one
    /// thread off the screen's, as the Diff view colors a file: the column
    /// shows them uncolored until then.
    pub(super) fn ask_hunk_colors(&mut self) {
        let Some(change) = &self.change else {
            return;
        };
        let (files, hunks) = story::split(&change.runs());
        let mut asked = Vec::new();
        for (path, list) in &hunks {
            if change.generated(path) {
                continue;
            }
            let text = files.get(path).map(Vec::as_slice).unwrap_or(&[]);
            let old_path = change
                .entries
                .iter()
                .find(|e| e.path == *path)
                .map_or(path.as_str(), |e| e.old())
                .to_string();
            for hunk in list {
                let lines = hunk_lines(text, hunk);
                let key = hunk_key(path, &lines);
                if let std::collections::hash_map::Entry::Vacant(e) = self.reader.colors.entry(key)
                {
                    e.insert(None);
                    asked.push((key, old_path.clone(), path.clone(), lines));
                }
            }
        }
        if asked.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let colored = asked
                .into_iter()
                .map(|(key, old_path, path, lines)| (key, hunk_colors(&old_path, &path, &lines)))
                .collect();
            let _ = tx.send(Msg::HunksColored(colored));
        });
    }

    /// The diff's hunks colored: the column laid out again with them.
    pub(super) fn hunks_colored(&mut self, colored: Vec<(u64, Option<HunkColors>)>) {
        let any = colored.iter().any(|(_, c)| c.is_some());
        self.reader.colors.extend(colored);
        if any {
            self.reader.stale = true;
        }
    }

    /// The whole column, for a page of its own (page.rs): the view at its
    /// top; how many rows it takes.
    pub(super) fn column_whole(&mut self) -> usize {
        self.reader.cur = 0;
        self.reader.top = 0;
        let cols = self.column_cols();
        self.column(cols).len()
    }

    /// The column laid out again on its next draw.
    pub(super) fn relay(&mut self) {
        self.reader.stale = true;
    }

    /// The cursor kept on a line and in sight, the section's last line no
    /// higher than the column's bottom.
    pub(super) fn keep_reading(&mut self) {
        let h = self.column_rect().height as usize;
        let (mut cur, mut top) = (self.reader.cur, self.reader.top);
        let rows = self.column(self.column_cols());
        cur = cur.min(rows.len().saturating_sub(1));
        if cur < top {
            top = cur;
        } else if h > 0 && cur >= top + h {
            top = cur + 1 - h;
        }
        top = top.min(rows.len().saturating_sub(h.max(1)));
        // Nor under the rows pinned at the top: the column goes back
        // until the cursor's line is under them.
        while top > 0 && cur >= top && cur < top + stuck(rows, top).len() {
            top -= 1;
        }
        (self.reader.cur, self.reader.top) = (cur, top);
    }

    /// The cursor moved down from under the rows pinned at the column's
    /// top, after the column scrolled.
    fn clear_of_pins(&mut self) {
        let (cur, top) = (self.reader.cur, self.reader.top);
        let rows = self.column(self.column_cols());
        let under = top + stuck(rows, top).len();
        self.reader.cur = cur.max(under).min(rows.len().saturating_sub(1));
    }

    /// A press or a drag on the column's scroll bar at `row`: its view
    /// there, the cursor kept in it.
    pub(super) fn scroll_story_to(&mut self, row: usize, drag: Option<kit::Grab>) {
        let total = self.column(self.column_cols()).len();
        let h = self.column_rect().height as usize;
        let top = self.reader.top;
        self.reader.top = match drag {
            Some(grab) => kit::scroll_drag(total, h, h, row, grab),
            None => kit::scroll_press(total, top, h, h, row).unwrap_or(top),
        };
        let r = &mut self.reader;
        r.cur = r
            .cur
            .clamp(r.top, (r.top + h.max(1) - 1).min(total.saturating_sub(1)));
        self.clear_of_pins();
        self.follow();
    }

    fn move_reading(&mut self, step: isize) {
        let cols = self.column_cols();
        let n = self.column(cols).len();
        let to = (self.reader.cur as isize + step).clamp(0, n.saturating_sub(1) as isize);
        self.reader.cur = to as usize;
        self.keep_reading();
        self.follow();
    }

    /// The column: the case, When it runs, then each chapter, Also changed and Tests
    /// last.
    fn lay_column(&self, cols: usize) -> Vec<Row> {
        let Some(story) = self.told_story() else {
            return Vec::new();
        };
        let theme = self.theme();
        let figure = plan::figure(story);
        let mut rows = self.case_rows(story, figure.as_ref(), cols, &theme);
        // When it runs follows the case on a page; in the column, which
        // shows a section alone, its rows are last, where its number sorts.
        let (runs, hint): (Vec<Row>, Vec<Row>) = self
            .runs_rows(cols, &theme)
            .into_iter()
            .partition(|r| r.section == RUNS);
        rows.extend(hint);
        let (after_the_case, last) = if self.page {
            (runs, Vec::new())
        } else {
            (Vec::new(), runs)
        };
        rows.extend(after_the_case);
        let (files, hunks) = self
            .change
            .as_ref()
            .map(|c| story::split(&c.runs()))
            .unwrap_or_default();
        for n in 1..=story.chapters.len() {
            rows.extend(self.chapter_rows(
                story,
                n,
                figure.is_some(),
                cols,
                (&files, &hunks),
                &theme,
            ));
        }
        rows.extend(last);
        rows
    }

    /// The case, as boards 204 and 220 draw it: its title on a header bar
    /// with the whole change counted at the right, what it is against and
    /// what was left out under it, then each of its parts that has
    /// something in it, a blank row apart: the problem, the example and
    /// the Decision (Why, Instead and Watch) each in a box of its own;
    /// Before and After for you, and the plan where it is a figure, under
    /// a header bar, since they draw boxes of their own; a plan with no
    /// flow a numbered list in a box. A box's top edge stays at the
    /// column's top while it scrolls, as a chapter's does.
    fn case_rows(
        &self,
        story: &Story,
        figure: Option<&Figure>,
        cols: usize,
        theme: &Theme,
    ) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        let plain = |spans: Vec<Span<'static>>| Row::plain(0, spans);
        let case = &story.case;
        let title = if case.title.is_empty() {
            "The diff's story".to_string()
        } else {
            case.title.clone()
        };
        let total = story.total;
        let size = vec![
            Span::styled(counted(total.files, "file"), Tone::Dim.style(theme)),
            Span::styled(format!("  +{}", total.added), Tone::Done.style(theme)),
            Span::styled(format!(" −{}", total.deleted), Tone::Failed.style(theme)),
            Span::styled("  ·  ", Tone::Faint.style(theme)),
            Span::styled(
                format!("all {} in the story", counted(total.hunks, "hunk")),
                Tone::Dim.style(theme),
            ),
        ];
        // A long title goes on in bars under its first, which alone
        // holds the count.
        // The same room header_bar leaves the title beside the count.
        let room = cols.saturating_sub(kit::spans_width(&size) + 3);
        let size = if room < 10 { Vec::new() } else { size };
        let room = cols.saturating_sub(kit::spans_width(&size) + 3).max(1);
        for (i, line) in wrap(&title, room).into_iter().enumerate() {
            let right = if i == 0 { size.clone() } else { Vec::new() };
            rows.push(plain(kit::header_bar(
                cols,
                vec![Span::styled(line, Tone::Text.bold(theme))],
                right,
                theme,
            )));
        }
        let mut under: Vec<String> = Vec::new();
        if let Some(change) = &self.change {
            under.push(change.against());
        }
        if !story.left_out.is_empty() {
            let files = counted(story.left_out.len(), "generated file");
            under.push(format!("{files} left out"));
        }
        if !under.is_empty() {
            rows.push(plain(kit::fit(
                vec![Span::styled(
                    format!(" {}", under.join("  ·  ")),
                    Tone::Faint.style(theme),
                )],
                cols,
                Style::new(),
            )));
        }
        let room = cols.saturating_sub(4);
        let prose = room.min(PROSE);
        let para = |text: &str, tone: Tone| -> Vec<Vec<Span<'static>>> {
            wrap(text, prose)
                .into_iter()
                .filter(|_| !text.is_empty())
                .map(|line| vec![Span::styled(line, tone.style(theme))])
                .collect()
        };
        let boxed =
            |rows: &mut Vec<Row>, frame: kit::SectionBox, lines: Vec<Vec<Span<'static>>>| {
                rows.push(plain(Vec::new()));
                let edge = rows.len();
                rows.push(edge_of(plain(frame.top.clone())));
                for line in lines {
                    let at = rows.len();
                    rows.push(Row {
                        pins: vec![at - edge],
                        frame: Some(1),
                        ..plain(frame.row(line, 1))
                    });
                }
                rows.push(edge_of(plain(frame.bottom.clone())));
            };
        let bar = |rows: &mut Vec<Row>, title: &str, right: Vec<Span<'static>>| {
            rows.push(plain(Vec::new()));
            rows.push(plain(kit::header_bar(
                cols,
                vec![Span::styled(title.to_string(), Tone::Text.bold(theme))],
                right,
                theme,
            )));
        };
        let problem = para(&case.problem, Tone::Text);
        if !problem.is_empty() {
            boxed(
                &mut rows,
                kit::section_box(cols, "Problem", Vec::new(), Vec::new(), theme),
                problem,
            );
        }
        if !(case.before.is_empty() && case.after.is_empty()) {
            bar(&mut rows, "For you", Vec::new());
            // Not in a box, so as wide as the prose outside one.
            for spans in sides_boxes(&case.before, &case.after, cols.min(PROSE), 60, theme) {
                rows.push(plain(spans));
            }
        }
        if let Some(example) = &story.example {
            let detail = vec![Span::styled(
                format!(" · {}", example.name),
                Tone::Dim.style(theme),
            )];
            let source = vec![Span::styled(
                format!("{} › {}", example.file, example.test),
                Tone::Faint.style(theme),
            )];
            // Its values, as the Markdown tells them, so the view, the
            // page and `diff-story` tell the same example.
            let values = format!("{} Now: {}", example.input, example.output);
            let lines = if example.input.is_empty() && example.output.is_empty() {
                Vec::new()
            } else {
                para(values.trim(), Tone::Text)
            };
            boxed(
                &mut rows,
                kit::section_box(cols, "Example", detail, source, theme),
                lines,
            );
        }
        let told = story.told();
        if told > 0 {
            let chapters = vec![Span::styled(
                format!("{}, outside in", counted(told, "chapter")),
                Tone::Dim.style(theme),
            )];
            match figure.and_then(|f| figure_rows(story, f, cols, theme)) {
                Some(lines) => {
                    bar(&mut rows, "The plan", chapters);
                    rows.extend(lines.into_iter().map(plain));
                }
                None => {
                    let list = (1..=told)
                        .map(|n| {
                            let title = story.chapter(n).map_or("", |c| c.title.as_str());
                            vec![
                                Span::styled(format!("{n}  "), Tone::Accent.bold(theme)),
                                Span::styled(title.to_string(), Tone::Text.style(theme)),
                            ]
                        })
                        .collect();
                    boxed(
                        &mut rows,
                        kit::section_box(cols, "The plan", Vec::new(), chapters, theme),
                        list,
                    );
                }
            }
        }
        // What the look for habits found, or where it stands (habits.rs),
        // in the box after Watch.
        let habits = crate::habits::case_words(story);
        let habits_tone = match &story.habits.look {
            crate::habits::Look::Found => Tone::Needs,
            _ => Tone::Faint,
        };
        let decision: Vec<Vec<Span<'static>>> = [
            ("Why", &case.why, Tone::Text),
            ("Instead", &case.instead, Tone::Dim),
            ("Watch", &case.watch, Tone::Needs),
        ]
        .into_iter()
        .chain(habits.as_ref().map(|h| ("Habits", h, habits_tone)))
        .flat_map(|(name, text, tone)| {
            let (style, text_tone) = match tone {
                Tone::Dim | Tone::Faint => (tone.style(theme), tone),
                _ => (tone.bold(theme), Tone::Text),
            };
            wrap(text, prose.saturating_sub(9).max(10))
                .into_iter()
                .filter(|_| !text.is_empty())
                .enumerate()
                .map(move |(i, line)| {
                    let lead = if i == 0 {
                        Span::styled(format!("{name:<9}"), style)
                    } else {
                        Span::raw(" ".repeat(9))
                    };
                    vec![lead, Span::styled(line, text_tone.style(theme))]
                })
                .collect::<Vec<_>>()
        })
        .collect();
        if !decision.is_empty() {
            boxed(
                &mut rows,
                kit::section_box(cols, "Decision", Vec::new(), Vec::new(), theme),
                decision,
            );
        }
        rows.push(plain(Vec::new()));
        // What it was told from, as kept with it; unsaid for one kept before.
        let from = match story.from_plan {
            Some(true) => "From the plan note and the commits. ",
            Some(false) => "From the commits and the diff. ",
            None => "",
        };
        // Who told it, when and at which commit: "the same change" when
        // that isn't the one the diff was read at, as board 211 says it.
        let read = self.read.as_ref();
        let mut told = story::told_line(story, read.map_or("", |r| r.commit.as_str()));
        // A page draws no footer: when the change was read goes here.
        if self.page
            && let Some(read) = read
        {
            if told.ends_with("same change") {
                told.push('.');
            }
            told = format!("{told} {}", story::read_line(read));
        }
        for line in wrap(format!("{from}{told}").trim(), cols) {
            if !line.is_empty() {
                rows.push(plain(vec![Span::styled(line, Tone::Faint.style(theme))]));
            }
        }
        rows.push(plain(Vec::new()));
        rows
    }

    /// Chapter `n` as a section of the column, as boards 217, 219 and 216
    /// draw it: its number and title on a header bar with its count at
    /// the right, the strip (with the figure), then each of its parts that
    /// has something in it in a box of its own, a blank row apart (its
    /// claim, How and Why; what it Decided, Instead of what and what to
    /// Watch; its schema), then its files under a Files bar, each file's
    /// header and hunks, each with its note, in a border of their own.
    /// A box's top edge, and the Files bar with the file's edge and
    /// header, stay at the column's top while what is under them scrolls.
    fn chapter_rows(
        &self,
        story: &Story,
        n: usize,
        with_strip: bool,
        cols: usize,
        (files, hunks): (&story::Files, &story::Hunks),
        theme: &Theme,
    ) -> Vec<Row> {
        let Some(chapter) = story.chapter(n) else {
            return Vec::new();
        };
        let mut rows: Vec<Row> = Vec::new();
        let plain = |spans: Vec<Span<'static>>| Row::plain(n, spans);
        // Each row's pins by how far above it they are.
        let pinned = |row: Row, at: usize, pins: &[usize]| Row {
            pins: pins.iter().map(|p| at - p).collect(),
            ..row
        };
        let number = if chapter.kind == Kind::Told {
            format!("{n}  ")
        } else {
            String::new()
        };
        rows.push(plain(kit::header_bar(
            cols,
            vec![Span::styled(
                format!("{number}{}", chapter.title),
                Tone::Text.bold(theme),
            )],
            vec![Span::styled(
                story::count_words(story.count_of(n)),
                Tone::Dim.style(theme),
            )],
            theme,
        )));
        if with_strip {
            let (spans, chips) = strip_row(story, n, cols, theme);
            rows.push(Row {
                chips,
                ..plain(spans)
            });
        }
        // The text parts' boxes: the lines are laid out in the box's room,
        // a column in from each side.
        let room = cols.saturating_sub(4);
        let prose = room.min(PROSE);
        let labeled = |label: &str, style: Style, text: &str, tone: Tone| {
            wrap(text, prose.saturating_sub(9).max(10))
                .into_iter()
                .filter(|_| !text.is_empty())
                .enumerate()
                .map(|(i, line)| {
                    let lead = if i == 0 {
                        Span::styled(format!("{label:<9}"), style)
                    } else {
                        Span::raw(" ".repeat(9))
                    };
                    vec![lead, Span::styled(line, tone.style(theme))]
                })
                .collect::<Vec<_>>()
        };
        let mut told: Vec<Vec<Span<'static>>> = wrap(&chapter.claim, prose)
            .into_iter()
            .filter(|_| !chapter.claim.is_empty())
            .map(|line| vec![Span::styled(line, Tone::Text.bold(theme))])
            .collect();
        let reasons: Vec<Vec<Span<'static>>> = [("How", &chapter.how), ("Why", &chapter.why)]
            .into_iter()
            .flat_map(|(label, text)| labeled(label, Tone::Dim.bold(theme), text, Tone::Text))
            .collect();
        if !told.is_empty() && !reasons.is_empty() {
            told.push(Vec::new());
        }
        told.extend(reasons);
        let mut decided: Vec<(Vec<Span<'static>>, Does)> = [
            ("Decided", &chapter.decided, Tone::Done),
            ("Instead", &chapter.instead, Tone::Dim),
            ("Watch", &chapter.watch, Tone::Needs),
        ]
        .into_iter()
        .flat_map(|(label, text, tone)| {
            let (style, text_tone) = if tone == Tone::Dim {
                (tone.style(theme), Tone::Dim)
            } else {
                (tone.bold(theme), Tone::Text)
            };
            labeled(label, style, text, text_tone)
        })
        .map(|line| (line, Does::Nothing))
        .collect();
        // The habits the look found in it, under the watch line in the same
        // box, each place a line of its own that Enter, a click and Tab
        // reach, opening that file at that line (board 213).
        for finding in story.habits.of(n) {
            let says = Span::styled(finding.habit.label().to_string(), Tone::Needs.bold(theme));
            for spans in labeled("", Style::new(), &finding.says, Tone::Text)
                .into_iter()
                .enumerate()
                .map(|(i, mut spans)| {
                    if i == 0 {
                        spans[0] = Span::styled(format!("{:<9}", says.content), says.style);
                    }
                    spans
                })
            {
                decided.push((spans, Does::Nothing));
            }
            for place in &finding.places {
                let spans = vec![
                    Span::raw(" ".repeat(9)),
                    Span::styled("↗ ", Tone::Accent.style(theme)),
                    Span::styled(
                        format!("{}:{}", place.path, place.line),
                        Tone::Accent.bold(theme),
                    ),
                    Span::styled(format!("   {}", place.code), Tone::Faint.style(theme)),
                ];
                let does = Does::Open {
                    path: place.path.clone(),
                    line: place.line,
                };
                decided.push((spans, does));
            }
        }
        let plainly = |lines: Vec<Vec<Span<'static>>>| {
            lines
                .into_iter()
                .map(|line| (line, Does::Nothing))
                .collect::<Vec<_>>()
        };
        let schema = super::schema::schema_rows(&chapter.schema, room, theme);
        let schema_count = super::schema::schema_count(&chapter.schema, theme);
        for (title, right, lines) in [
            ("Claim · How · Why", Vec::new(), plainly(told)),
            ("Decision", Vec::new(), decided),
            ("Schema", schema_count, plainly(schema)),
        ] {
            if lines.is_empty() {
                continue;
            }
            let frame = kit::section_box(cols, title, Vec::new(), right, theme);
            rows.push(plain(Vec::new()));
            let edge = rows.len();
            rows.push(edge_of(plain(frame.top.clone())));
            for (line, does) in lines {
                let at = rows.len();
                let row = Row {
                    frame: Some(1),
                    does,
                    ..plain(frame.row(line, 1))
                };
                rows.push(pinned(row, at, &[edge]));
            }
            rows.push(edge_of(plain(frame.bottom.clone())));
        }
        // The schema's references under a bar of their own, outside its
        // box, since their figure draws boxes of its own.
        let made = crate::schema::added(story.chapters.iter().map(|c| c.schema.as_slice()));
        let references = super::schema::references_rows(&chapter.schema, &made, cols, theme);
        if !references.is_empty() {
            rows.push(plain(Vec::new()));
            rows.push(plain(kit::header_bar(
                cols,
                vec![Span::styled("References", Tone::Text.bold(theme))],
                Vec::new(),
                theme,
            )));
            rows.extend(references.into_iter().map(plain));
        }
        let (removed, _, added, _) = self.palette();
        // Each file with its hunks, in the order hunks_of reads them; a
        // path listed twice (staged, and changed since) a file of each diff.
        let mut shown: Vec<(&str, usize, Vec<&story::HunkNote>)> = Vec::new();
        for (path, note) in story.hunks_of(n) {
            match shown.last_mut() {
                Some((p, run, list)) if *p == path && *run == note.run => list.push(note),
                _ => shown.push((path, note.run, vec![note])),
            }
        }
        for path in story.whole_files_of(n) {
            shown.push((path, 1, Vec::new()));
        }
        let entry_of = |path: &str, run: usize| {
            self.change.as_ref().and_then(|c| {
                c.entries
                    .iter()
                    .find(|e| e.path == path && self.run_of(e).is_none_or(|r| r == run))
            })
        };
        if !shown.is_empty() {
            // What is drawn under it: the files, and the lines of the
            // hunks this chapter holds (a whole file's all of them), so a
            // file split across chapters counts only its own lines here.
            let counted_files = shown.len();
            let (a, d) = shown.iter().fold((0, 0), |(a, d), (path, run, notes)| {
                if notes.is_empty() {
                    return entry_of(path, *run)
                        .map_or((a, d), |e| (a + e.additions, d + e.deletions));
                }
                let text = files.get(*path).map(Vec::as_slice).unwrap_or(&[]);
                let marks = notes
                    .iter()
                    .filter_map(|note| hunks.get(*path)?.iter().find(|h| h.id == note.id))
                    .flat_map(|hunk| hunk_lines(text, hunk))
                    .map(|(mark, ..)| mark);
                marks.fold((a, d), |(a, d), mark| match mark {
                    '+' => (a + 1, d),
                    '-' => (a, d + 1),
                    _ => (a, d),
                })
            });
            rows.push(plain(Vec::new()));
            let bar = rows.len();
            rows.push(plain(kit::header_bar(
                cols,
                vec![Span::styled("Files", Tone::Text.bold(theme))],
                vec![
                    Span::styled(counted(counted_files, "file"), Tone::Dim.style(theme)),
                    Span::styled("  ·  ", Tone::Faint.style(theme)),
                    Span::styled(format!("+{a}"), Tone::Done.style(theme)),
                    Span::styled(format!(" −{d}"), Tone::Failed.style(theme)),
                ],
                theme,
            )));
            // The file's lines go between its border's sides, with no
            // column between, as the Diff view draws them.
            let frame = kit::section_box(cols, "", Vec::new(), Vec::new(), theme);
            let inner = frame.inner(0);
            for (k, (path, run, notes)) in shown.into_iter().enumerate() {
                if k > 0 {
                    let at = rows.len();
                    rows.push(pinned(plain(Vec::new()), at, &[bar]));
                }
                let entry = entry_of(path, run);
                let status = match entry.map(|e| e.status) {
                    Some('A') => "new file",
                    Some('D') => "deleted",
                    Some('R') => "renamed",
                    _ => "",
                };
                let (a, d) = entry.map_or((0, 0), |e| (e.additions, e.deletions));
                let edge = rows.len();
                rows.push(pinned(edge_of(plain(frame.top.clone())), edge, &[bar]));
                let head = rows.len();
                rows.push(pinned(
                    Row {
                        does: Does::File {
                            path: path.to_string(),
                            run,
                        },
                        frame: Some(0),
                        ..plain(frame.row(
                            kit::header_bar(
                                inner,
                                vec![
                                    Span::styled(path.to_string(), Tone::Text.bold(theme)),
                                    Span::styled(format!("   +{a}"), Tone::Done.style(theme)),
                                    Span::styled(format!(" −{d}"), Tone::Failed.style(theme)),
                                ],
                                vec![Span::styled(status, Tone::Dim.style(theme))],
                                theme,
                            ),
                            0,
                        ))
                    },
                    head,
                    &[bar, edge],
                ));
                let inside = |rows: &mut Vec<Row>, row: Row| {
                    let at = rows.len();
                    let spans = frame.row(row.spans.clone(), 0);
                    let row = Row {
                        spans,
                        frame: Some(0),
                        ..row
                    };
                    rows.push(pinned(row, at, &[bar, edge, head]));
                };
                let text = files.get(path).map(Vec::as_slice).unwrap_or(&[]);
                for note in notes {
                    let Some(hunk) = hunks
                        .get(path)
                        .and_then(|list| list.iter().find(|h| h.id == note.id))
                    else {
                        continue;
                    };
                    let target = |new: Option<usize>, old: Option<usize>| Does::Change {
                        path: path.to_string(),
                        run: hunk.run,
                        hunk: hunk.id.clone(),
                        new,
                        old,
                    };
                    let mut over: Vec<Span<'static>> = Vec::new();
                    if !note.note.is_empty() {
                        over.push(Span::styled(
                            format!(" ‣ {}", note.note),
                            Tone::Dim.style(theme),
                        ));
                    }
                    if let Some((test_path, test)) = story.test_of(path, &note.id) {
                        let line = if test.new_count == 0 {
                            test.old_start
                        } else {
                            test.new_start
                        };
                        over.push(Span::styled(
                            format!("   ↵ Go to its test: {test_path}:{line}"),
                            Tone::Faint.style(theme),
                        ));
                    }
                    if !over.is_empty() {
                        // The hunk's first line on each side it has lines on,
                        // which may be a line kept around the change.
                        let new = (hunk.new_count > 0).then_some(hunk.new_start);
                        let old = (hunk.old_count > 0).then_some(hunk.old_start);
                        inside(
                            &mut rows,
                            Row {
                                does: target(new, old),
                                ..plain(over)
                            },
                        );
                    }
                    let lines = hunk_lines(text, hunk);
                    let colors = self
                        .reader
                        .colors
                        .get(&hunk_key(path, &lines))
                        .and_then(Option::as_ref);
                    // Side by side where the column has room, laid out
                    // between the border's sides, as the Diff view shows
                    // a change; one column, removed over added, where not.
                    let wide = self.opts.side_by_side && cols >= SIDE_BY_SIDE;
                    if wide {
                        for (spans, new, old, _) in side_by_side(
                            &lines,
                            colors.map(Vec::as_slice),
                            &[],
                            inner,
                            self.palette(),
                            theme,
                        ) {
                            inside(
                                &mut rows,
                                Row {
                                    does: target(new, old),
                                    code: Some(true),
                                    ..plain(spans)
                                },
                            );
                        }
                    }
                    let narrow = lines.iter().enumerate().filter(|_| !wide);
                    for (i, (mark, line, old, new)) in narrow {
                        let (mark, old, new) = (*mark, *old, *new);
                        if mark == '\\' {
                            inside(
                                &mut rows,
                                plain(vec![Span::styled(
                                    format!("      ⏎ {line}"),
                                    Tone::Faint.style(theme),
                                )]),
                            );
                            continue;
                        }
                        let number = match mark {
                            '-' => old,
                            _ => new,
                        }
                        .map_or(String::new(), |l| l.to_string());
                        let bg = match mark {
                            '+' => Some(added),
                            '-' => Some(removed),
                            _ => Some(Surface::Sunken.color(theme)),
                        };
                        let runs =
                            colors
                                .and_then(|c| c.get(i))
                                .and_then(|(old_runs, new_runs)| {
                                    if mark == '-' {
                                        old_runs.as_ref()
                                    } else {
                                        new_runs.as_ref()
                                    }
                                });
                        let (text, text_colors) = with_colors(line, runs);
                        // A long line goes on in rows of its own under it,
                        // so a change near its end is read here too.
                        let mut from = 0;
                        for (k, piece) in pieces(&text, inner.saturating_sub(8))
                            .into_iter()
                            .enumerate()
                        {
                            let number = if k == 0 { number.as_str() } else { "" };
                            let code =
                                colored_spans(&piece, &text_colors, from, Tone::Text.style(theme));
                            from += piece.len();
                            let lead = [
                                Span::styled(format!("{number:>5} "), Tone::Faint.style(theme)),
                                Span::styled(
                                    format!("{} ", if k == 0 { mark } else { ' ' }),
                                    match mark {
                                        '+' => Tone::Done.style(theme),
                                        '-' => Tone::Failed.style(theme),
                                        _ => Tone::Faint.style(theme),
                                    },
                                ),
                            ];
                            inside(
                                &mut rows,
                                Row {
                                    bg,
                                    does: target(new, old),
                                    code: Some(false),
                                    ..plain(lead.into_iter().chain(code).collect())
                                },
                            );
                        }
                    }
                    // A new file the diff gives only the start of (one not
                    // yet tracked, cut for what is sent): the rest is the
                    // Diff view's to show, said rather than left out.
                    let more = a.saturating_sub(hunk.new_count);
                    if entry.is_some_and(|e| e.status == 'A') && hunk.old_count == 0 && more > 0 {
                        inside(
                            &mut rows,
                            Row {
                                does: Does::File {
                                    path: path.to_string(),
                                    run: hunk.run,
                                },
                                ..plain(vec![Span::styled(
                                    format!(
                                        "      … {} more, shown in Diff",
                                        counted(more, "line")
                                    ),
                                    Tone::Faint.style(theme),
                                )])
                            },
                        );
                    }
                }
                let at = rows.len();
                rows.push(pinned(edge_of(plain(frame.bottom.clone())), at, &[bar]));
            }
        }
        rows.push(plain(Vec::new()));
        rows
    }

    // ── Doing what a line does ──────────────────────────────────────────────

    /// Enter on the column's cursor line, or a click on it: a change's, a
    /// file's or a pair of images' menu, or a place a habit names opened.
    fn act_on_line(&mut self, near: Option<(u16, u16)>) {
        let Some(row) = self.row_at_cur() else {
            return;
        };
        match row.does {
            target @ (Does::File { .. } | Does::Change { .. }) => {
                self.reader.target = Some(target);
                self.open_line_menu(near);
            }
            Does::Open { path, line } => self.open_place(&path, line),
            Does::Images { run, pair } => self.open_images_menu(run, pair, near),
            Does::Nothing => {}
        }
    }

    /// A place a habit names, opened at its line in the workspace's code
    /// view beside the diff, as the worktree has it (the server's
    /// `press code-at`); alone, with no code view, its place copied.
    fn open_place(&mut self, path: &str, line: usize) {
        let Some(top) = self.change.as_ref().map(|c| c.top.clone()) else {
            return;
        };
        let arg = format!("{}:{line}", top.join(path).display());
        match crate::host::host().command(&["press", "code-at", &arg]) {
            Some((0, ..)) => {}
            Some((_, out, err)) => {
                let said = if err.trim().is_empty() { out } else { err };
                self.say(format!("Couldn't open {path}:{line}: {}", said.trim()));
            }
            None => {
                self.clip(&format!("{path}:{line}"));
                self.say(format!(
                    "Copied {path}:{line}: the code view is the workspace's"
                ));
            }
        }
    }

    /// Tab in the column: the cursor on the next place a habit of the
    /// chapter names, or pair of images, after it (`back`: before it), else
    /// the view switcher.
    fn tab_to_place(&mut self, back: bool) {
        let cols = self.column_cols();
        let cur = self.reader.cur;
        let rows = self.column(cols);
        let is_place = |r: &&Row| matches!(r.does, Does::Open { .. } | Does::Images { .. });
        let next = if back {
            rows.iter()
                .enumerate()
                .take(cur)
                .rev()
                .find(|(_, r)| is_place(r))
                .map(|(i, _)| i)
        } else {
            rows.iter()
                .enumerate()
                .skip(cur + 1)
                .find(|(_, r)| is_place(r))
                .map(|(i, _)| i)
        };
        match next {
            Some(at) => {
                self.reader.cur = at;
                self.reader.col = 0;
                self.keep_reading();
            }
            // Past the last place, the switcher, the next stop; before
            // the first, the outline.
            None if !back => self.switch_to(),
            None => self.focus = Focus::List,
        }
    }

    /// The test covering the change a menu was opened on.
    pub(super) fn target_test(&self) -> Option<(String, String)> {
        match &self.reader.target {
            Some(Does::Change { path, hunk, .. }) => self.test_of_hunk(path, hunk),
            _ => None,
        }
    }

    /// The change a menu was opened on, shown in the Diff view: its file,
    /// the cursor on its line.
    pub(super) fn show_target(&mut self) {
        let Some(target) = self.reader.target.take() else {
            return;
        };
        let (path, run, new, old) = match target {
            Does::File { path, run } => (path, run, None, None),
            Does::Change {
                path,
                run,
                new,
                old,
                ..
            } => (path, run, new, old),
            Does::Open { path, line } => return self.open_place(&path, line),
            Does::Nothing | Does::Images { .. } => return,
        };
        self.trail_jump();
        if !self.show_path(&path, Some(run)) || (new.is_none() && old.is_none()) {
            return;
        }
        self.focus = self.main_side();
        let line = |l: Option<usize>| l.map_or((0, 0), |l| (l, 1));
        // A line added or taken out is found only where it is still one.
        let changed = !(new.is_some() && old.is_some());
        let found = if new.is_some() {
            self.at_hunk_changed(line(new), (0, 0), changed)
        } else {
            self.at_hunk_changed((0, 0), line(old), changed)
        };
        if !found {
            return self.say(
                "That line isn't among the file's changes as it is now: shown at its first change.",
            );
        }
        // A line taken out is the old side's, whatever faces it.
        if new.is_none() && old.is_some() && self.side_widths().0 > 0 {
            self.focus = Focus::Old;
        }
    }

    /// The column's lines selected with `v`, their text copied.
    pub(super) fn copy_reading(&mut self) {
        let Some(from) = self.reader.visual.take() else {
            return;
        };
        let cur = self.reader.cur;
        let cols = self.column_cols();
        let text: Vec<String> = self
            .column(cols)
            .iter()
            .skip(from.min(cur))
            .take(from.abs_diff(cur) + 1)
            .filter_map(Row::copied)
            .collect();
        let n = text.len();
        self.clip(&text.join("\n"));
        self.say(format!("Copied {}", counted(n, "line")));
    }

    /// The change a menu was opened on, its place copied as path:line.
    pub(super) fn copy_target(&mut self) {
        let Some(target) = self.reader.target.take() else {
            return;
        };
        let place = match target {
            Does::File { path, .. } => path,
            // A line only the old side has is at its old path (a rename's).
            Does::Change {
                path,
                new,
                old,
                run,
                ..
            } => match (new, old) {
                (Some(line), _) => format!("{path}:{line}"),
                (None, Some(line)) => {
                    let old_path = self
                        .change
                        .as_ref()
                        .and_then(|c| {
                            c.entries
                                .iter()
                                .find(|e| e.path == path && self.run_of(e).is_none_or(|r| r == run))
                        })
                        .map_or(path.clone(), |e| e.old().to_string());
                    format!("{old_path}:{line}")
                }
                (None, None) => path,
            },
            Does::Open { path, line } => format!("{path}:{line}"),
            Does::Nothing | Does::Images { .. } => return,
        };
        self.clip(&place);
        self.say(format!("Copied {place}"));
    }

    // ── The keys ────────────────────────────────────────────────────────────

    /// A key in the Story view; `None` for one the diff takes anywhere
    /// (closing, the first key of a pair, reading the change again, the
    /// commits, C-w). `counted`: the count was typed, not the 1 a key
    /// takes without one.
    pub(super) fn story_key(&mut self, key: KeyEvent, count: usize, counted: bool) -> Option<Act> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let outline = self.focus == Focus::List;
        let page = self.column_rect().height.max(1) as isize;
        let count = count as isize;
        match key.code {
            // v and V select the column's lines, y copies their text, as
            // a drag of the mouse does.
            KeyCode::Char('v' | 'V') if !outline && !ctrl => {
                self.reader.visual = match self.reader.visual {
                    Some(_) => None,
                    None => Some(self.reader.cur),
                };
            }
            KeyCode::Char('y') if !ctrl && !outline && self.reader.visual.is_some() => {
                self.copy_reading();
            }
            KeyCode::Esc if !outline && self.reader.visual.is_some() => self.reader.visual = None,
            KeyCode::Char('g') if !ctrl => return None,
            // E widens the list from the outline; in the column it is Vim's.
            KeyCode::Char('E') if !ctrl && outline => return None,
            KeyCode::Char('w') if ctrl => return None,
            // t in the outline, where Vim reads no keys: the chosen
            // chapter's test.
            KeyCode::Char('t') if key.modifiers.is_empty() && outline => self.test_key(),
            // The outline is the top: Esc goes no further, nor closes the diff.
            KeyCode::Esc if outline => return Some(Act::Same),
            KeyCode::Char('y') if !ctrl && outline => {
                self.habit = "plS";
                return Some(Act::Same);
            }
            KeyCode::Esc if !outline => self.focus = Focus::List,
            KeyCode::Tab if !outline => self.tab_to_place(false),
            KeyCode::BackTab if !outline => self.tab_to_place(true),
            // Shift-Tab from the outline reaches the switcher, the stop
            // before it.
            KeyCode::BackTab => self.switch_to(),
            KeyCode::Tab => self.focus = Focus::New,
            KeyCode::Left if !outline && !ctrl => self.focus = Focus::List,
            KeyCode::Char('l') | KeyCode::Right if outline && !ctrl => self.focus = Focus::New,
            // J and K scroll the column from anywhere in the Story view, as
            // they scroll the file from the file list.
            KeyCode::Char('J') => self.scroll_column(super::SCROLL * count as usize, true),
            KeyCode::Char('K') => self.scroll_column(super::SCROLL * count as usize, false),
            _ if outline && let Some(by) = super::nav(&key).and_then(|m| m.along(count)) => {
                let last = self.items().len().saturating_sub(1);
                self.choose_item(self.reader.item.saturating_add_signed(by).min(last));
            }
            KeyCode::Enter | KeyCode::Char('o' | ' ') if outline && !ctrl => {
                self.read_from_here();
            }
            KeyCode::Enter | KeyCode::Char('o' | ' ') if !outline && !ctrl => {
                self.act_on_line(None)
            }
            // Home and End the column's first and last line, as in a file.
            KeyCode::Home if !outline => {
                return Some(self.story_vim_keys(&[super::ch('g'), super::ch('g')], None));
            }
            KeyCode::End if !outline => return Some(self.story_vim_keys(&[super::ch('G')], None)),
            // The rest of the column's keys are the shared Vim's, a
            // reader's alone, any other doing nothing.
            _ if !outline && let Some(k) = Key::of_crossterm(&key) => {
                if !super::vim::reader_takes(&k) {
                    return Some(Act::Same);
                }
                return Some(self.story_vim_keys(&[k], counted.then_some(count as usize)));
            }
            _ if let Some(by) = super::nav(&key).and_then(|m| m.along(count)) => {
                self.move_reading(by)
            }
            KeyCode::Char('d') if ctrl => self.move_reading(page / 2),
            KeyCode::Char('u') if ctrl => self.move_reading(-(page / 2)),
            KeyCode::Char('f') if ctrl => self.move_reading(page),
            KeyCode::Char('b') if ctrl => self.move_reading(-page),
            KeyCode::PageDown => self.move_reading(page),
            KeyCode::PageUp => self.move_reading(-page),
            _ => return Some(Act::Same),
        }
        Some(Act::Redraw)
    }

    /// The menu's Copy path:line in the column: the place of the change
    /// under the cursor.
    pub(super) fn copy_column_place(&mut self) {
        let row = self.row_at_cur();
        match row.map(|r| r.does) {
            Some(target @ (Does::File { .. } | Does::Change { .. } | Does::Open { .. }))
                if self.focus != Focus::List =>
            {
                self.reader.target = Some(target);
                self.copy_target();
            }
            _ => {
                self.say("No change under the cursor: Enter on one in the column copies its place.")
            }
        }
    }

    /// The second key of a pair in the Story view.
    pub(super) fn story_pair(&mut self, first: char, c: char) {
        match (first, c) {
            ('g', 'g') if self.focus == Focus::List => self.choose_item(0),
            ('g', 'g') => {
                let count = self.count.take();
                self.story_vim_keys(&[super::ch('g'), super::ch('g')], count);
            }
            ('g', 'd') if self.focus != Focus::List => self.go_to_name(true),
            ('g', 'r') if self.focus != Focus::List => self.go_to_name(false),
            ('w', 'w') => {
                self.focus = if self.focus == Focus::List {
                    Focus::New
                } else {
                    Focus::List
                };
            }
            ('w', dir @ ('h' | 'j' | 'k' | 'l')) => self.window_move(dir),
            _ => {}
        }
    }

    /// The wheel over the Story view: the outline moves its entry, the
    /// column scrolls.
    pub(super) fn story_wheel(&mut self, x: u16, down: bool) {
        if x < self.list_cols() {
            let last = self.items().len().saturating_sub(1);
            let to = if down {
                (self.reader.item + 1).min(last)
            } else {
                self.reader.item.saturating_sub(1)
            };
            return self.choose_item(to);
        }
        self.scroll_column(3, down);
    }

    /// The column scrolled `by` lines, as far as the section's last line at
    /// its bottom, its cursor kept in sight.
    fn scroll_column(&mut self, by: usize, down: bool) {
        let cols = self.column_cols();
        let n = self.column(cols).len();
        let h = self.column_rect().height as usize;
        let r = &mut self.reader;
        r.top = if down {
            (r.top + by).min(n.saturating_sub(h.max(1)))
        } else {
            r.top.saturating_sub(by)
        };
        r.cur = r
            .cur
            .clamp(r.top, (r.top + h.max(1) - 1).min(n.saturating_sub(1)));
        self.clear_of_pins();
        self.follow();
    }

    // ── Clicks ──────────────────────────────────────────────────────────────

    /// What of the Story view is at a cell of the screen.
    pub(super) fn hit_at(&self, x: u16, y: u16) -> Option<Hit> {
        self.hits
            .iter()
            .find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            .map(|(hit, _)| *hit)
    }

    /// A press on something of the Story view: an entry of the outline
    /// is chosen, and read from when it already was; a line of the column
    /// takes the cursor, and does what it does when it already had it.
    /// What a second press does, and a press on a chapter of the strip,
    /// waits for the mouse to be let go, so a drag selects instead.
    pub(super) fn story_press(&mut self, hit: Hit) -> Act {
        match hit {
            Hit::Item(i) => {
                self.focus = Focus::List;
                if i == self.reader.item {
                    self.open_on_up = Some(hit);
                } else {
                    self.choose_item(i);
                }
            }
            Hit::Line(l) => {
                self.focus = Focus::New;
                // The column's Vim cursor where the click is on the line.
                let x0 = self.column_rect().x + 1;
                self.reader.col = usize::from(self.up_at.0.saturating_sub(x0));
                if l == self.reader.cur {
                    self.open_on_up = Some(hit);
                } else {
                    self.reader.cur = l;
                    self.follow();
                }
            }
            Hit::Chapter(_) => self.open_on_up = Some(hit),
        }
        self.read_if_reading();
        Act::Redraw
    }

    /// A click on the column's row `row` from its top, at screen column
    /// `x`: the cursor there.
    pub(super) fn click_reading_row(&mut self, row: usize, x: u16) {
        self.reader.cur = self.column_row(row);
        self.reader.col = usize::from(x.saturating_sub(self.column_rect().x + 1));
        self.follow();
    }

    /// The column's line on its `row`th screen row: a pinned row is the
    /// row it shows, not the one under it.
    pub(super) fn column_row(&mut self, row: usize) -> usize {
        let top = self.reader.top;
        let rows = self.column(self.column_cols());
        stuck(rows, top)
            .get(row)
            .copied()
            .unwrap_or(top + row)
            .min(rows.len().saturating_sub(1))
    }

    /// The mouse let go where it was pressed, with nothing selected.
    pub(super) fn story_release(&mut self, hit: Hit, at: (u16, u16)) {
        match hit {
            Hit::Item(_) => self.read_from_here(),
            Hit::Line(_) => self.act_on_line(Some(at)),
            Hit::Chapter(n) => self.trail_jump_moved(|app| {
                app.focus = Focus::New;
                app.go_to_section(n);
            }),
        }
    }

    // ── Drawing ─────────────────────────────────────────────────────────────

    /// The Story view's screen: the outline at the left where the file
    /// list is, the column beside it.
    pub(super) fn draw_story(&mut self, buf: &mut Buffer) {
        let theme = self.theme();
        let area = self.diff_area();
        let list = Rect::new(0, 0, self.list_cols(), area.height);
        self.draw_outline(buf, list, &theme);
        for y in area.y..area.bottom() {
            put_line(buf, list.right(), y, 1, &Spans::from(kit::rule_v(&theme)));
        }
        self.draw_column(buf, &theme);
    }

    /// The outline, as board 204 draws it: the case, When it runs once the
    /// change has run (board 228), the chapters told
    /// outside in with their counts, Also changed and Tests under THE
    /// REST, and the generated files under LEFT OUT, the chosen one on the
    /// highlight with the accent's bar.
    fn draw_outline(&mut self, buf: &mut Buffer, list: Rect, theme: &Theme) {
        let Some(story) = self.told_story().cloned() else {
            return;
        };
        let cols = list.width as usize;
        let items = self.items();
        let item_of = |item: Item| items.iter().position(|i| *i == item);
        let with_count = |lead: Vec<Span<'static>>, count: String| -> Vec<Span<'static>> {
            let room = cols.saturating_sub(width(&count) + 1);
            let mut spans = kit::fit(lead, room, Style::new());
            let used = kit::spans_width(&spans);
            spans.push(Span::raw(
                " ".repeat(cols.saturating_sub(used + width(&count))),
            ));
            spans.push(Span::styled(count, Tone::Faint.style(theme)));
            spans
        };
        let label = |text: &str| -> OutlineRow {
            (
                vec![Span::styled(format!(" {text}"), Tone::Dim.bold(theme))],
                None,
            )
        };
        let mut lines: Vec<OutlineRow> = vec![(
            vec![Span::styled(" The case", Tone::Text.style(theme))],
            item_of(Item::Case),
        )];
        if let Some(runs) = self.shown_runs() {
            lines.push((
                with_count(
                    vec![Span::styled(
                        format!(" {}", crate::runs::TITLE),
                        Tone::Text.style(theme),
                    )],
                    counted(runs.runs.len(), "run"),
                ),
                item_of(Item::Runs),
            ));
        }
        lines.push((Vec::new(), None));
        let told = story.told();
        if told > 0 {
            lines.push(label("OUTSIDE IN"));
        }
        for n in 1..=story.chapters.len() {
            if n == told + 1 {
                lines.push((Vec::new(), None));
                lines.push(label("THE REST"));
            }
            let title = story.chapter(n).map_or("", |c| c.title.as_str());
            lines.push((
                with_count(
                    vec![
                        Span::styled(format!(" {n} "), Tone::Dim.style(theme)),
                        Span::styled(title.to_string(), Tone::Text.style(theme)),
                    ],
                    short_count(story.count_of(n)),
                ),
                item_of(Item::Chapter(n)),
            ));
        }
        if !story.left_out.is_empty() {
            lines.push((Vec::new(), None));
            // What was left out, counted as the chapters are, so they and
            // the header add up.
            let (lead, _) = label("LEFT OUT");
            let count = format!(
                "{} · {}",
                counted(story.left.files, "file"),
                short_count(story.left)
            );
            lines.push((with_count(lead, count), None));
            for (i, left) in story.left_out.iter().enumerate() {
                // Its whole path, so two of one name (dist/index.js) differ.
                lines.push((
                    with_count(
                        vec![Span::styled(
                            format!(" {}", left.path),
                            Tone::Dim.style(theme),
                        )],
                        left.why.clone(),
                    ),
                    item_of(Item::LeftOut(i)),
                ));
            }
            lines.push((
                vec![Span::styled(
                    " Enter shows them in Diff",
                    Tone::Faint.style(theme),
                )],
                None,
            ));
        }
        // A long outline scrolls to keep the chosen entry in sight.
        let height = list.height as usize;
        let at = lines
            .iter()
            .position(|(_, item)| *item == Some(self.reader.item))
            .unwrap_or(0);
        let top = &mut self.reader.outline_top;
        if at < *top {
            *top = at;
        } else if height > 0 && at >= *top + height {
            *top = at + 1 - height;
        }
        *top = (*top).min(lines.len().saturating_sub(height.max(1)));
        let top = *top;
        for (y, (spans, item)) in lines.into_iter().skip(top).take(height).enumerate() {
            let y = y as u16;
            let row = Rect::new(list.x, list.y + y, list.width, 1);
            let chosen = item.is_some_and(|i| i == self.reader.item);
            let lit = item.is_some_and(|i| self.lit == Some(Hit::Item(i)));
            if chosen || lit {
                let bg = if chosen {
                    Surface::Chosen.color(theme)
                } else {
                    Surface::Raised.color(theme)
                };
                buf.set_style(row, Style::new().bg(bg));
            }
            let spans: Vec<Span<'static>> = if chosen {
                spans
                    .into_iter()
                    .map(|s| {
                        let style = s.style.add_modifier(Modifier::BOLD);
                        Span::styled(s.content, style)
                    })
                    .collect()
            } else {
                spans
            };
            put_line(buf, row.x, row.y, row.width, &Spans::from(spans));
            if chosen {
                put_line(
                    buf,
                    row.x,
                    row.y,
                    1,
                    &Spans::from(Span::styled("▌", Tone::Accent.style(theme))),
                );
            }
            if let Some(i) = item {
                self.hits.push((Hit::Item(i), row));
            }
            self.spot(Pane::List, row, row.x, i64::from(y), false);
        }
    }

    /// The column, from its first line, the cursor's line on the
    /// highlight, the section's scroll bar at its right edge, all thumb
    /// where the section fits.
    fn draw_column(&mut self, buf: &mut Buffer, theme: &Theme) {
        let rect = self.column_rect();
        let cols = self.column_cols();
        self.keep_reading();
        let (top, cur) = (self.reader.top, self.reader.cur);
        let x0 = rect.x + 1;
        let h = rect.height as usize;
        let all = self.column(cols);
        let total = all.len();
        // The rows pinned at the top take its first lines, over the rows
        // scrolled under them.
        let stuck = stuck(all, top);
        let shown: Vec<(usize, Row)> = (0..h)
            .map(|k| stuck.get(k).copied().unwrap_or(top + k))
            .filter_map(|i| Some((i, all.get(i)?.clone())))
            .collect();
        for (k, (i, row)) in shown.into_iter().enumerate() {
            let y = rect.y + k as u16;
            // In a pane too narrow for the column's least width, what is
            // on the screen of it.
            let line = Rect::new(x0, y, cols as u16, 1).intersection(buf.area);
            if let Some(bg) = row.bg {
                // Between the sides of the file's border.
                let inside = Rect::new(x0 + 1, y, (cols as u16).saturating_sub(2), 1);
                buf.set_style(inside, Style::new().bg(bg));
            }
            let selected = self
                .reader
                .visual
                .is_some_and(|v| (v.min(cur)..=v.max(cur)).contains(&i));
            if i == cur && self.focus != Focus::List {
                let col = (self.reader.col as u16).min((cols as u16).saturating_sub(1));
                self.reader.cursor_at = Some((x0 + col, y));
            }
            let highlight = if i == cur || selected {
                Some(Surface::Chosen.color(theme))
            } else if self.lit == Some(Hit::Line(i)) {
                Some(Surface::Raised.color(theme))
            } else {
                None
            };
            if let Some(bg) = highlight {
                buf.set_style(line, Style::new().bg(bg));
            }
            put_line(buf, x0, y, cols as u16, &Spans::from(row.spans.clone()));
            // A header bar's surface takes the highlight too, where a
            // change's own colors stay.
            if let Some(bg) = highlight {
                let bar = Surface::Panel.color(theme);
                for x in line.left()..line.right() {
                    if buf[(x, y)].bg == bar {
                        buf[(x, y)].set_bg(bg);
                    }
                }
            }
            if row.does != Does::Nothing {
                self.hits.push((Hit::Line(i), line));
            }
            for (n, at) in &row.chips {
                let chip =
                    Rect::new(x0 + at.start as u16, y, at.len() as u16, 1).intersection(line);
                if self.lit == Some(Hit::Chapter(*n)) {
                    buf.set_style(chip, Style::new().bg(Surface::Raised.color(theme)));
                }
                self.hits.push((Hit::Chapter(*n), chip));
            }
            // What a drag of the mouse copies: a box's lines without its
            // sides, and none of its edges.
            if !row.edge {
                let pad = row.frame.map_or(0, |p| 1 + p) as u16;
                let text = Rect::new(x0 + pad, y, line.width.saturating_sub(2 * pad), 1);
                self.spot(Pane::Wide, text, x0 + pad, i as i64, false);
            }
        }
        if kit::has_scrollbar(total, h) {
            kit::draw_scrollbar(
                buf,
                (rect.right().saturating_sub(1), rect.y, rect.height),
                (total, top, h),
                theme,
            );
        } else if !self.page {
            let thumb = Spans::from(Span::styled("┃", Tone::Text.style(theme)));
            for y in rect.y..rect.bottom() {
                put_line(buf, rect.right().saturating_sub(1), y, 1, &thumb);
            }
        }
    }
}

/// Each line of a hunk's colored runs, on the old side and the new
/// (`None` on the side it isn't on).
pub type HunkColors = Vec<(Option<Vec<Hl>>, Option<Vec<Hl>>)>;

/// What a hunk's colors are kept by: its path and its lines.
pub(super) fn hunk_key(path: &str, lines: &[HunkLine]) -> u64 {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    for (mark, text, _, _) in lines {
        (mark, text).hash(&mut h);
    }
    h.finish()
}

/// A hunk's lines colored as the Diff view colors a file: each side's
/// lines (the context with the lines taken out, and with the lines put
/// in) colored as a text of their own, the old under the file's old path,
/// each line given its side's runs. `None` where no grammar knows either
/// side, so a side known only by its first line (a script with no
/// extension, added or deleted) is colored though the other is empty.
fn hunk_colors(old_path: &str, path: &str, lines: &[HunkLine]) -> Option<HunkColors> {
    let side = |marks: [char; 2]| -> Vec<String> {
        lines
            .iter()
            .filter(|(m, ..)| marks.contains(m))
            .map(|(_, t, ..)| t.clone())
            .collect()
    };
    let old = highlight::highlight(old_path, &side([' ', '-']));
    let new = highlight::highlight(path, &side([' ', '+']));
    if old.is_none() && new.is_none() {
        return None;
    }
    let (mut o, mut n) = (0, 0);
    let mut out = Vec::with_capacity(lines.len());
    for (mark, ..) in lines {
        let on_old = matches!(mark, ' ' | '-');
        let on_new = matches!(mark, ' ' | '+');
        out.push((
            on_old.then(|| old.as_ref()?.get(o).cloned()).flatten(),
            on_new.then(|| new.as_ref()?.get(n).cloned()).flatten(),
        ));
        o += usize::from(on_old);
        n += usize::from(on_new);
    }
    Some(out)
}

/// A line of code with its tabs as four spaces, and the color of each of
/// that text's bytes from `runs`, which are of the line as it came.
pub(super) fn with_colors(
    text: &str,
    runs: Option<&Vec<Hl>>,
) -> (String, Vec<Option<ratatui::style::Color>>) {
    let mut out = String::with_capacity(text.len());
    let mut colors = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c == '\t' {
            out.push_str("    ");
            colors.extend([None; 4]);
            continue;
        }
        let color = runs
            .and_then(|r| r.iter().find(|h| h.range.contains(&at)))
            .map(|h| h.color);
        out.push(c);
        colors.extend(std::iter::repeat_n(color, c.len_utf8()));
    }
    (out, colors)
}

/// `text` in spans of `base`, each run in its color from `colors` (by
/// byte, `from` the first of `text`'s), the rest in `base`'s own.
pub(super) fn colored_spans(
    text: &str,
    colors: &[Option<ratatui::style::Color>],
    from: usize,
    base: Style,
) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut run = String::new();
    let mut color = None;
    for (at, c) in text.char_indices() {
        let here = colors.get(from + at).copied().flatten();
        if here != color && !run.is_empty() {
            let style = color.map_or(base, |c| base.fg(c));
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        color = here;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, color.map_or(base, |c| base.fg(c))));
    }
    spans
}

/// A line of code in pieces of at most `cols` columns, each piece whole
/// characters, spaces kept: at least one piece, empty for an empty line.
pub(super) fn pieces(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut out = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = width(c.encode_utf8(&mut [0; 4]));
        if used + w > cols && used > 0 {
            out.push(String::new());
            used = 0;
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
        used += w;
    }
    out
}

/// Before and After as board 140 draws them: two boxes side by side with
/// an arrow between, After's edge in the accent, each its text wrapped;
/// one over the other where the column is too narrow for two.
pub(super) fn sides_boxes(
    before: &str,
    after: &str,
    cols: usize,
    two_from: usize,
    theme: &Theme,
) -> Vec<Vec<Span<'static>>> {
    let dim = Style::new().fg(kit::border(theme));
    let accent = Tone::Accent.style(theme);
    let boxed = |title: &str, text: &str, w: usize, edge: Style, tone: Tone| {
        let inner = w.saturating_sub(4).max(4);
        let mut out = vec![vec![
            Span::styled("╭─ ", edge),
            Span::styled(title.to_string(), Tone::Text.bold(theme)),
            Span::styled(
                format!(" {}╮", "─".repeat(w.saturating_sub(width(title) + 5))),
                edge,
            ),
        ]];
        for line in wrap(text, inner) {
            let pad = inner.saturating_sub(width(&line));
            out.push(vec![
                Span::styled("│ ", edge),
                Span::styled(format!("{line}{}", " ".repeat(pad)), tone.style(theme)),
                Span::styled(" │", edge),
            ]);
        }
        out.push(vec![Span::styled(
            format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
            edge,
        )]);
        out
    };
    if cols < two_from {
        let mut out = boxed("Before", before, cols, dim, Tone::Dim);
        out.push(vec![Span::styled("   ▼", Tone::Faint.style(theme))]);
        out.extend(boxed("After", after, cols, accent, Tone::Text));
        return out;
    }
    let w = (cols - 5) / 2;
    let mut left = boxed("Before", before, w, dim, Tone::Dim);
    let mut right = boxed("After", after, w, accent, Tone::Text);
    // Both as tall as the taller, each bottom edge kept last.
    let tall = left.len().max(right.len());
    for (side, edge) in [(&mut left, dim), (&mut right, accent)] {
        let bottom = side.pop().unwrap_or_default();
        while side.len() + 1 < tall {
            side.push(vec![
                Span::styled("│ ", edge),
                Span::raw(" ".repeat(w.saturating_sub(4))),
                Span::styled(" │", edge),
            ]);
        }
        side.push(bottom);
    }
    left.into_iter()
        .zip(right)
        .enumerate()
        .map(|(i, (mut l, r))| {
            l.push(Span::styled(
                if i == 1 { " ──▶ " } else { "     " },
                Tone::Faint.style(theme),
            ));
            l.extend(r);
            l
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story;

    #[test]
    fn a_long_line_goes_on_in_pieces_of_the_column() {
        assert_eq!(pieces("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(pieces("", 3), [""]);
        assert_eq!(pieces("a  b", 10), ["a  b"]);
    }

    #[test]
    fn a_hunk_is_colored_on_each_side_as_a_text_of_its_own() {
        let lines: Vec<HunkLine> = vec![
            (' ', "fn a() {".into(), Some(1), Some(1)),
            ('-', "    let s = 1;".into(), Some(2), None),
            ('+', "    let s = \"x\";".into(), None, Some(2)),
            (' ', "}".into(), Some(3), Some(3)),
        ];
        let colors = hunk_colors("src/a.rs", "src/a.rs", &lines).expect("Rust is known");
        // The context has both sides' runs, a line taken out the old's
        // alone and one put in the new's alone.
        let sides: Vec<(bool, bool)> = colors
            .iter()
            .map(|(o, n)| (o.is_some(), n.is_some()))
            .collect();
        assert_eq!(
            sides,
            [(true, true), (true, false), (false, true), (true, true)]
        );
        let new = colors[2].1.as_ref().unwrap();
        let at = lines[2].1.find('"').unwrap();
        let string = new.iter().find(|h| h.range.contains(&at)).unwrap();
        assert_eq!(string.color, ratatui::style::Color::Indexed(2));
        assert!(hunk_colors("notes.unknownext", "notes.unknownext", &lines).is_none());
        // A script known by its first line alone, added: the new side
        // colored though the old has no line to know it by.
        let added: Vec<HunkLine> = vec![
            ('+', "#!/bin/bash".into(), None, Some(1)),
            ('+', "echo \"hi\"".into(), None, Some(2)),
        ];
        let colors = hunk_colors("bin/deploy", "bin/deploy", &added).expect("known by its shebang");
        assert!(colors.iter().all(|(o, n)| o.is_none() && n.is_some()));
        assert!(colors[1].1.as_ref().is_some_and(|runs| !runs.is_empty()));
    }

    #[test]
    fn a_tab_keeps_each_byte_s_color_where_it_now_is() {
        let runs = vec![Hl {
            range: 1..3,
            color: ratatui::style::Color::Indexed(5),
        }];
        let (text, colors) = with_colors("\tfn x", Some(&runs));
        assert_eq!(text, "    fn x");
        assert_eq!(colors[3], None);
        assert_eq!(colors[4], Some(ratatui::style::Color::Indexed(5)));
        assert_eq!(colors[6], None);
        let spans = colored_spans(&text, &colors, 0, Style::new());
        let texts: Vec<&str> = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(texts, ["    ", "fn", " x"]);
    }

    #[test]
    fn a_missing_newline_at_the_end_is_said_under_its_line() {
        let (files, hunks) = story::split(&[
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-one\n\\ No newline at end of file\n+one\n",
        ]);
        let marks: Vec<char> = hunk_lines(&files["a.rs"], &hunks["a.rs"][0])
            .iter()
            .map(|l| l.0)
            .collect();
        assert_eq!(marks, ['-', '\\', '+']);
    }

    #[test]
    fn a_hunk_has_only_the_lines_its_header_counts() {
        // A patch's last hunk, the empty line after its closing newline
        // included, as story::split keeps it.
        let (files, hunks) = story::split(&[
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,2 @@\n one\n+two\n",
        ]);
        let lines = hunk_lines(&files["a.rs"], &hunks["a.rs"][0]);
        let numbers: Vec<(char, Option<usize>)> = lines.iter().map(|l| (l.0, l.3)).collect();
        assert_eq!(numbers, [(' ', Some(1)), ('+', Some(2))]);
    }
}

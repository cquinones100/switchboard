//! `switchboard diff`: what M-d showed in diffview.nvim, as a program of
//! Switchboard's own run in a pane's place (nvim/lua/plugins/diffview.lua,
//! nvim/diff.lua). The changed files in reading order on the left, the
//! chosen file's diff side by side on the right, an added file or a deleted
//! one alone in a single pane; git's green and red over the background, the
//! words that changed in a stronger shade, syntax colours, and the file
//! opened on its first changed word.
//!
//! With the diff_story setting on, the change is told as a story (story.rs,
//! tell.rs): the diff waits under a cover while Haiku reads it, blank for
//! its first 300ms so a story known by then shows no words flashing away,
//! then saying what is read and each chapter as Haiku names it (`t` shows
//! the answer itself); Esc shows the diff now. The story opens in the
//! Story view (app/reading.rs, board 204): the case beside an outline of
//! its chapters, each chapter read alone in one column, every hunk of the
//! diff placed in one of them (place.rs). The plain Diff is the other view,
//! the files in the kinds' order and Haiku's order of the code by its
//! paths (order.rs), and the switcher at the top (switcher.rs), `{` and
//! `}` step between them; the menu copies the story as Markdown.
//!
//! `c` goes through the branch's commits one at a time, oldest first, as
//! diffview's `:DiffviewFileHistory --reverse` did: each commit's own diff,
//! a diff of its own (`History`) drawn in this one's place, the menu's
//! The next commit and The commit before moving between them, and `c`,
//! `q` or `Esc` back to the whole branch.
//!
//! M-d's change runs from the merge
//! base to the working tree (git.rs's `read_to_work_tree`, diffview.lua's
//! `uncommitted_mode` as upstream's 7b85aa7 added it): each file with
//! changes not yet committed is marked ● in the list and "uncommitted" in
//! its bar, and Copy a link on GitHub gives none from its working-tree
//! side; the files
//! only uncommitted are listed last under "Not committed yet". The story
//! stays the commits' own, the one told ahead, placed against the whole
//! diff without asking Haiku again: a hunk is matched to the one told by
//! its changed lines, and one no chapter explains goes in Also changed. With
//! nothing to show at all, the workspace says so in its box and the diff
//! closes. `R` reads the change again, as diffview's refresh did, so edits
//! made while it is open come in, the story kept while its key is the same.
//!
//! Asked for (`--working`), it shows the working tree's changes instead,
//! the changes not staged and those staged in a section each, as
//! diffview's plain `:DiffviewOpen` listed them (git.rs's `read_working`),
//! a file both staged and changed since in both.
//!
//! The menu's Copy path:line copies the cursor's `path:line` and Copy a
//! link on GitHub a link to it; `v` or `V` in a side of the diff selects
//! lines, as Visual mode did in diffview's buffers, and then those copy
//! the lines selected (`path:12-20`, `#L12-L20`), and `y` their text. A
//! drag of the mouse selects any text on the screen and copies it
//! (select.rs). Every key is in one table (actions.rs), which drives the
//! keys taken, each focus's footer and the box of every key (`?`, `F1`,
//! keys.rs).
//!
//! Alone (`switchboard-diff`), it heads its screen with a line of its own,
//! keeps the row of buttons at the bottom with a Settings button before
//! Close, and has a settings view of its own on M-m (own.rs); `m` in
//! the file list, or a right click, opens its menu either way.
//!
//! The list's width is yours to set (width.rs): a drag of its right edge or
//! the pane resize keys while it has the keys, kept for the next diff, the
//! menu's "Use the file list's default width" going back to the default.
//!
//! The screen is drawn into a cell buffer and only what changed is sent,
//! through the renderer the multiplexer's is (`switchboard_ui::screen`), so the
//! program is tested by drawing into a buffer and reading it back.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
    MouseEvent, MouseEventKind,
};
use crossterm::terminal;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::Span;

use super::git::{self, Change, Entry, Section};
use super::highlight::{self, Hl};
use super::order;
use super::place;
use super::sides::{self, Item};
use super::story::{self, Progress, Reading, Story};
use super::tell::{self, Asked, Heard, Teller};
use switchboard_ui::draw::width;
use switchboard_ui::input::Key;
use switchboard_ui::kit::nav::Move;
use switchboard_ui::kit::{self, Tone};
use switchboard_ui::pointer::Pointer;
use switchboard_ui::screen::Screen;

use crate::host::host;
use crate::{settings, util};
use actions::{Do, Where};

pub mod actions;
mod draw;
mod goto;
mod here;
mod hunk_sides;
mod keys;
mod own;
mod page;
mod palette;
mod question;
#[cfg(test)]
mod reader_tests;
mod reading;
mod runs;
mod schema;
mod select;
mod stamp;
mod switcher;
mod trail;
mod vim;
#[cfg(test)]
mod vim_tests;
use vim::ch;
mod width;

pub use page::story_page;

pub use reading::Mode;
use reading::{Hit, Place_, Reader};
pub use width::ResizeKey;

/// The list's narrow width.
const LIST_WIDTH: u16 = 30;
/// Lines J and K scroll the diff from the list.
const SCROLL: usize = 5;
/// How long the terminal is given to say its colours as the diff starts.
const ASK_WAIT: Duration = Duration::from_millis(200);
/// How long the cover stays blank, and how long a message stays.
const COVER_BLANK: Duration = Duration::from_millis(300);
const MESSAGE_FOR: Duration = Duration::from_secs(5);
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// git's own colours, mixed over the terminal's background, as GitHub
/// shows a diff.
const ADDED: u32 = 0x2ea043;
const REMOVED: u32 = 0xf85149;

/// Which of the diff's scroll bars a press is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarDrag {
    List,
    Diff,
    /// The Story view's column.
    Story,
}

/// The settings the diff follows, read as it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The diff told as a story (diff_story).
    pub story: bool,
    /// A row of buttons for the list's keys (easy_keys), with the keys
    /// named after them (key_help_line).
    pub easy: bool,
    pub key_help: bool,
    /// The light theme's colours (theme).
    pub light: bool,
    /// Whether Haiku may be asked at all; off in the tests.
    pub haiku: bool,
    /// The workspace's server is asked for the pane beside at the diff's
    /// edges (a pane of it); off in the tests.
    pub server: bool,
    /// Outside the workspace, through the desktop's clipboard too; off in
    /// the tests.
    pub clipboard: bool,
    /// The diff runs alone, as `switchboard-diff`: its own header, its
    /// Settings button and its settings view on M-m.
    pub alone: bool,
    /// The view used last is kept between runs;
    /// off in the tests.
    pub keep: bool,
    /// Alone in a terminal that takes the mouse pointer's shapes (Ghostty,
    /// kitty), the diff sets the pointer itself; in
    /// a pane the workspace does, told the shape; off in the tests.
    pub pointer: bool,
    /// The Story view's column draws a change side by side where they are `SIDE_BY_SIDE` wide (diff_side_by_side);
    /// off, removed over added however wide.
    pub side_by_side: bool,
}

impl Options {
    pub fn read() -> Options {
        let on = settings::is_on;
        Options {
            story: on("diff_story"),
            easy: on("easy_keys"),
            key_help: on("key_help_line"),
            light: settings::value("theme")
                .is_some_and(|theme| switchboard_ui::theme::light_for(&theme)),
            alone: crate::host::is_alone(),
            keep: true,
            side_by_side: on("diff_side_by_side"),
            haiku: true,
            server: host().in_pane(),
            clipboard: true,
            pointer: !host().in_pane() && switchboard_ui::pointer::here(),
        }
    }
}

/// Which part of the screen has the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Old,
    New,
}

/// What the program's work off the screen's thread reports.
pub enum Msg {
    /// What it says while it reads the change.
    Loading(String),
    /// The change, with anything to say about how it was read.
    Loaded(Result<(Box<Change>, Option<String>), String>),
    /// The change has nothing to show, and what to say so.
    Nothing(String),
    /// The change read again (R), by the reading's number.
    Refreshed(u64, Result<Box<Change>, String>),
    /// What telling a story comes to, by the story's number, so an answer
    /// to one asked before the change was read again is dropped.
    Heard(u64, Heard),
    /// What the look for the story's habits came to, by the same number.
    Habits(u64, crate::habits::Habits),
    /// Whether the standalone diff may ask about the look at a story's
    /// habits, by the story's number: why not, or whether its repository
    /// was answered "Always" (question.rs).
    Decided(u64, Box<crate::habits::Asked>, Result<bool, String>),
    /// Haiku's order of the code, by path.
    Order(Vec<String>),
    /// A side of a file coloured, by the file's key (`Entry::key`).
    Coloured {
        path: String,
        new_side: bool,
        lines: Vec<Vec<Hl>>,
    },
    /// The Story column's hunks colored, by the hash of each hunk's
    /// path and lines (`reading::hunk_key`).
    HunksColored(Vec<(u64, Option<reading::HunkColors>)>),
    /// What a side of a file defines, by the file's key, for the reading
    /// of the change it was asked for (here.rs).
    Defs {
        reading: u64,
        key: String,
        new_side: bool,
        defs: Vec<switchboard_highlight::Def>,
    },
    /// The diff's files read for gd and gr, by the reading they are for.
    Sources(u64, Vec<goto::Source>),
    /// What the change does when it runs, found or gone (app/runs.rs).
    Runs(Option<Box<crate::runs::Runs>>),
    /// What a commit's diff of the history was told, by its number.
    History(u64, Box<Msg>),
    /// HEAD now, when it is no longer the commit the change was read at,
    /// by the watch's round (stamp.rs).
    Head(u64, Option<String>),
}

/// What a commit's diff asks of the branch's diff it was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wants {
    /// The next commit (1) or the one before (-1).
    Step(i32),
    /// Back to the whole branch.
    Leave,
    /// The settings view, which is the branch's diff's to show.
    Settings,
}

/// The branch's commits one at a time: the commits, oldest first, which is
/// shown, and its own diff, whose messages come back through
/// `Msg::History` under its number, so one for a commit left behind is
/// dropped.
struct History {
    commits: Vec<(String, String)>,
    at: usize,
    id: u64,
    app: Box<App>,
}

/// A file's two sides, read once.
struct Sides {
    old: Vec<String>,
    new: Vec<String>,
    rows: Vec<sides::Row>,
    /// Shown alone: Some(true) the new side (an added file), Some(false)
    /// the old (a deleted one).
    alone: Option<bool>,
    binary: bool,
    old_hl: Option<Vec<Vec<Hl>>>,
    new_hl: Option<Vec<Vec<Hl>>>,
    opened: HashSet<usize>,
    all_open: bool,
}

impl Sides {
    /// The columns of a side of `w` its line numbers take before its text,
    /// as board 12 draws them: a blank, the number at the right of at
    /// least three columns, a blank; none on a side too narrow to spare
    /// them.
    fn gutter(&self, w: usize) -> usize {
        let digits = self.old.len().max(self.new.len()).max(1).to_string().len();
        let g = digits.max(3) + 2;
        if w >= g + 20 { g } else { 0 }
    }
}

/// One side of a screen line of the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cell {
    /// A piece of a line: its index and the bytes of it shown here.
    Text { line: usize, range: Range<usize> },
    /// The gap facing a line only the other side has.
    Gap,
}

/// One screen line of the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Pair {
        row: usize,
        old: Cell,
        new: Cell,
    },
    Fold {
        first: usize,
        count: usize,
    },
    /// A line across both sides saying what a file is in its place (a
    /// binary file, an empty one).
    Card(Vec<Span<'static>>),
}

/// What a line over the list's files is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoryLook {
    /// A commit's subject.
    Title,
    /// The keys under it.
    Comment,
}

/// The label over generated files in UX 2.0's list, last.
const GENERATED_LAST: &str = "Generated, last";
/// The label over the files only the working tree changes, last.
pub(super) const NOT_COMMITTED: &str = "Not committed yet";

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
enum ListRow {
    Header(Section),
    Loading,
    Heading(String, StoryLook),
    File(usize),
    /// A section's label in its tone with its count, and the blank row
    /// before it.
    Label(String, Tone, Option<usize>),
    Blank,
    /// The whole change's files and lines added and deleted, with their
    /// bar, as GitHub's PR header shows them; filtered, the files left's.
    Totals,
}

/// The whole change's files, lines added and lines deleted, summed once
/// each time the change is read; a binary file counts as a file with no
/// lines, and a file both staged and changed since as one file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Totals {
    files: usize,
    added: usize,
    deleted: usize,
}

impl Totals {
    fn of<'a>(entries: impl IntoIterator<Item = &'a Entry> + Clone) -> Totals {
        let files: HashSet<&str> = entries
            .clone()
            .into_iter()
            .map(|e| e.path.as_str())
            .collect();
        Totals {
            files: files.len(),
            added: entries.clone().into_iter().map(|e| e.additions).sum(),
            deleted: entries.into_iter().map(|e| e.deletions).sum(),
        }
    }
}

/// The story's state.
#[derive(Clone, Debug, PartialEq)]
enum Telling {
    Off,
    Waiting,
    Told,
    Untold(String),
}

/// A button of the row at the bottom, a row of the settings view, or a
/// button of a box's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Bar(usize),
    /// Back where the reader was before the last jump, and forward again
    /// (trail.rs).
    Back,
    Forward,
    /// The row's Settings button, alone.
    Settings,
    /// A row of the settings view.
    Option(usize),
    /// One of the views, in the switcher.
    Mode(Mode),
    /// The switcher's `{` (false) and `}` (true).
    ViewStep(bool),
}

/// What a button of the row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    /// The change before or after the cursor; in the Story view, the
    /// chapter.
    ChangeBefore,
    ChangeAfter,
    Widen,
    CopyLink,
    Refresh,
    Close,
}

/// The row's buttons (easy mode's, and the diff alone's).
const BUTTONS: [(&str, Press); 6] = [
    ("◀ Change", Press::ChangeBefore),
    ("Change ▶", Press::ChangeAfter),
    ("Widen", Press::Widen),
    ("Copy link", Press::CopyLink),
    ("Refresh", Press::Refresh),
    ("Close", Press::Close),
];

/// The diff's keys as mission control's Keys view lists them, a group
/// each, from the table of its actions (actions.rs), with the cover's
/// keys while the story is told last.
pub fn key_groups() -> Vec<(&'static str, Vec<(String, String)>)> {
    let owned = |rows: &[(&str, &str)]| -> Vec<(String, String)> {
        rows.iter()
            .map(|(k, d)| (k.to_string(), d.to_string()))
            .collect()
    };
    let mut out: Vec<(&'static str, Vec<(String, String)>)> = actions::groups()
        .into_iter()
        .map(|(group, rows)| {
            let title = match group {
                actions::Group::Everywhere => "M-d's diff",
                actions::Group::FileList => "M-d: the file list",
                actions::Group::ASide => "M-d: a side of the diff",
                actions::Group::StoryView => "M-d: the story view",
                actions::Group::Copying => "M-d: copying",
            };
            (title, owned(&rows))
        })
        .collect();
    out.push((
        "M-d: the cover while the story is told",
        owned(actions::COVER),
    ));
    out
}

/// What came of a key or the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Same,
    Redraw,
    Quit,
}

pub struct App {
    opts: Options,
    tx: Sender<Msg>,
    cols: u16,
    rows: u16,
    /// While the change is read, what it says; and why it couldn't be.
    loading: Option<String>,
    failed: Option<String>,
    /// Why there is nothing to show, said on the diff's own screen outside
    /// the workspace; in it, the workspace says so and the diff closes.
    nothing: Option<String>,
    closed: bool,
    change: Option<Change>,
    totals: Totals,
    /// The files the path filter leaves, summed as each sort narrows them,
    /// and how many files (by path) the list may show before it filters.
    left: Totals,
    listed_files: usize,
    reading: Reading,
    /// Indexes into the change's files, in the order shown.
    order: Vec<usize>,
    /// The list's cursor (an index into `order`), the file it shows.
    at: usize,
    /// What `/` filters the list's paths by (`path_matches`), kept while
    /// the diff is open, and whether it is being typed.
    path_filter: String,
    filtering: bool,
    /// The list's first row on the screen, and its width.
    list_top: usize,
    list_width: u16,
    /// The width you gave the list (width.rs), which it opens at and `E`
    /// narrows it to; none for `LIST_WIDTH`. Whether `E` (or
    /// diff_list_wide) has the list as wide as its longest path, which it
    /// stays as the screen changes size; whether a drag, a key or the
    /// menu has set the width here, which a commit's diff gives back to
    /// the branch's; the file it is kept in; the column a press on the
    /// list's edge landed on and whether the drag after it has moved the
    /// edge; whether the mouse is over the edge; and the keys that move a
    /// pane's divider left or right.
    set_width: Option<u16>,
    list_widened: bool,
    width_touched: bool,
    width_file: Option<PathBuf>,
    edge_drag: Option<(u16, bool)>,
    edge_hover: bool,
    resize_keys: Vec<ResizeKey>,
    /// The list's row the cursor was on when the list last followed it:
    /// the list scrolls to the cursor only when the cursor has moved, so
    /// the wheel scrolls it past the cursor.
    list_followed: Option<usize>,
    /// Whether the view was scrolled off the cursor's file, in the one
    /// scroll of files: the cursor stays where it is, out of sight, until
    /// a key moves it, which brings the view back.
    adrift: bool,
    /// Whether the end of a file has said how to go on to the next.
    said_end: bool,
    /// The scroll bar whose thumb is being dragged, the screen row its
    /// first row is on, and where the drag started (`kit::scroll_grab`).
    bar_drag: Option<(BarDrag, u16, kit::Grab)>,
    focus: Focus,
    /// The user has moved through the list, so a story arriving keeps the
    /// file shown.
    moved: bool,
    /// Each file's two sides once read, and each text read, by commit and path.
    files: HashMap<String, Sides>,
    texts: HashMap<(String, String), Option<String>>,
    /// Each file's screen lines by its key, for the sides' widths they
    /// were laid out for.
    lines: HashMap<String, (u16, u16, Vec<Line>)>,
    /// The diff's cursor (a screen line of the shown file and a column),
    /// and the view's first line: line `top` of the list's file `view`.
    /// That is the shown file, but while UX 2.0 reads the files as one
    /// scroll, where it may be a file before it, and `top` past its lines
    /// (on the rule and the bar before the next).
    cur: usize,
    col: usize,
    top: usize,
    view: usize,
    /// Haiku's order of the code by its paths, when no story is told.
    smart: HashMap<String, usize>,
    /// The story shown, placed against the diff (place.rs), and the one
    /// told of the change (of its commits alone, in a change running to
    /// the working tree, its generated files left out).
    story: Option<Story>,
    told: Option<Story>,
    /// The key of the story asked for, and its number, so an answer to one
    /// asked before the change was read again is dropped.
    story_key: Option<String>,
    tells: u64,
    /// How many times the change has been read again (R), for the number
    /// of the latest, and whether Haiku's order of the files was asked for.
    refreshes: u64,
    asked_order: bool,
    telling: Telling,
    /// The answer so far while the story is told, and when the cover went
    /// up (none once it is down); `raw` shows the answer itself on it.
    progress: Option<Progress>,
    cover: Option<Instant>,
    /// Whether the cover went up for the story being told, so the
    /// workspace is told once it is ready (`Action::Ready`), and how many
    /// times it has been told so.
    covered: bool,
    readied: usize,
    raw: bool,
    /// With a story told (reading.rs): which of the two views is shown,
    /// and the Story view's own state.
    mode: Mode,
    reader: Reader,
    /// The story asked next is Tell it again's, asked anew.
    retelling: bool,
    /// Where each thing of the Story view a click lands on was last
    /// drawn, and the one under the mouse.
    hits: Vec<(Hit, Rect)>,
    lit: Option<Hit>,
    /// What of the Story view a press landed on that was already chosen,
    /// done once the mouse is let go with nothing dragged over, and
    /// where.
    open_on_up: Option<Hit>,
    up_at: (u16, u16),
    /// The test "Go to its test" in the menu goes to: its path and id.
    test_to: Option<(String, String)>,
    /// Where the Diff view was left, for the way back from the Story view.
    files_place: Option<Place_>,
    /// A message in a box over the screen, and when it was said.
    message: Option<(String, Instant)>,
    /// The first key of a pair (y, g, ], [, z, C-w as w), and a count typed.
    pending: Option<char>,
    /// The sides the workspace's pane was last asked for (`beside`), for
    /// the tests, which have no server to move.
    #[cfg(test)]
    asked_beside: std::cell::Cell<Option<char>>,
    /// Where a selection of lines started (`v`, `V`), as a screen line of
    /// the diff, on the side with the focus; and where one started in the
    /// list, as the file the cursor was on, kept only while the list has
    /// the focus.
    visual: Option<usize>,
    list_visual: Option<usize>,
    /// The view the switcher's cursor is on while the switcher has the
    /// keys (Tab reaches it), by its place among the views.
    switching: Option<usize>,
    /// The chapter `[` or `]` last landed on in the Diff view, with the
    /// path of the file it landed in and the diff's cursor there, so the
    /// list, which has no line of its own, steps on from it rather than
    /// from the file's first chapter, while the cursor hasn't moved since.
    chapter_landed: Option<(String, usize, usize)>,
    /// The keys that do nothing as the next key, the second keys of the
    /// pairs the diff no longer takes, typed from habit: a `c`, `p` or `f`
    /// after `[` or `]` (`]c`, `]p`, `]f`), which would open the commits
    /// or wait for Vim's `f`, and a `p`, `l` or `S` after a `y` copying
    /// nothing (`yp`, `yl`, `yS`), which would move the keys.
    habit: &'static str,
    /// The shared Vim the file's sides move by (vim.rs).
    vim: switchboard_vim::Editor,
    /// The one the Story view's column moves by.
    story_vim: switchboard_vim::Editor,
    /// Vim's `/` or `?` line, open on the message line, and whether it
    /// searches the Story view's column (else the shown file's side).
    prompt: Option<(switchboard_vim::Prompt, bool)>,
    /// The diff's files as gd and gr read them (goto.rs), once read, and
    /// what was asked while they were; the reading they are for, counted
    /// up as the change is read again.
    sources: Option<Vec<goto::Source>>,
    asked: Option<goto::Ask>,
    sources_read: u64,
    /// The places gd's or gr's picker lists.
    picks: Vec<goto::Spot>,
    /// A jump already kept on the trail by what the key did (gd, gr).
    jumped: bool,
    /// What the mouse selected (select.rs), the rows of text last drawn,
    /// where its button was pressed, and the last press with how many in a
    /// row it made.
    selection: Option<select::Selection>,
    spots: Vec<select::Spot>,
    pressed: Option<(u16, u16)>,
    clicks: Option<(Instant, u16, u16, u8)>,
    /// Where the diff's rows were last drawn from, how many rows that is
    /// from where they were first, and what a screen row adds to for its
    /// row's number.
    diff_drawn: Option<(usize, usize)>,
    diff_scrolled: i64,
    diff_base: i64,
    count: Option<usize>,
    spin: usize,
    hover: Option<Button>,
    /// Where the mouse was last, and the pointer's shape last said for it
    /// (`point`), none until one is.
    mouse_at: Option<(u16, u16)>,
    pointer: Option<Pointer>,
    /// Where each button was last drawn.
    buttons: Vec<(Button, Rect)>,
    /// The row of buttons over the diff, where each was drawn on the
    /// screen (header and all).
    bar: Vec<(Button, Rect)>,
    /// Where the reader was before each jump, and where back left
    /// (trail.rs).
    back: Vec<trail::Spot>,
    ahead: Vec<trail::Spot>,
    /// The list as last drawn: how many rows it has, and how many of them
    /// run down to its last file (none with no file), which a click shows
    /// a file from; the pointer's shape is read from these, so a movement
    /// of the mouse never builds the list's rows again.
    list_drawn: (usize, Option<usize>),
    /// The diff's scroll bar where it was last drawn: its column, first
    /// row and height, for the pointer's shape over it.
    diff_bar: Option<(u16, u16, usize)>,
    /// The row the diff's text started on as last drawn, under its
    /// heading, for the pointer's shape over it.
    body_top: Option<u16>,
    /// Who tells the workspace the pointer's shape, off the thread that
    /// draws and reads the keys, started with the first shape (`tell`).
    pointer_tx: Option<(Sender<Option<&'static str>>, std::thread::JoinHandle<()>)>,
    /// Escapes to write after the frame: the clipboard's.
    pub out: Vec<u8>,
    teller: Teller,
    /// The look for the told story's habits (habits.rs).
    looker: crate::habits::Looker,
    /// The look the standalone diff asks about before it looks, by the
    /// story's number, until it is answered (question.rs).
    asking: Option<(u64, crate::habits::Asked)>,
    /// When the habits question last opened, whose first moment takes no
    /// keys (question.rs).
    question_opened: Option<std::time::Instant>,
    /// The question's option its keys chose, which a hover doesn't move.
    question_at: usize,
    /// In a unit test, the looks it would have made.
    #[cfg(test)]
    looks: Vec<crate::habits::Asked>,
    /// The branch's commits one at a time, while `c` shows them; how many
    /// commits' diffs have been made, for their numbers.
    history: Option<History>,
    histories: u64,
    /// Set in a commit's diff of the history: what it asks of the diff it
    /// was opened from, and what its list is headed with (the commit and
    /// its subject).
    in_history: bool,
    wants: Option<Wants>,
    title: Option<(String, String)>,
    /// The colours the terminal said it draws in, as the diff started
    /// (src/mux/terminal.rs): its background, for the tints, and its text.
    term: switchboard_ui::terminal::Colors,
    /// Set while the screen is drawn, when no file is read.
    drawing: bool,
    /// The settings view while it is open, and the menu while it is up.
    settings: Option<own::View>,
    menu: Option<own::Open>,
    /// Whether the terminal draws a button's rounded ends.
    round: bool,
    /// The workspace's tab follows several PRs (`--several`), which puts
    /// "Show another of this tab's PRs" in the menu.
    several: bool,
    /// The repository as the header names it (`~/...`), and the settings
    /// file as the settings view does.
    top_shown: String,
    settings_shown: String,
    settings_path: PathBuf,
    /// When the change on the screen was read and at which commit, HEAD
    /// now once the branch has moved on since, and the thread that looks,
    /// with the round of its last read (stamp.rs).
    read: Option<git::Read>,
    behind: Option<String>,
    watch: Option<stamp::Watch>,
    /// What the change does when it runs, as last found (app/runs.rs).
    runs: Option<Box<crate::runs::Runs>>,
    runs_watch: Option<runs::Watch>,
    watch_round: u64,
    /// Drawn as a page (page.rs), whose case line says when the change
    /// was read, since it draws no footer.
    page: bool,
    /// What each side of a file defines, by its key and side, for the
    /// definition the cursor is in (here.rs), `None` while it is read,
    /// and the reading of the change they are for; and what the cursor is
    /// on as the workspace was last told it.
    defs: HashMap<(String, bool), Option<Vec<switchboard_highlight::Def>>>,
    defs_read: u64,
    here_told: Option<Option<switchboard_plugin_api::Here>>,
}

/// Whether `path` is left by the path filter `filter`: every word in it,
/// case aside, a word starting with `!` one it must not hold.
fn path_matches(filter: &str, path: &str) -> bool {
    let path = path.to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|word| match word.strip_prefix('!') {
            Some("") => true,
            Some(not) => !path.contains(not),
            None => path.contains(word),
        })
}

/// `fg` mixed over `bg`, `amount` of it.
fn blend(fg: u32, bg: u32, amount: f64) -> Color {
    let channel = |c: u32, shift: u32| ((c >> shift) & 0xff) as f64;
    let mix =
        |shift| (channel(fg, shift) * amount + channel(bg, shift) * (1.0 - amount)).round() as u8;
    Color::Rgb(mix(16), mix(8), mix(0))
}

impl App {
    pub fn new(opts: Options, cols: u16, rows: u16, tx: Sender<Msg>) -> App {
        App {
            opts,
            tx,
            cols: cols.max(20),
            rows: rows.max(5),
            loading: Some("Reading the change…".into()),
            failed: None,
            nothing: None,
            closed: false,
            change: None,
            totals: Totals::default(),
            left: Totals::default(),
            listed_files: 0,
            reading: Reading::default(),
            order: Vec::new(),
            at: 0,
            path_filter: String::new(),
            filtering: false,
            list_top: 0,
            list_width: LIST_WIDTH,
            set_width: None,
            list_widened: false,
            width_touched: false,
            width_file: None,
            edge_drag: None,
            edge_hover: false,
            resize_keys: width::default_keys(),
            list_followed: None,
            adrift: false,
            said_end: false,
            bar_drag: None,
            focus: Focus::List,
            moved: false,
            files: HashMap::new(),
            texts: HashMap::new(),
            lines: HashMap::new(),
            cur: 0,
            col: 0,
            top: 0,
            view: 0,
            smart: HashMap::new(),
            story: None,
            told: None,
            story_key: None,
            tells: 0,
            refreshes: 0,
            asked_order: false,
            telling: Telling::Off,
            progress: None,
            cover: None,
            covered: false,
            readied: 0,
            raw: false,
            mode: Mode::Diff,
            reader: Reader::default(),
            retelling: false,
            hits: Vec::new(),
            lit: None,
            open_on_up: None,
            up_at: (0, 0),
            test_to: None,
            files_place: None,
            message: None,
            pending: None,
            #[cfg(test)]
            asked_beside: Default::default(),
            visual: None,
            list_visual: None,
            switching: None,
            chapter_landed: None,
            habit: "",
            vim: vim::reader(),
            story_vim: vim::reader(),
            prompt: None,
            sources: None,
            asked: None,
            sources_read: 0,
            picks: Vec::new(),
            jumped: false,
            selection: None,
            spots: Vec::new(),
            pressed: None,
            clicks: None,
            diff_drawn: None,
            diff_scrolled: 0,
            diff_base: 0,
            count: None,
            spin: 0,
            hover: None,
            mouse_at: None,
            pointer: None,
            buttons: Vec::new(),
            bar: Vec::new(),
            back: Vec::new(),
            ahead: Vec::new(),
            list_drawn: (0, None),
            diff_bar: None,
            body_top: None,
            pointer_tx: None,
            out: Vec::new(),
            teller: Teller::default(),
            looker: crate::habits::Looker::default(),
            asking: None,
            question_opened: None,
            question_at: 0,
            #[cfg(test)]
            looks: Vec::new(),
            history: None,
            histories: 0,
            in_history: false,
            wants: None,
            title: None,
            defs: HashMap::new(),
            defs_read: 0,
            here_told: None,
            term: Default::default(),
            drawing: false,
            settings: None,
            menu: None,
            round: false,
            several: false,
            top_shown: String::new(),
            settings_shown: String::new(),
            settings_path: PathBuf::new(),
            read: None,
            behind: None,
            watch: None,
            runs: None,
            runs_watch: None,
            watch_round: 0,
            page: false,
        }
    }

    /// A file's text at a commit, read once (tests give it beforehand).
    pub fn give_text(&mut self, commit: &str, path: &str, text: Option<String>) {
        self.texts.insert((commit.into(), path.into()), text);
    }

    fn text(&mut self, commit: &str, path: &str) -> Option<String> {
        let key = (commit.to_string(), path.to_string());
        if let Some(t) = self.texts.get(&key) {
            return t.clone();
        }
        let top = self.change.as_ref()?.top.clone();
        let t = git::text_at(&top, commit, path);
        self.texts.insert(key, t.clone());
        t
    }

    /// Ends the work under way, as the program quits.
    pub fn stop(&mut self) {
        // The pane gets its beam back; alone, the terminal does as it is
        // put back (`Term`).
        // Once what waits to be told has been, this is asked on this
        // thread, which has nothing left to draw: the diff may have been
        // run from a shell that stays in the pane, which must not keep the
        // diff's shape.
        if self.opts.server && self.pointer.take().is_some() {
            if let Some((tx, told)) = self.pointer_tx.take() {
                drop(tx);
                let _ = told.join();
            }
            host().pointer(None);
        }
        self.teller.stop();
        if let Some(watch) = &self.watch {
            watch.stop();
        }
        if let Some(watch) = &self.runs_watch {
            watch.stop();
        }
        self.looker.stop();
        if let Some(h) = &mut self.history {
            h.app.stop();
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.resize_now(cols, rows);
        self.read_view();
    }

    fn resize_now(&mut self, cols: u16, rows: u16) {
        // The header's row, alone, is none of the diff's.
        let rows = rows.saturating_sub(self.lead());
        self.screen_now(cols, rows);
        self.selection = None;
        if let Some(h) = &mut self.history {
            h.app.resize(cols, rows);
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    /// Whether anything on the screen moves by itself (a spinner, a
    /// message's time, the cover's first moments).
    pub fn ticking(&self) -> bool {
        self.loading.is_some()
            || self.cover.is_some()
            || self.message.is_some()
            || self.telling == Telling::Waiting
            || self.history.as_ref().is_some_and(|h| h.app.ticking())
    }

    /// The spinner's next frame, and a message gone once its time is up;
    /// whether the screen changed.
    pub fn tick(&mut self) -> bool {
        self.spin = (self.spin + 1) % SPINNER.len();
        let mut changed = false;
        if self
            .message
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= MESSAGE_FOR)
        {
            self.message = None;
            changed = true;
        }
        if let Some(h) = &mut self.history {
            changed |= h.app.tick();
        }
        self.ticking() || changed
    }

    fn spinner(&self) -> &'static str {
        SPINNER[self.spin % SPINNER.len()]
    }

    // ── The change ──────────────────────────────────────────────────────────

    pub fn event(&mut self, msg: Msg) {
        self.event_apply(msg);
        self.ask_again();
        self.read_view();
    }

    fn event_apply(&mut self, msg: Msg) {
        // What lays the screen out again ends the mouse's selection, whose
        // rows would be other text.
        let same_rows = matches!(
            msg,
            Msg::Coloured { .. }
                | Msg::Defs { .. }
                | Msg::Sources(..)
                | Msg::HunksColored(_)
                | Msg::History(..)
                | Msg::Heard(_, Heard::Progress(_))
                | Msg::Head(..)
        );
        if !same_rows {
            self.selection = None;
        }
        match msg {
            Msg::Loading(text) => self.loading = Some(text),
            Msg::Loaded(Err(why)) => {
                self.loading = None;
                self.failed = Some(why);
            }
            Msg::Loaded(Ok((change, said))) => {
                self.loading = None;
                // Read anew after a setting changed what is read: what the
                // reading before said (nothing to show, or why it failed)
                // no longer holds.
                self.nothing = None;
                self.failed = None;
                if self.change.is_some() {
                    self.files.clear();
                    self.forget_sources();
                    self.texts
                        .retain(|(commit, _), _| commit != git::INDEX && commit != git::WORK_TREE);
                    self.lines.clear();
                    self.forget_defs();
                    self.visual = None;
                }
                self.loaded(*change);
                if let Some(said) = said {
                    self.say(said);
                }
            }
            Msg::Nothing(text) => self.nothing_to_show(text),
            Msg::Head(round, head) => self.head_moved(round, head),
            Msg::Runs(runs) => self.runs_found(runs),
            Msg::Refreshed(id, read) if id == self.refreshes => match read {
                Ok(change) => self.refreshed(*change),
                Err(why) => self.say(format!("Couldn't read the change again: {why}")),
            },
            Msg::Refreshed(..) => {}
            // An answer to a story asked before the change was read again.
            Msg::Heard(id, _) if id != self.tells => {}
            Msg::Heard(_, Heard::Progress(p)) => {
                // The model that tells it, where another program asked
                // first and this one follows its telling.
                if !p.model.is_empty() {
                    self.reading.model = story::model_by(Some(&p.model), 0, 0, false);
                }
                self.progress = Some(p);
            }
            Msg::Heard(_, Heard::Told(told)) => self.told(*told),
            Msg::Habits(id, _) if id != self.tells => {}
            Msg::Habits(_, habits) => self.habits_found(habits),
            Msg::Decided(id, asked, verdict) => self.decided(id, *asked, verdict),
            Msg::Heard(_, Heard::Untold(why)) => {
                self.telling = Telling::Untold(why);
                self.cover = None;
                self.ready();
                self.show_story(None);
                let _ = self.settle_mode();
                self.sort();
                self.ask_order();
            }
            Msg::Order(order) => {
                self.smart = order::places(&order);
                self.sort();
            }
            Msg::Coloured {
                path,
                new_side,
                lines,
            } => {
                if let Some(s) = self.files.get_mut(&path) {
                    if new_side {
                        s.new_hl = Some(lines);
                    } else {
                        s.old_hl = Some(lines);
                    }
                }
            }
            Msg::HunksColored(colored) => self.hunks_colored(colored),
            Msg::Defs {
                reading,
                key,
                new_side,
                defs,
            } => {
                if reading == self.defs_read {
                    self.defs.insert((key, new_side), Some(defs));
                }
            }
            Msg::Sources(reading, sources) => self.take_sources(reading, sources),
            Msg::History(id, msg) => {
                if let Some(h) = self.history.as_mut().filter(|h| h.id == id) {
                    h.app.event(*msg);
                }
            }
        }
    }

    /// The change is read: its files listed, the first one someone wrote
    /// shown, and its story asked for.
    pub fn loaded(&mut self, change: Change) {
        self.loaded_now(change);
        self.read_view();
    }

    fn loaded_now(&mut self, change: Change) {
        self.loading = None;
        self.totals = Totals::of(&change.entries);
        // The header's words for the repository, worked out here rather
        // than as it draws.
        self.top_shown = util::tilde(&change.top);
        self.change = Some(change);
        self.note_read();
        self.order = (0..self.entries().len()).collect();
        self.show_story(None);
        self.sort();
        // A width of your own is the one it opens at, else its longest
        // path's; E still widens it. A commit's diff the branch's widened
        // list opened is fitted to its own paths too.
        if self.kept_width().is_none() || (self.in_history && self.list_widened) {
            self.list_width = self.fit_width();
            // Wide whatever the screen leaves it now, so a wider screen
            // fits it to its longest path.
            self.list_widened = true;
        }
        self.pick_first();
        self.ask_story(true);
    }

    /// The story's context: the tab's plan note, with the diff_story_plan
    /// setting on and the diff in a pane of the workspace, asked of the
    /// workspace for each telling, so a plan turned off since is never sent.
    fn story_context(&mut self) -> String {
        if self.opts.server {
            story::plan_context(None)
        } else {
            String::new()
        }
    }

    /// The change has nothing to show, as pane-in-place.sh found before it
    /// opened the diff: in the workspace, its box says so and the diff
    /// closes, giving the pane its place back; elsewhere, or with no
    /// answer from the workspace, the diff's own screen says so.
    fn nothing_to_show(&mut self, text: String) {
        self.loading = None;
        // A reading before that failed no longer holds.
        self.failed = None;
        let said = self.opts.server
            && host()
                .command(&["say", "--", &text])
                .is_some_and(|(code, ..)| code == 0);
        if said {
            self.closed = true;
        } else {
            self.nothing = Some(text);
        }
    }

    /// Whether the diff has closed itself, its work done.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The story shown: the one told (`told`, of the committed part, its
    /// generated files left out) placed against the diff M-d shows, what
    /// isn't committed yet included (place.rs).
    fn show_story(&mut self, told: Option<Story>) {
        self.story = match (&self.change, &told) {
            (Some(change), Some(told)) if self.opts.story => Some(place::place(told, change)),
            _ => None,
        };
        self.told = told;
        // The column is laid out from the story: again for this one.
        self.reader.target = None;
        self.relay();
    }

    /// The same story placed again, the column still on the chapter it
    /// shows: found by its kind, since Also changed and Could be cut come
    /// and go before Tests; where nothing is left in it, Could be cut, else
    /// the case. Whether the chapter is still there.
    fn story_again(&mut self, told: Option<Story>) -> bool {
        let chapter = |app: &Self, n: usize| Some(app.story.as_ref()?.chapter(n)?.kind);
        let kind = chapter(self, self.section());
        let chosen = self.left_out_chosen();
        self.show_story(told);
        let chapters = self.story.as_ref().map_or(0, |s| s.chapters.len());
        let of_kind = |app: &Self, kind| (1..=chapters).find(|&n| chapter(app, n) == Some(kind));
        let same = match kind {
            None | Some(story::Kind::Told) => Some(self.section()),
            Some(kind) => of_kind(self, kind),
        };
        match same {
            Some(n) => self.reader.section = n,
            None => self.go_to_section(of_kind(self, story::Kind::Cut).unwrap_or(0)),
        }
        self.follow();
        self.choose_left_out(chosen.as_deref());
        same.is_some()
    }

    /// No story, and none coming: the Diff view as it was left before the
    /// Story view took its place. One still being told keeps the view.
    fn settle_mode(&mut self) -> bool {
        let falls =
            !self.has_story_view() && self.mode != Mode::Diff && self.telling != Telling::Waiting;
        if falls {
            self.files_again();
        }
        falls
    }

    /// R: the change read again off the screen's thread, as it was read
    /// (the same base, or the working tree's changes), so edits made since
    /// it opened come in, as diffview's refresh read them. A commit of the
    /// history, which doesn't change, isn't.
    fn refresh(&mut self) {
        if self.in_history {
            return;
        }
        let Some(change) = &self.change else {
            return;
        };
        let (top, base) = (change.top.clone(), change.base.clone());
        let (working, to_work_tree) = (change.working(), change.to_work_tree());
        self.refreshes += 1;
        let id = self.refreshes;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let read = if working {
                git::read_working(&top)
            } else if to_work_tree {
                git::read_to_work_tree(&top, &base)
            } else {
                git::read_change(&top, &base)
            };
            let read = read.map(|mut c| {
                // It may have been switched since the diff opened.
                let facts = git::facts(&top).ok();
                c.branch = facts.and_then(|f| git::branch_of(&f.git_dir));
                c
            });
            let _ = tx.send(Msg::Refreshed(
                id,
                read.map(Box::new).map_err(|e| e.to_string()),
            ));
        });
    }

    /// The change read again: its files listed anew, the cursor kept on its
    /// file (the file now in its place when it is gone), and the story kept
    /// while its key is the same (the commits' own, for a change running to
    /// the working tree, so editing tells no new story), what isn't
    /// committed put in its last page again; else asked for, with no
    /// cover over a diff already open. What its base is to the branch is
    /// the open change's, since it is read against the same base.
    fn refreshed(&mut self, mut change: Change) {
        // A file's definitions are read again from its new text.
        self.forget_defs();
        if let Some(open) = &self.change {
            change.why = open.why.clone();
        }
        let keep = self.current().map(Entry::key);
        let was = self.at;
        // The view's file by key, read before the change is replaced.
        let view = self
            .order
            .get(self.view)
            .and_then(|&i| self.entry(i))
            .map(Entry::key);
        // Each file's sides read again, the index and the files on disk
        // anew; a commit's text doesn't change.
        self.files.clear();
        self.forget_sources();
        self.texts
            .retain(|(commit, _), _| commit != git::INDEX && commit != git::WORK_TREE);
        self.lines.clear();
        self.visual = None;
        let (key, _) = story::key_of(change.told_part());
        self.totals = Totals::of(&change.entries);
        // The header's words for the repository, worked out here rather
        // than as it draws.
        self.top_shown = util::tilde(&change.top);
        self.change = Some(change);
        self.note_read();
        self.order = (0..self.entries().len()).collect();
        // A story held back by a merge left unresolved is asked again once
        // the merge is done or given up, its key the same.
        let held_by_merge = self.told.is_none()
            && matches!(&self.telling, Telling::Untold(why) if why == tell::CONFLICT);
        if self.story_key.as_deref() == Some(key.as_str()) && !held_by_merge {
            // A story still being told when the story was turned off since
            // ends untold, as ask_story would have it.
            crate::host::reread_settings();
            if self.telling == Telling::Waiting && !settings::is_on("diff_story") {
                self.teller.stop();
                self.teller = Teller::default();
                self.telling = Telling::Untold("it is off in Settings".into());
                self.cover = None;
                // What the stopped teller already sent is no longer heard.
                self.tells += 1;
            }
            let told = self.told.clone();
            self.story_again(told);
            // Haiku's order of the files listed now, when it was asked for
            // those listed before.
            if self.asked_order {
                self.ask_order();
            }
        } else {
            self.asked_order = false;
            // A story still being told of what the diff showed before is
            // of no use now: it ends, and this one's is asked for.
            if self.telling == Telling::Waiting {
                self.teller.stop();
                self.teller = Teller::default();
            }
            // The story to come is another one: the Story view starts
            // again on it.
            if self.mode != Mode::Diff {
                self.reader = Reader::default();
            }
            self.show_story(None);
            self.ask_story(false);
            // The files where they were left: nothing of the page's
            // place is put back over them.
            if self.settle_mode() {
                return;
            }
        }
        self.sort();
        let entries = self.entries();
        let at = keep.and_then(|k| self.order.iter().position(|&i| entries[i].key() == k));
        match at {
            Some(at) => {
                self.at = at;
                self.load_shown();
            }
            None => self.show_at(was),
        }
        let entries = self.entries();
        self.view = view
            .and_then(|v| self.order.iter().position(|&i| entries[i].key() == v))
            .unwrap_or(self.at);
        self.fit_view();
    }

    /// The view's first line and the cursor kept within their files as
    /// they are laid out now, which reading the change again may shorten.
    fn fit_view(&mut self) {
        if self.order.is_empty() {
            return;
        }
        self.fix_view();
        let n = self.stream_len(self.view);
        self.top = self.top.min(n.saturating_sub(1));
        let n = self.screen_lines().len();
        self.cur = self.cur.min(n.saturating_sub(1));
    }

    fn entries(&self) -> &[Entry] {
        self.change.as_ref().map_or(&[], |c| c.entries.as_slice())
    }

    fn entry(&self, i: usize) -> Option<&Entry> {
        self.entries().get(i)
    }

    /// The file under the list's cursor.
    fn current(&self) -> Option<&Entry> {
        self.order.get(self.at).and_then(|&i| self.entry(i))
    }

    /// The files the list may show: all of them.
    fn listable(&self) -> Vec<usize> {
        (0..self.entries().len()).collect()
    }

    /// The files in the order known now, those the path filter leaves,
    /// the cursor kept on its file.
    fn sort(&mut self) {
        // The list's selection is by its files' places, which change here.
        self.list_visual = None;
        let keep = self.current().map(Entry::key);
        let view = self
            .order
            .get(self.view)
            .and_then(|&i| self.entry(i))
            .map(Entry::key);
        let listable = self.listable();
        self.listed_files = Totals::of(listable.iter().map(|&i| &self.entries()[i])).files;
        let mut order: Vec<usize> = listable
            .into_iter()
            .filter(|&i| path_matches(&self.path_filter, &self.entries()[i].path))
            .collect();
        let entries = self.entries().to_vec();
        let smart = &self.smart;
        let apart = self.not_committed_apart();
        let made = |p: &str| self.is_generated(p);
        order.sort_by(|&a, &b| {
            let (pa, pb) = (&entries[a].path, &entries[b].path);
            // Generated files stay the order's last, after what isn't
            // committed yet, so they keep one GENERATED, LAST label.
            let generated = |p: &String| made(p);
            let last = |p: &String| apart.contains(p.as_str());
            entries[a]
                .section
                .cmp(&entries[b].section)
                .then_with(|| generated(pa).cmp(&generated(pb)))
                .then_with(|| last(pa).cmp(&last(pb)))
                .then_with(|| order::reading_order(pa, pb, smart, &made))
        });
        self.left = Totals::of(order.iter().map(|&i| &entries[i]));
        self.order = order;
        if let Some(keep) = keep
            && let Some(at) = self.order.iter().position(|&i| entries[i].key() == keep)
        {
            self.at = at;
        }
        self.at = self.at.min(self.order.len().saturating_sub(1));
        // The view stays on its file where that file still is, else on
        // the shown one; fix_view puts one now after it back on it.
        self.view = view
            .and_then(|v| self.order.iter().position(|&i| entries[i].key() == v))
            .unwrap_or(self.at);
    }

    /// The first file someone wrote, else the first.
    fn pick_first(&mut self) {
        let first = self.first_written();
        self.show_at(first);
    }

    /// The width that fits the list's longest path, the status and counts
    /// beside it, at most half the screen.
    fn fit_width(&self) -> u16 {
        let longest = self
            .entries()
            .iter()
            .map(|e| width(&e.path))
            .max()
            .unwrap_or(0) as u16;
        self.narrow_width().max((longest + 14).min(self.cols / 2))
    }

    /// The story asked for, under the cover (with `cover`), unless there is
    /// none to tell (`story::worth_telling`): its generated files left out,
    /// decided once here, so their hunks never reach the model. In a change running to the working tree it
    /// is its commits' story, the one told ahead, found under the same key;
    /// with nothing committed there is none to wait for, only the files not
    /// committed yet in their page.
    fn ask_story(&mut self, cover: bool) {
        let context = self.story_context();
        let Some(change) = &self.change else {
            return;
        };
        let told = change.told_part();
        let (key, paths) = story::key_of(told);
        let (entries, diffs, hunks) = story::told_of(told);
        let worth = story::worth_telling(told);
        // Made from the told part each time, so a retell's plan read anew
        // goes into it.
        let commits = story::commits(&told.raw_commits);
        let input = story::input(&entries, &diffs, &hunks, &commits, &context);
        let nothing_committed = change.to_work_tree() && told.entries.is_empty();
        // What the model is given, and which model, for the cover's
        // first lines.
        let (additions, deletions) = (
            entries.iter().map(|e| e.additions).sum::<usize>(),
            entries.iter().map(|e| e.deletions).sum::<usize>(),
        );
        let model = story::model(entries.len(), additions + deletions, !context.is_empty());
        self.reading = Reading {
            files: entries.len(),
            additions,
            deletions,
            estimate: Some(story::estimate(story::count(&hunks))),
            model,
        };
        self.story_key = Some(key.clone());
        // A new number, so an answer to a story asked before goes unheard.
        self.tells += 1;
        let id = self.tells;
        // Read fresh, so a story turned off since the diff opened sends
        // nothing on a refresh either.
        crate::host::reread_settings();
        if !self.opts.story {
            return;
        }
        if !settings::is_on("diff_story") {
            // An answer still awaited from before goes unheard: nothing waits.
            self.telling = Telling::Untold("it is off in Settings".into());
            return;
        }
        if nothing_committed {
            self.telling = Telling::Untold("nothing is committed yet".into());
            self.ask_order();
            return;
        }
        if let Err(why) = worth {
            self.telling = Telling::Untold(why.into());
            return;
        }
        if !self.opts.haiku {
            self.telling = Telling::Untold("Haiku isn't asked here".into());
            return;
        }
        // A file still in conflict, or no claude to ask, the teller says
        // so once it finds no story kept.
        self.telling = Telling::Waiting;
        // A telling before this one said nothing of this one.
        self.progress = None;
        if cover {
            self.cover = Some(Instant::now());
        }
        self.covered = cover;
        let asked = Asked {
            top: change.top.clone(),
            key,
            input,
            paths,
            files: diffs,
            hunks,
            model: model.into(),
            plan: !context.is_empty(),
            fresh: std::mem::take(&mut self.retelling),
            conflicted: change.unmerged || change.entries.iter().any(|e| e.status == 'U'),
            commit: told.right.clone(),
        };
        let teller = self.teller.clone();
        let tx = self.tx.clone();
        // The teller looks for a merge left unresolved before it asks,
        // after a story already kept is found.
        std::thread::spawn(move || {
            teller.tell(&asked, &|heard| {
                let _ = tx.send(Msg::Heard(id, heard));
            });
        });
    }

    /// The menu's Tell it again: the story kept forgotten and told anew
    /// under the cover, by the model the diff_story_model setting names
    /// now. The settings and the
    /// tab's plan are read again, and what is sent made anew from them, so
    /// a model or a plan turned off since the diff opened counts.
    pub(super) fn tell_again(&mut self) {
        let Some(key) = self.story_key.clone() else {
            return self.no_story();
        };
        if self.telling == Telling::Waiting {
            return;
        }
        // Read fresh: a story turned off since the diff opened sends nothing.
        crate::host::reread_settings();
        if !settings::is_on("diff_story") {
            return self.say(
                "No story is told: Settings' \"Diff told as a story\" (diff_story) is off now.",
            );
        }
        // A merge left unresolved tells nothing, so the story kept stays.
        let conflicted = |c: &Change| {
            c.unmerged || c.entries.iter().any(|e| e.status == 'U') || git::unmerged(&c.top)
        };
        if self.change.as_ref().is_some_and(conflicted) {
            return self.say("No story is told while a merge conflict is unresolved.");
        }
        // Nor without claude to ask, so the story kept stays.
        if tell::claude_command().is_none() {
            return self.say("No story is told: claude isn't installed.");
        }
        // A look still running for the story told before would keep its
        // findings again once they are cleared.
        self.looker.stop();
        tell::forget(&key);
        self.retelling = true;
        // A new telling: an order asked when the last one failed is asked
        // again only if this one fails too, not on a refresh meanwhile.
        self.asked_order = false;
        self.reader = Reader::default();
        self.show_story(None);
        self.lines.clear();
        self.sort();
        let at = self.at.min(self.order.len().saturating_sub(1));
        self.show_at(at);
        self.ask_story(true);
    }

    /// The story told or failed under the cover: the workspace told the
    /// diff is ready, so a tab left while it loaded can say so. A story
    /// never covered (kept, or told ahead) tells nothing.
    fn ready(&mut self) {
        if std::mem::take(&mut self.covered) {
            self.readied += 1;
            host().ready("Diff");
        }
    }

    /// Haiku's order of the code by its paths, when no story is told.
    fn ask_order(&mut self) {
        // The paths go to Claude only while Settings' diff_story lets the
        // diff send it what changed.
        // Read fresh, the diff alone's file too, so a story turned off since
        // the diff opened sends nothing.
        crate::host::reread_settings();
        if !self.opts.haiku || !self.opts.story || !settings::is_on("diff_story") {
            return;
        }
        let Some(change) = &self.change else {
            return;
        };
        // A file in conflict, now or as the change was read, asks nothing,
        // as its story doesn't.
        if change.unmerged || change.entries.iter().any(|e| e.status == 'U') {
            return;
        }
        // The working tree's own changes (--working) are no committed part
        // to order: nothing of them goes beyond the story asked for.
        if change.working() {
            return;
        }
        // The committed part alone, as the story reads: what isn't
        // committed yet is never sent.
        // Keyed by the same part, so clearing the cache finds it.
        let part = change.told_part();
        let files = order::ordered(part);
        if files.is_empty() {
            return;
        }
        self.asked_order = true;
        let (left, right) = part.order_sides();
        let (top, left, right) = (change.top.clone(), left.to_string(), right.to_string());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // A merge left unresolved, which the change's statuses may not
            // show, asks nothing.
            if git::unmerged(&top) {
                return;
            }
            if let Some(order) = order::ask_order(&top, &left, &right, &files) {
                let _ = tx.send(Msg::Order(order));
            }
        });
    }

    /// The story is told: placed against the diff, the Story view beside.
    pub fn told(&mut self, story: Story) {
        self.told_now(story);
        self.read_view();
    }

    fn told_now(&mut self, story: Story) {
        if let Some(missed) = story::missed_text(&story) {
            self.say(format!("{missed}."));
        }
        self.show_story(Some(story));
        self.telling = Telling::Told;
        self.cover = None;
        self.ready();
        self.enter_story();
        // Haiku's order is for a diff with no story told: not asked again
        // on a refresh while this one is shown.
        self.smart = Default::default();
        self.asked_order = false;
        self.sort();
        if !self.moved {
            self.pick_first();
        }
        self.lines.clear();
        self.ask_habits();
    }

    /// The told story's habits asked for, once per story, off the screen's
    /// thread (habits.rs): those kept, else another program's look followed,
    /// else looked for here; the story shows meanwhile, and they come in
    /// place when found. Not in a commit of the history, nor where Claude
    /// isn't asked; the standalone diff decides, off the screen's thread
    /// too, and asks first (question.rs).
    fn ask_habits(&mut self) {
        let (Some(change), Some(told)) = (&self.change, &self.told) else {
            return;
        };
        if self.in_history || !self.opts.haiku || !self.opts.story {
            return;
        }
        let asked = crate::habits::Asked::of(told, change.told_part());
        if self.standalone() {
            // A question about a story before this one is dropped.
            self.asking = None;
            if self.menu.as_ref().is_some_and(|m| m.asks_habits()) {
                self.menu = None;
            }
            self.decide_alone(asked);
            return;
        }
        self.look_for_habits(asked);
    }

    /// The look at `asked` made off the screen's thread, its findings
    /// coming in as `Msg::Habits`.
    fn look_for_habits(&mut self, asked: crate::habits::Asked) {
        // A unit test keeps the look it would make, never starting the
        // computer's own claude.
        #[cfg(test)]
        {
            self.looks.push(asked);
        }
        #[cfg(not(test))]
        self.start_look(asked);
    }

    #[cfg(not(test))]
    fn start_look(&mut self, asked: crate::habits::Asked) {
        self.looker.stop();
        self.looker = crate::habits::Looker::default();
        let looker = self.looker.clone();
        let (tx, id) = (self.tx.clone(), self.tells);
        std::thread::spawn(move || {
            let heard = |habits| {
                let _ = tx.send(Msg::Habits(id, habits));
            };
            if let Some(habits) = looker.find(&asked, &heard) {
                heard(habits);
            }
        });
    }

    /// The story's habits come in, placed with it where the reader is: the
    /// column's cursor, and a visual selection's other end, kept on the
    /// line each was on, the nearest with its words, as far from the top of
    /// the column's rows as it was, and the change a menu is open on kept.
    /// The look moves hunks into Could be cut alone, so a line no longer in
    /// the chapter shown is followed there.
    fn habits_found(&mut self, habits: crate::habits::Habits) {
        let Some(mut told) = self.told.clone() else {
            return;
        };
        told.habits = habits;
        let cols = self.column_cols();
        let (cur, from_top) = (
            self.reader.cur,
            self.reader.cur.saturating_sub(self.reader.top),
        );
        let text_at = |app: &mut Self, at: usize| {
            app.story
                .is_some()
                .then(|| app.column(cols).get(at).map(|r| r.text()))
                .flatten()
        };
        let was = text_at(self, cur);
        let anchor = self.reader.visual.map(|v| (v, text_at(self, v)));
        let target = self.reader.target.take();
        let same = self.story_again(Some(told));
        self.reader.target = target;
        let (stays, item) = (self.section(), self.reader.item);
        let find = |app: &mut Self, text: &str, near: usize| {
            app.column(cols)
                .iter()
                .enumerate()
                .filter(|(_, r)| r.text() == text)
                .map(|(i, _)| i)
                .min_by_key(|i| i.abs_diff(near))
        };
        let mut at = was.as_deref().and_then(|w| find(self, w, cur));
        let here = at.is_some() && same;
        let cut = self.story.as_ref().and_then(|s| {
            (1..=s.chapters.len())
                .find(|&n| s.chapter(n).is_some_and(|c| c.kind == story::Kind::Cut))
        });
        if at.is_none()
            && let (Some(w), Some(n)) = (was.filter(|w| !w.trim().is_empty()), cut)
        {
            self.go_to_section(n);
            at = find(self, &w, 0);
            if at.is_none() {
                self.go_to_section(stays);
                self.reader.item = item;
            }
        }
        self.reader.cur = at.unwrap_or(if same { cur } else { 0 });
        self.reader.top = self.reader.cur.saturating_sub(from_top);
        self.reader.visual = anchor
            .filter(|_| here)
            .and_then(|(v, text)| find(self, &text?, v));
    }

    // ── The file shown ──────────────────────────────────────────────────────

    /// Shows the list's file at `at`, opened at its first change.
    fn show_at(&mut self, at: usize) {
        self.visual = None;
        self.adrift = false;
        if self.order.is_empty() {
            return;
        }
        self.at = at.min(self.order.len() - 1);
        self.view = self.at;
        self.load_shown();
        self.first_change();
    }

    /// The shown file now the list's file at `at`, the cursor on its line
    /// `cur`, the view where it was: a change, a click or the scroll bar's
    /// end taking the cursor from one file into another while UX 2.0 reads
    /// them as one scroll.
    fn cross_to(&mut self, at: usize, cur: usize) {
        self.visual = None;
        self.adrift = false;
        self.at = at;
        self.load_shown();
        self.cur = cur;
        self.col = 0;
        self.moved = true;
        self.keep_side();
    }

    /// The side with the focus kept where the shown file has it, else its
    /// other: an added file has no old side, a deleted one no new.
    fn keep_side(&mut self) {
        let (ow, nw) = self.side_widths();
        self.focus = match self.focus {
            Focus::New if nw == 0 => Focus::Old,
            Focus::Old if ow == 0 => Focus::New,
            focus => focus,
        };
    }

    /// The files the view reaches read, before it is drawn: the scroll is
    /// drawn only as far as the files already read, so drawing never runs
    /// git, which a key or the wheel moving the view does here, as moving
    /// to a file always read the shown one.
    fn read_view(&mut self) {
        // A gd or gr held while a box or a filter had the keys, which what
        // just happened (a key, a click, the files read) may have closed.
        self.answer_held();
        if self.order.is_empty() {
            return;
        }
        // The cursor in the view first, reading the files between them,
        // then the files the view reaches.
        self.fit_view();
        self.keep_cursor();
        let h = self.body_height();
        self.rows_left(self.view, self.top, h);
    }

    /// Whether the list's file `k` has its sides read.
    fn is_read(&self, k: usize) -> bool {
        self.order
            .get(k)
            .and_then(|&i| self.entry(i))
            .is_some_and(|e| self.files.contains_key(&e.key()))
    }

    /// Reads the shown file's two sides, once, and asks for their colours.
    fn load_shown(&mut self) {
        self.load(self.at);
    }

    /// Reads the two sides of the list's file at `k`, once, and asks for
    /// their colours.
    fn load(&mut self, k: usize) {
        if self.drawing {
            return;
        }
        let Some(entry) = self.order.get(k).and_then(|&i| self.entry(i)).cloned() else {
            return;
        };
        if self.files.contains_key(&entry.key()) {
            return;
        }
        let Some(change) = &self.change else {
            return;
        };
        let (left, right) = change.sides(&entry);
        let old_text = if entry.status == 'A' {
            Some(String::new())
        } else {
            self.text(&left, entry.old())
        };
        let new_text = if entry.status == 'D' {
            Some(String::new())
        } else {
            self.text(&right, &entry.path)
        };
        let binary = entry.binary || old_text.is_none() || new_text.is_none();
        let old = sides::lines_of(&old_text.unwrap_or_default());
        let new = sides::lines_of(&new_text.unwrap_or_default());
        let alone = match entry.status {
            'A' => Some(true),
            'D' => Some(false),
            _ => None,
        };
        let rows = match alone {
            Some(true) => sides::alone(&new, true),
            Some(false) => sides::alone(&old, false),
            None => sides::align(&old, &new),
        };
        for (new_side, lines) in [(false, old.clone()), (true, new.clone())] {
            if lines.is_empty() {
                continue;
            }
            let tx = self.tx.clone();
            let path = entry.key();
            let named = if new_side {
                entry.path.clone()
            } else {
                entry.old().to_string()
            };
            std::thread::spawn(move || {
                if let Some(lines) = highlight::highlight(&named, &lines) {
                    let _ = tx.send(Msg::Coloured {
                        path,
                        new_side,
                        lines,
                    });
                }
            });
        }
        self.files.insert(
            entry.key(),
            Sides {
                old,
                new,
                rows,
                alone,
                binary,
                old_hl: None,
                new_hl: None,
                opened: HashSet::new(),
                all_open: false,
            },
        );
    }

    /// The columns the list is drawn in: its width, or fewer in a pane too
    /// narrow to leave the diff ten beside it. A click and the pointer's
    /// shape take the list to end where it is drawn.
    fn list_cols(&self) -> u16 {
        self.list_width.min(self.cols.saturating_sub(10))
    }

    /// The diff area's columns, and each side's.
    fn diff_area(&self) -> Rect {
        // The Story view's outline is where the list is.
        let x = self.list_cols() + 1;
        let bottom = u16::from(self.has_footer());
        Rect::new(
            x,
            0,
            self.cols.saturating_sub(x),
            self.rows.saturating_sub(bottom),
        )
    }

    /// Whether the screen's last row is the footer of keys (UX 2.0, as
    /// board 12 draws it): not under the row of buttons (easy mode's, and
    /// the diff alone's), which is there instead, nor on a screen too short
    /// to spare it.
    pub(super) fn has_footer(&self) -> bool {
        !self.has_buttons() && self.rows >= 5
    }

    /// The columns of the old side and the new; one of them 0 for a file
    /// shown alone.
    fn side_widths(&self) -> (u16, u16) {
        match self.current() {
            Some(entry) => self.widths_of(entry),
            None => self.widths_of_alone(None),
        }
    }

    /// The columns of a file's old side and its new.
    fn widths_of(&self, entry: &Entry) -> (u16, u16) {
        self.widths_of_alone(self.files.get(&entry.key()).and_then(|s| s.alone))
    }

    fn widths_of_alone(&self, alone: Option<bool>) -> (u16, u16) {
        // A column kept for the scroll bar.
        let w = self.diff_area().width.saturating_sub(1);
        match alone {
            Some(true) => (0, w),
            Some(false) => (w, 0),
            None => {
                let old = w.saturating_sub(1) / 2;
                (old, w.saturating_sub(old + 1))
            }
        }
    }

    /// The rows over the diff's text: the bar.
    fn head_height(&self) -> usize {
        1
    }

    /// The rows the diff's text takes, below the page's heading and the
    /// bar.
    fn body_height(&self) -> usize {
        (self.diff_area().height as usize).saturating_sub(self.head_height())
    }

    /// The rows of the list's file `k` in the scroll: its lines, and while
    /// the files read as one, a rule and the next file's bar after them.
    fn stream_len(&mut self, k: usize) -> usize {
        let n = self.lines_of(k).len();
        if k + 1 < self.order.len() { n + 2 } else { n }
    }

    /// The place `by` rows on from row `top` of file `k` in the scroll,
    /// stopping at the last file's last row.
    fn stream_ahead(&mut self, mut k: usize, mut top: usize, mut by: usize) -> (usize, usize) {
        loop {
            let n = self.stream_len(k);
            if top + by < n {
                return (k, top + by);
            }
            if k + 1 >= self.order.len() {
                return (k, n.saturating_sub(1));
            }
            by -= n.saturating_sub(top);
            k += 1;
            top = 0;
        }
    }

    /// The place `by` rows back from row `top` of file `k` in the scroll,
    /// stopping at the first file's first row.
    fn stream_back(&mut self, mut k: usize, mut top: usize, mut by: usize) -> (usize, usize) {
        loop {
            if top >= by {
                return (k, top - by);
            }
            if k == 0 {
                return (0, 0);
            }
            by -= top + 1;
            k -= 1;
            top = self.stream_len(k).saturating_sub(1);
        }
    }

    /// How many rows the scroll's place (`k`, `top`) is after the view's
    /// first; `None` when it is before it.
    fn rows_from_view(&mut self, k: usize, top: usize) -> Option<usize> {
        if (k, top) < (self.view, self.top) {
            return None;
        }
        let mut rows = 0;
        let mut at = self.view;
        let mut from = self.top;
        while at < k {
            rows += self.stream_len(at).saturating_sub(from);
            at += 1;
            from = 0;
        }
        Some(rows + top - from)
    }

    /// Which of the story's runs a file's changes are in: a working tree's
    /// staged changes are its first, those not staged its second; a
    /// branch's change has one, and every hunk counts.
    fn run_of(&self, entry: &Entry) -> Option<usize> {
        match entry.section {
            Section::Committed => None,
            Section::Staged => Some(1),
            Section::Unstaged => Some(2),
        }
    }

    /// Whether a file has changes not yet committed, in a change running to
    /// the working tree: marked ● in the list and "uncommitted" in its bar.
    fn changed_since(&self, entry: &Entry) -> bool {
        self.change.as_ref().is_some_and(|c| c.dirty(&entry.path))
    }

    /// The shown file's screen lines, laid out for the sides' widths.
    fn screen_lines(&mut self) -> &[Line] {
        self.lines_of(self.at)
    }

    /// The screen lines of the list's file `k`, read first if it hasn't
    /// been, laid out for its sides' widths.
    fn lines_of(&mut self, k: usize) -> &[Line] {
        self.load(k);
        let Some(entry) = self.order.get(k).and_then(|&i| self.entry(i)).cloned() else {
            return &[];
        };
        let key = entry.key();
        // Not laid out until read, so nothing empty is kept for it.
        if !self.files.contains_key(&key) {
            return &[];
        }
        let (ow, nw) = self.widths_of(&entry);
        let fresh = self
            .lines
            .get(&key)
            .is_some_and(|(o, n, _)| *o == ow && *n == nw);
        if !fresh {
            let lines = self.build_lines(&entry, ow as usize, nw as usize);
            self.lines.insert(key.clone(), (ow, nw, lines));
        }
        &self.lines[&key].2
    }

    fn build_lines(&self, entry: &Entry, ow: usize, nw: usize) -> Vec<Line> {
        let Some(s) = self.files.get(&entry.key()) else {
            return Vec::new();
        };
        let mut head: Vec<Line> = Vec::new();
        // In the one scroll a binary file says so in its place.
        if s.binary {
            let faint = Tone::Faint.style(&self.theme());
            head.push(Line::Card(vec![Span::styled(
                " A binary file: no text to compare.",
                faint,
            )]));
            return head;
        }
        // An empty file, added or deleted, gets a line saying so, for the
        // cursor and the change buttons to stop on.
        if s.rows.is_empty() {
            let faint = Tone::Faint.style(&self.theme());
            head.push(Line::Card(vec![Span::styled(" An empty file.", faint)]));
            return head;
        }
        let mut out = Vec::new();
        out.append(&mut head);
        for item in sides::items(&s.rows, &s.opened, s.all_open || s.alone.is_some()) {
            match item {
                Item::Fold { first, count } => out.push(Line::Fold { first, count }),
                Item::Row(r) => {
                    let row = &s.rows[r];
                    let old_pieces = row
                        .old
                        .map(|o| sides::wrap(&s.old[o], (ow - s.gutter(ow)).max(1)))
                        .unwrap_or_default();
                    let new_pieces = row
                        .new
                        .map(|n| sides::wrap(&s.new[n], (nw - s.gutter(nw)).max(1)))
                        .unwrap_or_default();
                    let tall = match s.alone {
                        Some(true) => new_pieces.len(),
                        Some(false) => old_pieces.len(),
                        None => old_pieces.len().max(new_pieces.len()),
                    }
                    .max(1);
                    for k in 0..tall {
                        let cell = |line: Option<usize>, pieces: &[Range<usize>]| match (
                            line,
                            pieces.get(k),
                        ) {
                            (Some(line), Some(range)) => Cell::Text {
                                line,
                                range: range.clone(),
                            },
                            _ => Cell::Gap,
                        };
                        out.push(Line::Pair {
                            row: r,
                            old: cell(row.old, &old_pieces),
                            new: cell(row.new, &new_pieces),
                        });
                    }
                }
            }
        }
        out
    }

    /// The kit's colors for the theme the diff is drawn in.
    fn theme(&self) -> switchboard_ui::Theme {
        if self.opts.light {
            switchboard_ui::Theme::LIGHT
        } else {
            switchboard_ui::Theme::DARK
        }
    }

    /// Opens the shown file at its first change, the cursor on the first
    /// word that changed, in the middle of the screen.
    fn first_change(&mut self) {
        let height = self.body_height();
        let alone = self
            .current()
            .and_then(|e| self.files.get(&e.key()))
            .and_then(|s| s.alone);
        let rows_changed: Vec<bool> = self
            .current()
            .and_then(|e| self.files.get(&e.key()))
            .map(|s| s.rows.iter().map(|r| r.changes()).collect())
            .unwrap_or_default();
        let lines = self.screen_lines().to_vec();
        self.cur = 0;
        self.col = 0;
        self.top = 0;
        if alone.is_some() {
            return;
        }
        let found = lines.iter().position(
            |l| matches!(l, Line::Pair { row, .. } if rows_changed.get(*row) == Some(&true)),
        );
        if let Some(i) = found {
            self.cur = i;
            if let (
                Line::Pair {
                    row,
                    new: Cell::Text { range, .. },
                    ..
                },
                Some(entry),
            ) = (&lines[i], self.current())
                && let Some(s) = self.files.get(&entry.key())
                && let Some(w) = s.rows[*row].new_words.first()
                && w.start >= range.start
                && w.start <= range.end
            {
                let line = &s.new[s.rows[*row].new.unwrap_or(0)];
                self.col = width(&line[range.start..w.start]);
            }
            self.top = i.saturating_sub(height / 2);
        }
    }

    /// The line number (from 1) under the cursor on a side, the nearest
    /// line above (else below) where the side has none there.
    fn line_under(&mut self, new_side: bool) -> Option<usize> {
        self.line_at(new_side, self.cur)
    }

    /// The line number (from 1) at a screen line of the diff, on a side,
    /// as `line_under` finds it.
    fn line_at(&mut self, new_side: bool, cur: usize) -> Option<usize> {
        let lines = self.screen_lines().to_vec();
        let on = |l: &Line| match l {
            Line::Pair { old, new, .. } => match if new_side { new } else { old } {
                Cell::Text { line, .. } => Some(line + 1),
                Cell::Gap => None,
            },
            _ => None,
        };
        lines
            .get(..=cur.min(lines.len().saturating_sub(1)))
            .and_then(|before| before.iter().rev().find_map(on))
            .or_else(|| lines.iter().skip(cur).find_map(on))
    }

    // ── Keys ────────────────────────────────────────────────────────────────

    /// A key pressed, the files the view then reaches read (`read_view`),
    /// as are those after the mouse, an event or a resize.
    pub fn key(&mut self, key: KeyEvent) -> Act {
        let act = self.key_taken(key);
        self.asked_after(act)
    }

    /// A habits question that waits, asked once what a key or a click
    /// did leaves the diff in front with no other box up (question.rs).
    fn asked_after(&mut self, act: Act) -> Act {
        match act {
            Act::Quit => Act::Quit,
            _ if self.ask_again() => Act::Redraw,
            act => act,
        }
    }

    fn key_taken(&mut self, key: KeyEvent) -> Act {
        if key.kind == KeyEventKind::Release {
            return Act::Same;
        }
        let habit = std::mem::take(&mut self.habit);
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        if let KeyCode::Char(c) = key.code
            && plain
            && habit.contains(c)
        {
            return Act::Same;
        }
        if let Some(forward) = self.trail_key(&key) {
            self.message = None;
            self.switching = None;
            self.go_along(forward);
            self.read_view();
            return Act::Redraw;
        }
        let before = self.before_key(&key);
        let act = self.key_now(key);
        self.after(before);
        self.read_view();
        act
    }

    fn key_now(&mut self, key: KeyEvent) -> Act {
        if key.kind == KeyEventKind::Release {
            return Act::Same;
        }
        // A message closes on the next key, which goes on to do what it
        // does, as vim.notify's never held one up; Esc only closes it.
        let closed = self.history.is_none() && self.message.take().is_some();
        // The list's selection is gone once the focus has left the list,
        // however it left.
        if self.focus != Focus::List {
            self.list_visual = None;
        }
        // What the mouse selected: Esc clears it, y copies it again, any
        // other key ends it, but a pane resize key, which lets it go itself
        // when the list's width changes.
        if self.selection.is_some() && self.menu.is_none() && self.resize_step(&key).is_none() {
            match key.code {
                KeyCode::Esc => {
                    self.selection = None;
                    self.pending = None;
                    self.count = None;
                    return Act::Redraw;
                }
                KeyCode::Char('y') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.copy_selection();
                    return Act::Redraw;
                }
                _ => self.selection = None,
            }
        }
        if closed && key.code == KeyCode::Esc {
            return Act::Redraw;
        }
        let act = self.key_on(key);
        match act {
            Act::Same if closed => Act::Redraw,
            act => act,
        }
    }

    fn key_on(&mut self, key: KeyEvent) -> Act {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // M-m, alone: the settings view, opened or closed. In the workspace
        // the key is the workspace's, and never taken here.
        let alt_m = key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Char('m');
        // With nothing to show, or a change that couldn't be read, too.
        if alt_m && self.opts.alone && !self.in_history {
            self.toggle_settings();
            return Act::Redraw;
        }
        // A pane resize key, whatever else is open: the list's width, or
        // handed back to the workspace (width.rs); a commit's diff takes it
        // for its own list.
        // Not over a change that couldn't be read or shows nothing, where
        // any key closes the diff.
        let closes = self.failed.is_some() || self.nothing.is_some();
        if let Some(by) = self.resize_step(&key).filter(|_| !closes) {
            if let Some(h) = &mut self.history
                && self.menu.is_none()
                && self.settings.is_none()
            {
                let act = h.app.key(key);
                return self.after_history(act);
            }
            return self.resize_key(by);
        }
        let reset = ctrl && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4'));
        if (self.menu.is_some() || self.settings.is_some()) && reset {
            // C-\ C-n, which the palette's commands press first: the menu
            // and the settings view close, so the keys after reach the diff.
            self.close_menu();
            self.settings = None;
        } else if self.menu.is_some() || self.settings.is_some() {
            if ctrl && key.code == KeyCode::Char('c') {
                return Act::Quit;
            }
            return if self.menu.is_some() {
                if self.question_settling() {
                    return Act::Same;
                }
                if let Some(act) = self.question_key(key) {
                    return act;
                }
                self.menu_key(key)
            } else {
                self.settings_key(key)
            };
        }
        // A commit of the history has the keys, but C-c, which closes the
        // whole diff.
        if let Some(h) = &mut self.history {
            // But for closing the search line open in it.
            if ctrl && key.code == KeyCode::Char('c') && h.app.prompt.is_none() {
                return Act::Quit;
            }
            let act = h.app.key(key);
            return self.after_history(act);
        }
        // C-\ C-n, which the palette's commands press first: back to the
        // diff's own keys from wherever typing is, Vim's search line too.
        if ctrl && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4')) {
            self.prompt = None;
            self.pending = None;
            self.message = None;
            self.filtering = false;
            self.close_menu();
            self.vim = vim::reader();
            self.story_vim = vim::reader();
            return Act::Redraw;
        }
        // Vim's search line has every other key while it is open, Ctrl-C
        // closing it.
        if self.prompt.is_some() {
            return self.prompt_key(&key);
        }
        if ctrl && key.code == KeyCode::Char('c') {
            return Act::Quit;
        }
        if ctrl && key.code == KeyCode::Char('n') {
            return Act::Same;
        }
        // A refreshed story still being told moves no focus among files out
        // of sight.
        if alt_arrow(&key).is_some()
            && self.mode != Mode::Diff
            && !self.has_story_view()
            && self.telling == Telling::Waiting
        {
            return Act::Same;
        }
        if let Some(dir) = alt_arrow(&key) {
            // Moving between windows ends typing the path filter, kept.
            self.filtering = false;
            let windows = self.loading.is_none()
                && self.failed.is_none()
                && !(self.cover.is_some() && self.telling == Telling::Waiting);
            if windows {
                self.window_move(dir);
            } else {
                self.beside(dir);
            }
            return Act::Redraw;
        }
        // With nothing to show, alone, the menu's keys open the settings,
        // the one thing of its menu that works there: a setting may be why.
        let menu_key = (key.code == KeyCode::Char('m') && key.modifiers.is_empty())
            || (key.code == KeyCode::F(10) && key.modifiers == KeyModifiers::SHIFT);
        if (self.nothing.is_some() || self.failed.is_some()) && self.opts.alone && menu_key {
            self.toggle_settings();
            return Act::Redraw;
        }
        if self.failed.is_some() || self.nothing.is_some() {
            return Act::Quit;
        }
        if self.loading.is_some() {
            return match key.code {
                KeyCode::Char('q') => Act::Quit,
                // A commit of the history being read: Esc and c go back
                // too; the branch's own loading screen stays on Esc.
                KeyCode::Esc | KeyCode::Char('c') if self.in_history => Act::Quit,
                _ => Act::Same,
            };
        }
        if self.cover.is_some() && self.telling == Telling::Waiting {
            // C-w and a direction: the workspace's pane on that side, as the
            // M-arrows go there; any other second key ends the pair.
            if self.pending.take() == Some('w') {
                if let KeyCode::Char(dir @ ('h' | 'j' | 'k' | 'l')) = key.code {
                    self.beside(dir);
                }
                return Act::Same;
            }
            return match key.code {
                KeyCode::Char('w') if ctrl => {
                    self.pending = Some('w');
                    Act::Same
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.cover = None;
                    // Told again from the Story view: the files now, as the
                    // cover says, while the story is told.
                    if self.mode != Mode::Diff && !self.has_story_view() {
                        self.files_again();
                    }
                    Act::Redraw
                }
                KeyCode::Char('t') => {
                    self.raw = !self.raw;
                    Act::Redraw
                }
                _ => Act::Same,
            };
        }
        if self.filtering {
            // S-F10 opens the menu from the filter too, the filter kept,
            // as a right click there does.
            if key.code == KeyCode::F(10) && key.modifiers == KeyModifiers::SHIFT {
                self.filtering = false;
                self.open_menu(None);
                return Act::Redraw;
            }
            return self.filter_key(key);
        }
        // The switcher, reached by Tab, has the keys.
        if self.switching.is_some() {
            return self.switch_key(key);
        }
        let before = self.focus;
        let act = self.normal_key(key);
        if self.focus != before {
            self.visual = None;
        }
        act
    }

    fn normal_key(&mut self, key: KeyEvent) -> Act {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // While a refreshed story is told, its place takes only q, closing,
        // and { and }, back to the files: nothing acts on files out of
        // sight.
        if self.mode != Mode::Diff && !self.has_story_view() && self.telling == Telling::Waiting {
            self.pending = None;
            return match actions::bound(&key, Where::List) {
                Some(Do::ViewBefore | Do::ViewAfter) => {
                    self.show_files();
                    Act::Redraw
                }
                Some(Do::Close) => Act::Quit,
                _ => Act::Same,
            };
        }
        if let Some(first) = self.pending.take() {
            return self.second_key(first, key);
        }
        if self.vim_waiting()
            && let Some(key) = Key::of_crossterm(&key)
        {
            return if self.on_story() {
                self.story_vim_keys(&[key], None)
            } else {
                self.vim_keys(&[key], None)
            };
        }
        if let KeyCode::Char(c @ '0'..='9') = key.code
            && !ctrl
            && (c != '0' || self.count.is_some())
        {
            let n = c.to_digit(10).unwrap_or(0) as usize;
            self.count = Some(self.count.unwrap_or(0) * 10 + n);
            return Act::Same;
        }
        let counted = self.count.is_some();
        let count = self.count.take().unwrap_or(1).max(1);
        // The keys of the table of actions, wherever they work.
        if let Some(act) = self.table_key(&key) {
            self.read_if_reading();
            return act;
        }
        // The Story view has the keys while it is on the screen.
        if self.on_story()
            && let Some(act) = self.story_key(key, count, counted)
        {
            self.read_if_reading();
            return act;
        }
        let list = self.focus == Focus::List;
        let page = self.body_height().max(1);
        let selected = if list { self.list_visual } else { self.visual };
        match key.code {
            // y on the lines selected copies their text; in a side with
            // none it is Vim's.
            KeyCode::Char('y') if !ctrl && selected.is_some() => self.copy_visual(),
            KeyCode::Char('y') if !ctrl && list => {
                self.habit = "plS";
                return Act::Same;
            }
            KeyCode::Char(c @ ('g' | 'z')) if !ctrl => {
                self.pending = Some(c);
                self.count = Some(count).filter(|n| *n > 1);
                return Act::Same;
            }
            KeyCode::Char('w') if ctrl => {
                self.pending = Some('w');
                return Act::Same;
            }
            KeyCode::Char('E') if list => self.widen(),
            KeyCode::Char('/') if list && !ctrl => {
                self.filtering = true;
                self.list_visual = None;
            }
            // Tab goes from the list to the side, then the switcher while
            // there is one, then the list again; Shift-Tab the other way.
            KeyCode::Tab if list => self.focus = self.main_side(),
            KeyCode::Tab if self.has_switcher() => self.switch_to(),
            KeyCode::Tab => self.focus = Focus::List,
            KeyCode::BackTab if list && self.has_switcher() => self.switch_to(),
            KeyCode::BackTab if list => self.focus = self.main_side(),
            KeyCode::BackTab => self.focus = Focus::List,
            KeyCode::Esc if list && self.list_visual.is_some() => self.list_visual = None,
            // A filter kept is cleared first.
            KeyCode::Esc if list && self.filter_hides().is_some() => {
                self.path_filter.clear();
                self.refilter();
            }
            // A commit's list goes back to the whole branch; the branch's
            // goes to the Story view, never closing the diff.
            KeyCode::Esc if list && self.in_history => return Act::Quit,
            KeyCode::Esc if list && self.has_story_view() => self.story_at_chosen(),
            KeyCode::Esc if list => return Act::Same,
            KeyCode::Esc if self.visual.is_some() => self.visual = None,
            KeyCode::Esc => self.focus = Focus::List,
            KeyCode::Char('v' | 'V') if list && !ctrl => {
                self.list_visual = match self.list_visual {
                    Some(_) => None,
                    None => Some(self.at),
                };
            }
            KeyCode::Char('v' | 'V') if !ctrl => {
                self.visual = match self.visual {
                    Some(_) => None,
                    None => Some(self.cur),
                };
            }
            KeyCode::Char('J') if list => self.scroll_chosen(SCROLL * count, true),
            KeyCode::Char('K') if list => self.scroll_chosen(SCROLL * count, false),
            _ if list && let Some(by) = nav(&key).and_then(|m| m.along(count as isize)) => {
                self.move_list(by)
            }
            KeyCode::Char('d') if ctrl && list => self.move_list((page / 2) as isize),
            KeyCode::Char('u') if ctrl && list => self.move_list(-((page / 2) as isize)),
            KeyCode::Char('t') if list && key.modifiers.is_empty() => self.test_key(),
            KeyCode::Enter | KeyCode::Char('l' | 'o') | KeyCode::Right if list => {
                self.focus = self.main_side();
            }
            KeyCode::Char('e') if ctrl => self.scroll_diff(count, true),
            KeyCode::Char('y') if ctrl => self.scroll_diff(count, false),
            // Enter on a fold opens it; on a line, its menu.
            KeyCode::Enter if self.on_fold() => self.open_fold(),
            KeyCode::Enter => self.open_side_menu(None),
            KeyCode::Left => {
                self.focus = match self.focus {
                    Focus::New if self.side_widths().0 > 0 => Focus::Old,
                    _ => Focus::List,
                }
            }
            KeyCode::Right => {
                if self.focus == Focus::Old && self.side_widths().1 > 0 {
                    self.focus = Focus::New;
                }
            }
            // Home and End the file's first and last line, as ever.
            KeyCode::Home if !list => return self.vim_keys(&[ch('g'), ch('g')], None),
            KeyCode::End if !list => return self.vim_keys(&[ch('G')], None),
            // A screen of the file from the list too.
            KeyCode::Char('f' | 'b') | KeyCode::PageDown | KeyCode::PageUp
                if list && (ctrl || !matches!(key.code, KeyCode::Char(_))) =>
            {
                return self.page_from_list(&key);
            }
            // The rest is the shared Vim's, on a side of the file: a
            // reader's keys alone, any other doing nothing.
            _ if !list && let Some(key) = Key::of_crossterm(&key) => {
                if !vim::reader_takes(&key) {
                    return Act::Same;
                }
                return self.vim_keys(&[key], counted.then_some(count));
            }
            _ => return Act::Same,
        }
        Act::Redraw
    }

    /// The second key of a pair: Vim's g, z and C-w.
    fn second_key(&mut self, first: char, key: KeyEvent) -> Act {
        let KeyCode::Char(c) = key.code else {
            return Act::Redraw;
        };
        let counted = self.count.is_some();
        let count = self.count.take().unwrap_or(1);
        // The Story view has pairs of its own, and no file under a cursor.
        if self.on_story() {
            // The count typed before the pair, for gg in the column.
            self.count = counted.then_some(count);
            self.story_pair(first, c);
            self.count = None;
            self.read_if_reading();
            return Act::Redraw;
        }
        match (first, c) {
            ('g', 'g') if self.focus == Focus::List => self.move_list(isize::MIN / 2),
            ('g', 'g') => {
                return self.vim_keys(&[ch('g'), ch('g')], counted.then_some(count));
            }
            ('g', 'd') if self.focus != Focus::List => self.go_to_name(true),
            ('g', 'r') if self.focus != Focus::List => self.go_to_name(false),
            ('z', 'o' | 'v') => self.open_fold(),
            ('z', 'a') if !self.close_fold() => self.open_fold(),
            ('z', 'c') => {
                self.close_fold();
            }
            ('z', 'R') => self.all_folds(true),
            ('z', 'M') => self.all_folds(false),
            ('w', dir @ ('h' | 'j' | 'k' | 'l')) => self.window_move(dir),
            ('w', 'w') => {
                self.focus = match self.focus {
                    Focus::List => self.first_side(),
                    Focus::Old if self.side_widths().1 > 0 => Focus::New,
                    _ => Focus::List,
                }
            }
            _ => {}
        }
        Act::Redraw
    }

    /// C-w with h, j, k or l, and the M-arrows: the list or the side of
    /// the diff that way, else the workspace's pane there, as nvim/diff.lua
    /// moved between diffview's windows and handed off to tmux at the
    /// edges.
    fn window_move(&mut self, dir: char) {
        self.switching = None;
        // The Story view's two panes: the outline and the column, then
        // the panes beside.
        if self.on_story() {
            self.focus = match (dir, self.focus) {
                ('h', Focus::Old | Focus::New) => Focus::List,
                ('l', Focus::List) => Focus::New,
                _ => return self.beside(dir),
            };
            return self.read_if_reading();
        }
        let (old, new) = self.side_widths();
        self.focus = match (dir, self.focus) {
            ('h', Focus::New) if old > 0 => Focus::Old,
            ('h', Focus::New | Focus::Old) => Focus::List,
            ('l', Focus::List) => self.first_side(),
            ('l', Focus::Old) if new > 0 => Focus::New,
            _ => return self.beside(dir),
        };
    }

    /// The workspace's pane on a side of the diff's (`select-pane -L`),
    /// off the screen's thread; nothing outside the workspace.
    fn beside(&self, dir: char) {
        #[cfg(test)]
        self.asked_beside.set(Some(dir));
        if !self.opts.server {
            return;
        }
        let side = match dir {
            'h' => "-L",
            'j' => "-D",
            'k' => "-U",
            _ => "-R",
        };
        std::thread::spawn(move || {
            let _ = host().command(&["select-pane", side]);
        });
    }

    /// The side a file's diff is read on: the new, or the old one alone.
    fn main_side(&self) -> Focus {
        if self.side_widths().1 > 0 {
            Focus::New
        } else {
            Focus::Old
        }
    }

    fn first_side(&self) -> Focus {
        if self.side_widths().0 > 0 {
            Focus::Old
        } else {
            Focus::New
        }
    }

    fn move_list(&mut self, by: isize) {
        if self.order.is_empty() {
            return;
        }
        // A key that moves it brings the cursor back in sight, where it
        // was or not.
        self.list_followed = None;
        let to = (self.at as isize + by).clamp(0, self.order.len() as isize - 1) as usize;
        if to != self.at {
            self.moved = true;
            self.show_at(to);
        }
    }

    /// The view's file the shown one, but while the files read as one
    /// scroll and it is still a file before it, or one after it the view
    /// was scrolled to, off the cursor's file.
    fn fix_view(&mut self) {
        let past = self.view > self.at && !self.adrift;
        if past || self.view >= self.order.len() {
            self.view = self.at;
        }
    }

    /// The view scrolled so the cursor is in it, but one scrolled off the
    /// cursor's file, which stays until the cursor moves.
    fn keep_cursor(&mut self) {
        let h = self.body_height().max(1);
        self.fix_view();
        if self.adrift {
            return;
        }
        match self.rows_from_view(self.at, self.cur) {
            None => (self.view, self.top) = (self.at, self.cur),
            Some(d) if d >= h => {
                (self.view, self.top) = self.stream_ahead(self.view, self.top, d + 1 - h);
            }
            Some(_) => {}
        }
    }

    /// The cursor kept on the lines of its own file the view shows, after
    /// the view scrolled: on its file's first or last line in sight, never
    /// in another file, and left where it is once its file has scrolled out.
    fn cursor_into_view(&mut self, h: usize) {
        let n = self.lines_of(self.at).len();
        let first = match self.view.cmp(&self.at) {
            std::cmp::Ordering::Less => Some(0),
            std::cmp::Ordering::Equal => Some(self.top),
            std::cmp::Ordering::Greater => None,
        };
        let in_sight = first.filter(|&lo| lo < n).and_then(|lo| {
            let down = self.rows_from_view(self.at, lo)?;
            (down < h).then(|| (lo, (lo + h - 1 - down).min(n - 1)))
        });
        self.adrift = in_sight.is_none();
        if let Some((lo, hi)) = in_sight {
            self.cur = self.cur.clamp(lo, hi);
        }
    }

    /// How many rows the scroll has from row `top` of file `k` to its end,
    /// counted no further than `upto`.
    fn rows_left(&mut self, mut k: usize, top: usize, upto: usize) -> usize {
        let mut rows = self.stream_len(k).saturating_sub(top);
        while rows < upto && k + 1 < self.order.len() {
            k += 1;
            rows += self.stream_len(k);
        }
        rows
    }

    /// The list's `J` and `K`: the diff scrolled `by` lines within the
    /// list's chosen file, stopping with its first line at the top or its
    /// last at the bottom, so the files reading as one scroll never takes
    /// it on into another file.
    fn scroll_chosen(&mut self, by: usize, down: bool) {
        if self.order.is_empty() {
            self.scroll_diff(by, down);
            return;
        }
        let h = self.body_height().max(1);
        self.fix_view();
        let n = self.lines_of(self.at).len();
        let last = n.saturating_sub(h);
        let from = if self.view == self.at {
            self.top.min(last)
        } else {
            0
        };
        self.view = self.at;
        self.adrift = false;
        self.top = if down {
            (from + by).min(last)
        } else {
            from.saturating_sub(by)
        };
        let hi = (self.top + h - 1).min(n.saturating_sub(1));
        self.cur = self.cur.clamp(self.top.min(hi), hi);
        self.moved = true;
    }

    /// The rows the diff has in all and the first shown, for its scroll
    /// bar: the shown file's lines, or while the files read as one scroll,
    /// every file's, one not read yet counted by its changed lines, since
    /// the scroll never reads every file.
    fn diff_extent(&mut self) -> (usize, usize) {
        let (mut total, mut top) = (0, 0);
        for k in 0..self.order.len() {
            if k == self.view {
                top = total + self.top;
            }
            let entry = self.order.get(k).and_then(|&i| self.entry(i));
            let laid = entry.and_then(|e| self.lines.get(&e.key()).map(|(_, _, l)| l.len()));
            let guess = entry.map_or(1, |e| (e.additions + e.deletions).max(1));
            let gap = if k + 1 < self.order.len() { 2 } else { 0 };
            total += laid.unwrap_or(guess) + gap;
        }
        (total, top)
    }

    /// The diff scrolled so row `to` of `diff_extent` is at the top, as
    /// far as the scroll goes.
    fn scroll_diff_to(&mut self, to: usize) {
        let (_, top) = self.diff_extent();
        if to > top {
            self.scroll_diff(to - top, true);
        } else if to < top {
            self.scroll_diff(top - to, false);
        }
    }

    /// The list's rows in all and its width, for its scroll bar.
    fn list_extent(&self) -> (usize, u16) {
        (
            self.list_rows().len(),
            self.list_width.min(self.cols.saturating_sub(10)),
        )
    }

    /// Where a press on a scroll bar lands, the list's or the diff's, and
    /// the row in the bar.
    fn on_scroll_bar(&mut self, x: u16, y: u16) -> Option<(BarDrag, usize)> {
        // The Story view's column, at its right edge while it runs past.
        if self.on_story() {
            let rect = self.column_rect();
            let total = self.column(self.column_cols()).len();
            let on = x + 1 == rect.right() && y >= rect.y && y < rect.bottom();
            return (on && total > rect.height as usize)
                .then(|| (BarDrag::Story, (y - rect.y) as usize));
        }
        // The list's bar is there while the list last drawn ran past the
        // screen, so nothing is built to find it.
        let pinned = self.list_pinned();
        let w = self.list_width.min(self.cols.saturating_sub(10));
        let h = self.list_height();
        let on_track = y >= pinned && usize::from(y - pinned) < h;
        if w > 0 && x + 1 == w && on_track && self.list_drawn.0 > h {
            return Some((BarDrag::List, (y - pinned) as usize));
        }
        let area = self.diff_area();
        if x + 1 != area.right() {
            return None;
        }
        let body = area.y + self.head_height() as u16;
        if y >= body && y < area.bottom() {
            let (total, _) = self.diff_extent();
            if total > self.body_height() {
                return Some((BarDrag::Diff, (y - body) as usize));
            }
        }
        None
    }

    /// Whether the mouse is over a scroll bar a press would take
    /// (`on_scroll_bar`), found from what was last drawn, so a movement of
    /// the mouse measures nothing: the diff's by where it was drawn, the list's by its rows then, with the filter's
    /// typing ended as a press ends it before it looks.
    fn over_scroll_bar(&mut self, x: u16, y: u16) -> bool {
        let at = |bar: Option<(u16, u16, usize)>| {
            bar.is_some_and(|(bx, by, h)| x == bx && y >= by && usize::from(y - by) < h)
        };
        let pinned = u16::from(!self.path_filter.is_empty());
        let h = usize::from(self.diff_area().height.saturating_sub(pinned));
        let w = self.list_width.min(self.cols.saturating_sub(10));
        let on_track = y >= pinned && usize::from(y - pinned) < h;
        (w > 0 && x + 1 == w && on_track && self.list_drawn.0 > h) || at(self.diff_bar)
    }

    /// The first line a scroll bar's surface shows now.
    fn bar_top(&mut self, bar: BarDrag) -> usize {
        match bar {
            BarDrag::List => self.list_top,
            BarDrag::Diff => self.diff_extent().1,
            BarDrag::Story => self.reader.top,
        }
    }

    /// A press or a drag (`drag`, the thumb's row it was taken by) on a
    /// scroll bar's row `row`.
    fn scroll_bar_to(&mut self, bar: BarDrag, row: usize, drag: Option<kit::Grab>) {
        match bar {
            BarDrag::List => {
                // Reading the list: a story arriving keeps it.
                self.moved = true;
                let h = self.list_height();
                let (rows, _) = self.list_extent();
                self.list_top = if let Some(grab) = drag {
                    kit::scroll_drag(rows, h, h, row, grab)
                } else {
                    kit::scroll_press(rows, self.list_top, h, h, row).unwrap_or(self.list_top)
                };
            }
            BarDrag::Diff => {
                let h = self.body_height().max(1);
                let (total, top) = self.diff_extent();
                let to = if let Some(grab) = drag {
                    kit::scroll_drag(total, h, h, row, grab)
                } else {
                    kit::scroll_press(total, top, h, h, row).unwrap_or(top)
                };
                // The end as the bar counts it is the diff's end, wherever
                // reading its files would put it: the last file's last lines,
                // read alone, as G reads only the file it goes to.
                if to >= total.saturating_sub(h) {
                    self.scroll_diff_to_end(h);
                } else if to == 0 {
                    self.scroll_diff_to_start();
                } else {
                    self.scroll_diff_to(to);
                }
            }
            BarDrag::Story => self.scroll_story_to(row, drag),
        }
    }

    /// The diff scrolled to its start: in the one scroll of files, the first
    /// file's first line with the cursor there, whatever the files between
    /// were estimated at.
    fn scroll_diff_to_start(&mut self) {
        if self.order.is_empty() {
            self.scroll_diff_to(0);
            return;
        }
        if self.at != 0 {
            self.cross_to(0, 0);
        }
        self.cur = 0;
        self.adrift = false;
        (self.view, self.top) = (0, 0);
        self.moved = true;
    }

    /// The diff scrolled to its end, `h` rows showing: in the one scroll
    /// of files, the last file's last rows, with the cursor on its last
    /// line, reading that file alone rather than every file before it.
    fn scroll_diff_to_end(&mut self, h: usize) {
        if self.order.is_empty() {
            self.scroll_diff(usize::MAX / 2, true);
            return;
        }
        let k = self.order.len() - 1;
        let n = self.lines_of(k).len();
        let last = n.saturating_sub(1);
        if k != self.at {
            self.cross_to(k, last);
        }
        self.cur = last;
        self.adrift = false;
        (self.view, self.top) = (k, n.saturating_sub(h));
        self.moved = true;
    }

    /// The diff scrolled `by` lines, the cursor kept in view: within its
    /// own file while the files read as one scroll, where the view goes on
    /// into the next file and the cursor doesn't.
    fn scroll_diff(&mut self, by: usize, down: bool) {
        let h = self.body_height().max(1);
        if !self.order.is_empty() {
            self.fix_view();
            (self.view, self.top) = if down {
                let left = self.rows_left(self.view, self.top, by + h);
                let by = by.min(left.saturating_sub(h));
                self.stream_ahead(self.view, self.top, by)
            } else {
                self.stream_back(self.view, self.top, by)
            };
            self.cursor_into_view(h);
            self.moved = true;
            return;
        }
        let n = self.screen_lines().len();
        let last = n.saturating_sub(h);
        self.top = if down {
            (self.top + by).min(last)
        } else {
            self.top.saturating_sub(by).min(last)
        };
        let hi = (self.top + h - 1).min(n.saturating_sub(1));
        self.cur = self.cur.clamp(self.top.min(hi), hi);
        self.moved = true;
    }

    /// Easy mode's change buttons: the start of the next change or the one
    /// before.
    /// While the files read as one scroll, one past the last change goes on
    /// to the next file's first, and one before the first to the last of
    /// the file before.
    fn change_jump(&mut self, count: usize, forward: bool) {
        self.adrift = false;
        for _ in 0..count {
            let starts = self.change_starts(self.at);
            let next = if forward {
                starts.iter().find(|&&i| i > self.cur).copied()
            } else {
                starts.iter().rev().find(|&&i| i < self.cur).copied()
            };
            match next {
                Some(i) => self.cur = i,
                None => {
                    let mut found = None;
                    let mut k = self.at;
                    while found.is_none() {
                        k = match forward {
                            true if k + 1 < self.order.len() => k + 1,
                            false if k > 0 => k - 1,
                            _ => break,
                        };
                        let starts = self.change_starts(k);
                        found = if forward {
                            starts.first()
                        } else {
                            starts.last()
                        }
                        .map(|&i| (k, i));
                    }
                    match found {
                        Some((k, i)) => self.cross_to(k, i),
                        None => break,
                    }
                }
            }
        }
        self.col = 0;
        self.keep_cursor();
    }

    /// The screen lines a change starts at in the list's file `k`.
    fn change_starts(&mut self, k: usize) -> Vec<usize> {
        let lines = self.lines_of(k).to_vec();
        let sides = self
            .order
            .get(k)
            .and_then(|&i| self.entry(i))
            .and_then(|e| self.files.get(&e.key()));
        let rows = sides.map(|s| &s.rows);
        let changed: Vec<bool> = lines
            .iter()
            .map(|l| match (l, rows) {
                (Line::Pair { row, .. }, Some(rows)) => rows[*row].changes(),
                _ => false,
            })
            .collect();
        let starts: Vec<usize> = (0..lines.len())
            .filter(|&i| changed[i] && (i == 0 || !changed[i - 1]))
            .collect();
        // In the one scroll every file is a stop: one with no line marked
        // changed (added or deleted, shown on one side; binary; renamed
        // alone; empty) starts at its first line.
        if starts.is_empty() && !lines.is_empty() {
            return vec![0];
        }
        starts
    }

    fn open_fold(&mut self) {
        let cur = self.cur;
        let Some(Line::Fold { first, .. }) = self.screen_lines().get(cur).cloned() else {
            return;
        };
        if let Some(path) = self.current().map(Entry::key)
            && let Some(s) = self.files.get_mut(&path)
        {
            s.opened.insert(first);
        }
        self.lines.clear();
    }

    /// The fold the cursor's line was opened from, by its first row; none
    /// on a line in no fold, or a file that never folds.
    fn fold_at_cursor(&mut self) -> Option<usize> {
        let cur = self.cur;
        let Some(Line::Pair { row, .. }) = self.screen_lines().get(cur).cloned() else {
            return None;
        };
        let path = self.current().map(Entry::key)?;
        let s = self.files.get(&path)?;
        if s.alone.is_some() {
            return None;
        }
        // With every fold open, each fold the file has.
        let opened: HashSet<usize> = if s.all_open {
            sides::items(&s.rows, &HashSet::new(), false)
                .into_iter()
                .filter_map(|item| match item {
                    Item::Fold { first, .. } => Some(first),
                    Item::Row(_) => None,
                })
                .collect()
        } else {
            s.opened.clone()
        };
        let holds = |first: usize| {
            let mut others = opened.clone();
            others.remove(&first);
            sides::items(&s.rows, &others, false).into_iter().any(|item| {
                matches!(item, Item::Fold { first: f, count } if f == first && (f..f + count).contains(&row))
            })
        };
        opened.iter().copied().find(|f| holds(*f))
    }

    /// zc, za off a fold and the line menu's Close its fold: the fold the
    /// cursor's line was opened from closed again, the cursor on it; false
    /// when the line is in none.
    pub(super) fn close_fold(&mut self) -> bool {
        let Some(first) = self.fold_at_cursor() else {
            return false;
        };
        let Some(path) = self.current().map(Entry::key) else {
            return false;
        };
        let Some(s) = self.files.get_mut(&path) else {
            return false;
        };
        // With every fold open, each of the others stays open.
        if s.all_open {
            s.all_open = false;
            s.opened = sides::items(&s.rows, &HashSet::new(), false)
                .into_iter()
                .filter_map(|item| match item {
                    Item::Fold { first, .. } => Some(first),
                    Item::Row(_) => None,
                })
                .collect();
        }
        s.opened.remove(&first);
        self.lines.clear();
        if let Some(at) = self
            .screen_lines()
            .iter()
            .position(|l| matches!(l, Line::Fold { first: f, .. } if *f == first))
        {
            self.cur = at;
        }
        self.keep_cursor();
        true
    }

    fn all_folds(&mut self, open: bool) {
        if let Some(path) = self.current().map(Entry::key)
            && let Some(s) = self.files.get_mut(&path)
        {
            s.all_open = open;
            if !open {
                s.opened.clear();
            }
        }
        self.lines.clear();
        let n = self.screen_lines().len();
        self.cur = self.cur.min(n.saturating_sub(1));
        self.keep_cursor();
    }

    /// E: the list widened to fit its longest path, or narrowed again, to
    /// the width you gave it when you gave it one; the cursor kept on what
    /// it was on as the lines wrap anew.
    fn widen(&mut self) {
        // A wide list whose paths changed since (R listing a longer one)
        // fits them first.
        let refit = self.fit_width();
        if self.list_widened && self.list_width != refit {
            self.relay_out(refit);
            return;
        }
        // By the mode rather than the width shown, which the screen's
        // half may cap at the narrow width too.
        self.list_widened = !self.list_widened;
        let to = if self.list_widened {
            self.fit_width()
        } else {
            self.narrow_width()
        };
        self.relay_out(to);
    }

    // ── The path filter ─────────────────────────────────────────────────────

    /// A key while the path filter is typed: text narrows the list, the
    /// arrows move in it, Enter keeps the filter and gives the keys back to
    /// the list, Esc clears it.
    fn filter_key(&mut self, key: KeyEvent) -> Act {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.filtering = false;
                self.path_filter.clear();
                self.refilter();
            }
            KeyCode::Enter => self.filtering = false,
            _ if let Some(by) = Key::of_crossterm(&key).and_then(kit::nav::typing_rows) => {
                self.move_list(by)
            }
            KeyCode::Backspace => {
                self.path_filter.pop();
                self.refilter();
            }
            KeyCode::Char('u') if ctrl => {
                self.path_filter.clear();
                self.refilter();
            }
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.path_filter.push(c);
                self.refilter();
            }
            _ => return Act::Same,
        }
        Act::Redraw
    }

    /// The list narrowed to what the filter leaves, the cursor on its first
    /// file and that file shown.
    fn refilter(&mut self) {
        self.sort();
        self.list_top = 0;
        self.list_followed = None;
        self.moved = true;
        if self.order.is_empty() {
            self.at = 0;
            self.view = 0;
        } else {
            self.show_at(0);
        }
    }

    /// How many files the filter leaves of how many the list may show.
    fn filtered_count(&self) -> (usize, usize) {
        (self.order.len(), self.listable().len())
    }

    /// The rows over the list's scrolling ones: the filter's line, while it
    /// is typed or kept, pinned there so it shows wherever the list is.
    pub(super) fn list_pinned(&self) -> u16 {
        u16::from(self.filtering || !self.path_filter.is_empty())
    }

    /// How many of the list's rows show under what is pinned.
    pub(super) fn list_height(&self) -> usize {
        (self.diff_area().height - self.list_pinned().min(self.diff_area().height)) as usize
    }

    // ── The story ───────────────────────────────────────────────────────

    /// Why there is no story to move through, said.
    fn no_story(&mut self) {
        let text = if self.in_history {
            "A commit of the history has no story of its own.\nc goes back to the whole branch's."
                .to_string()
        } else if !self.opts.story {
            "No story for this diff: diff stories are off in Settings (diff_story).".to_string()
        } else if self.telling == Telling::Waiting {
            "The story is still being told.\nThe Story view shows it once it is.".to_string()
        } else {
            let why = match &self.telling {
                Telling::Untold(why) => why.clone(),
                _ => "it couldn't be told".into(),
            };
            format!("No story for this diff: {why}.\nThe list is in the kinds' order.")
        };
        self.say(text);
    }

    /// The list's rows: its heading, the spinner while the story is told,
    /// and the files in reading order, what isn't committed yet and the
    /// generated files each under a label of their own.
    fn list_rows(&self) -> Vec<ListRow> {
        let first = self
            .order
            .first()
            .and_then(|&i| self.entry(i))
            .map_or(Section::Committed, |e| e.section);
        let mut rows = vec![ListRow::Header(first)];
        if !self.entries().is_empty() {
            rows.extend([ListRow::Totals, ListRow::Blank]);
        }
        if self.telling == Telling::Waiting {
            rows.push(ListRow::Loading);
        }
        let cols = self.list_width.saturating_sub(2).max(8) as usize;
        if let Some((_, subject)) = &self.title {
            for line in switchboard_ui::draw::wrap(subject, cols) {
                rows.push(ListRow::Heading(line, StoryLook::Title));
            }
            rows.push(ListRow::Heading(
                "the menu steps the commits · c back".into(),
                StoryLook::Comment,
            ));
        }
        let apart = self.not_committed_apart();
        let generated = |k: usize| {
            self.order
                .get(k)
                .and_then(|&j| self.entry(j))
                .is_some_and(|e| self.is_generated(&e.path))
        };
        for (k, &i) in self.order.iter().enumerate() {
            let Some(e) = self.entry(i) else {
                continue;
            };
            let before = k
                .checked_sub(1)
                .and_then(|j| self.order.get(j))
                .and_then(|&j| self.entry(j));
            // A working tree's staged changes under a heading of their own.
            if e.section != first && k > 0 && before.map(|p| p.section) != Some(e.section) {
                rows.push(ListRow::Header(e.section));
            }
            // What only the working tree changes under a label of its own
            // in the needs tone, after the commits' files.
            if apart.contains(e.path.as_str())
                && !before.is_some_and(|p| apart.contains(p.path.as_str()))
            {
                if k > 0 {
                    rows.push(ListRow::Blank);
                }
                let files = self
                    .order
                    .iter()
                    .filter(|&&j| {
                        self.entry(j)
                            .is_some_and(|e| apart.contains(e.path.as_str()))
                    })
                    .count();
                rows.push(ListRow::Label(
                    NOT_COMMITTED.into(),
                    Tone::Needs,
                    Some(files),
                ));
            }
            // The generated files the order puts last under a label saying
            // so.
            if generated(k) && !(k > 0 && generated(k - 1)) {
                if k > 0 {
                    rows.push(ListRow::Blank);
                }
                rows.push(ListRow::Label(GENERATED_LAST.into(), Tone::Dim, None));
            }
            rows.push(ListRow::File(k));
        }
        rows
    }

    /// The files only the working tree changes, which the list puts last
    /// under "Not committed yet"; a file the commits change too stays
    /// among theirs, marked ●, and so does a generated file among the
    /// generated ones, last.
    pub(super) fn not_committed_apart(&self) -> HashSet<&str> {
        let Some(u) = self.change.as_ref().and_then(|c| c.uncommitted.as_ref()) else {
            return HashSet::new();
        };
        if self.title.is_some() {
            return HashSet::new();
        }
        let committed: HashSet<&str> = u
            .committed
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        u.dirty
            .iter()
            .map(String::as_str)
            .filter(|p| !committed.contains(p) && !self.is_generated(p))
            .collect()
    }

    /// The menu's next commit and the one before: in a commit of the
    /// history, the next commit or the one before; on the branch, its
    /// commits from the first, or from the last.
    fn step_commits(&mut self, step: i32) {
        if self.in_history {
            self.wants = Some(Wants::Step(step));
            return;
        }
        let Some(change) = &self.change else {
            return;
        };
        if change.working() {
            return self
                .say("These are the working tree's changes: there are no commits to go through.");
        }
        let commits = git::commits_between(&change.top, &change.left, &change.right);
        if commits.is_empty() {
            return self.say("No commits on this branch since its base.");
        }
        let at = if step > 0 { 0 } else { commits.len() - 1 };
        self.show_commit(commits, at);
    }

    // ── The branch's commits one at a time ─────────────────────────────────

    /// `c`: the branch's commits, oldest first, the first shown.
    fn open_history(&mut self) {
        let Some(change) = &self.change else {
            return;
        };
        if change.working() {
            return self
                .say("These are the working tree's changes: there are no commits to go through.");
        }
        let commits = git::commits_between(&change.top, &change.left, &change.right);
        self.open_commits(commits);
    }

    /// The history of these commits (as `open_history` reads them), the
    /// first shown.
    fn open_commits(&mut self, commits: Vec<(String, String)>) {
        if commits.is_empty() {
            return self.say("No commits on this branch since its base.");
        }
        self.show_commit(commits, 0);
    }

    /// A commit of the history shown: a diff of its own, which reads the
    /// commit's change off the screen's thread and tells no story (a
    /// commit is the branch's story a step at a time already).
    fn show_commit(&mut self, commits: Vec<(String, String)>, at: usize) {
        let Some((top, branch)) = self
            .change
            .as_ref()
            .map(|c| (c.top.clone(), c.branch.clone()))
        else {
            return;
        };
        let Some((hash, subject)) = commits.get(at).cloned() else {
            return;
        };
        self.histories += 1;
        let id = self.histories;
        let (tx, rx) = channel::<Msg>();
        let outer = self.tx.clone();
        std::thread::spawn(move || {
            for msg in rx {
                if outer.send(Msg::History(id, Box::new(msg))).is_err() {
                    break;
                }
            }
        });
        let opts = Options {
            story: false,
            haiku: false,
            ..self.opts
        };
        let mut app = App::new(opts, self.cols, self.rows, tx.clone());
        app.term = self.term;
        app.in_history = true;
        app.list_width = self.list_width;
        app.list_widened = self.list_widened;
        app.set_width = self.set_width;
        app.width_file = self.width_file.clone();
        app.resize_keys = self.resize_keys.clone();
        let short: String = hash.chars().take(7).collect();
        app.title = Some((
            format!(" Commit {} of {} · {short}", at + 1, commits.len()),
            subject,
        ));
        std::thread::spawn(move || {
            let read = git::read_commit(&top, &hash)
                .map(|c| (Box::new(Change { branch, ..c }), None))
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Loaded(read));
        });
        if let Some(mut old) = self.history.take() {
            old.app.stop();
        }
        self.history = Some(History {
            commits,
            at,
            id,
            app: Box::new(app),
        });
    }

    /// What a commit's diff asked for, after a key or a click there: the
    /// next commit or the one before, or back to the whole branch, as it
    /// is too when it would have closed.
    fn after_history(&mut self, act: Act) -> Act {
        // What a commit's Paste kept on the pane is told by this app's
        // tell_here, the one that runs, so the cursor's place is told
        // again after it.
        if let Some(told) = self.history.as_mut().and_then(|h| h.app.here_told.take()) {
            self.here_told = Some(told);
        }
        // A width the list was given in a commit's diff is the branch's
        // too; one the commit's diff only opened at, or E widened it to,
        // leaves the branch's list as it was.
        let given = self.history.as_mut().and_then(|h| {
            std::mem::take(&mut h.app.width_touched).then_some((
                h.app.set_width,
                h.app.list_widened,
                h.app.list_width,
            ))
        });
        // The default width asked for there is the branch's own default,
        // from its own paths.
        match given {
            // Its file already taken away there.
            Some((None, ..)) => self.default_width_here(),
            Some((set_width, widened, width)) => {
                self.set_width = set_width;
                self.list_widened = widened;
                self.relay_out(width);
            }
            None => {}
        }
        let Some(h) = &mut self.history else {
            return act;
        };
        match h.app.wants.take() {
            Some(Wants::Step(by)) => {
                let to = h.at as i64 + i64::from(by);
                if to >= 0 && (to as usize) < h.commits.len() {
                    let commits = std::mem::take(&mut h.commits);
                    self.show_commit(commits, to as usize);
                } else {
                    h.app.say(if by > 0 {
                        "This is the branch's last commit; c goes back to the whole branch."
                    } else {
                        "This is the branch's first commit; c goes back to the whole branch."
                    });
                }
                Act::Redraw
            }
            Some(Wants::Leave) => {
                self.leave_history();
                Act::Redraw
            }
            Some(Wants::Settings) => {
                self.toggle_settings();
                Act::Redraw
            }
            None if act == Act::Quit => {
                self.leave_history();
                Act::Redraw
            }
            None => act,
        }
    }

    /// Back to the whole branch, where it was.
    fn leave_history(&mut self) {
        if let Some(mut h) = self.history.take() {
            h.app.stop();
        }
    }

    // ── Copying ─────────────────────────────────────────────────────────────

    /// Puts text on the clipboard: through the terminal (OSC 52), which the
    /// multiplexer passes on, and the desktop's own outside it.
    fn clip(&mut self, text: &str) {
        self.out.extend_from_slice(
            format!("\x1b]52;c;{}\x07", util::base64(text.as_bytes())).as_bytes(),
        );
        if self.opts.clipboard && std::env::var_os("SWITCHBOARD").is_none() {
            let text = text.to_string();
            std::thread::spawn(move || {
                host().copy(&text);
            });
        }
    }

    /// Where the cursor is: the file, which side, and the lines, the first
    /// and the last of those selected (the cursor's alone with none). A
    /// selection ends once it is copied, as Vim's `y` leaves Visual mode.
    fn here(&mut self) -> Option<(String, bool, usize, usize)> {
        let entry = self.current()?.clone();
        let new_side = match self.focus {
            Focus::Old => false,
            Focus::New => true,
            Focus::List => self.main_side() == Focus::New,
        };
        let line = self.line_under(new_side).unwrap_or(1);
        self.list_visual = None;
        let (first, last) = match self.visual.take().filter(|_| self.focus != Focus::List) {
            Some(from) => {
                let other = self.line_at(new_side, from).unwrap_or(line);
                (line.min(other), line.max(other))
            }
            None => (line, line),
        };
        let path = if new_side {
            entry.path.clone()
        } else {
            entry.old().to_string()
        };
        Some((path, new_side, first, last))
    }

    fn copy_path(&mut self) {
        let Some((path, _, first, last)) = self.here() else {
            return self.say("No file here");
        };
        let text = format!("{path}:{}", span(first, last, ""));
        self.clip(&text);
        self.say(format!("Copied {text}"));
    }

    fn copy_link(&mut self) {
        let Some((path, new_side, first, last)) = self.here() else {
            return self.say("No file here");
        };
        let line = span(first, last, "L");
        let (Some(change), Some(entry)) = (&self.change, self.current()) else {
            return;
        };
        // The working tree's side of a file with changes not yet committed
        // has no line on GitHub to link to yet.
        if new_side && change.dirty(&entry.path) {
            let text = format!(
                "{} has uncommitted changes, so this side has no GitHub link yet",
                entry.path
            );
            return self.say(text);
        }
        let Some(repo) = git::github_repo(&change.top) else {
            return self.say("origin isn't on GitHub");
        };
        let (left, right) = change.sides(entry);
        let commit = change
            .commit_of(if new_side { &right } else { &left })
            .to_string();
        let text = format!("https://github.com/{repo}/blob/{commit}/{path}#L{line}");
        self.clip(&text);
        self.say(format!("Copied {text}"));
    }

    fn copy_story(&mut self) {
        let Some(story) = &self.story else {
            return self.say("No story told for this diff yet");
        };
        let read = match (&self.read, &self.change) {
            (Some(read), _) => read.clone(),
            (None, Some(change)) => git::Read::of(change),
            (None, None) => git::Read::default(),
        };
        let text = story::markdown(
            story,
            &read,
            self.shown_runs().map(|r| (r, self.head_now())),
        );
        let n = story.told();
        self.clip(&text);
        self.say(format!("Copied the story as Markdown, {n} chapters"));
    }

    /// Text pasted: into the path filter being typed, and nowhere else.
    pub fn paste(&mut self, text: &str) -> Act {
        // Pasted into the menu's search; nothing else is typed into under
        // the menu or the settings view.
        if self.menu.as_ref().is_some_and(|m| m.asks_habits()) {
            return Act::Same;
        }
        if self.menu.is_some() {
            return self.menu_paste(text);
        }
        if self.settings.is_some() {
            return Act::Same;
        }
        if let Some(h) = &mut self.history {
            let act = h.app.paste(text);
            return self.after_history(act);
        }
        if !self.filtering {
            return Act::Same;
        }
        self.path_filter.extend(
            text.chars()
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .filter(|c| !c.is_control()),
        );
        self.refilter();
        self.read_view();
        Act::Redraw
    }

    // ── The mouse ───────────────────────────────────────────────────────────

    pub fn mouse(&mut self, m: MouseEvent) -> Act {
        let act = self.mouse_taken(m);
        self.asked_after(act)
    }

    fn mouse_taken(&mut self, mut m: MouseEvent) -> Act {
        // A click comes between a bracket and the key after it.
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.habit = "";
        }
        // Where the mouse is on the screen, header and all, for the
        // pointer's shape (`shape_at`).
        self.mouse_at = Some((m.column, m.row));
        // A click anywhere closes Vim's search line, as Esc does, and
        // forgets a y waiting for its motion.
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.prompt = None;
            self.switching = None;
            self.drop_pending_yank();
        }
        // The header's row, alone, takes no click, and the row of buttons
        // under it its own; the rest is the diff's, counted from under
        // them.
        let lead = self.lead();
        if lead > 0 {
            // A drag or a release over them goes on as one at the diff's
            // first row, so a selection started under them ends.
            let held = matches!(m.kind, MouseEventKind::Drag(_) | MouseEventKind::Up(_));
            if m.row < lead && !held {
                let on_switcher = self.has_switcher() && m.row == self.switcher_row();
                if on_switcher || (self.has_buttons() && m.row == u16::from(self.has_header())) {
                    let act = self.bar_mouse(m);
                    self.read_view();
                    return act;
                }
                return Act::Same;
            }
            m.row = m.row.saturating_sub(lead);
        }
        let before = self.before_click(&m);
        let act = self.mouse_now(m);
        self.after(before);
        self.read_view();
        act
    }

    /// The rows over the diff: the header, alone, the row of buttons,
    /// and the view switcher.
    pub(super) fn lead(&self) -> u16 {
        u16::from(self.has_header())
            + u16::from(self.has_buttons())
            + u16::from(self.has_switcher())
    }

    /// The mouse on the row of buttons: the one under it lit, and pressed
    /// by a click.
    fn bar_mouse(&mut self, m: MouseEvent) -> Act {
        let hit = self
            .bar
            .iter()
            .find(|(_, r)| m.row == r.y && m.column >= r.x && m.column < r.right())
            .map(|(b, _)| *b);
        match m.kind {
            MouseEventKind::Moved => {
                if hit == self.hover {
                    return Act::Same;
                }
                self.hover = hit;
                Act::Redraw
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // A click ends typing the filter, the filter kept, as one
                // anywhere does.
                self.close_menu();
                self.filtering = false;
                let Some(button) = hit else {
                    return Act::Redraw;
                };
                let before = self.before_click(&m);
                let act = self.press(button);
                if !matches!(button, Button::Back | Button::Forward) {
                    self.after(before);
                }
                act
            }
            _ => Act::Same,
        }
    }

    /// The button drawn at a cell.
    fn hit(&self, x: u16, y: u16) -> Option<Button> {
        self.buttons
            .iter()
            .find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            .map(|(b, _)| *b)
    }

    /// Says the mouse pointer's shape for where the mouse is, when it has
    /// changed since it was last said (crates/ui/src/pointer.rs): in a
    /// pane to the workspace, which shows it over the pane, and alone as
    /// what to write to a terminal that takes it. Called once the screen
    /// is drawn and after the mouse, so the shape follows what is under
    /// the mouse now.
    pub fn point(&mut self) -> Vec<u8> {
        // Nobody to show it: nothing is looked up.
        if !self.opts.server && !self.opts.pointer {
            return Vec::new();
        }
        let Some(shape) = self.point_now() else {
            return Vec::new();
        };
        if self.opts.server {
            self.tell(shape.name());
        } else if self.opts.pointer {
            return shape.osc();
        }
        Vec::new()
    }

    /// Tells the workspace the shape over the diff's pane from a thread of
    /// its own, so the thread that draws and reads
    /// the keys never waits on the server; of several waiting, only the
    /// last is told.
    fn tell(&mut self, shape: &'static str) {
        let (tx, _) = self.pointer_tx.get_or_insert_with(|| {
            let (tx, rx) = channel::<Option<&'static str>>();
            let told = std::thread::spawn(move || {
                while let Ok(mut shape) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        shape = newer;
                    }
                    host().pointer(shape);
                }
            });
            (tx, told)
        });
        let _ = tx.send(Some(shape));
    }

    /// The shape to say now: the one under the mouse, when it differs from
    /// the one last said.
    fn point_now(&mut self) -> Option<Pointer> {
        let (x, y) = self.mouse_at?;
        let shape = self.shape_at(x, y);
        (self.pointer != Some(shape)).then(|| {
            self.pointer = Some(shape);
            shape
        })
    }

    /// The pointer's shape over a cell, by what a click there does
    /// (`mouse_now`): the hand over a button, the list's rows down to its
    /// last file (a click on a row over a file shows that file), a fold in
    /// the diff; the text beam over the diff's text and where a click
    /// types (the filter's line); the arrow over the
    /// rest, a scroll bar included, as the workspace's own have it.
    fn shape_at(&mut self, x: u16, mut y: u16) -> Pointer {
        // The header's row takes no click, the row of buttons its own; the
        // rest is counted from under them, as the mouse is (`mouse`).
        let lead = self.lead();
        if y < lead {
            let button = self
                .bar
                .iter()
                .any(|(_, r)| y == r.y && x >= r.x && x < r.right());
            return if button {
                Pointer::Hand
            } else {
                Pointer::Arrow
            };
        }
        y -= lead;
        // Nothing is read for it, as nothing is while the screen is drawn:
        // a file not read yet is no row of text, in a commit's diff of the
        // history too.
        let drawing = std::mem::replace(&mut self.drawing, true);
        let shape = self.shape_under_header(x, y);
        self.drawing = drawing;
        shape
    }

    fn shape_under_header(&mut self, x: u16, y: u16) -> Pointer {
        // The menu (m, a right click) and the settings view take every
        // click while they are up, over a commit's diff of the history too.
        if let Some(shape) = self.menu_pointer(x, y) {
            return shape;
        }
        if self.settings.is_some() {
            return if self.hit(x, y).is_some() {
                Pointer::Hand
            } else {
                Pointer::Arrow
            };
        }
        if let Some(h) = &mut self.history {
            // A commit's diff reads nothing for it either.
            let drawing = std::mem::replace(&mut h.app.drawing, true);
            let shape = h.app.shape_under_header(x, y);
            h.app.drawing = drawing;
            return shape;
        }
        // A scroll bar's thumb being dragged has the mouse until it is let
        // go, over the row's buttons too.
        if self.bar_drag.is_some() {
            return Pointer::Arrow;
        }
        // The row's buttons press wherever it is drawn, the change being
        // read and under the story's cover too; while a refreshed story is
        // told, whose place takes only closing, Close alone of its keys.
        let map_told =
            self.mode != Mode::Diff && !self.has_story_view() && self.telling == Telling::Waiting;
        if let Some(button) = self.hit(x, y) {
            let inert = map_told
                && matches!(button, Button::Bar(i) if self.bar_press(i) != Some(Press::Close));
            return if inert { Pointer::Arrow } else { Pointer::Hand };
        }
        // As a click: the cover, and a refreshed story still being told,
        // take nothing but the row's buttons.
        let waiting = self.cover.is_some() && self.telling == Telling::Waiting;
        // With nothing to show, or the change unread, a click anywhere
        // closes the diff, as any key does.
        if self.failed.is_some() || self.nothing.is_some() {
            return Pointer::Hand;
        }
        if self.bar_drag.is_some() || self.loading.is_some() || waiting || map_told {
            return Pointer::Arrow;
        }
        // The Story view: a hand over an entry of the outline, and a line of
        // the column that does something, which a click takes; the text's shape over the rest of the column.
        if self.hit_at(x, y).is_some() {
            return Pointer::Hand;
        }
        if self.on_story() {
            return if x > self.list_cols() && y < self.diff_area().bottom() {
                Pointer::Text
            } else {
                Pointer::Arrow
            };
        }
        if self.over_scroll_bar(x, y) {
            return Pointer::Arrow;
        }
        let area = self.diff_area();
        if y >= area.bottom() {
            return Pointer::Arrow;
        }
        if x < self.list_cols() {
            let pinned = self.list_pinned();
            if y < pinned {
                return Pointer::Text;
            }
            // A click shows the file at the row or the next one under it,
            // so every row down to the last file is pressed; those under
            // it are not.
            let from = self.list_top + (y - pinned) as usize;
            let pressed = self.list_drawn.1.is_some_and(|files| from < files);
            return if pressed {
                Pointer::Hand
            } else {
                Pointer::Arrow
            };
        }
        // Where the diff's rows start, as last drawn: the heading over them
        // (a chapter's why) isn't laid out again.
        let Some(body) = self.body_top else {
            return Pointer::Arrow;
        };
        // The rule beside the list is the diff's body to a click.
        if y < body || self.order.is_empty() {
            return Pointer::Arrow;
        }
        let row = (y - body) as usize;
        // A rule or a bar between two files of the scroll is no text.
        let view = if self.view < self.order.len() {
            self.view
        } else {
            self.at
        };
        let (k, t) = self.stream_ahead(view, self.top, row);
        let on_a_line = self.view == view && self.rows_from_view(k, t) == Some(row);
        let line = self.lines_of(k).get(t).filter(|_| on_a_line).cloned();
        match line {
            // A fold opens.
            Some(Line::Fold { .. }) => Pointer::Hand,
            Some(_) => Pointer::Text,
            None => Pointer::Arrow,
        }
    }

    fn mouse_now(&mut self, m: MouseEvent) -> Act {
        // A click waits out the question's first moment as keys do.
        if self.question_settling() {
            return Act::Same;
        }
        // The wheel over the question chooses nothing in it, and a hover
        // only lights an option (`question_key`), so an Enter pressed to
        // read on stays No; a click still answers.
        let asks = self.menu.as_ref().is_some_and(|m| m.asks_habits());
        if asks
            && matches!(
                m.kind,
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
            )
        {
            return Act::Same;
        }
        if self.menu.is_some() {
            return self.menu_mouse(m);
        }
        if self.settings.is_some() {
            let hit = self.hit(m.column, m.row);
            if matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)) {
                if hit == self.hover {
                    return Act::Same;
                }
                self.hover = hit;
                return Act::Redraw;
            }
            // A press closes a message; its release leaves the one the
            // press may have said (why a setting couldn't be written).
            let pressed = matches!(m.kind, MouseEventKind::Down(_));
            let closed = pressed && self.message.take().is_some();
            return match self.settings_mouse(m, hit) {
                Act::Same if closed => Act::Redraw,
                act => act,
            };
        }
        if let Some(h) = &mut self.history {
            let act = h.app.mouse(m);
            return self.after_history(act);
        }
        let (x, y) = (m.column, m.row);
        let hit = self.hit(x, y);
        match m.kind {
            MouseEventKind::Drag(MouseButton::Left) if self.bar_drag.is_some() => {
                let Some((bar, from, grab)) = self.bar_drag else {
                    return Act::Same;
                };
                let row = y.saturating_sub(from) as usize;
                self.scroll_bar_to(bar, row, Some(grab));
                return Act::Redraw;
            }
            MouseEventKind::Up(MouseButton::Left) if self.bar_drag.is_some() => {
                self.bar_drag = None;
                return Act::Same;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.edge_drag.is_some() => {
                return self.drag_edge(x);
            }
            MouseEventKind::Up(MouseButton::Left) if self.edge_drag.is_some() => {
                return self.release_edge(Some((x, y)));
            }
            MouseEventKind::Drag(MouseButton::Left) if self.pressed.is_some() => {
                return self.drag_select(x, y);
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let open = self.open_on_up.take().filter(|_| self.selection.is_none());
                let act = self.release_select();
                return match open {
                    Some(hit) => {
                        self.story_release(hit, self.up_at);
                        Act::Redraw
                    }
                    None => act,
                };
            }
            MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                let lit = self.hit_at(x, y);
                let edge = hit.is_none() && self.on_edge(x, y);
                if hit == self.hover && lit == self.lit && edge == self.edge_hover {
                    return Act::Same;
                }
                self.hover = hit;
                self.lit = lit;
                self.edge_hover = edge;
                return Act::Redraw;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            // The place of a refreshed story still being told takes no wheel.
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
                if self.mode != Mode::Diff
                    && !self.has_story_view()
                    && self.telling == Telling::Waiting =>
            {
                return Act::Same;
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = m.kind == MouseEventKind::ScrollDown;
                // Over the Story view, the outline moves and the column scrolls.
                if self.on_story() {
                    self.story_wheel(x, down);
                    return Act::Redraw;
                }
                if x < self.list_cols() {
                    // The list alone moves; the cursor stays on its file.
                    // Reading the list: a story arriving keeps it.
                    self.moved = true;
                    self.list_top = if down {
                        self.list_top + 3
                    } else {
                        self.list_top.saturating_sub(3)
                    };
                } else {
                    self.scroll_diff(3, down);
                }
                return Act::Redraw;
            }
            // A right click opens the menu of what is under it, beside it.
            MouseEventKind::Down(MouseButton::Right) => {
                let map_told = self.mode != Mode::Diff
                    && !self.has_story_view()
                    && self.telling == Telling::Waiting;
                let shown = self.failed.is_none()
                    && self.nothing.is_none()
                    && self.loading.is_none()
                    && !map_told
                    && !(self.cover.is_some() && self.telling == Telling::Waiting);
                if !shown {
                    return Act::Same;
                }
                self.message = None;
                self.filtering = false;
                self.right_click(x, y);
                return Act::Redraw;
            }
            _ => return Act::Same,
        }
        // A click closes a message and goes on to do what it does; but on
        // a scroll bar, which scrolls under a selection, it ends what was
        // selected.
        self.pressed = None;
        let closed = self.message.take().is_some();
        // A click anywhere but the filter's line ends typing in it, the
        // filter kept, so a button's keys or a click in the diff act as
        // they would; one on that line types into it again.
        let pinned = self.list_pinned();
        let typing = std::mem::take(&mut self.filtering);
        // The Settings button, wherever the row is drawn: with nothing to
        // show, while the change is read and under the story's cover.
        if hit == Some(Button::Settings) {
            return self.press(Button::Settings);
        }
        if self.failed.is_some() || self.nothing.is_some() {
            return Act::Quit;
        }
        // The cover, and the place of a refreshed story still being told,
        // take no click but the row's buttons: nothing out of sight is chosen.
        let map_told =
            self.mode != Mode::Diff && !self.has_story_view() && self.telling == Telling::Waiting;
        if self.loading.is_some()
            || (self.cover.is_some() && self.telling == Telling::Waiting)
            || map_told
        {
            // A button of the row drawn there presses its keys, which do
            // there what they do from the keyboard: Close closes.
            if let Some(button @ Button::Bar(_)) = hit {
                return self.press(button);
            }
            return if closed { Act::Redraw } else { Act::Same };
        }
        if let Some(button) = hit {
            self.selection = None;
            self.visual = None;
            self.list_visual = None;
            return self.press(button);
        }
        // A press on the list's edge takes it: the drag after it sets the
        // list's width (width.rs).
        if self.on_edge(x, y) {
            return self.press_edge(x);
        }
        // A press on something of the Story view does what it does, and a
        // drag from it still selects its text.
        if let Some(hit) = self.hit_at(x, y) {
            self.selection = None;
            self.pressed = Some((x, y));
            self.up_at = (x, y);
            return self.story_press(hit);
        }
        // Nothing else of the Story view takes a click but the pane it is
        // in, which takes the keys.
        if self.on_story() && self.on_scroll_bar(x, y).is_none() {
            let column = self.column_rect();
            if y < self.diff_area().bottom() {
                self.focus = if x < self.list_cols() {
                    Focus::List
                } else {
                    Focus::New
                };
            }
            // A line of the column with nothing to do takes the cursor,
            // and the page it is in is read, as a line that does does.
            if self.focus != Focus::List && y >= column.y && y < column.bottom() {
                self.click_reading_row((y - column.y) as usize, x);
            }
            // The outline taking the keys ends the column's selection.
            self.read_if_reading();
            self.selection = None;
            self.pressed = Some((x, y));
            return Act::Redraw;
        }
        if let Some((bar, row)) = self.on_scroll_bar(x, y) {
            // The press focuses the side its bar is on, as a press there does.
            match bar {
                BarDrag::List => self.focus = Focus::List,
                BarDrag::Diff if self.focus == Focus::List => self.focus = self.main_side(),
                BarDrag::Story => self.focus = Focus::New,
                BarDrag::Diff => {}
            }
            // The drag goes on from where the press left it, the diff's real
            // end included, which reading files on the way can move.
            self.scroll_bar_to(bar, row, None);
            let top = self.bar_top(bar);
            self.bar_drag = Some((bar, y - row as u16, (row, top)));
            return Act::Redraw;
        }
        let selected =
            self.selection.is_some() || self.visual.is_some() || self.list_visual.is_some();
        self.selection = None;
        self.visual = None;
        self.list_visual = None;
        // A drag from here selects; a second press on the cell selects its
        // word and a third its line, in place of what a click does.
        self.pressed = Some((x, y));
        let clicks = self.count_click(x, y);
        if clicks > 1 && self.select_unit(x, y, clicks == 3) {
            return Act::Redraw;
        }
        if y >= self.diff_area().bottom() {
            // Drawn again when the click closed a message, ended a
            // selection or the filter's typing, so they are gone from the
            // screen too.
            return if closed || selected || typing {
                Act::Redraw
            } else {
                Act::Same
            };
        }
        if x < self.list_cols() {
            self.focus = Focus::List;
            if y < pinned {
                self.filtering = true;
                return Act::Redraw;
            }
            if let Some(k) = self.list_file_at(y) {
                self.moved = true;
                self.show_at(k);
            }
            return Act::Redraw;
        }
        if self.click_diff_line(x, y) && self.on_fold() {
            self.open_fold();
        }
        Act::Redraw
    }

    /// The file of the list a click on row `y` shows: the one on it, or
    /// the next one under it.
    fn list_file_at(&mut self, y: u16) -> Option<usize> {
        let pinned = self.list_pinned();
        let at = self.list_top + y.checked_sub(pinned)? as usize;
        let rows = self.list_rows();
        rows.get(at..)?.iter().find_map(|r| match r {
            ListRow::File(k) => Some(*k),
            _ => None,
        })
    }

    /// The side's line of the diff on row `y`: its file and screen line,
    /// none on a row where that side shows no line (a fold, the gap
    /// facing the other side's line, a rule between two files).
    fn side_line_at(&mut self, y: u16, new_side: bool) -> Option<(usize, usize)> {
        let (k, t) = self.diff_line_at(y)?;
        let text = matches!(self.lines_of(k).get(t), Some(Line::Pair { old, new, .. })
            if matches!(if new_side { new } else { old }, Cell::Text { .. }));
        text.then_some((k, t))
    }

    /// The file of the list on row `y` itself, none on a row that isn't
    /// one (a heading, a label, a blank).
    fn list_file_on(&mut self, y: u16) -> Option<usize> {
        let pinned = self.list_pinned();
        let at = self.list_top + y.checked_sub(pinned)? as usize;
        match self.list_rows().get(at)? {
            ListRow::File(k) => Some(*k),
            _ => None,
        }
    }

    /// The file and screen line of the diff on row `y`, while the files
    /// read as one scroll; none on a rule or a bar between them.
    fn diff_line_at(&mut self, y: u16) -> Option<(usize, usize)> {
        let area = self.diff_area();
        let body = area.y + self.head_height() as u16;
        if y < body || y >= area.bottom() || self.order.is_empty() {
            return None;
        }
        self.fix_view();
        let row = (y - body) as usize;
        let (k, t) = self.stream_ahead(self.view, self.top, row);
        let on_a_line = self.rows_from_view(k, t) == Some(row) && t < self.lines_of(k).len();
        on_a_line.then_some((k, t))
    }

    /// A click in the diff's body: the cursor on the line clicked, in the
    /// file it is of, and the side clicked takes the keys. False off the
    /// body, and on a rule or a bar between two files, which does nothing.
    fn click_diff_line(&mut self, x: u16, y: u16) -> bool {
        let area = self.diff_area();
        let body = area.y + self.head_height() as u16;
        if y < body || y >= area.bottom() {
            return false;
        }
        // While the files read as one scroll, the file clicked in is
        // shown; a click on a rule or a bar between them does nothing.
        if !self.order.is_empty() {
            let Some((k, t)) = self.diff_line_at(y) else {
                return false;
            };
            self.adrift = false;
            if k != self.at {
                self.cross_to(k, t);
            }
            self.cur = t;
        }
        let (ow, _) = self.side_widths();
        self.focus = if ow > 0 && x < area.x + ow {
            Focus::Old
        } else {
            self.main_side()
        };
        let side_x = if self.focus == Focus::Old {
            area.x
        } else {
            area.x + if ow > 0 { ow + 1 } else { 0 }
        };
        let (ow, nw) = self.side_widths();
        let side_w = if self.focus == Focus::Old { ow } else { nw };
        let gutter = self
            .current()
            .and_then(|e| self.files.get(&e.key()))
            .map_or(0, |s| s.gutter(side_w as usize));
        self.col = (x.saturating_sub(side_x) as usize).saturating_sub(gutter);
        true
    }

    /// A right click: the menu of what it lands on, beside it. On what a
    /// drag or `v` selected, copying it and pasting it into Claude's
    /// prompt; on a line of the column or a side, that line's menu, as
    /// Enter opens it; on an entry of the outline or a file of the list,
    /// chosen, the view's menu with what it holds for it (its test);
    /// elsewhere the view's menu.
    fn right_click(&mut self, x: u16, y: u16) {
        self.switching = None;
        if self.on_selection(x, y) {
            return self.open_selection_menu(Some((x, y)));
        }
        self.selection = None;
        self.visual = None;
        self.list_visual = None;
        self.reader.visual = None;
        let near = Some((x, y));
        if self.on_story() {
            let column = self.column_rect();
            match self.hit_at(x, y) {
                Some(reading::Hit::Item(i)) => {
                    self.focus = Focus::List;
                    if i != self.reader.item {
                        self.choose_item(i);
                    }
                }
                _ if x > self.list_cols() && y >= column.y && y < column.bottom() => {
                    self.focus = Focus::New;
                    self.click_reading_row((y - column.y) as usize, x);
                    self.read_if_reading();
                    return self.line_menu(near);
                }
                _ => {}
            }
            self.read_if_reading();
            return self.open_menu(near);
        }
        if x < self.list_cols() && y < self.diff_area().bottom() {
            if let Some(k) = self.list_file_at(y) {
                self.focus = Focus::List;
                self.moved = true;
                self.show_at(k);
            }
            return self.open_menu(near);
        }
        if self.click_diff_line(x, y) && self.focus != Focus::List {
            return self.line_menu(near);
        }
        self.open_menu(near)
    }

    /// Enter's menu of the line under the cursor in the column or a side;
    /// the view's menu on a line that has none (a habit's place opens, a
    /// fold opens with Enter).
    fn line_menu(&mut self, near: Option<(u16, u16)>) {
        if self.on_story() {
            match self.row_at_cur().map(|r| r.does) {
                Some(reading::Does::Images { run, pair }) => {
                    self.open_images_menu(run, pair, near);
                }
                Some(target @ (reading::Does::File { .. } | reading::Does::Change { .. })) => {
                    self.reader.target = Some(target);
                    self.open_line_menu(near);
                }
                _ => self.open_menu(near),
            }
            return;
        }
        let cur = self.cur;
        match self.screen_lines().get(cur) {
            Some(Line::Pair { .. }) => self.open_side_menu(near),
            _ => self.open_menu(near),
        }
    }

    /// Whether the cursor is on a fold of a side.
    fn on_fold(&mut self) -> bool {
        let cur = self.cur;
        matches!(self.screen_lines().get(cur), Some(Line::Fold { .. }))
    }

    /// What easy mode's `i`th button does, as the row is drawn.
    fn bar_press(&self, i: usize) -> Option<Press> {
        BUTTONS.get(i).map(|(_, p)| *p)
    }

    /// A button pressed, as its keys would be.
    fn press(&mut self, button: Button) -> Act {
        // A button does its own work, never finishing a pair, a count or
        // a copy made before the click.
        self.pending = None;
        self.count = None;
        match button {
            Button::Back | Button::Forward => {
                self.settings = None;
                self.go_along(button == Button::Forward);
                return Act::Redraw;
            }
            Button::Bar(i) => {
                let Some(press) = self.bar_press(i) else {
                    return Act::Redraw;
                };
                // Over the settings view, a button goes back to the diff
                // and does its work there; Close only closes the view.
                let over_view = self.settings.take().is_some();
                if over_view && press == Press::Close {
                    return Act::Redraw;
                }
                return self.press_bar(press);
            }
            Button::Settings => self.toggle_settings(),
            Button::Option(_) => {}
            Button::Mode(mode) => {
                self.settings = None;
                self.switching = None;
                self.choose_mode(mode);
            }
            Button::ViewStep(forward) => {
                self.settings = None;
                self.step_view(if forward { 1 } else { -1 });
            }
        }
        Act::Redraw
    }

    /// What a button of the row does, from the file list: on a commit's
    /// diff of the history while one is open, which takes it as its own,
    /// typing in its filter ended, the filter kept, as a click ends it
    /// here.
    fn press_bar(&mut self, press: Press) -> Act {
        if let Some(h) = &mut self.history {
            h.app.pending = None;
            h.app.count = None;
            h.app.filtering = false;
            let act = h.app.press_bar(press);
            return self.after_history(act);
        }
        self.filtering = false;
        self.focus = Focus::List;
        match press {
            // In the Story view the change buttons step the chapters.
            Press::ChangeBefore | Press::ChangeAfter if self.on_story() => {
                let step = if press == Press::ChangeAfter { 1 } else { -1 };
                self.trail_jump_moved(|app| app.chapter_step(step));
                self.read_if_reading();
            }
            // A click's own check (bar_mouse) and a key's (key) keep these
            // on the trail.
            Press::ChangeBefore => self.change_jump(1, false),
            Press::ChangeAfter => self.change_jump(1, true),
            Press::Widen => self.widen(),
            Press::CopyLink if self.on_story() => self.say(
                "A link to a line is the Diff view's to copy: Enter on the change, Show it in Diff, then Copy link.",
            ),
            Press::CopyLink => self.copy_link(),
            Press::Refresh => self.refresh(),
            Press::Close => return Act::Quit,
        }
        Act::Redraw
    }
}

/// The step `key` is in one of the diff's lists, as in every list
/// (`kit::nav`), but `g`, which starts a pair here (`gg` the top), and
/// C-n and C-p, since the palette's commands press C-\ C-n first.
fn nav(key: &KeyEvent) -> Option<Move> {
    use switchboard_ui::input::KeyCode as K;
    Key::of_crossterm(key)
        .filter(|k| !k.mods.ctrl && k.code != K::Char('g'))
        .and_then(kit::nav::step)
}

/// The side an M-arrow moves to (h, j, k or l), for an arrow with Alt
/// alone.
fn alt_arrow(key: &KeyEvent) -> Option<char> {
    if key.modifiers != KeyModifiers::ALT {
        return None;
    }
    match key.code {
        KeyCode::Left => Some('h'),
        KeyCode::Down => Some('j'),
        KeyCode::Up => Some('k'),
        KeyCode::Right => Some('l'),
        _ => None,
    }
}

/// In a change running to the working tree, the files it lists with
/// changes not yet committed, and those its commits change, each in the
/// kinds' order, then A to Z (diffview.lua's `look_uncommitted`); none in
/// any other change.
pub fn uncommitted_orders(change: &Change) -> (Vec<String>, Vec<String>) {
    let Some(u) = &change.uncommitted else {
        return (Vec::new(), Vec::new());
    };
    let none = HashMap::new();
    let made = |p: &str| change.generated(p);
    let listed: HashSet<&str> = change.entries.iter().map(|e| e.path.as_str()).collect();
    let in_order = |paths: Vec<&String>| -> Vec<String> {
        let mut kept: Vec<String> = paths
            .into_iter()
            .filter(|p| listed.contains(p.as_str()))
            .cloned()
            .collect();
        kept.sort_by(|a, b| order::reading_order(a, b, &none, &made));
        kept.dedup();
        kept
    };
    (
        in_order(u.dirty.iter().collect()),
        in_order(u.committed.entries.iter().map(|e| &e.path).collect()),
    )
}

/// Lines as the menu's copies of a place name them: one line alone, else the first and
/// the last, the last after `mark` (GitHub's `#L12-L20`).
fn span(first: usize, last: usize, mark: &str) -> String {
    if last > first {
        format!("{first}-{mark}{last}")
    } else {
        first.to_string()
    }
}

// ── Running it ──────────────────────────────────────────────────────────────

/// Reads the change in `dir` off the screen's thread: the base kept for
/// the branch's commit, else asked for and fetched (said on the screen
/// meanwhile), then the change against it, to the working tree; with
/// nothing to show, says so (`Change::nothing_to_show`) rather than give an empty diff.
fn load(dir: PathBuf, base: Option<String>, working: bool, tx: Sender<Msg>) {
    let result = (|| -> Result<(Box<Change>, Option<String>), String> {
        let facts = git::facts(&dir).map_err(|e| e.to_string())?;
        if working {
            let mut change = git::read_working(&facts.top).map_err(|e| e.to_string())?;
            change.branch = git::branch_of(&facts.git_dir);
            return Ok((Box::new(change), None));
        }
        let mut said = None;
        let (base, why) = match base {
            Some(b) => (b, git::Why::Named),
            None => match git::cached_for_opening(&dir) {
                Some(kept) => kept,
                None => {
                    let _ = tx.send(Msg::Loading("Fetching the base branch...".into()));
                    let Some(found) = git::fetch_base(&dir) else {
                        return Err("Couldn't work out the branch's base".into());
                    };
                    if !found.fetched {
                        said = Some(format!(
                            "Could not fetch {}; comparing with it as last fetched.",
                            found.base
                        ));
                    }
                    (found.base, found.why)
                }
            },
        };
        let mut change = git::read_to_work_tree(&facts.top, &base).map_err(|e| e.to_string())?;
        change.why = why;
        change.branch = git::branch_of(&facts.git_dir);
        Ok((Box::new(change), said))
    })();
    let nothing = result
        .as_ref()
        .ok()
        .and_then(|(change, said)| Some((change.nothing_to_show()?, said)));
    let msg = match nothing {
        Some((text, Some(said))) => Msg::Nothing(format!("{text}\n\n{said}")),
        Some((text, None)) => Msg::Nothing(text),
        None => Msg::Loaded(result),
    };
    let _ = tx.send(msg);
}

/// The terminal as the diff wants it while it runs, and put back however
/// it ends: raw, on the alternate screen, clicks, drags and the wheel
/// reported, and every movement too with the hover on; text pasted
/// bracketed, so a paste into the filter or the menu's search arrives
/// whole; and keys told apart (the kitty keyboard protocol's flag 1, which
/// crossterm reads), as Neovim asked for them. In a pane the workspace sends keys so only while the diff
/// asks.
struct Term {
    /// Whether the diff set the mouse pointer's shape, so the terminal's
    /// text beam is put back, as the workspace's client puts it back.
    pointer: bool,
}

impl Term {
    fn enter(pointer: bool) -> io::Result<Term> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        out.write_all(
            b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[>1u\x1b[?1003h",
        )?;
        out.flush()?;
        Ok(Term { pointer })
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        let mut out = io::stdout();
        if self.pointer {
            let _ = out.write_all(&Pointer::Text.osc());
        }
        let _ = out.write_all(
            b"\x1b[<u\x1b[?2004l\x1b[?1003l\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[0m\x1b[?25h\x1b[?1049l",
        );
        let _ = out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// Set by SIGHUP or SIGTERM: the program ends at the next turn of its loop.
static ENDED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    ENDED.store(true, Ordering::Relaxed);
}

/// Runs the diff on this terminal until it is closed: the change in `dir`
/// against `base` (worked out as M-d does when `None`), or with `working`
/// the working tree's changes.
pub fn run(
    dir: PathBuf,
    base: Option<String>,
    working: bool,
    resize_keys: Vec<ResizeKey>,
    several: bool,
) -> ExitCode {
    let (cols, rows) = terminal::size().unwrap_or((80, 24));
    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = channel();
    let opts = Options::read();
    let mut app = App::new(opts, cols, rows, tx.clone());
    app.round = host().draws("round");
    app.several = several && opts.server;
    app.keep_width_in(width::kept_file());
    app.watch_head();
    app.watch_runs();
    // In a pane, only the keys the workspace named (none when keys.json
    // binds none, or for a diff typed there by hand, whose keys the
    // workspace keeps); alone, its defaults.
    if opts.server || !resize_keys.is_empty() {
        app.resize_keys = resize_keys;
    }
    {
        let tx = tx.clone();
        std::thread::spawn(move || load(dir, base, working, tx));
    }
    // The pane closed under it (M-w), or the server ending: the loop ends
    // as it does on q, so the ask under way and its partial file go too.
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: a handler that only stores to an atomic.
        unsafe {
            libc::signal(signal, on_signal as *const () as libc::sighandler_t);
        }
    }
    // Every movement with the hover on: the menu (m, a right click) lights
    // its option under the mouse, whatever else is on, and the pointer's
    // shape follows what is under it.
    let mut term = match Term::enter(opts.pointer) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("switchboard diff: can't take the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The workspace passes the pane resize keys on only to a pane marked
    // with the keys it takes (width.rs), which a diff from an older build
    // never is.
    if opts.server {
        let keys = format!("keys:{}", width::notations(&app.resize_keys));
        let _ = host().command(&["set", "@resize_keys", &keys]);
    }
    // The terminal's colours: its background for the tints and for the
    // `system` theme, which Neovim followed through Ghostty's, its text's
    // for the faint words and the buttons.
    let (colors, _) = switchboard_ui::terminal::ask(ASK_WAIT);
    if let Some(light) = colors.light() {
        switchboard_ui::theme::set_system(light);
    }
    app.opts.light = Options::read().light;
    app.term = colors;
    let mut screen = Screen::default();
    let mut dirty = true;
    let mut point = false;
    let mut last_tick = Instant::now();
    let mut reread = Instant::now();
    while !ENDED.load(Ordering::Relaxed) {
        while let Ok(msg) = rx.try_recv() {
            app.event(msg);
            dirty = true;
        }
        if app.closed() {
            break;
        }
        if last_tick.elapsed() >= Duration::from_millis(100) {
            last_tick = Instant::now();
            if app.tick() {
                dirty = true;
            }
        }
        if dirty {
            let (cols, rows) = terminal::size().unwrap_or((cols, rows));
            let mut buf = ratatui::buffer::Buffer::empty(Rect::new(0, 0, cols, rows));
            let cursor = app.draw(&mut buf);
            let mut bytes = screen.render(&buf, cursor);
            bytes.append(&mut app.out);
            let mut out = io::stdout().lock();
            let _ = out.write_all(&bytes);
            let _ = out.flush();
            dirty = false;
            point = true;
            // What the cursor is on, for M-c, once the screen shows it.
            app.tell_here();
        }
        // The pointer's shape, once what is under the mouse is drawn.
        if std::mem::take(&mut point) {
            let shape = app.point();
            if !shape.is_empty() {
                let mut out = io::stdout().lock();
                let _ = out.write_all(&shape);
                let _ = out.flush();
            }
        }
        // Alone, the settings read anew each hour, so one changed since
        // (by hand) is followed.
        if opts.alone && reread.elapsed() >= Duration::from_secs(3600) {
            reread = Instant::now();
            crate::host::reread_settings();
            let before = app.opts;
            app.opts = app.opts.read_again();
            app.settings_changed(before);
            if app.opts != before {
                dirty = true;
            }
        }
        // What M-p asked of the diff in front (palette.rs).
        match app.answer_palette() {
            Some(Act::Quit) => break,
            Some(_) => dirty = true,
            None => {}
        }
        let act = match event::poll(Duration::from_millis(50)) {
            Ok(true) => match event::read() {
                Ok(TermEvent::Key(key)) => app.key(key),
                Ok(TermEvent::Mouse(m)) => {
                    point = true;
                    app.mouse(m)
                }
                Ok(TermEvent::Paste(text)) => app.paste(&text),
                Ok(TermEvent::Resize(c, r)) => {
                    app.resize(c, r);
                    screen.invalidate();
                    Act::Redraw
                }
                Ok(_) => Act::Same,
                Err(_) => Act::Quit,
            },
            Ok(false) => Act::Same,
            Err(_) => Act::Quit,
        };
        match act {
            Act::Quit => break,
            Act::Redraw => dirty = true,
            Act::Same => {}
        }
    }
    app.stop();
    // Nothing for M-c to paste once the diff has gone.
    if opts.server {
        host().here(None, true);
    }
    // The terminal's beam is put back only when the diff changed it.
    term.pointer = app.opts.pointer && app.pointer.is_some();
    if opts.server {
        let _ = host().command(&["set", "-u", "@resize_keys"]);
    }
    drop(term);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;
    use std::path::Path;
    use switchboard_ui::kit::Surface;

    pub(super) fn opts() -> Options {
        Options {
            story: true,
            easy: false,
            key_help: true,
            light: false,
            haiku: false,
            server: false,
            clipboard: false,
            alone: false,
            keep: false,
            pointer: false,
            side_by_side: true,
        }
    }

    pub(super) fn entry(path: &str, status: char, additions: usize, deletions: usize) -> Entry {
        Entry {
            path: path.into(),
            old_path: None,
            status,
            additions,
            deletions,
            binary: false,
            section: Section::Committed,
        }
    }

    /// A change of three files: a README line changed, a function's body
    /// changed, and a file added, with their texts on each side.
    pub(super) fn app() -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let header = |p: &str| format!("diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n");
        let diff = format!(
            "{}@@ -1,2 +1,2 @@\n # Title\n-Old words here.\n+New words here.\n{}@@ -1,3 +1,3 @@\n function f() {{\n-  return 1;\n+  return 2;\n }}\n{}@@ -0,0 +1 @@\n+export const x = 1;\n",
            header("README.md"),
            header("src/a.js"),
            header("src/new.js"),
        );
        app.give_text("L", "README.md", Some("# Title\nOld words here.\n".into()));
        app.give_text("R", "README.md", Some("# Title\nNew words here.\n".into()));
        app.give_text(
            "L",
            "src/a.js",
            Some("function f() {\n  return 1;\n}\n".into()),
        );
        app.give_text(
            "R",
            "src/a.js",
            Some("function f() {\n  return 2;\n}\n".into()),
        );
        app.give_text("R", "src/new.js", Some("export const x = 1;\n".into()));
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: vec![
                entry("src/a.js", 'M', 1, 1),
                entry("README.md", 'M', 1, 1),
                entry("src/new.js", 'A', 1, 0),
            ],
            diff,
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        app
    }

    pub(super) fn draw(app: &mut App) -> Buffer {
        // The whole screen: the diff, under its header when it runs alone.
        let rows = app.rows + app.lead();
        let mut buf = Buffer::empty(Rect::new(0, 0, app.cols, rows));
        app.draw(&mut buf);
        buf
    }

    pub(super) fn screen(app: &mut App) -> Vec<String> {
        let buf = draw(app);
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    pub(super) fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    /// The menu (S-F10) opened and its option `label` taken.
    pub(super) fn choose(app: &mut App, label: &str) {
        app.key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT));
        for _ in 0..40 {
            if screen(app)
                .iter()
                .any(|l| l.contains('›') && l.contains(label))
            {
                app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                return;
            }
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        panic!("no {label} in the menu: {:?}", screen(app));
    }

    /// From a side of the diff, Esc to the list, `keys` moving there,
    /// and `l` back into the side, as ]f and [f once did.
    fn by_list(app: &mut App, keys: &str) {
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        press(app, keys);
        press(app, "l");
    }

    /// The first line holding `text`.
    pub(super) fn line_with(lines: &[String], text: &str) -> usize {
        lines
            .iter()
            .position(|l| l.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in {lines:?}"))
    }

    /// The list's part of each line.
    fn list(shown: &[String]) -> Vec<String> {
        shown.iter().map(|l| l.chars().take(30).collect()).collect()
    }

    /// A change of the files given, with no text to show.
    fn app_of(entries: Vec<Entry>) -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries,
            diff: String::new(),
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        app
    }

    #[test]
    fn a_files_side_moves_by_a_readers_vim_and_a_key_that_edits_does_nothing() {
        let mut app = app();
        press(&mut app, "l");
        assert_ne!(app.focus, Focus::List);
        press(&mut app, "gg");
        assert_eq!((app.cur, app.col), (0, 0));
        let text = app.side_text(app.focus == Focus::New);
        press(&mut app, "w");
        assert!(app.col > 0, "w goes to the next word: {text:?}");
        let at = (app.cur, app.col);
        press(&mut app, "x");
        assert_eq!(app.message, None);
        assert_eq!((app.cur, app.col), at);
        assert_eq!(app.side_text(app.focus == Focus::New), text);
        press(&mut app, "G");
        assert_eq!(app.cur, text.len() - 1);
    }

    #[test]
    fn the_list_heads_with_the_whole_changes_files_lines_and_bar() {
        {
            let mut app = app_of(vec![
                entry("src/a.rs", 'M', 10, 2),
                entry("src/b.rs", 'A', 3, 0),
            ]);
            let shown = screen(&mut app);
            let at = line_with(&shown, "2 files  +13 −2");
            assert!(shown[at].contains("■■■■■"), "{shown:?}");
            assert!(at < line_with(&list(&shown), "a.rs"), "{shown:?}");
            let row = app.totals_row(40);
            let cells = |tone: Tone| {
                row.iter()
                    .filter(|s| s.style == tone.style(&app.theme()))
                    .map(|s| s.content.chars().filter(|c| *c == '■').count())
                    .sum::<usize>()
            };
            assert_eq!((cells(Tone::Done), cells(Tone::Failed)), (4, 1));
        }
    }

    #[test]
    fn a_binary_file_adds_a_file_to_the_totals_and_no_lines() {
        let mut bin = entry("logo.png", 'A', 0, 0);
        bin.binary = true;
        let mut app = app_of(vec![entry("src/a.rs", 'M', 10, 2), bin]);
        line_with(&screen(&mut app), "2 files  +10 −2");
    }

    #[test]
    fn the_totals_count_only_the_files_the_path_filter_leaves() {
        let mut app = app_of(vec![
            entry("src/a.rs", 'M', 10, 2),
            entry("src/b.rs", 'A', 3, 0),
            entry("tests/c.rs", 'A', 7, 1),
        ]);
        line_with(&screen(&mut app), "3 files  +20 −3");
        press(&mut app, "/src");
        let shown = screen(&mut app);
        line_with(&list(&shown), "2 of 3 files  +13 −2");
        // What the filter hides is the footer's first word, never a row
        // of the list, with no box key while ? is a letter of the filter
        // (board 203).
        let footer = shown.last().unwrap();
        assert!(
            footer.starts_with(" 1 hidden  ↑↓ move  ↵ keep  esc clear  S-F10 menu"),
            "{footer:?}"
        );
        assert!(!footer.contains("keys"), "{footer:?}");
        let rows = list(&shown[..shown.len() - 1]);
        assert!(!rows.iter().any(|l| l.contains("hidden")), "{shown:?}");
        // Kept, the list's footer leads with it and that Esc clears it.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let footer = screen(&mut app).pop().unwrap();
        assert!(
            footer.starts_with(" 1 hidden  esc clears  ↑↓ move"),
            "{footer:?}"
        );
        // In a narrow pane it is kept, the keys after it dropped first.
        app.resize(60, 24);
        let footer = screen(&mut app).pop().unwrap();
        assert!(footer.starts_with(" 1 hidden  esc clears"), "{footer:?}");
        app.resize(100, 24);
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        let shown = screen(&mut app);
        line_with(&list(&shown), "3 files  +20 −3");
        assert!(!shown.iter().any(|l| l.contains("hidden")), "{shown:?}");
        // In easy mode, with no footer, the row of buttons says it.
        app.opts.easy = true;
        app.resize(160, 30);
        press(&mut app, "/src");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        line_with(&screen(&mut app), "1 hidden · esc clears");
    }

    #[test]
    fn a_file_both_staged_and_changed_since_counts_once_filtered_too() {
        let mut staged = entry("a.txt", 'M', 2, 1);
        staged.section = Section::Staged;
        let mut unstaged = entry("a.txt", 'M', 1, 0);
        unstaged.section = Section::Unstaged;
        let mut app = app_of(vec![staged, unstaged, entry("b.txt", 'M', 4, 0)]);
        line_with(&screen(&mut app), "2 files  +7 −1");
        press(&mut app, "/a.txt");
        let shown = list(&screen(&mut app));
        line_with(&shown, "1 of 2 files  +3 −1");
        assert!(screen(&mut app).last().unwrap().starts_with(" 1 hidden"));
    }

    #[test]
    fn totals_too_wide_for_the_list_close_up_before_cutting_the_bar() {
        let mut app = app_of(
            (0..10)
                .map(|n| entry(&format!("src/f{n}.rs"), 'M', 18, 4))
                .collect(),
        );
        app.path_filter = "f1".into();
        app.sort();
        let row: String = app
            .totals_row(28)
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(row.trim_end(), " 1 of 10 files +18 −4 ■■■■■");
        // Wider still, the words are cut and the bar, its deleted cell
        // last, stays whole.
        let mut app = app_of(
            (0..20)
                .map(|n| entry(&format!("f{n}.rs"), 'M', 184, 36))
                .collect(),
        );
        app.path_filter = "f1".into();
        app.sort();
        let row = app.totals_row(30);
        let text: String = row.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(width(&text), 30, "{text:?}");
        assert!(text.ends_with(" ■■■■■"), "{text:?}");
        let last = row.last().unwrap();
        assert_eq!(last.content, "", "no faint cells");
        assert_eq!(row[row.len() - 2].content, "■", "the deleted cell kept");
    }

    #[test]
    fn the_pointer_is_a_hand_over_what_a_click_presses_the_beam_over_text_and_the_arrow_elsewhere()
    {
        let mut app = app();
        app.opts.easy = true;
        app.resize(220, 16);
        screen(&mut app);
        // On the screen, the row of buttons at its top, the diff under it.
        let on_screen = |app: &mut App, x: u16, y: u16| {
            app.mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
            screen(app);
            app.point_now()
        };
        let over = |app: &mut App, x: u16, y: u16| {
            let lead = app.lead();
            on_screen(app, x, y + lead)
        };
        assert_eq!(
            app.point_now(),
            None,
            "nothing until the mouse is somewhere"
        );
        // A button, said once however far the mouse moves on it.
        let (_, at) = *app.bar.iter().find(|(b, _)| *b == Button::Bar(1)).unwrap();
        assert_eq!(on_screen(&mut app, at.x + 1, at.y), Some(Pointer::Hand));
        assert_eq!(on_screen(&mut app, at.x + 2, at.y), None);
        // The diff's text, and the bar over it.
        let area = app.diff_area();
        let body = area.y + app.head_height() as u16;
        assert_eq!(over(&mut app, area.x + 8, body), Some(Pointer::Text));
        assert_eq!(over(&mut app, area.x + 9, body), None);
        assert_eq!(over(&mut app, area.x + 8, area.y), Some(Pointer::Arrow));
        // A file's row in the list and the rows over it, which a click
        // shows the file from, then the rows under its last file.
        let rows = app.list_rows();
        let file = rows
            .iter()
            .position(|r| matches!(r, ListRow::File(_)))
            .unwrap();
        let y = (file - app.list_top) as u16 + app.list_pinned();
        assert_eq!(over(&mut app, 3, y), Some(Pointer::Hand));
        assert!(matches!(rows[0], ListRow::Header(_)));
        assert_eq!(over(&mut app, 3, 0), None, "a heading shows its first file");
        assert_eq!(
            over(&mut app, 3, rows.len() as u16 + 1),
            Some(Pointer::Arrow)
        );
        // The filter's line takes typing.
        app.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        assert_eq!(over(&mut app, 3, 0), Some(Pointer::Text));
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(over(&mut app, 3, 0), Some(Pointer::Hand));
    }

    #[test]
    fn alone_the_shape_is_written_to_a_terminal_that_takes_it() {
        let moved = |app: &mut App, x: u16, y: u16| {
            app.mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
            screen(app);
            app.point()
        };
        let mut app = app();
        screen(&mut app);
        let area = app.diff_area();
        let body = area.y + app.head_height() as u16;
        // A terminal that doesn't take the shapes is sent none.
        assert_eq!(moved(&mut app, area.x + 8, body), b"");
        assert_eq!(moved(&mut app, area.x + 8, area.y), b"");
        app.opts.pointer = true;
        assert_eq!(moved(&mut app, area.x + 8, body), Pointer::Text.osc());
        assert_eq!(moved(&mut app, area.x + 9, body), b"", "once per change");
        assert_eq!(moved(&mut app, area.x + 8, area.y), Pointer::Arrow.osc());
    }

    #[test]
    fn easy_mode_puts_a_button_for_each_key_over_the_diff_and_a_click_presses_it() {
        let mut app = app();
        app.opts.easy = true;
        // Wide enough for every button and the keys named after them.
        app.resize(220, 16);
        let shown = screen(&mut app);
        // Over the diff.
        let bar = &shown[0];
        for label in [
            "◀ Change",
            "Change ▶",
            "Widen",
            "Copy link",
            "Refresh",
            "Close",
        ] {
            assert!(bar.contains(label), "{label} in {bar:?}");
        }
        assert!(!bar.contains("Ask"), "{bar:?}");
        assert!(bar.contains("R refresh"), "{bar:?}");
        assert!(
            bar.contains("choose a file"),
            "the keys named after them: {bar:?}"
        );
        app.opts.key_help = false;
        assert!(!screen(&mut app)[0].contains("choose a file"));
        // A click on Change ▶ presses ]c, the next change.
        let (_, at) = *app.bar.iter().find(|(b, _)| *b == Button::Bar(1)).unwrap();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x + 1,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(app.mouse(click), Act::Redraw);
        let last = Button::Bar(BUTTONS.len() - 1);
        let (_, close) = *app.bar.iter().find(|(b, _)| *b == last).unwrap();
        let click = MouseEvent {
            column: close.x + 1,
            row: close.y,
            ..click
        };
        assert_eq!(app.mouse(click), Act::Quit);
    }

    /// The diff run alone, as `switchboard-diff`.
    fn alone() -> App {
        let mut app = app();
        app.opts.alone = true;
        app.resize(200, 60);
        app
    }

    fn alt_m() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT)
    }

    fn click_on(app: &mut App, button: Button) -> Act {
        // The row of buttons is drawn where it is on the screen; anything
        // else under the header and the row.
        let on_bar = app.bar.iter().find(|(b, _)| *b == button).copied();
        let (down, (_, at)) = match on_bar {
            Some(found) => (0, found),
            None => (
                app.lead(),
                *app.buttons.iter().find(|(b, _)| *b == button).unwrap(),
            ),
        };
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x + 1,
            row: at.y + down,
            modifiers: KeyModifiers::NONE,
        })
    }

    #[test]
    fn alone_it_heads_its_screen_and_its_row_ends_with_settings_before_close() {
        let mut app = alone();
        let shown = screen(&mut app);
        // Its own header: its name, what it compares, and its version.
        assert!(shown[0].starts_with(" switchboard-diff   /repo · against origin/main"));
        assert!(
            shown[0].ends_with(env!("CARGO_PKG_VERSION")),
            "{:?}",
            shown[0]
        );
        // The row of buttons under it, with no easy mode, back and forward
        // first and Settings before Close.
        let bar = &shown[1];
        assert!(bar.starts_with("  ←   →"), "{bar:?}");
        // The diff under them.
        assert!(shown[2].contains("CHANGES"), "{:?}", shown[2]);
        let (settings, close) = (bar.find("Settings").unwrap(), bar.find("Close").unwrap());
        assert!(settings < close, "{bar:?}");
        assert!(
            bar.contains("Refresh") && bar.contains("Close   M-m settings"),
            "{bar:?}"
        );
        // The read stamp at its right.
        assert!(bar.ends_with(" · R"), "{bar:?}");

        // Drawn as the kit draws a button: bold in the accent on the panel
        // surface, on the chosen surface under the mouse.
        let theme = app.theme();
        let (_, at) = *app
            .bar
            .iter()
            .find(|(b, _)| *b == Button::Settings)
            .unwrap();
        let cell = |app: &mut App| draw(app)[(at.x + 1, at.y)].clone();
        let resting = cell(&mut app);
        assert_eq!(resting.bg, Surface::Panel.color(&theme));
        assert_eq!(resting.fg, Tone::Accent.fg(&theme));
        assert!(resting.modifier.contains(ratatui::style::Modifier::BOLD));
        app.mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: at.x + 1,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(cell(&mut app).bg, Surface::Chosen.color(&theme));

        // In the workspace: no header, no row without easy mode, and with
        // it no Settings button.
        let mut embedded = super::tests::app();
        embedded.resize(200, 30);
        let shown = screen(&mut embedded);
        assert!(!shown[0].contains("switchboard-diff"), "{:?}", shown[0]);
        assert!(!shown.last().unwrap().contains("Close"));
        embedded.opts.easy = true;
        let bar = screen(&mut embedded).remove(0);
        assert!(
            bar.contains("Close") && !bar.contains("Settings"),
            "{bar:?}"
        );
    }

    #[test]
    fn alone_m_m_and_the_settings_button_open_its_settings_view() {
        let mut app = alone();
        assert_eq!(app.key(alt_m()), Act::Redraw);
        assert!(app.in_settings());
        let shown = screen(&mut app);
        let text = shown.join("\n");
        // The header stays, the view under it: the diff's own options as
        // its manifest names them, and the file they are kept in, with no
        // Updates group.
        assert!(shown[0].starts_with(" switchboard-diff"), "{:?}", shown[0]);
        assert!(text.contains("  Settings"), "{text}");
        assert!(text.contains("settings.json · none changed"), "{text}");
        let row = shown
            .iter()
            .find(|l| l.contains("Diff told as a story"))
            .unwrap();
        assert!(row.contains("diff_story") && row.contains(" on"), "{row:?}");
        assert!(
            text.contains("OPTIONS") && !text.contains("UPDATES"),
            "{text}"
        );
        assert!(!text.contains("diff_update_check"), "{text}");
        // What only the workspace has a use for is none of its rows, and
        // Ask, removed, is no row at all.
        assert!(!text.contains("diff_beside_share"));
        assert!(
            !text.contains("diff_ask") && !text.contains("Ask Claude"),
            "{text}"
        );
        // The chosen row is opened to its default and what Enter does.
        assert!(text.contains("default on  ·  Enter: on or off"), "{text}");
        // The row of buttons stays, Settings lit, and says how to go back.
        let bar = &shown[1];
        assert!(bar.ends_with("Esc back to the diff"), "{bar:?}");
        let (_, at) = *app
            .bar
            .iter()
            .find(|(b, _)| *b == Button::Settings)
            .unwrap();
        let lit = draw(&mut app)[(at.x + 1, at.y)].clone();
        assert_ne!(lit.bg, Surface::Panel.color(&app.theme()));

        // Tab and Shift-Tab reach each row, coming round.
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert!(screen(&mut app).join("\n").contains("▌ Diff side by side"));
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        // j and k move through the rows; Esc goes back to the diff.
        press(&mut app, "j");
        let shown = screen(&mut app).join("\n");
        assert!(shown.contains("story Claude writes"), "{shown}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.in_settings());
        assert!(screen(&mut app).join("\n").contains("README.md"));

        // A click on the Settings button opens it, and M-m closes it.
        screen(&mut app);
        assert_eq!(click_on(&mut app, Button::Settings), Act::Redraw);
        assert!(app.in_settings());
        app.key(alt_m());
        assert!(!app.in_settings());

        // A button pressed over the view goes back to the diff: Close only
        // closes the view, and the diff stays open.
        app.key(alt_m());
        screen(&mut app);
        let close = Button::Bar(BUTTONS.len() - 1);
        assert_eq!(click_on(&mut app, close), Act::Redraw);
        assert!(!app.in_settings());

        // On a screen too narrow for the row, Settings and Close stay.
        app.resize(60, 30);
        let bar = screen(&mut app).remove(1);
        assert!(bar.contains("Settings") && bar.contains("Close"), "{bar:?}");
        assert!(!bar.contains("Refresh") && !bar.contains("Ask"), "{bar:?}");

        // With nothing to show, the view still opens, and a change read
        // after takes the screen back.
        app.nothing = Some("Nothing here".into());
        app.key(alt_m());
        assert!(app.in_settings());
        app.key(alt_m());
        let change = app.change.clone().unwrap();
        // So does m, the menu's key.
        press(&mut app, "m");
        assert!(app.in_settings());
        app.key(alt_m());
        // The row stays on that screen, and its Settings button opens the
        // view rather than closing the diff.
        let bar = screen(&mut app).remove(1);
        assert!(bar.contains("Settings") && bar.contains("Close"), "{bar:?}");
        assert!(!bar.contains("Page"), "only what works there: {bar:?}");
        assert_eq!(click_on(&mut app, Button::Settings), Act::Redraw);
        assert!(app.in_settings());
        app.key(alt_m());
        app.event(Msg::Loaded(Ok((Box::new(change), None))));
        assert!(app.nothing.is_none());

        // From a commit of the history, the Settings button opens the
        // branch's diff's view, never one of the commit's own.
        let mut inner = alone();
        inner.in_history = true;
        inner.toggle_settings();
        assert!(!inner.in_settings());
        assert_eq!(inner.wants, Some(Wants::Settings));
    }

    #[test]
    fn in_the_workspace_m_m_is_not_taken_and_the_menu_points_at_switchboards_settings() {
        let mut app = app();
        app.resize(200, 30);
        assert_eq!(app.key(alt_m()), Act::Same);
        assert!(!app.in_settings());
        // m in the file list opens the diff's menu, which says where the
        // settings are.
        press(&mut app, "m");
        let text = screen(&mut app).join("\n");
        assert!(
            text.contains("Settings are in Switchboard's Settings (Diff)"),
            "{text}"
        );
        assert!(text.contains("Refresh") && text.contains("Close"), "{text}");
        // Chosen with no server to open them, it says where they are.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.in_settings());
        let said = app.message.take().map(|(t, _)| t).unwrap_or_default();
        assert!(
            said.contains("Switchboard's Settings, under Diff"),
            "{said:?}"
        );
        // The palette's reset closes it, so the keys it sends after reach
        // the diff.
        press(&mut app, "m");
        app.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        assert!(app.menu.is_none());
        // Esc closes the menu and leaves the diff open.
        press(&mut app, "m");
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Act::Redraw
        );
        assert!(app.menu.is_none());

        // Alone, its first option is the settings view.
        let mut app = alone();
        press(&mut app, "m");
        let text = screen(&mut app).join("\n");
        assert!(!text.contains("Switchboard's Settings"), "{text}");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.in_settings());
    }

    #[test]
    fn a_story_turned_off_in_the_settings_stops_being_told_and_is_dropped() {
        let mut app = app();
        app.show_story(Some(commits_story()));
        app.telling = Telling::Waiting;
        app.cover = Some(Instant::now());
        assert!(app.story.is_some());
        let before = app.opts;
        app.opts.story = false;
        app.settings_changed(before);
        assert!(app.story.is_none() && app.told.is_none());
        assert_ne!(app.telling, Telling::Waiting);
        assert!(app.cover.is_none());
        // The list is the files alone again.
        let listed = screen(&mut app).join("\n");
        assert!(listed.contains("README.md"), "{listed}");
    }

    /// A change running to the working tree, its commits' part changing
    /// src/a.js and src/b.js, `b` the line src/b.js has on disk now, and
    /// `dirty` the files not committed: src/new.js not at all.
    fn to_work_tree(b: &str, dirty: &[&str], extra: &[&str]) -> Change {
        let header = |p: &str| format!("diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n");
        let committed_diff = format!(
            "{}@@ -1 +1 @@\n-a = 1\n+a = 2\n{}@@ -1 +1 @@\n-b = 1\n+b = 2\n",
            header("src/a.js"),
            header("src/b.js")
        );
        let mut diff = format!(
            "{}@@ -1 +1 @@\n-a = 1\n+a = 2\n{}@@ -1 +1 @@\n-b = 1\n+{b}\n{}@@ -0,0 +1 @@\n+fresh\n",
            header("src/a.js"),
            header("src/b.js"),
            header("src/new.js")
        );
        let mut entries = vec![
            entry("src/a.js", 'M', 1, 1),
            entry("src/b.js", 'M', 1, 1),
            entry("src/new.js", 'A', 1, 0),
        ];
        for path in extra {
            diff.push_str(&format!("{}@@ -0,0 +1 @@\n+more\n", header(path)));
            entries.push(entry(path, 'A', 1, 0));
        }
        let committed = Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            left: "L".into(),
            right: "H".into(),
            entries: vec![entry("src/a.js", 'M', 1, 1), entry("src/b.js", 'M', 1, 1)],
            diff: committed_diff,
            ..Change::default()
        };
        Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            left: "L".into(),
            right: "H".into(),
            entries,
            diff,
            uncommitted: Some(git::Uncommitted {
                dirty: dirty.iter().map(|p| p.to_string()).collect(),
                committed: Box::new(committed),
            }),
            ..Change::default()
        }
    }

    /// The diff of `to_work_tree`, with each file's sides.
    fn working_app() -> App {
        working_app_with(opts())
    }

    fn working_app_with(opts: Options) -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts, 100, 16, tx);
        app.give_text("L", "src/a.js", Some("a = 1\n".into()));
        app.give_text(git::WORK_TREE, "src/a.js", Some("a = 2\n".into()));
        app.give_text("L", "src/b.js", Some("b = 1\n".into()));
        app.give_text(git::WORK_TREE, "src/b.js", Some("b = 3\n".into()));
        app.give_text(git::WORK_TREE, "src/new.js", Some("fresh\n".into()));
        app.loaded(to_work_tree("b = 3", &["src/b.js", "src/new.js"], &[]));
        app
    }

    /// The story of the commits' part alone, as Haiku tells it.
    fn commits_story() -> Story {
        let change = to_work_tree("b = 3", &[], &[]);
        let answer = r#"{"chapters": [
            {"id": "c1", "title": "Bump a", "claim": "a moves.", "hunks": [{"id": "src/a.js#1", "note": "Check a."}]},
            {"id": "c2", "title": "Bump b", "claim": "b follows.", "hunks": [{"id": "src/b.js#1", "note": "Check b."}]}
        ]}"#;
        let (told, files, hunks) = story::told_of(change.told_part());
        let paths: Vec<String> = told.iter().map(|e| e.path.clone()).collect();
        story::parse(answer, &paths, &files, &hunks).unwrap()
    }

    /// A change adding a file of `lines` lines at each of
    /// `paths`, the list on the second.
    fn added_files(paths: &[&str], lines: usize) -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(Options { ..opts() }, 120, 24, tx);
        let mut diff = String::new();
        let mut entries = Vec::new();
        for p in paths {
            let text: String = (1..=lines).map(|i| format!("{p} line {i}\n")).collect();
            diff.push_str(&format!(
                "diff --git a/{p} b/{p}\n--- /dev/null\n+++ b/{p}\n@@ -0,0 +1,{lines} @@\n"
            ));
            for line in text.lines() {
                diff.push_str(&format!("+{line}\n"));
            }
            app.give_text("R", p, Some(text));
            entries.push(entry(p, 'A', lines, 0));
        }
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries,
            diff,
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        app.show_at(1);
        app
    }

    #[test]
    fn neither_the_file_nor_the_list_is_greyed_wherever_the_keys_are() {
        let mut app = added_files(&["src/one.js", "src/two.js"], 3);
        let file = app.diff_area();
        // The colors of the text in the list and in the file, and whether
        // it is drawn faint, as text in the terminal's own color is.
        let texts = |app: &mut App| {
            let buf = draw(app);
            let of = |x0: u16, x1: u16| -> Vec<(Color, bool)> {
                (0..file.bottom())
                    .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                    .filter(|&at| buf[at].symbol().trim() != "")
                    .map(|at| {
                        (
                            buf[at].fg,
                            buf[at].modifier.contains(ratatui::style::Modifier::DIM),
                        )
                    })
                    .collect()
            };
            (of(0, file.x - 1), of(file.x, file.right()))
        };
        // How much of one pane's text changed color between two draws.
        let changed = |a: &[(Color, bool)], b: &[(Color, bool)]| {
            assert_eq!(a.len(), b.len());
            a.iter().zip(b).filter(|(a, b)| a != b).count() * 2 > a.len()
        };
        // With the keys in the list, the file it shows is as it is with
        // the keys in it: no cell of it greyed.
        let (list, file_from_list) = texts(&mut app);
        app.focus = app.main_side();
        let (greyed_list, shown) = texts(&mut app);
        assert_eq!(list, greyed_list, "the list is never greyed");
        assert!(!changed(&list, &greyed_list), "the list stays lit");
        assert_eq!(shown, file_from_list, "the file is lit from the list");
        // And nothing of the screen is greyed while the list has them.
        app.focus = Focus::List;
        let from_list = draw(&mut app);
        let mut greyed = from_list.clone();
        kit::unfocused(&mut greyed, file, &app.theme());
        let differ = |a: &Buffer, b: &Buffer| {
            (0..file.bottom())
                .flat_map(|y| (file.x..file.right()).map(move |x| (x, y)))
                .any(|at| a[at] != b[at])
        };
        assert!(differ(&from_list, &greyed), "greying the file would show");
    }

    #[test]
    fn an_added_files_lines_are_numbered_and_tinted_as_added_and_a_footer_names_the_keys() {
        let mut app = added_files(&["src/one.js", "src/two.js"], 3);
        // With the keys in the file.
        app.focus = app.main_side();
        let buf = draw(&mut app);
        app.focus = Focus::List;
        let shown = screen(&mut app);
        let first = line_with(&shown, "src/two.js line 1");
        assert!(
            shown[first].contains("   1 src/two.js line 1"),
            "{:?}",
            shown[first]
        );
        assert!(shown[first + 2].contains("   3 src/two.js line 3"));
        // Tinted green from the number to the side's right edge.
        let added = app.palette().2;
        let x = app.diff_area().x;
        assert_eq!(buf[(x + 1, first as u16)].bg, added);
        assert_eq!(buf[(x + 40, first as u16)].bg, added);
        // The footer on the last row, the list's keys while it has the
        // focus (no chapters with no story), the diff's once a side has it.
        let stamp = format!("read {} · R", story::said_at(app.read.as_ref().unwrap().at));
        assert_eq!(
            shown[23].trim().strip_suffix(&stamp).map(str::trim),
            Some("↑↓ move  ↵ read  / filter  m menu  ? keys"),
            "the keys, then the read stamp at the right"
        );
        press(&mut app, "l");
        assert!(
            screen(&mut app)[23].contains(
                "/ search  ↵ menu  ^] definition  gr uses  ^o back  esc the list  m view actions  F1 keys"
            ),
            "{:?}",
            screen(&mut app)[23]
        );
        // In the workspace M-c is last; in a narrow pane the keys go from
        // the start, the box's and M-c kept (board 208).
        app.opts.server = true;
        app.resize(50, 24);
        let footer = screen(&mut app).pop().unwrap();
        assert!(footer.starts_with(" F1 keys  M-c Claude"), "{footer:?}");
        assert!(!footer.contains("search"), "{footer:?}");
        // A click on the footer chooses nothing in the list.
        let at_before = app.at;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 2,
            row: 23,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.at, at_before);
    }

    #[test]
    fn with_no_story_what_only_the_working_tree_changes_is_listed_last_under_not_committed_yet() {
        let mut app = working_app_with(Options {
            story: false,
            ..opts()
        });
        let names = list(&screen(&mut app));
        let heading = line_with(&names, "NOT COMMITTED YET");
        assert!(names[heading].trim_end().ends_with('1'), "{names:?}");
        assert!(names[0].trim_end().ends_with('2'), "{names:?}");
        // b.js, changed by the commits too, stays among theirs, marked.
        assert!(line_with(&names, "a.js") < heading && line_with(&names, "b.js") < heading);
        assert!(line_with(&names, "new.js") > heading, "{names:?}");
    }

    /// A change to the working tree whose commits change a.js
    /// and Cargo.lock, and whose working tree alone new.js and
    /// package-lock.json; told as a story with `story`.
    fn generated_and_apart(story: bool) -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(Options { story, ..opts() }, 100, 16, tx);
        for (side, text) in [("L", "x = 1\n"), (git::WORK_TREE, "x = 2\n")] {
            for p in ["src/a.js", "Cargo.lock", "src/new.js", "package-lock.json"] {
                app.give_text(side, p, Some(text.into()));
            }
        }
        let mut change = to_work_tree("b = 3", &["src/new.js", "package-lock.json"], &[]);
        change.entries = ["src/a.js", "Cargo.lock", "src/new.js", "package-lock.json"]
            .iter()
            .map(|p| entry(p, 'M', 1, 1))
            .collect();
        if let Some(u) = &mut change.uncommitted {
            u.committed.entries =
                vec![entry("src/a.js", 'M', 1, 1), entry("Cargo.lock", 'M', 1, 1)];
        }
        app.loaded(change);
        app
    }

    #[test]
    fn generated_files_stay_last_after_whats_not_committed_yet() {
        let mut app = generated_and_apart(false);
        let names = list(&screen(&mut app));
        let apart = line_with(&names, "NOT COMMITTED YET");
        let generated = line_with(&names, "GENERATED, LAST");
        assert!(line_with(&names, "a.js") < apart, "{names:?}");
        assert!(apart < line_with(&names, "new.js"), "{names:?}");
        assert!(line_with(&names, "new.js") < generated, "{names:?}");
        assert!(generated < line_with(&names, "Cargo.lock"), "{names:?}");
        assert!(generated < line_with(&names, "package-lock"), "{names:?}");
        assert_eq!(
            names.iter().filter(|l| l.contains("GENERATED")).count(),
            1,
            "{names:?}"
        );
    }

    #[test]
    fn the_lists_shift_j_and_k_scroll_the_chosen_file_and_stop_at_its_ends() {
        let mut app = added_files(&["a.js", "b.js", "c.js"], 40);
        let h = app.body_height();
        assert!(h < 40, "{h}");
        let n = app.lines_of(1).len();
        // J held stops with the second file's last line at the bottom.
        for _ in 0..10 {
            press(&mut app, "J");
        }
        assert_eq!((app.at, app.view, app.top), (1, 1, n - h));
        assert!(screen(&mut app).iter().any(|l| l.contains("b.js line 40")));
        // K held stops with its first line at the top.
        for _ in 0..10 {
            press(&mut app, "K");
        }
        assert_eq!((app.at, app.view, app.top), (1, 1, 0));
        // The diff's own j stops at the file's last line too.
        press(&mut app, "l");
        for _ in 0..n {
            press(&mut app, "j");
        }
        assert_eq!((app.at, app.cur), (1, n - 1));
        // A file shorter than the diff's area doesn't move.
        let mut short = added_files(&["a.js", "b.js", "c.js"], 3);
        press(&mut short, "J");
        assert_eq!((short.at, short.view, short.top), (1, 1, 0));
    }

    #[test]
    fn the_cursor_stays_in_its_file_and_the_view_scrolls_on_past_it() {
        let mut app = added_files(&["a.js", "b.js", "c.js"], 40);
        let h = app.body_height();
        let n = app.lines_of(1).len();
        let ctrl = |app: &mut App, c: char| {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        };
        press(&mut app, "l");
        // k at the file's first line stays there.
        press(&mut app, "ggk");
        assert_eq!((app.at, app.cur), (1, 0));
        // C-d near the end stops at the last line, and so does a count.
        app.cur = n - 3;
        ctrl(&mut app, 'd');
        assert_eq!((app.at, app.cur), (1, n - 1));
        assert!(app.message.is_none());
        press(&mut app, "gg99j");
        assert_eq!((app.at, app.cur), (1, n - 1));
        // j there stays, saying once how to go on.
        press(&mut app, "j");
        assert_eq!((app.at, app.cur), (1, n - 1));
        let said = app.message.clone().map(|(t, _)| t);
        assert_eq!(
            said.as_deref(),
            Some("End of b.js · esc, then ↓ for the next file")
        );
        press(&mut app, "j");
        press(&mut app, "j");
        assert_eq!((app.at, app.cur), (1, n - 1));
        assert!(app.message.is_none());
        // By the list, the next file's first change and back, the focus
        // in the diff again.
        app.message = None;
        by_list(&mut app, "j");
        assert_eq!((app.at, app.cur, app.focus), (2, 0, Focus::New));
        by_list(&mut app, "j");
        assert_eq!(app.at, 2);
        by_list(&mut app, "k");
        assert_eq!((app.at, app.cur), (1, 0));
        by_list(&mut app, "2k");
        assert_eq!(app.at, 0);
        by_list(&mut app, "j");
        // The wheel scrolls into the next file, the cursor on its file's
        // last line in sight and the list's file unchanged.
        app.scroll_diff(n - 3, true);
        assert_eq!((app.at, app.view, app.top, app.cur), (1, 1, n - 3, n - 3));
        app.scroll_diff(2, true);
        assert_eq!((app.at, app.cur), (1, n - 1));
        let shown = screen(&mut app);
        assert!(shown.iter().any(|l| l.contains("c.js line 1")), "{shown:?}");
        // Its file scrolled out, the cursor is left where it is.
        for _ in 0..4 {
            app.scroll_diff(h, true);
        }
        assert_eq!((app.at, app.view, app.cur), (1, 2, n - 1));
        let shown = screen(&mut app);
        assert!(
            shown.iter().any(|l| l.contains("c.js line 40")),
            "{shown:?}"
        );
        assert_eq!((app.at, app.view), (1, 2));
        // Scrolled back, it is on its file's first line in sight again.
        app.scroll_diff(h, false);
        assert_eq!(app.at, 1);
        assert!(app.rows_from_view(1, app.cur).is_some_and(|d| d < h));
        // A key that moves it brings the view back to it.
        for _ in 0..4 {
            app.scroll_diff(h, true);
        }
        press(&mut app, "k");
        assert_eq!(app.at, 1);
        assert!(app.rows_from_view(1, app.cur).is_some_and(|d| d < h));
    }

    #[test]
    fn the_list_sets_whats_not_committed_apart_the_why_heads_the_diff_and_the_files_read_as_one_scroll()
     {
        let (tx, _rx) = channel();
        let mut app = App::new(Options { ..opts() }, 160, 30, tx);
        app.give_text("L", "src/a.js", Some("a = 1\n".into()));
        app.give_text(git::WORK_TREE, "src/a.js", Some("a = 2\n".into()));
        app.give_text("L", "src/b.js", Some("b = 1\n".into()));
        app.give_text(git::WORK_TREE, "src/b.js", Some("b = 3\n".into()));
        app.give_text(git::WORK_TREE, "src/new.js", Some("fresh\n".into()));
        app.give_text(git::WORK_TREE, "Cargo.lock", Some("more\n".into()));
        app.loaded(to_work_tree(
            "b = 3",
            &["src/b.js", "src/new.js"],
            &["Cargo.lock"],
        ));
        app.told(commits_story());
        app.show_files();
        let shown = screen(&mut app);
        let names = list(&shown);
        let at = |names: &[String], text: &str| {
            names
                .iter()
                .position(|l| l.contains(text))
                .unwrap_or_else(|| panic!("{text} in {names:?}"))
        };
        // The list, plain beside a story: what isn't committed under a
        // label of its own, the generated file last under its own.
        assert!(!names.iter().any(|l| l.contains("Bump a")), "{names:?}");
        assert!(
            at(&names, "a.js") < at(&names, "b.js")
                && at(&names, "b.js") < at(&names, "NOT COMMITTED YET")
                && at(&names, "NOT COMMITTED YET") < at(&names, "new.js")
                && at(&names, "new.js") < at(&names, "GENERATED, LAST")
                && at(&names, "GENERATED, LAST") < at(&names, "Cargo.lock"),
            "{names:?}"
        );
        assert!(
            names[at(&names, "NOT COMMITTED YET")]
                .trim_end()
                .ends_with('1')
        );
        assert!(names[at(&names, "b.js")].contains('●'));
        assert!(names[at(&names, "new.js")].contains('●'));
        assert!(!names[at(&names, "a.js")].contains('●'));
        assert!(!shown.iter().any(|l| l.contains("1/2")), "{shown:?}");
        // Over the diff, under the switcher, the file's bar alone: no
        // chapter, no note.
        assert!(shown[0].contains("{   Story  Diff   }"), "{:?}", shown[0]);
        assert!(shown[1].contains("src/a.js   +1 −1"), "{:?}", shown[1]);
        assert!(shown[1].contains("origin/main  ⟷  HEAD"), "{:?}", shown[1]);
        assert!(!shown.iter().any(|l| l.contains("Check a.")), "{shown:?}");
        // The next file follows, its bar under a rule.
        let next = at(&shown, "src/b.js   +1 −1");
        assert!(
            at(&shown, "a = 2") < next && shown[next - 1].contains("────"),
            "{shown:?}"
        );
        assert!(shown[next].contains("origin/main  ⟷  working tree"));
        // A bar too narrow for a long path cuts the path, never its counts
        // or what happened to the file.
        let long = entry("src/components/settings/placeholder.png", 'A', 0, 0);
        let bar: String = app
            .bar(&long, 40)
            .iter()
            .map(|s| s.content.to_string())
            .collect();
        assert!(bar.contains("placeholder.png   +0 −0  added"), "{bar:?}");
        // An added file says so on its bar.
        assert!(
            shown
                .iter()
                .any(|l| l.contains("src/new.js   +1 −0  added")),
            "{shown:?}"
        );
        // Moving on past a.js's last line stays in a.js; the list goes
        // into b.js.
        press(&mut app, "l");
        for _ in 0..8 {
            press(&mut app, "j");
        }
        assert_eq!(app.current().unwrap().path, "src/a.js");
        by_list(&mut app, "j");
        assert_eq!(app.current().unwrap().path, "src/b.js");
        // And back into a.js.
        by_list(&mut app, "k");
        assert_eq!(app.current().unwrap().path, "src/a.js");
        // The wheel scrolls through the files as one, as far as the last
        // file's end at the bottom, the cursor left in its file.
        app.resize(160, 12);
        press(&mut app, "gg");
        for _ in 0..10 {
            app.scroll_diff(3, true);
        }
        assert_eq!(app.current().unwrap().path, "src/a.js");
        let shown = screen(&mut app);
        assert!(shown[10].contains("more"), "{shown:?}");
        assert!(
            shown[11].contains("/ search"),
            "the footer under it: {shown:?}"
        );
        // Not committed yet on its file's bar.
        let fresh = app
            .order
            .iter()
            .position(|&i| app.entries()[i].path == "src/new.js")
            .unwrap();
        app.show_at(fresh);
        let shown = screen(&mut app);
        assert!(shown[1].contains("src/new.js"), "{:?}", shown[1]);
        // Read again with a file more, the view past the end of what its
        // file now holds: kept within it, the shown file still shown.
        app.view = 0;
        app.top = 500;
        app.give_text(git::WORK_TREE, "src/c.js", Some("more\n".into()));
        app.refreshed(to_work_tree(
            "b = 3",
            &["src/b.js", "src/new.js"],
            &["Cargo.lock", "src/c.js"],
        ));
        assert_eq!(app.current().unwrap().path, "src/new.js");
        let _ = screen(&mut app);
        press(&mut app, "j");
    }

    #[test]
    fn read_again_the_commits_story_is_kept_and_whats_not_committed_comes_in() {
        let mut app = working_app();
        app.told(commits_story());
        app.show_files();
        press(&mut app, "jj");
        assert_eq!(app.current().unwrap().path, "src/new.js");
        // A file written since, while the commits stay as they were.
        app.refreshed(to_work_tree(
            "b = 3",
            &["src/b.js", "src/c.js", "src/new.js"],
            &["src/c.js"],
        ));
        assert_eq!(app.telling, Telling::Told, "the story kept");
        let story = app.story.as_ref().unwrap();
        let titles: Vec<&str> = story.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Bump a", "Bump b", story::ALSO]);
        assert_eq!(
            story.hunks["src/new.js"][0].chapter, 3,
            "explained by no chapter"
        );
        assert_eq!(story.home["src/c.js"], 3);
        assert_eq!(
            app.current().unwrap().path,
            "src/new.js",
            "the cursor kept on its file"
        );
        // A new commit: the story told is of commits no longer the
        // branch's, so it goes until theirs is told.
        let mut moved = to_work_tree("b = 3", &["src/new.js"], &[]);
        if let Some(u) = &mut moved.uncommitted {
            u.committed.diff = u.committed.diff.replace("+b = 2", "+b = 3");
        }
        // What the base is to the branch stays the open change's.
        if let Some(open) = &mut app.change {
            open.why = git::Why::NoPr;
        }
        app.refreshed(moved);
        assert_eq!(
            app.change.as_ref().unwrap().against(),
            "against origin/main (no PR)"
        );
        assert_eq!(
            app.telling,
            Telling::Untold("Haiku isn't asked here".into())
        );
        assert!(app.story.is_none());
        // An answer to the story asked before is dropped.
        let before = app.tells;
        app.event(Msg::Heard(
            before + 1,
            Heard::Told(Box::new(commits_story())),
        ));
        assert_eq!(
            app.telling,
            Telling::Untold("Haiku isn't asked here".into())
        );
    }

    #[test]
    fn v_selects_lines_on_a_side_and_the_menu_copies_them_as_a_range() {
        let mut app = app();
        press(&mut app, "j");
        assert_eq!(app.current().unwrap().path, "src/a.js");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.focus, Focus::New);
        press(&mut app, "ggvjj");
        let shown = draw(&mut app);
        let (ow, _) = app.side_widths();
        let x = app.diff_area().x + ow + 2;
        assert!(
            shown[(x, 1)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED),
            "the lines selected lit"
        );
        // The menu's copy takes the lines selected.
        choose(&mut app, "Copy path:line");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied src/a.js:1-3");
        assert_eq!(app.visual, None, "the selection ends once copied");
        app.message = None;
        choose(&mut app, "Copy path:line");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied src/a.js:3");
        // yp is no copy: y is Vim's with nothing selected.
        app.message = None;
        press(&mut app, "yp");
        assert!(
            app.message
                .as_ref()
                .is_none_or(|(m, _)| !m.starts_with("Copied")),
            "{:?}",
            app.message
        );
        // Esc ends a selection before it leaves the side.
        app.message = None;
        press(&mut app, "v");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!((app.visual, app.focus), (None, Focus::New));
        assert_eq!(span(12, 20, "L"), "12-L20");
        assert_eq!(span(7, 7, "L"), "7");
    }

    #[test]
    fn the_list_reads_docs_first_and_the_diff_is_side_by_side() {
        let mut app = app();
        let shown = screen(&mut app);
        let names = list(&shown);
        let at = |name: &str| names.iter().position(|l| l.contains(name)).unwrap();
        assert!(names[0].contains("CHANGES"), "{names:?}");
        assert!(
            at("README.md") < at("a.js") && at("a.js") < at("new.js"),
            "{names:?}"
        );
        // README.md is shown first: its old line on the left, its new on
        // the right, on the same row.
        let y = shown
            .iter()
            .position(|l| l.contains("Old words here."))
            .expect("the old line");
        let row = &shown[y];
        assert!(row.contains("New words here."), "side by side: {row:?}");
        assert!(
            row.find("Old").unwrap() < row.find("New").unwrap(),
            "old on the left: {row:?}"
        );
        assert!(
            shown[0].contains("README.md"),
            "the path over the diff: {:?}",
            shown[0]
        );
        // The changed word in the stronger shade, the rest of the line in
        // the fainter one.
        // With the keys in the file.
        app.focus = app.main_side();
        let buf = draw(&mut app);
        app.focus = Focus::List;
        let x = row[..row.find("Old").unwrap()].chars().count() as u16;
        let y = y as u16;
        assert_eq!(
            buf[(x, y)].bg,
            blend(REMOVED, 0x1d1f21, 0.55),
            "the word changed"
        );
        assert_eq!(
            buf[(x + 4, y)].bg,
            blend(REMOVED, 0x1d1f21, 0.14),
            "the line around it"
        );
        assert_eq!(app.cur, y as usize - 1, "opened on the first change");
    }

    #[test]
    fn a_working_trees_changes_not_staged_come_first_and_its_staged_ones_after() {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let header = |p: &str| format!("diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n");
        let staged = format!("{}@@ -1 +1 @@\n-a = 1\n+a = 2\n", header("a.txt"));
        let unstaged = format!("{}@@ -1 +1 @@\n-a = 2\n+a = 3\n", header("a.txt"));
        app.give_text("H", "a.txt", Some("a = 1\n".into()));
        app.give_text(git::INDEX, "a.txt", Some("a = 2\n".into()));
        app.give_text(git::WORK_TREE, "a.txt", Some("a = 3\n".into()));
        let in_section = |section| Entry {
            section,
            ..entry("a.txt", 'M', 1, 1)
        };
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            left: "H".into(),
            right: "H".into(),
            entries: vec![in_section(Section::Staged), in_section(Section::Unstaged)],
            diff: unstaged,
            staged: Some(staged),
            ..Change::default()
        });
        let shown = screen(&mut app);
        let names = list(&shown);
        let at = |text: &str| names.iter().position(|l| l.contains(text)).unwrap();
        assert!(at("CHANGES") < at("STAGED CHANGES"), "{names:?}");
        assert_eq!(names.iter().filter(|l| l.contains("a.txt")).count(), 2);
        let row = shown
            .iter()
            .find(|l| l.contains("a = 3"))
            .expect("the file");
        assert!(row.contains("a = 2"), "the index beside the file: {row:?}");
        press(&mut app, "j");
        assert_eq!(app.current().unwrap().section, Section::Staged);
        let row = screen(&mut app)
            .into_iter()
            .find(|l| l.contains("a = 2"))
            .expect("the staged change");
        assert!(row.contains("a = 1"), "HEAD beside the index: {row:?}");
    }

    #[test]
    fn the_footer_says_when_the_diff_was_read_and_when_the_branch_moved_on() {
        let mut app = app();
        let read = app.read.clone().expect("read as it opened");
        assert_eq!(read.commit, "R", "HEAD's commit then");
        let opened = format!("read {}", story::said_at(read.at));
        let last = |app: &mut App| screen(app).last().cloned().unwrap_or_default();
        let shown = last(&mut app);
        assert!(
            shown.ends_with(&format!("read {} · R", story::said_at(read.at))),
            "{shown:?}"
        );
        assert!(shown.contains("move"), "the keys beside it: {shown:?}");
        // A commit lands: the out-of-date line in the stamp's place.
        let moved = "Out of date: now d4e5f6a · R reads it again";
        let round = app.watch_round;
        app.event(Msg::Head(round, Some("d4e5f6a7b8c9".into())));
        assert!(last(&mut app).ends_with(moved), "{:?}", last(&mut app));
        // Where R reads nothing (the filter typed into), no hint.
        app.filtering = true;
        assert!(last(&mut app).ends_with("Out of date: now d4e5f6a"));
        app.filtering = false;
        // A failed R leaves it.
        app.event(Msg::Refreshed(app.refreshes, Err("no".into())));
        app.message = None;
        assert!(last(&mut app).ends_with(moved));
        // HEAD moving back clears it, and moving on shows it again.
        app.event(Msg::Head(round, None));
        assert!(last(&mut app).contains("read "));
        app.event(Msg::Head(round, Some("d4e5f6a7b8c9".into())));
        // A successful R reads it at HEAD: the stamp, with the new commit,
        // and what the watch said of the read before is dropped.
        let mut change = app.change.clone().unwrap();
        change.right = "d4e5f6a7b8c9".into();
        app.event(Msg::Refreshed(app.refreshes, Ok(Box::new(change))));
        let read = app.read.clone().unwrap();
        let stamp = format!("read {} · d4e5f6a", story::said_at(read.at));
        assert!(last(&mut app).ends_with(&stamp), "{:?}", last(&mut app));
        app.event(Msg::Head(round, Some("0123456789".into())));
        assert!(last(&mut app).ends_with(&stamp), "a round before");
        // Easy mode's row of buttons, in the footer's place, holds it too.
        app.opts.easy = true;
        app.event(Msg::Head(app.watch_round, Some("0123456789".into())));
        let shown = screen(&mut app);
        assert!(
            shown[0].ends_with("Out of date: now 0123456 · R reads it again"),
            "{shown:#?}"
        );
        // A commit of the history shows neither, in its row or its footer.
        app.open_commits(vec![("a1".repeat(20), "Return two".to_string())]);
        app.history.as_mut().unwrap().app.loaded(Change {
            top: PathBuf::from("/repo"),
            left: "P".into(),
            right: "C".into(),
            entries: vec![entry("src/a.js", 'M', 1, 1)],
            ..Change::default()
        });
        let shown = screen(&mut app).join("\n");
        assert!(
            !shown.contains("Out of date") && !shown.contains(&opened),
            "{shown}"
        );
        app.opts.easy = false;
        let shown = screen(&mut app).join("\n");
        assert!(
            !shown.contains("Out of date") && !shown.contains(&opened),
            "{shown}"
        );
    }

    #[test]
    fn c_goes_through_the_branchs_commits_one_at_a_time_and_back() {
        let mut app = app();
        let commits = vec![
            ("a1".repeat(20), "Return two".to_string()),
            ("b2".repeat(20), "Say so in the README".to_string()),
        ];
        app.open_commits(commits);
        let h = app.history.as_mut().expect("the history");
        assert_eq!(h.at, 0);
        h.app.give_text(
            "P",
            "src/a.js",
            Some("function f() {\n  return 1;\n}\n".into()),
        );
        h.app.give_text(
            "C",
            "src/a.js",
            Some("function f() {\n  return 2;\n}\n".into()),
        );
        h.app.loaded(Change {
            top: PathBuf::from("/repo"),
            left: "P".into(),
            right: "C".into(),
            entries: vec![entry("src/a.js", 'M', 1, 1)],
            diff: "diff --git a/src/a.js b/src/a.js\n@@ -2 +2 @@\n-  return 1;\n+  return 2;\n"
                .into(),
            ..Change::default()
        });
        let shown = screen(&mut app);
        let names = list(&shown);
        assert!(names[0].contains("Commit 1 of 2 · a1a1a1a"), "{names:?}");
        assert!(names.iter().any(|l| l.contains("Return two")), "{names:?}");
        assert!(
            shown
                .iter()
                .any(|l| l.contains("return 1;") && l.contains("return 2;")),
            "the commit's own change: {shown:?}"
        );
        // [ and ] are the chapters', which a commit has none of: the
        // menu steps the commits.
        press(&mut app, "]");
        assert_eq!(app.history.as_ref().unwrap().at, 0);
        app.history.as_mut().unwrap().app.message = None;
        choose(&mut app, "The next commit");
        assert_eq!(app.history.as_ref().unwrap().at, 1);
        let title = app.history.as_ref().unwrap().app.title.clone().unwrap();
        assert_eq!(title.0, " Commit 2 of 2 · b2b2b2b");
        assert!(
            screen(&mut app)
                .iter()
                .any(|l| l.contains("Reading the change")),
            "read off the screen's thread"
        );
        // Read, it takes the keys: none after the last commit.
        app.history.as_mut().unwrap().app.loaded(Change::default());
        choose(&mut app, "The next commit");
        assert_eq!(
            app.history.as_ref().unwrap().at,
            1,
            "no commit after the last"
        );
        let h = app.history.as_mut().unwrap();
        assert!(h.app.message.take().unwrap().0.contains("last commit"));
        choose(&mut app, "The commit before");
        assert_eq!(app.history.as_ref().unwrap().at, 0);
        // c goes back to the whole branch, and so does q, rather than close.
        press(&mut app, "c");
        assert!(app.history.is_none());
        assert!(list(&screen(&mut app))[0].contains("CHANGES"));
        app.open_commits(vec![("c3".repeat(20), "One".into())]);
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Act::Redraw
        );
        assert!(app.history.is_none());
        app.open_commits(Vec::new());
        assert!(app.history.is_none());
        assert_eq!(
            app.message.as_ref().unwrap().0,
            "No commits on this branch since its base."
        );
    }

    #[test]
    fn an_added_file_is_shown_alone_and_the_keys_move_through_the_list() {
        let mut app = app();
        press(&mut app, "jj");
        assert_eq!(app.current().unwrap().path, "src/new.js");
        let shown = screen(&mut app);
        let row = shown
            .iter()
            .find(|l| l.contains("export const x"))
            .expect("the new file");
        assert_eq!(
            row.matches("export").count(),
            1,
            "alone, not beside an empty half"
        );
        press(&mut app, "k");
        assert_eq!(app.current().unwrap().path, "src/a.js");
        press(&mut app, "gg");
        assert_eq!(app.current().unwrap().path, "README.md");
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Act::Quit
        );
    }

    #[test]
    fn c_w_and_the_m_arrows_move_between_the_list_and_the_sides() {
        let mut app = app();
        screen(&mut app);
        let ctrl_w = KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL);
        app.key(ctrl_w);
        press(&mut app, "l");
        assert_eq!(app.focus, Focus::Old);
        app.key(ctrl_w);
        press(&mut app, "l");
        assert_eq!(app.focus, Focus::New);
        let alt = |code| KeyEvent::new(code, KeyModifiers::ALT);
        app.key(alt(KeyCode::Left));
        assert_eq!(app.focus, Focus::Old);
        app.key(alt(KeyCode::Left));
        assert_eq!(app.focus, Focus::List);
        // At the edge the workspace's pane is asked for (not here, with no
        // server), and the focus stays.
        app.key(alt(KeyCode::Left));
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn c_w_and_a_direction_under_the_story_cover_asks_for_the_workspaces_pane_beside() {
        let mut app = app();
        app.telling = Telling::Waiting;
        app.cover = Some(Instant::now());
        app.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        app.key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        assert_eq!(app.asked_beside.get(), Some('l'));
        assert!(app.cover.is_some(), "the cover stays up");
        // A key after C-w that is no direction ends the pair, and Esc after
        // it still shows the diff.
        app.asked_beside.set(None);
        app.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(app.asked_beside.get(), None);
        assert!(app.pending.is_none());
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.cover.is_none());
    }

    #[test]
    fn the_workspace_is_told_the_diff_is_ready_once_when_its_covered_story_is_told_or_fails() {
        let mut app = app();
        // Told under the cover: once.
        app.telling = Telling::Waiting;
        app.cover = Some(Instant::now());
        app.covered = true;
        app.told(commits_story());
        assert_eq!(app.readied, 1);
        app.told(commits_story());
        assert_eq!(app.readied, 1, "once a telling");
        // Failed under the cover: once.
        app.telling = Telling::Waiting;
        app.covered = true;
        let id = app.tells;
        app.event(Msg::Heard(id, Heard::Untold("it failed".into())));
        assert_eq!(app.readied, 2);
        // A story never covered (kept, or told ahead) tells nothing.
        app.telling = Telling::Waiting;
        app.told(commits_story());
        assert_eq!(app.readied, 2);
    }

    #[test]
    fn the_cover_is_blank_at_first_then_says_what_is_read() {
        let mut app = app();
        app.telling = Telling::Waiting;
        app.cover = Some(Instant::now());
        assert!(
            screen(&mut app).iter().all(|l| l.is_empty()),
            "blank at first"
        );
        app.cover = Some(Instant::now() - Duration::from_secs(1));
        app.progress = Some(Progress {
            model: String::new(),
            text: r#"{"title": "Two", "chapters": [{"id": "c1", "title": "Return two", "hunks": []}, {"id": "c2", "title": "Sa"#
                .into(),
            started: util::now_secs(),
        });
        let shown = screen(&mut app);
        assert!(
            shown
                .iter()
                .any(|l| l.contains("elling the change as a story"))
        );
        assert!(
            shown.iter().any(|l| l.contains("Read 3 files (+3 −2)")),
            "{shown:?}"
        );
        assert!(shown.iter().any(|l| l.contains("✓ 1. Return two")));
        assert!(shown.iter().any(|l| l.contains("Esc shows the diff now")));
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(
            screen(&mut app).iter().any(|l| l.contains("README.md")),
            "Esc shows the diff"
        );
    }

    #[test]
    fn the_list_past_the_screen_has_a_scroll_bar_that_pages_and_drags() {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let paths: Vec<String> = (0..40).map(|i| format!("f{i:02}.txt")).collect();
        let mut diff = String::new();
        for p in &paths {
            diff.push_str(&format!(
                "diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -1 +1 @@\n-a\n+b\n"
            ));
            app.give_text("L", p, Some("a\n".into()));
            app.give_text("R", p, Some("b\n".into()));
        }
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: paths.iter().map(|p| entry(p, 'M', 1, 1)).collect(),
            diff,
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        let shown = screen(&mut app);
        let bar_col = |shown: &[String]| -> Vec<char> {
            shown
                .iter()
                .take(16)
                .map(|l| l.chars().nth(29).unwrap_or(' '))
                .collect()
        };
        let col = bar_col(&shown);
        assert!(col.contains(&'┃') && col.contains(&'│'), "{shown:#?}");
        let click = |app: &mut App, kind: MouseEventKind, row: u16| {
            app.mouse(MouseEvent {
                kind,
                column: 29,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        click(&mut app, MouseEventKind::Down(MouseButton::Left), 14);
        assert!(app.list_top > 0, "a press below the thumb pages down");
        click(&mut app, MouseEventKind::Drag(MouseButton::Left), 0);
        assert_eq!(app.list_top, 0, "dragged back to the top");
        click(&mut app, MouseEventKind::Up(MouseButton::Left), 0);
        assert!(app.bar_drag.is_none());
    }

    #[test]
    fn the_wheel_scrolls_the_list_past_its_cursor() {
        let mut app = app();
        screen(&mut app);
        let wheel = |app: &mut App, column: u16, down: bool| {
            app.mouse(MouseEvent {
                kind: if down {
                    MouseEventKind::ScrollDown
                } else {
                    MouseEventKind::ScrollUp
                },
                column,
                row: 3,
                modifiers: KeyModifiers::NONE,
            })
        };
        // Past the totals and the blank under them, then past README.md.
        wheel(&mut app, 2, true);
        wheel(&mut app, 2, true);
        let shown = list(&screen(&mut app));
        assert_eq!(app.list_top, 5, "{shown:?}");
        assert!(!shown.iter().any(|l| l.contains("README.md")), "{shown:?}");
        assert_eq!(app.current().unwrap().path, "README.md", "still chosen");
        press(&mut app, "j");
        screen(&mut app);
        assert_eq!(app.list_top, 4, "a key brings the cursor back in sight");
    }

    #[test]
    fn ga_does_nothing_in_the_list_the_diff_or_a_commit_of_the_history() {
        let mut app = app();
        let before = screen(&mut app);
        press(&mut app, "ga");
        assert!(app.message.is_none(), "{:?}", app.message);
        assert_eq!(screen(&mut app), before, "nothing opens over the list");
        // The pair is over: the key after it does its own work.
        press(&mut app, "j");
        assert_eq!(app.current().unwrap().path, "src/a.js", "j moved");
        press(&mut app, "l");
        let before = screen(&mut app);
        press(&mut app, "ga");
        assert!(app.message.is_none(), "{:?}", app.message);
        assert_eq!(screen(&mut app), before, "nothing opens over the diff");
        app.in_history = true;
        press(&mut app, "ga");
        assert!(app.message.is_none(), "{:?}", app.message);
    }

    #[test]
    fn a_message_closes_on_the_next_key_which_goes_on_to_do_its_work() {
        let mut app = app();
        screen(&mut app);
        choose(&mut app, "Copy path:line");
        assert!(app.message.is_some(), "Copied said");
        press(&mut app, "j");
        assert!(app.message.is_none());
        assert_eq!(app.current().unwrap().path, "src/a.js", "and j moved");
        // Esc only closes it, rather than closing the diff from the list.
        choose(&mut app, "Copy path:line");
        let esc = app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(esc, Act::Redraw);
        assert!(app.message.is_none());
    }

    #[test]
    fn the_tints_are_mixed_over_the_terminals_own_background() {
        let mut app = app();
        assert_eq!(app.palette().0, blend(REMOVED, 0x1d1f21, 0.14), "unsaid");
        let mut said = switchboard_ui::terminal::Colors::default();
        said.take(b"\x1b]11;rgb:28/2a/36\x07");
        said.take(b"\x1b]10;rgb:f8/f8/f2\x07");
        app.term = said;
        assert_eq!(app.palette().0, blend(REMOVED, 0x282a36, 0.14));
        assert_eq!(app.palette().3, blend(ADDED, 0x282a36, 0.55));
        // A dark background under the light theme (set by hand) isn't mixed
        // over: the theme's own is.
        app.opts.light = true;
        assert_eq!(app.palette().0, blend(REMOVED, 0xffffff, 0.14));
    }

    /// A key as the Keys view writes it, as the terminal sends it.
    fn events(token: &str) -> Vec<KeyEvent> {
        let plain = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        match token {
            "esc" => vec![KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)],
            "tab" => vec![KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)],
            "←" => vec![KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)],
            "→" => vec![KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)],
            "↵" => vec![KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)],
            "⇧↵" => vec![KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)],
            "S-F10" => vec![KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)],
            t if t.starts_with("C-M-S-") => t[6..]
                .chars()
                .map(|c| {
                    let mods = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT;
                    KeyEvent::new(KeyCode::Char(c), mods)
                })
                .collect(),
            t if t.starts_with('^') => t[1..]
                .chars()
                .map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
                .collect(),
            t => t.chars().map(plain).collect(),
        }
    }

    /// A change of five files, each one line changed: two under `src/`,
    /// a test, a README and a doc.
    fn five() -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let paths = [
            "src/a.rs",
            "src/b.rs",
            "tests/a.rs",
            "README.md",
            "docs/guide.md",
        ];
        let mut diff = String::new();
        for p in paths {
            diff.push_str(&format!(
                "diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -1 +1 @@\n-old\n+new\n"
            ));
            app.give_text("L", p, Some("old\n".into()));
            app.give_text("R", p, Some("new\n".into()));
        }
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: paths.iter().map(|p| entry(p, 'M', 1, 1)).collect(),
            diff,
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        app
    }

    fn listed(app: &App) -> Vec<String> {
        app.order
            .iter()
            .map(|&i| app.entries()[i].path.clone())
            .collect()
    }

    pub(super) fn special(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn a_path_filter_matches_every_word_and_leaves_out_a_bang_word() {
        assert!(path_matches("", "src/a.rs"));
        assert!(path_matches("SRC a.rs", "src/a.rs"));
        assert!(!path_matches("src b.rs", "src/a.rs"));
        assert!(!path_matches("!tests/", "tests/a.rs"));
        assert!(path_matches("!tests/ !", "src/a.rs"));
    }

    #[test]
    fn slash_filters_the_file_list_by_path_and_esc_clears_it() {
        let mut app = five();
        press(&mut app, "/src");
        assert_eq!(listed(&app), ["src/a.rs", "src/b.rs"]);
        assert_eq!(app.at, 0, "the cursor on the first file left");
        let shown = screen(&mut app);
        line_with(&shown, "2 of 5 files");
        // Enter keeps it, and j moves among the files left.
        special(&mut app, KeyCode::Enter);
        press(&mut app, "jj");
        assert_eq!(listed(&app).len(), 2);
        assert_eq!(app.current().unwrap().path, "src/b.rs");
        // / reopens it, Esc clears it.
        press(&mut app, "/");
        special(&mut app, KeyCode::Esc);
        assert_eq!(listed(&app).len(), 5);
        assert!(!screen(&mut app).iter().any(|l| l.contains("of 5 files")));
        // Esc again, in the list, leaves the diff open: with no story, it
        // does nothing.
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Act::Same
        );
    }

    #[test]
    fn a_bang_word_leaves_paths_out_and_nothing_left_says_so() {
        let mut app = five();
        press(&mut app, "/!tests/");
        assert!(!listed(&app).contains(&"tests/a.rs".to_string()));
        assert_eq!(listed(&app).len(), 4);
        special(&mut app, KeyCode::Esc);
        press(&mut app, "/nothing");
        assert!(listed(&app).is_empty());
        line_with(&screen(&mut app), "No file's path matches");
    }

    #[test]
    fn the_filter_line_stays_in_sight_down_a_long_list() {
        let mut app = five();
        app.resize(100, 6);
        press(&mut app, "GG");
        press(&mut app, "/");
        let shown = screen(&mut app);
        assert!(shown[0].contains("5 of 5 files"), "{shown:?}");
        press(&mut app, "s");
        assert!(screen(&mut app)[0].contains("of 5 files"));
    }

    #[test]
    fn the_palettes_reset_ends_typing_the_filter() {
        let mut app = five();
        press(&mut app, "/src");
        app.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        assert!(!app.filtering);
        assert_eq!(app.path_filter, "src", "the filter kept");
        press(&mut app, "j");
        assert_eq!(app.current().unwrap().path, "src/b.rs");
    }

    #[test]
    fn a_click_on_a_button_ends_typing_the_filter() {
        let mut app = five();
        app.opts.easy = true;
        app.resize(220, 16);
        press(&mut app, "/src");
        screen(&mut app);
        let close = BUTTONS
            .iter()
            .position(|(_, p)| *p == Press::Close)
            .unwrap();
        let (_, at) = *app
            .bar
            .iter()
            .find(|(b, _)| *b == Button::Bar(close))
            .unwrap();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x + 1,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(app.mouse(click), Act::Quit);
        assert_eq!(app.path_filter, "src");
    }

    #[test]
    fn every_key_is_safe_while_the_filter_leaves_no_files() {
        for action in actions::ACTIONS {
            let mut presses: Vec<Vec<KeyEvent>> = action
                .binds
                .iter()
                .map(|(bind, _)| vec![bind.event()])
                .collect();
            presses.extend(action.keys.split(' ').map(events));
            {
                for keys in presses {
                    let mut app = five();
                    let paths = [
                        "src/a.rs",
                        "src/b.rs",
                        "tests/a.rs",
                        "README.md",
                        "docs/guide.md",
                    ];
                    app.told(story::Story {
                        chapters: (0..2)
                            .map(|n| story::Chapter {
                                title: format!("Part {n}"),
                                claim: "Why.".into(),
                                ..Default::default()
                            })
                            .collect(),
                        named: paths
                            .iter()
                            .enumerate()
                            .map(|(i, p)| (p.to_string(), (i / 2).min(1) + 1))
                            .collect(),
                        ..Default::default()
                    });
                    press(&mut app, "/nothing");
                    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    for start in ["", "\t"] {
                        if start == "\t" {
                            app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
                        }
                        for event in &keys {
                            app.key(*event);
                        }
                        for keys in ["[", "]", "{", "}", "jkGJK"] {
                            press(&mut app, keys);
                        }
                        screen(&mut app);
                    }
                }
            }
        }
    }

    #[test]
    fn a_click_on_the_empty_filter_line_keeps_typing() {
        let mut app = five();
        press(&mut app, "/");
        screen(&mut app);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 3,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        app.mouse(click);
        assert!(app.filtering);
        press(&mut app, "q");
        assert_eq!(app.path_filter, "q");
    }

    #[test]
    fn an_alt_arrow_to_the_diff_ends_typing_the_filter() {
        let mut app = five();
        press(&mut app, "/src");
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        assert!(!app.filtering);
        assert_ne!(app.focus, Focus::List);
        assert_eq!(app.path_filter, "src");
    }

    #[test]
    fn the_filter_stays_through_the_change_read_again() {
        let mut app = five();
        press(&mut app, "/src");
        special(&mut app, KeyCode::Enter);
        let change = app.change.clone().unwrap();
        app.refreshed(change);
        assert_eq!(listed(&app), ["src/a.rs", "src/b.rs"]);
    }

    #[test]
    fn the_keys_view_lists_keys_the_diff_takes() {
        // Each key of the table does something wherever its row says it
        // works, in a fresh diff with that part having the keys.
        let place = |here: Where| -> App {
            let mut app = match here {
                Where::List | Where::Side => app(),
                Where::Outline | Where::Column => story_app(),
            };
            if matches!(here, Where::Side | Where::Column) {
                app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            }
            assert_eq!(app.keys_at(), here);
            app
        };
        for action in actions::ACTIONS {
            for here in action.works {
                for (bind, does) in action.binds {
                    let mut app = place(*here);
                    let act = app.key(bind.event());
                    assert_ne!(act, Act::Same, "{} ({does:?}) in {here:?}", action.keys);
                }
            }
        }
        // ga is none of them, and the groups are the box's and the cover.
        let groups = key_groups();
        let keys: Vec<String> = groups
            .iter()
            .flat_map(|(_, rows)| rows.iter().map(|(k, _)| k.clone()))
            .collect();
        assert!(
            !keys.iter().any(|k| k.split(' ').any(|t| t == "ga")),
            "{keys:?}"
        );
        assert_eq!(groups.len(), 6);
        assert_eq!(groups[0].0, "M-d's diff");
    }

    pub(super) fn mouse(app: &mut App, kind: MouseEventKind, x: u16, y: u16) -> Act {
        app.mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    }

    pub(super) const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
    pub(super) const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
    pub(super) const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

    /// Where `text` is on the screen: its column and row.
    pub(super) fn place_of(shown: &[String], text: &str) -> (u16, u16) {
        let y = line_with(shown, text);
        let before = &shown[y][..shown[y].find(text).unwrap()];
        (before.chars().count() as u16, y as u16)
    }

    /// What was last put on the clipboard, read back from the escape sent
    /// for it (OSC 52), which is taken.
    pub(super) fn clipboard(app: &mut App) -> String {
        let sent = String::from_utf8(std::mem::take(&mut app.out)).unwrap();
        let Some(at) = sent.rfind("\x1b]52;c;") else {
            return String::new();
        };
        let coded = sent[at + 7..].trim_end_matches('\x07');
        let value = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        let mut bytes = Vec::new();
        for four in coded.trim_end_matches('=').as_bytes().chunks(4) {
            let n = four
                .iter()
                .fold(0u32, |n, c| (n << 6) | u32::from(value(*c)))
                << (6 * (4 - four.len()));
            bytes.extend_from_slice(&n.to_be_bytes()[1..four.len()]);
        }
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn a_drag_in_a_side_copies_its_text_without_line_numbers_or_the_other_side() {
        let mut app = app();
        press(&mut app, "j");
        let shown = screen(&mut app);
        let (x, y) = place_of(&shown, "function f() {");
        let (x, y) = {
            // The new side's copy of the line, right of the old side's.
            let (ow, _) = app.side_widths();
            let from = (app.diff_area().x + ow) as usize;
            let rest: String = shown[y as usize].chars().skip(from).collect();
            let _ = x;
            (from as u16 + place_of(&[rest], "function f() {").0, y)
        };
        // Three whole lines, from the first's start to the last's end.
        mouse(&mut app, DOWN, x, y);
        assert_eq!(mouse(&mut app, DRAG, x + 40, y + 2), Act::Redraw);
        mouse(&mut app, UP, x + 40, y + 2);
        assert_eq!(clipboard(&mut app), "function f() {\n  return 2;\n}");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 3 lines");
        // What is selected is lit, and stays until a key or a click.
        app.message = None;
        let drawn = draw(&mut app);
        assert_eq!(drawn[(x, y + 1)].bg, Color::Indexed(239));
        assert_ne!(
            drawn[(x - 2, y + 1)].bg,
            Color::Indexed(239),
            "not the numbers"
        );
        // y copies it again; Esc clears it before anything else.
        press(&mut app, "y");
        assert_eq!(clipboard(&mut app), "function f() {\n  return 2;\n}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.selection.is_none() && app.message.is_none());
        assert_eq!(app.focus, Focus::New, "Esc cleared the selection alone");
        // The y before it waits for no second key: the next key is its own.
        let at = app.cur;
        press(&mut app, "j");
        assert_eq!(app.cur, at + 1);
        // And so is the key after y, when it isn't yp's or yl's.
        draw(&mut app);
        mouse(&mut app, DOWN, x, y);
        mouse(&mut app, DRAG, x + 3, y);
        mouse(&mut app, UP, x + 3, y);
        let at = app.cur;
        press(&mut app, "yj");
        assert!(app.selection.is_none());
        assert_eq!(app.cur, at + 1);
        // By characters: from inside one line to inside the next, backwards.
        draw(&mut app);
        mouse(&mut app, DOWN, x + 7, y + 1);
        mouse(&mut app, DRAG, x + 9, y);
        mouse(&mut app, UP, x + 9, y);
        assert_eq!(clipboard(&mut app), "f() {\n  return");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 2 lines");
    }

    #[test]
    fn a_double_click_copies_a_word_and_a_triple_click_its_line() {
        let mut app = app();
        press(&mut app, "j");
        let shown = screen(&mut app);
        let (x, y) = place_of(&shown, "return 2;");
        mouse(&mut app, DOWN, x + 2, y);
        mouse(&mut app, UP, x + 2, y);
        assert!(app.out.is_empty(), "a click copies nothing");
        mouse(&mut app, DOWN, x + 2, y);
        mouse(&mut app, UP, x + 2, y);
        assert_eq!(clipboard(&mut app), "return");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 1 line");
        mouse(&mut app, DOWN, x + 2, y);
        mouse(&mut app, UP, x + 2, y);
        assert_eq!(clipboard(&mut app), "  return 2;");
    }

    #[test]
    fn v_then_y_copies_the_lines_text_and_ends_the_selection() {
        let mut app = app();
        press(&mut app, "j");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        press(&mut app, "ggVjy");
        assert_eq!(clipboard(&mut app), "function f() {\n  return 2;");
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 2 lines");
        assert_eq!(app.visual, None, "y ends it, as Vim's leaves Visual mode");
        // The file's own text, a tab a tab, though the screen shows spaces.
        app.give_text("R", "src/a.js", Some("if (x) {\n\treturn 2;\n}\n".into()));
        app.files.clear();
        app.lines.clear();
        press(&mut app, "ggVjy");
        assert_eq!(clipboard(&mut app), "if (x) {\n\treturn 2;");
        // The key after y does its own work.
        press(&mut app, "ggVjy");
        let at = app.cur;
        press(&mut app, "j");
        assert_eq!((app.visual, app.cur), (None, at + 1));
        // In the list, v selects files and y copies their paths.
        app.focus = Focus::List;
        press(&mut app, "ggvjy");
        assert_eq!(clipboard(&mut app), "README.md\nsrc/a.js");
        assert_eq!(app.list_visual, None);
        // Esc closes the message, and then, with no story, does nothing.
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.key(esc), Act::Redraw);
        assert_eq!(app.key(esc), Act::Same);
        // A side's selection is none of the list's: easy mode's buttons
        // move to the list with it left behind.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        press(&mut app, "v");
        app.press(Button::Bar(0));
        assert_eq!((app.focus, app.list_visual), (Focus::List, None));
    }

    #[test]
    fn a_drag_in_the_file_list_copies_its_rows_and_a_click_still_chooses_a_file() {
        let mut app = app();
        let shown = screen(&mut app);
        let (_, first) = place_of(&list(&shown), "README.md");
        let (_, second) = place_of(&list(&shown), "a.js");
        mouse(&mut app, DOWN, 0, first);
        mouse(&mut app, DRAG, 29, second);
        mouse(&mut app, UP, 29, second);
        let rows: Vec<String> = [first, second]
            .iter()
            .map(|y| list(&shown)[*y as usize].trim_end().to_string())
            .collect();
        assert!(rows[0].contains("README.md") && rows[1].contains("a.js"));
        assert_eq!(clipboard(&mut app), rows.join("\n"));
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 2 lines");
        // A press and a release on one cell selects nothing.
        app.message = None;
        let shown = screen(&mut app);
        let (x, y) = place_of(&list(&shown), "new.js");
        mouse(&mut app, DOWN, x, y);
        mouse(&mut app, DRAG, x, y);
        mouse(&mut app, UP, x, y);
        assert_eq!(app.current().unwrap().path, "src/new.js");
        assert!(app.selection.is_none() && app.out.is_empty() && app.message.is_none());
        // A drag from the list's empty rows selects nothing of the diff
        // beside them.
        draw(&mut app);
        mouse(&mut app, DOWN, 5, 12);
        mouse(&mut app, DRAG, 20, 13);
        mouse(&mut app, UP, 20, 13);
        assert!(app.selection.is_none() && app.out.is_empty());
    }

    #[test]
    fn a_selection_stays_on_its_text_as_the_wheel_scrolls_and_copies_what_scrolled_away() {
        let mut app = added_files(&["a.rs", "b.rs"], 60);
        let shown = screen(&mut app);
        let path = app.current().unwrap().path.clone();
        let (x, y) = place_of(&shown, &format!("{path} line 6"));
        mouse(&mut app, DOWN, x, y);
        draw(&mut app);
        mouse(&mut app, DRAG, x + 4, y + 1);
        // The wheel under the held mouse: the end follows the text there.
        for _ in 0..4 {
            mouse(&mut app, MouseEventKind::ScrollDown, x + 4, y + 1);
            draw(&mut app);
        }
        let shown = screen(&mut app);
        assert!(!shown.iter().any(|l| l.ends_with(&format!("{path} line 6"))));
        mouse(&mut app, UP, x + 4, y + 1);
        // To the fifth column of line 19, now under the mouse.
        let lines: Vec<String> = (6..=18).map(|i| format!("{path} line {i}")).collect();
        assert_eq!(clipboard(&mut app), format!("{}\n{path}", lines.join("\n")));
        assert_eq!(app.message.as_ref().unwrap().0, "Copied 14 lines");
        // A press on the scroll bar scrolls under the selection, kept.
        app.message = None;
        draw(&mut app);
        let bar = app.diff_area().right() - 1;
        let row = app.diff_area().y + app.head_height() as u16 + 1;
        mouse(&mut app, DOWN, bar, row);
        mouse(&mut app, UP, bar, row);
        assert!(app.selection.is_some());
    }

    #[test]
    fn a_turn_of_the_wheel_under_a_held_drag_copies_the_rows_it_took_off_the_screen() {
        let mut app = added_files(&["a.rs", "b.rs"], 60);
        let shown = screen(&mut app);
        let path = app.current().unwrap().path.clone();
        // A drag along the first row in sight, then the wheel, which takes
        // that row and the two after it off the screen at once.
        let (x, y) = place_of(&shown, &format!("{path} line 1"));
        mouse(&mut app, DOWN, x, y);
        draw(&mut app);
        mouse(&mut app, DRAG, x + 3, y);
        mouse(&mut app, MouseEventKind::ScrollDown, x + 3, y);
        draw(&mut app);
        mouse(&mut app, UP, x + 3, y);
        assert_eq!(
            clipboard(&mut app),
            format!("{path} line 1\n{path} line 2\n{path} line 3\n{path}")
        );
    }

    #[test]
    fn a_line_wrapped_is_copied_as_one_with_nothing_added_where_it_wraps() {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let long = "let answer = compute(first_argument, second_argument, third_argument);";
        app.give_text("R", "src/long.rs", Some(format!("{long}\nshort\n")));
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: vec![entry("src/long.rs", 'A', 2, 0)],
            diff: format!(
                "diff --git a/src/long.rs b/src/long.rs\n--- /dev/null\n+++ b/src/long.rs\n@@ -0,0 +1,2 @@\n+{long}\n+short\n"
            ),
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        let shown = screen(&mut app);
        let (x, y) = place_of(&shown, "let answer");
        let (_, last) = place_of(&shown, "short");
        assert!(
            last > y + 1,
            "the long line takes more than a row: {shown:?}"
        );
        mouse(&mut app, DOWN, x, y);
        mouse(&mut app, DRAG, x + 60, last);
        mouse(&mut app, UP, x + 60, last);
        assert_eq!(clipboard(&mut app), format!("{long}\nshort"));
        // A triple click on its second row takes the whole line.
        app.message = None;
        draw(&mut app);
        for _ in 0..3 {
            mouse(&mut app, DOWN, x + 2, y + 1);
            mouse(&mut app, UP, x + 2, y + 1);
        }
        assert_eq!(clipboard(&mut app), long);
    }

    /// The answer `story_app` is told: the case, four chapters whose plan
    /// is one figure (counting and the topics feed the page, the store
    /// feeds counting), and the test of counting. The formatting of
    /// src/fmt.rs is in no chapter, and Cargo.lock is generated.
    pub(super) const STORY_ANSWER: &str = r#"{"title": "Signups map", "problem": "Today, the event page lists signups as a table.",
      "before": "The event page lists signups as a table.", "after": "A map shows signups by ZIP code.",
      "why": "Organizers asked where people come from.", "instead": "of a chart, since ZIPs are places.", "watch": "ZIPs with few signups.",
      "example": {"file": "src/count.test.rs", "test": "counts", "name": "no signups", "input": "None.", "output": "0."},
      "chapters": [
        {"id": "c1", "title": "Wire the page", "claim": "The page shows the map.", "how": "page() calls both.", "why": "", "decided": "Topics under the map.", "instead": "of beside it", "watch": "",
         "hunks": ["src/page.rs#1"], "files": []},
        {"id": "c2", "title": "Count the signups", "claim": "Signups are counted by ZIP.", "hunks": [{"id": "src/count.rs#1", "note": "The count."}]},
        {"id": "c3", "title": "Draw the topics", "claim": "Topics get a callout.", "hunks": ["src/topics.rs#1"]},
        {"id": "c4", "title": "Store each outline", "claim": "Each ZIP's outline is kept.", "hunks": ["src/store.rs#1"]}
      ],
      "flow": true, "edges": [{"from": "c1", "to": "you", "says": "the map"}, {"from": "c2", "to": "c1", "says": "3"},
        {"from": "c4", "to": "c2", "says": "zip"}, {"from": "c3", "to": "c1", "says": "topics"}],
      "tests": [{"id": "src/count.test.rs#1", "covers": ["src/count.rs#1"]}]}"#;

    /// A change of seven files told as `answer`, on a screen large enough
    /// for the Story view.
    pub(super) fn story_app_told(opts: Options, answer: &str) -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts, 120, 40, tx);
        let added = [
            (
                "src/store.rs",
                "pub fn store_outline(zip: &str) {\n    keep(zip);\n}\n",
            ),
            (
                "src/count.rs",
                "pub fn count_signups() -> usize {\n    store_outline(\"x\");\n    0\n}\n",
            ),
            (
                "src/count.test.rs",
                "fn counts() {\n    assert_eq!(count_signups(), 0);\n}\n",
            ),
            ("src/topics.rs", "pub fn topics() -> usize {\n    3\n}\n"),
            (
                "src/page.rs",
                "pub fn page() {\n    count_signups();\n    topics();\n}\n",
            ),
        ];
        let mut diff = String::new();
        let mut entries = Vec::new();
        for (path, text) in added {
            let lines = text.lines().count();
            diff.push_str(&format!(
                "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{lines} @@\n"
            ));
            for line in text.lines() {
                diff.push_str(&format!("+{line}\n"));
            }
            app.give_text("R", path, Some(text.into()));
            entries.push(entry(path, 'A', lines, 0));
        }
        diff.push_str(
            "diff --git a/src/fmt.rs b/src/fmt.rs\n--- a/src/fmt.rs\n+++ b/src/fmt.rs\n@@ -1 +1 @@\n-fn  spaced() {}\n+fn spaced() {}\n",
        );
        app.give_text("L", "src/fmt.rs", Some("fn  spaced() {}\n".into()));
        app.give_text("R", "src/fmt.rs", Some("fn spaced() {}\n".into()));
        entries.push(entry("src/fmt.rs", 'M', 1, 1));
        diff.push_str(
            "diff --git a/Cargo.lock b/Cargo.lock\n--- a/Cargo.lock\n+++ b/Cargo.lock\n@@ -1 +1 @@\n-v1\n+v2\n",
        );
        app.give_text("L", "Cargo.lock", Some("v1\n".into()));
        app.give_text("R", "Cargo.lock", Some("v2\n".into()));
        entries.push(entry("Cargo.lock", 'M', 1, 1));
        let change = Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            left: "L".into(),
            right: "R".into(),
            entries,
            diff,
            ..Default::default()
        };
        let (told, files, hunks) = story::told_of(&change);
        let paths: Vec<String> = told.iter().map(|e| e.path.clone()).collect();
        let mut story = story::parse(answer, &paths, &files, &hunks).unwrap();
        story::check_example(&mut story, &files, &hunks);
        story.model = "sonnet".into();
        // Told at a fixed time, at the commit the diff is read at.
        story.told_at = Some(TOLD_AT);
        story.told_on = Some("R".into());
        app.loaded(change);
        app.told(story);
        app
    }

    /// When the fixture's story was told.
    const TOLD_AT: i64 = 1_700_000_000_000;

    /// The story told again, changed by `change`.
    fn retell(app: &mut App, change: impl FnOnce(&mut Story)) {
        let mut story = app.told.clone().unwrap();
        change(&mut story);
        app.told(story);
    }

    pub(super) fn story_app() -> App {
        story_app_told(opts(), STORY_ANSWER)
    }

    pub(super) fn enter(app: &mut App) {
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    fn key(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// The story app in the Diff view, `path` chosen in the file list.
    fn files_at(path: &str) -> App {
        let mut app = story_app();
        app.show_files();
        app.focus = Focus::List;
        let at = app
            .order
            .iter()
            .position(|&i| app.entries()[i].path == path)
            .unwrap();
        app.show_at(at);
        app
    }

    /// The outline's index of an entry.
    fn item_index(app: &App, item: reading::Item) -> usize {
        app.items().iter().position(|it| *it == item).unwrap()
    }

    /// The chapter the story puts `path`'s first hunk in.
    fn chapter_of(app: &App, path: &str) -> usize {
        app.story.as_ref().unwrap().hunks[path][0].chapter
    }

    #[test]
    fn esc_from_a_side_then_the_list_reaches_the_story_at_the_files_chapter() {
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        for path in ["src/count.rs", "src/count.test.rs"] {
            let mut app = files_at(path);
            key(&mut app, KeyCode::Tab);
            assert_ne!(app.focus, Focus::List);
            assert_ne!(app.key(esc), Act::Quit);
            assert_eq!(app.focus, Focus::List);
            assert_ne!(app.key(esc), Act::Quit, "{path}: the diff stays open");
            assert!(app.on_story(), "{path}");
            assert_eq!(app.focus, Focus::List);
            let chapter = chapter_of(&app, path);
            assert_eq!(
                app.reader.item,
                item_index(&app, reading::Item::Chapter(chapter)),
                "{path}"
            );
            assert_eq!(app.section(), chapter, "{path}: the column shows it");
        }
        // A generated file: its own entry.
        let mut app = files_at("Cargo.lock");
        assert_ne!(app.key(esc), Act::Quit);
        assert!(app.on_story());
        assert_eq!(app.reader.item, item_index(&app, reading::Item::LeftOut(0)));
    }

    #[test]
    fn esc_in_the_outline_leaves_the_diff_open_and_unchanged() {
        let mut app = story_app();
        press(&mut app, "j");
        let item = app.reader.item;
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Act::Same
        );
        assert!(app.on_story());
        assert_eq!((app.focus, app.reader.item), (Focus::List, item));
    }

    #[test]
    fn the_story_switch_from_the_files_goes_where_esc_goes() {
        let mut app = files_at("src/topics.rs");
        app.choose_mode(Mode::Story);
        assert!(app.on_story());
        let chapter = chapter_of(&app, "src/topics.rs");
        assert_eq!(
            app.reader.item,
            item_index(&app, reading::Item::Chapter(chapter))
        );
    }

    #[test]
    fn a_kept_filter_matching_no_file_says_slash_edits_it_and_esc_reaches_the_top() {
        let mut app = files_at("src/count.rs");
        press(&mut app, "/nothing");
        line_with(&screen(&mut app), "Backspace or esc widens it");
        special(&mut app, KeyCode::Enter);
        line_with(
            &screen(&mut app),
            "No file's path matches “nothing”. / edits it.",
        );
        // Esc clears the filter kept, then reaches the Story view.
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.key(esc), Act::Redraw);
        assert_eq!(app.path_filter, "");
        assert!(!app.on_story());
        assert_ne!(app.key(esc), Act::Quit);
        assert!(app.on_story());
    }

    #[test]
    fn esc_leaves_the_loading_screen_and_the_refreshed_storys_spinner_open_and_q_closes() {
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let mut app = app();
        app.loading = Some("Reading the change…".into());
        assert_eq!(app.key(esc), Act::Same);
        assert_eq!(app.key(q), Act::Quit);
        // A commit's loading screen: Esc goes back to the branch.
        app.in_history = true;
        assert_eq!(app.key(esc), Act::Quit);
        // A refreshed story being told, in the Story view's place.
        let mut app = story_app();
        app.story = None;
        app.telling = Telling::Waiting;
        assert!(app.mode != Mode::Diff && !app.has_story_view());
        assert_eq!(app.key(esc), Act::Same);
        assert_eq!(app.key(q), Act::Quit);
    }

    #[test]
    fn the_story_opens_on_the_case_with_its_plan_as_one_figure_and_the_outline_beside_it() {
        let mut app = story_app();
        assert!(app.on_story(), "the Story view the first time");
        retell(&mut app, |s| s.from_plan = Some(true));
        // At 120 columns the plan is too wide for one row: numbered, in
        // a box with its count on the top edge.
        let shown = screen(&mut app);
        let plan = line_with(&shown, "╭─ The plan ─");
        assert!(shown[plan].contains("4 chapters, outside in"), "{shown:#?}");
        assert!(shown[plan + 1].contains("│ 1  Wire the page"), "{shown:#?}");
        app.resize(160, 48);
        let shown = screen(&mut app);
        let row = |text: &str| line_with(&shown, text);
        assert!(shown[row("Signups map")].contains("Signups map"));
        let size = row("6 files  +18");
        assert_eq!(size, row("Signups map"), "the count on the title's bar");
        assert!(
            shown[size + 1].contains("1 generated file left out"),
            "{shown:#?}"
        );
        assert!(row("╭─ Problem ─") < row("For you"));
        assert!(shown[row("╭─ Before")].contains("╭─ After"));
        assert!(shown[row("╭─ Example · no signups")].contains("src/count.test.rs › counts"));
        // The plan: you, then the page, counting and the store in a row,
        // the topics under the page's next column.
        // A figure holds boxes, so its title is a bar, not a box.
        let plan = row(" The plan ");
        assert!(!shown[plan].contains("╭"), "{shown:#?}");
        let top = plan
            + 1
            + shown[plan + 1..]
                .iter()
                .position(|l| l.contains("│ You │"))
                .unwrap();
        let boxes = &shown[top];
        let at = |name: &str| boxes.find(name);
        assert!(at("You") < at("Wire the page"), "{shown:#?}");
        assert!(at("Wire the page") < at("Count the signups"));
        assert!(at("Count the signups") < at("Store each outline"));
        assert!(
            shown[top + 1..top + 8]
                .iter()
                .any(|l| l.contains("Draw the topics")),
            "the topics under the top row: {shown:#?}"
        );
        assert!(row("╭─ Decision ─") > plan);
        assert!(shown[row("Instead  of a chart")].contains("since ZIPs are places"));
        let told = story::said_at(TOLD_AT);
        assert!(
            row(&format!(
                "From the plan note and the commits. Told by Sonnet at {told} on R."
            )) > row("Watch")
        );
        // When it was told and at which commit: the one read, so no more;
        // another, after a rebase that left the diff as it was, the same
        // change; none kept, unsaid; no model kept, "Told at".
        let case = |app: &mut App| {
            let lines = screen(app);
            lines[line_with(&lines, "From the plan note")].clone()
        };
        retell(&mut app, |s| s.told_on = Some("9f8e7d6c5b4a".into()));
        let said = case(&mut app);
        assert!(
            said.contains(&format!(
                "Told by Sonnet at {told} on 9f8e7d6 · the same change"
            )),
            "{said:?}"
        );
        retell(&mut app, |s| s.told_on = None);
        assert!(case(&mut app).contains(&format!("Told by Sonnet at {told}.")));
        retell(&mut app, |s| s.model.clear());
        assert!(case(&mut app).contains(&format!("commits. Told at {told}.")));
        // The outline: the case, the chapters told outside in, then the
        // rest, and what was left out, at the list's own width, which
        // fits its longest path.
        let cols = usize::from(app.list_width);
        let outline: Vec<String> = shown
            .iter()
            .map(|l| l.chars().take(cols).collect())
            .collect();
        let at = |text: &str| line_with(&outline, text);
        assert!(at("The case") < at("OUTSIDE IN"));
        assert!(at("1 Wire the page") < at("4 Store each outline"));
        assert!(at("4 Store each outline") < at("THE REST"));
        assert!(at("THE REST") < at("5 Also changed"));
        assert!(at("5 Also changed") < at("6 Tests"));
        assert!(at("6 Tests") < at("LEFT OUT"));
        assert!(outline[at("Cargo.lock")].contains("lockfile"));
        assert!(at("Enter shows them in Diff") > at("Cargo.lock"));
    }

    #[test]
    fn every_hunk_is_in_one_chapter_and_the_counts_add_up_to_the_header() {
        let app = story_app();
        let story = app.story.as_ref().unwrap();
        assert_eq!(story.hunks["src/fmt.rs"][0].chapter, 5, "Also changed");
        assert_eq!(story.hunks["src/count.test.rs"][0].chapter, 6, "Tests");
        assert!(!story.hunks.contains_key("Cargo.lock"));
        let mut sum = story::Count::default();
        for c in &story.counts {
            sum.add(*c);
        }
        assert_eq!(sum, story.total);
        assert_eq!(story.total.files, 6);
        assert_eq!(story.left.files, 1);
    }

    /// The story app with a schema in chapter 2, its table the counting
    /// function's.
    fn schema_app() -> App {
        story_app_told(opts(), &schema_answer())
    }

    fn schema_answer() -> String {
        STORY_ANSWER.replace(
            r#""note": "The count."}]}"#,
            r#""note": "The count."}], "schema": [
              {"name": "count_signups", "change": "added", "hunks": ["src/count.rs#1"], "columns": [
                {"name": "store_outline", "change": "added", "type": "usize", "why": ""}]}]}"#,
        )
    }

    /// The column's lines of chapter `n`, which it goes to.
    fn chapter_lines(app: &mut App, n: usize) -> Vec<String> {
        app.go_to_section(n);
        app.column_lines()
    }

    #[test]
    fn a_chapter_with_a_schema_draws_its_box_counted_on_its_top_edge_a_blank_row_apart() {
        let mut app = schema_app();
        let lines = chapter_lines(&mut app, 2);
        let at = |text: &str| line_with(&lines, text);
        let schema = at("─ Schema ─");
        assert!(lines[schema].starts_with("╭─ Schema "), "{lines:#?}");
        assert!(
            lines[schema].contains("1 table changed  ·  1 column with no reason given ─╮"),
            "{}",
            lines[schema]
        );
        // Its claim in a box over it, a blank row between them.
        let claim = at("─ Claim · How · Why ─");
        assert!(lines[claim + 1].contains("Signups are counted by ZIP."));
        assert!(lines[schema - 2].starts_with("╰"), "{lines:#?}");
        assert!(lines[schema - 1].trim().is_empty(), "{lines:#?}");
        // Its tables inside; Vim reads the sides as spaces, so a line ends
        // on its last word.
        let table = at("count_signups");
        assert!(lines[table].starts_with("   ") && lines[table].ends_with("added"));
        // No box inside another: one top edge open at a time.
        for line in lines.iter().filter(|l| l.starts_with('│')) {
            assert!(!line[3..].contains('╭'), "a box in a box: {lines:#?}");
        }
    }

    #[test]
    fn a_chapter_with_no_notes_or_schema_draws_no_box_for_them() {
        let mut app = story_app();
        let two = chapter_lines(&mut app, 2).join("\n");
        assert!(two.contains("Claim · How · Why"), "{two}");
        assert!(!two.contains("Decision"), "{two}");
        assert!(!two.contains("Schema"), "{two}");
        let one = chapter_lines(&mut app, 1).join("\n");
        assert!(one.contains("Decision"), "{one}");
    }

    #[test]
    fn lines_copied_from_a_box_leave_its_sides_out_and_a_click_on_a_pinned_row_takes_it() {
        let mut app = story_app();
        enter(&mut app);
        app.resize(120, 8);
        let lines = chapter_lines(&mut app, 2);
        let claim = line_with(&lines, "Signups are counted by ZIP.");
        app.reader.cur = claim;
        press(&mut app, "kvjy");
        assert_eq!(
            clipboard(&mut app),
            "Claim · How · Why\nSignups are counted by ZIP."
        );
        // Scrolled into a file, a click on the pinned Files bar takes the
        // bar, not the line under it.
        let line = line_with(&lines, "pub fn count_signups");
        app.reader.top = line;
        app.reader.cur = line + 3;
        screen(&mut app);
        app.click_reading_row(0, 0);
        assert!(app.column_lines()[app.reader.cur].contains("Files"));
    }

    #[test]
    fn a_drag_across_a_box_copies_its_line_without_the_sides() {
        let mut app = story_app();
        let shown = screen(&mut app);
        let (x, y) = place_of(&shown, "Today, the event page");
        // From its first word to past the box's right side.
        mouse(&mut app, DOWN, x, y);
        mouse(&mut app, DRAG, x + 100, y);
        draw(&mut app);
        mouse(&mut app, UP, x + 100, y);
        assert_eq!(
            clipboard(&mut app),
            "Today, the event page lists signups as a table."
        );
    }

    #[test]
    fn a_scrolled_box_keeps_its_top_edge_and_the_files_their_bar_and_header() {
        // A file after the one scrolled through, so each place below is one
        // the column can scroll to.
        let answer = schema_answer().replace(
            r#""note": "The count."}]"#,
            r#""note": "The count."}, "src/topics.rs#1"]"#,
        );
        let mut app = story_app_told(opts(), &answer);
        enter(&mut app);
        app.resize(120, 8);
        let lines = chapter_lines(&mut app, 2);
        // Under the switcher.
        let top = app.column_rect().y as usize + app.lead() as usize;
        // Into the Schema box, past its top edge.
        let edge = line_with(&lines, "─ Schema ─");
        app.reader.top = edge + 1;
        app.reader.cur = edge + 2;
        let shown = screen(&mut app);
        assert!(shown[top].contains("╭─ Schema "), "{shown:#?}");
        // Into a file's lines, past the Files bar and the file's header.
        let line = line_with(&lines, "pub fn count_signups");
        app.reader.top = line;
        app.reader.cur = line + 3;
        let shown = screen(&mut app);
        assert!(shown[top].contains("Files") && shown[top].contains("2 files"));
        assert!(shown[top + 1].contains("╭──"), "{shown:#?}");
        assert!(shown[top + 2].contains("src/count.rs"), "{shown:#?}");
        // At the file's last line its edge and header let go, the bar
        // alone staying, rather than an edge over the bottom edge.
        let last = line_with(&lines, "pub fn count_signups") + 3;
        assert!(lines[last + 1].contains("╰"), "{lines:#?}");
        app.reader.top = last;
        app.reader.cur = last;
        let shown = screen(&mut app);
        assert!(shown[top].contains("Files"), "{shown:#?}");
        assert!(shown[top + 1].contains("4 + }"), "{shown:#?}");
        assert!(shown[top + 2].contains("╰"), "{shown:#?}");
        // Two rows before it, the same: the header never goes alone.
        app.reader.top = last - 2;
        app.reader.cur = last;
        let shown = screen(&mut app);
        assert!(shown[top].contains("Files"), "{shown:#?}");
        assert!(!shown[top + 1].contains("╭"), "{shown:#?}");
        app.reader.top = line;
        app.reader.cur = line + 3;
        screen(&mut app);
        // The cursor moved up under them takes the column back.
        app.reader.cur = line;
        screen(&mut app);
        assert!(app.reader.top < line, "{}", app.reader.top);
    }

    #[test]
    fn a_chapter_reads_under_its_strip_and_the_brackets_step_the_chapters() {
        let mut app = story_app();
        // Enter on the case reads from it; ] goes to chapter 1.
        enter(&mut app);
        assert_eq!(app.focus, Focus::New);
        press(&mut app, "]");
        assert_eq!(app.section(), 1);
        press(&mut app, "]");
        assert_eq!(app.section(), 2);
        let shown = screen(&mut app);
        let row = |text: &str| line_with(&shown, text);
        let head = row("2  Count the signups");
        // The strip under its title: the four chapters, the second lit.
        let strip = &shown[head + 1];
        assert!(
            strip.contains("Wire the page") || strip.contains("1"),
            "{strip}"
        );
        assert!(row("Signups are counted by ZIP.") > head);
        assert!(shown[row("src/count.rs")].contains("+4"));
        assert!(shown.iter().any(|l| l.contains("The count.")), "its note");
        // [ goes back.
        press(&mut app, "[");
        assert_eq!(app.section(), 1);
    }

    #[test]
    fn the_habits_come_in_place_under_the_watch_line_and_tab_steps_through_their_places() {
        use crate::habits::{Finding, Habit, Habits, Look, Place};
        let mut app = story_app();
        let before = chapter_lines(&mut app, 1);
        assert!(!before.iter().any(|l| l.contains("Habits")), "unasked");
        app.habits_found(Habits {
            look: Look::Found,
            findings: vec![Finding {
                chapter: 1,
                habit: Habit::Duplicate,
                says: "It repeats keep() in the store.".into(),
                places: vec![
                    Place {
                        path: "src/store.rs".into(),
                        line: 2,
                        code: "keep(zip);".into(),
                    },
                    Place {
                        path: "src/lib.rs".into(),
                        line: 7,
                        code: "fn keep(".into(),
                    },
                ],
            }],
            cut: vec![],
        });
        let case = chapter_lines(&mut app, 0);
        assert!(
            case.iter()
                .any(|l| l.contains("Habits") && l.contains("1 habit: 1 duplicate"))
        );
        let lines = chapter_lines(&mut app, 1);
        let says = lines
            .iter()
            .position(|l| l.contains("Repeats") && l.contains("It repeats keep()"))
            .expect("the finding in its chapter");
        assert!(
            lines[says + 1].contains("↗ src/store.rs:2") && lines[says + 1].contains("keep(zip);")
        );
        assert!(lines[says + 2].contains("↗ src/lib.rs:7"));
        // Tab from the column's top steps to each place, then the outline.
        app.focus = Focus::New;
        app.reader.cur = 0;
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.reader.cur, says + 1);
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.reader.cur, says + 2);
        key(&mut app, KeyCode::BackTab);
        assert_eq!(app.reader.cur, says + 1);
        // Enter alone, with no workspace, copies the place.
        enter(&mut app);
        assert_eq!(
            app.message.as_ref().map(|m| m.0.as_str()),
            Some("Copied src/store.rs:2: the code view is the workspace's")
        );
        // Past the last, the switcher, then the outline.
        app.reader.cur = says + 2;
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.switching, Some(0));
        key(&mut app, KeyCode::Tab);
        assert_eq!((app.switching, app.focus), (None, Focus::List));
    }

    #[test]
    fn habits_coming_in_keep_the_chapter_read_and_follow_a_hunk_that_is_cut() {
        use crate::habits::{Cut, Habits, Look};
        let cut = || Habits {
            look: Look::Found,
            findings: vec![],
            cut: vec![Cut {
                id: "src/topics.rs#1".into(),
                why: "Nothing calls it.".into(),
            }],
        };
        let title = |app: &App| {
            let story = app.story.as_ref().unwrap();
            story.chapter(app.section()).unwrap().title.clone()
        };
        // Could be cut comes in before Tests, which stays shown and lit.
        let mut app = story_app();
        app.go_to_section(6);
        press(&mut app, "l");
        press(&mut app, "jj");
        let line = app.column_text(app.reader.cur);
        app.habits_found(cut());
        assert_eq!(title(&app), "Tests");
        assert_eq!(app.column_text(app.reader.cur), line);
        let item = reading::Item::Chapter(app.section());
        assert_eq!(app.reader.item, item_index(&app, item));
        // A line of the hunk cut is followed there.
        let mut app = story_app();
        let lines = chapter_lines(&mut app, 3);
        app.reader.cur = line_with(&lines, "pub fn topics");
        app.habits_found(cut());
        assert_eq!(title(&app), "Could be cut");
        assert!(app.column_text(app.reader.cur).contains("pub fn topics"));
        // As a line drawn the same in an earlier chapter is: src/page.rs's
        // line 4 is a lone brace too.
        let one = |id: &str| Habits {
            cut: vec![Cut {
                id: id.into(),
                why: "Nothing calls it.".into(),
            }],
            ..cut()
        };
        let mut app = story_app();
        let lines = chapter_lines(&mut app, 2);
        app.reader.cur = line_with(&lines, "4 + }");
        app.habits_found(one("src/count.rs#1"));
        assert_eq!(title(&app), "Could be cut");
        assert!(app.column_text(app.reader.cur).contains("4 + }"));
        // Also changed with nothing left in it: what it held, not the case.
        let mut app = story_app();
        app.go_to_section(5);
        assert_eq!(title(&app), "Also changed");
        app.habits_found(one("src/fmt.rs#1"));
        assert_eq!(title(&app), "Could be cut");
        assert_eq!(app.reader.cur, 0);
    }

    #[test]
    fn a_chapter_gone_on_a_refresh_leaves_the_outline_on_the_one_the_column_shows() {
        // Also changed (5) empties as the change is read again: Tests is 5.
        let mut app = story_app();
        app.go_to_section(6);
        let spot = app.reader.cur;
        app.trail_jump();
        let change = app.change.as_mut().unwrap();
        let at = change.diff.find("diff --git a/src/fmt.rs").unwrap();
        let end = change.diff[at + 1..]
            .find("diff --git")
            .map_or(change.diff.len(), |i| at + 1 + i);
        change.diff.replace_range(at..end, "");
        change.entries.retain(|e| e.path != "src/fmt.rs");
        let told = app.told.clone();
        assert!(app.story_again(told));
        assert_eq!(app.section(), 5);
        let item = item_index(&app, reading::Item::Chapter(5));
        assert_eq!((app.reader.item, app.reader.cur), (item, spot));
        assert!(app.column_text(0).contains("Tests"));
        // Back to a chapter no longer there: the last there is.
        app.go_to_section(1);
        press(&mut app, "H");
        assert_eq!((app.section(), app.reader.item), (5, item));
    }

    #[test]
    fn back_to_a_generated_file_chosen_lights_it_wherever_its_entry_now_is() {
        use crate::habits::{Cut, Habits, Look};
        let mut app = story_app();
        app.go_to_section(2);
        app.reader.item = item_index(&app, reading::Item::LeftOut(0));
        enter(&mut app);
        assert_eq!(app.mode, Mode::Diff);
        // Could be cut comes in over it while the file is read.
        app.habits_found(Habits {
            look: Look::Found,
            findings: vec![],
            cut: vec![Cut {
                id: "src/topics.rs#1".into(),
                why: "Nothing calls it.".into(),
            }],
        });
        press(&mut app, "H");
        assert!(app.on_story());
        assert_eq!(app.section(), 2);
        assert_eq!(app.reader.item, item_index(&app, reading::Item::LeftOut(0)));
    }

    #[test]
    fn go_to_its_test_from_the_outline_the_hunks_menu_and_the_diff_list() {
        let mut app = story_app();
        // t on chapter 2 in the outline goes to its test, in Tests.
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Down);
        assert_eq!(
            app.items()[app.reader.item],
            super::reading::Item::Chapter(2)
        );
        press(&mut app, "t");
        assert_eq!(app.focus, Focus::New);
        assert_eq!(app.section(), 6);
        assert!(app.column_lines()[app.reader.cur].contains("fn counts()"));
        // In the Diff list, t on a file with no test says so.
        app.show_files();
        assert_eq!(app.mode, Mode::Diff);
        app.focus = Focus::List;
        let at = |app: &App, path: &str| {
            app.order
                .iter()
                .position(|&i| app.entries()[i].path == path)
                .unwrap()
        };
        app.show_at(at(&app, "src/topics.rs"));
        press(&mut app, "t");
        assert_eq!(
            app.message.as_ref().map(|m| m.0.as_str()),
            Some(super::reading::NO_TEST)
        );
        // And on counting, its test.
        app.message = None;
        app.show_at(at(&app, "src/count.rs"));
        press(&mut app, "m");
        let shown = screen(&mut app);
        assert!(
            shown.iter().any(|l| l.contains("Go to its test")),
            "{shown:#?}"
        );
    }

    #[test]
    fn enter_on_a_generated_file_left_out_shows_it_in_diff() {
        let mut app = story_app();
        let i = app
            .items()
            .iter()
            .position(|item| matches!(item, super::reading::Item::LeftOut(_)))
            .unwrap();
        app.reader.item = i;
        enter(&mut app);
        assert_eq!(app.mode, Mode::Diff);
        assert_eq!(app.current().unwrap().path, "Cargo.lock");
    }

    #[test]
    fn the_views_are_story_and_diff_and_none_but_diff_with_the_setting_off() {
        let mut app = story_app();
        press(&mut app, "m");
        let shown = screen(&mut app);
        assert!(shown.iter().any(|l| l.contains("Story")));
        assert!(shown.iter().any(|l| l.contains("Diff")));
        assert!(
            !shown
                .iter()
                .any(|l| l.contains("Talk") || l.contains("Map "))
        );
        let mut off = story_app_told(
            Options {
                story: false,
                ..opts()
            },
            STORY_ANSWER,
        );
        assert_eq!(off.mode, Mode::Diff);
        assert!(!off.has_story_view());
        let _ = screen(&mut off);
    }

    /// A file of a test's own for the list's width, in a folder made new
    /// for the test, so nothing already in the temporary directory is
    /// written through.
    fn width_file(test: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "switchboard-diff-{test}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).expect("a folder of the test's own");
        dir.join("diff-list-width")
    }

    fn remove_width_file(file: &Path) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The diff opened with the list's width kept in `file`.
    fn app_keeping(file: &Path) -> App {
        let mut app = app();
        app.keep_width_in(file.to_path_buf());
        app
    }

    const RESIZE: KeyModifiers = KeyModifiers::CONTROL
        .union(KeyModifiers::ALT)
        .union(KeyModifiers::SHIFT);

    #[test]
    fn a_drag_of_the_list_s_edge_sets_its_width_which_the_next_diff_opens_at() {
        let file = width_file("drag");
        let mut app = app_keeping(&file);
        assert_eq!(app.list_width, LIST_WIDTH, "no file is the default");
        // The edge is the column after the list's last, lit under the mouse.
        assert_eq!(mouse(&mut app, MouseEventKind::Moved, 30, 3), Act::Redraw);
        let accent = Tone::Accent.fg(&app.theme());
        assert_eq!(draw(&mut app)[(30, 3)].fg, accent);
        assert_eq!(mouse(&mut app, MouseEventKind::Moved, 40, 3), Act::Redraw);
        assert_ne!(draw(&mut app)[(30, 3)].fg, accent);
        mouse(&mut app, DOWN, 30, 3);
        assert_eq!(mouse(&mut app, DRAG, 42, 5), Act::Redraw);
        assert_eq!(app.list_width, 42);
        assert_eq!(app.diff_area().x, 43);
        assert_eq!(draw(&mut app)[(42, 3)].fg, accent, "lit while dragged");
        assert!(!file.exists(), "nothing is kept as the mouse moves");
        // No wider than half the screen, no narrower than 24 columns.
        mouse(&mut app, DRAG, 90, 5);
        assert_eq!(app.list_width, 50);
        mouse(&mut app, DRAG, 3, 5);
        assert_eq!(app.list_width, 24);
        mouse(&mut app, DRAG, 42, 5);
        mouse(&mut app, UP, 42, 5);
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "42");
        assert!(app.selection.is_none(), "the drag selected nothing");
        // The next diff opens at it, not at its longest path's.
        assert_eq!(app_keeping(&file).list_width, 42);
        let (tx, _rx) = channel();
        let mut next = App::new(opts(), 100, 16, tx);
        next.keep_width_in(file.clone());
        next.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: vec![entry("src/a.js", 'M', 1, 1)],
            diff: String::new(),
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        assert_eq!(next.list_width, 42);
        remove_width_file(&file);
    }

    #[test]
    fn the_pane_resize_keys_set_the_list_s_width_while_the_list_has_the_keys() {
        let file = width_file("keys");
        let mut app = app_keeping(&file);
        assert_eq!(app.focus, Focus::List);
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE)),
            Act::Redraw
        );
        assert_eq!(app.list_width, 35);
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "35");
        // The chord without its Shift is no resize; with the letter in
        // its upper case it is the same key.
        let unshifted = KeyModifiers::CONTROL | KeyModifiers::ALT;
        app.key(KeyEvent::new(KeyCode::Char('h'), unshifted));
        assert_eq!(app.list_width, 35);
        app.key(KeyEvent::new(KeyCode::Char('H'), RESIZE));
        assert_eq!(app.list_width, 30);
        app.key(KeyEvent::new(KeyCode::Char('h'), RESIZE));
        app.key(KeyEvent::new(KeyCode::Char('h'), RESIZE));
        assert_eq!(app.list_width, 24, "no narrower than 24 columns");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "24");
        // In a side of the diff the keys are the workspace's.
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE)),
            Act::Same
        );
        assert_eq!(app.list_width, 24);
        // So they are with the menu open, which keeps the keys it had.
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        press(&mut app, "m");
        assert!(app.menu.is_some());
        app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE));
        assert_eq!(app.list_width, 24);
        assert!(app.menu.is_some());
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        // The keys the workspace names are the ones taken.
        app.resize_keys = vec![ResizeKey::parse("M-Right", "3").unwrap()];
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        assert_eq!(app.list_width, 27);
        app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE));
        assert_eq!(app.list_width, 27);
        assert_eq!(ResizeKey::parse("C-M-S-h", "0"), None);
        assert_eq!(ResizeKey::parse("not a key", "5"), None);
        // A key that keeps its own meaning in the diff is no resize key.
        assert_eq!(ResizeKey::parse("Escape", "5"), None);
        assert_eq!(ResizeKey::parse("Enter", "-5"), None);
        remove_width_file(&file);
    }

    #[test]
    fn e_goes_between_the_width_set_and_the_longest_path() {
        let file = width_file("widen");
        let mut app = app_keeping(&file);
        // A path of 26 columns, which with its status and counts (14 more)
        // fits in 40.
        if let Some(change) = app.change.as_mut() {
            change.entries[0].path = "a/longer/path/to/a/file.rs".into();
        }
        mouse(&mut app, DOWN, 30, 3);
        mouse(&mut app, DRAG, 26, 3);
        mouse(&mut app, UP, 26, 3);
        assert_eq!(app.list_width, 26);
        press(&mut app, "E");
        assert_eq!(app.list_width, 40);
        // A screen of another width keeps the width E gave it.
        app.resize(90, 16);
        assert_eq!(app.list_width, 40);
        press(&mut app, "E");
        assert_eq!(app.list_width, 26);
        // One at the width set takes it as a narrow screen lets.
        app.resize(50, 16);
        assert_eq!(app.list_width, 25);
        app.resize(100, 16);
        assert_eq!(app.list_width, 26);
        remove_width_file(&file);
    }

    #[test]
    fn use_the_file_list_s_default_width_in_the_menu_forgets_the_width_kept() {
        let file = width_file("default");
        let mut app = app_keeping(&file);
        // Its last option, past the menu's first screen: up from the first.
        let offered = |app: &mut App| {
            app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
            screen(app)
                .iter()
                .any(|l| l.contains("Use the file list's default width"))
        };
        // With no width of its own the menu doesn't offer it.
        press(&mut app, "m");
        assert!(!offered(&mut app));
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE));
        assert_eq!(app.list_width, 35);
        // A right click on the list opens the menu, which offers it last.
        let right = MouseEventKind::Down(MouseButton::Right);
        assert_eq!(mouse(&mut app, right, 4, 3), Act::Redraw);
        assert!(offered(&mut app));
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.menu.is_none());
        assert_eq!(app.list_width, LIST_WIDTH);
        assert_eq!(app.set_width, None);
        assert!(!file.exists(), "no file is the default");
        assert_eq!(app_keeping(&file).list_width, LIST_WIDTH);
        remove_width_file(&file);
    }

    /// The diff with one file whose first lines are long enough to wrap,
    /// and a short last line.
    fn app_wrapping() -> App {
        let (tx, _rx) = channel();
        let mut app = App::new(opts(), 100, 16, tx);
        let long = |w: &str| format!("{} {w}", "word ".repeat(40).trim_end());
        let old: String = (0..6)
            .map(|i| format!("{}\n", long(&format!("old{i}"))))
            .collect();
        let new: String = (0..6)
            .map(|i| format!("{}\n", long(&format!("new{i}"))))
            .collect();
        let old = format!("{old}last\n");
        let new = format!("{new}last\n");
        let mut diff =
            "diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n@@ -1,7 +1,7 @@\n".to_string();
        for i in 0..6 {
            diff.push_str(&format!("-{}\n", long(&format!("old{i}"))));
        }
        for i in 0..6 {
            diff.push_str(&format!("+{}\n", long(&format!("new{i}"))));
        }
        diff.push_str(" last\n");
        app.give_text("L", "f.txt", Some(old));
        app.give_text("R", "f.txt", Some(new));
        app.loaded(Change {
            top: PathBuf::from("/repo"),
            base: "origin/main".into(),
            why: git::Why::default(),
            left: "L".into(),
            right: "R".into(),
            entries: vec![entry("f.txt", 'M', 6, 6)],
            diff,
            staged: None,
            raw_commits: String::new(),
            uncommitted: None,
            marked: Default::default(),
            unmerged: false,
            branch: None,
        });
        app
    }

    /// The row of the diff the cursor's screen line is part of.
    fn cursor_row(app: &mut App) -> Option<usize> {
        let cur = app.cur;
        match app.screen_lines().get(cur) {
            Some(Line::Pair { row, .. }) => Some(*row),
            _ => None,
        }
    }

    #[test]
    fn the_cursor_stays_on_its_row_as_every_change_of_width_wraps_the_lines_anew() {
        let file = width_file("anchor");
        let mut app = app_wrapping();
        app.keep_width_in(file.clone());
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        // The cursor on the last line of the file, past the wrapped ones.
        press(&mut app, "G");
        let row = cursor_row(&mut app);
        assert!(row.is_some());
        let before = app.screen_lines().len();
        // A wider list: the sides narrower, the long lines on more rows.
        while app.focus != Focus::List {
            app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        }
        for _ in 0..4 {
            app.key(KeyEvent::new(KeyCode::Char('l'), RESIZE));
        }
        assert_eq!(app.list_width, 50);
        assert!(app.screen_lines().len() > before, "the lines wrapped anew");
        assert_eq!(cursor_row(&mut app), row, "a key");
        // A drag back, E, and the pane resized each keep it there too.
        mouse(&mut app, DOWN, 50, 3);
        mouse(&mut app, DRAG, 26, 3);
        mouse(&mut app, UP, 26, 3);
        assert_eq!(cursor_row(&mut app), row, "a drag");
        press(&mut app, "E");
        assert_eq!(cursor_row(&mut app), row, "E");
        app.resize(70, 16);
        assert_eq!(cursor_row(&mut app), row, "the pane resized");
        // In sight in the view.
        assert!(app.cur >= app.top && app.cur < app.top + app.body_height());
        remove_width_file(&file);
    }

    #[test]
    fn a_selection_by_v_keeps_its_rows_through_a_new_width() {
        let file = width_file("visual");
        let mut app = app_wrapping();
        app.keep_width_in(file.clone());
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        press(&mut app, "G");
        press(&mut app, "V");
        let start = app.visual.unwrap();
        let start_row = match app.screen_lines().get(start) {
            Some(Line::Pair { row, .. }) => *row,
            _ => panic!("v started on a row"),
        };
        app.resize(70, 16);
        let now = app.visual.unwrap();
        assert!(
            matches!(app.screen_lines().get(now), Some(Line::Pair { row, .. }) if *row == start_row)
        );
        remove_width_file(&file);
    }
}

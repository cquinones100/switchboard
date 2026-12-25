//! What a native client and the server say to each other, as plain data
//! (src/mux/native/mod.rs says when each is sent). Carried by `proto`'s
//! `ClientMsg::Native`, `ServerMsg::Native` and `ServerMsg::NativeData`.
//! Every place in a box is in cells, from 0 at its top left.
//!
//! A change an older client would misread, or a message an older server
//! would not know, bumps `VERSION`; a field added reads with a default and
//! doesn't.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::mission::described;
pub use crate::mission::described::Mission;
use crate::mux::input::{Key, Mouse};
use crate::mux::{Direction, PaneId, TabId};
pub use crate::ui::windows::Window;
use switchboard_ui::describe::{Act, Described};

/// This protocol's version, which each side names as a client attaches.
pub const VERSION: u32 = 11;

/// The tab the client has in front and the pane in it with the keys, which
/// are its own: what a key, a paste or a command is for, whatever the session
/// has in front in a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct On {
    pub tab: TabId,
    /// None where it shows none of the tab's panes.
    pub pane: Option<PaneId>,
}

/// What a native client sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromNative {
    /// What it has in front, as it attaches, as the server says its version
    /// again after an upgrade, and as it changes.
    Here(On),
    /// The repository its own sidebar is filtered to in each session, by the
    /// directory of the main clone, one with no filter left out: as it
    /// attaches, as the server says its version again, and as it changes.
    Repositories(BTreeMap<String, PathBuf>),
    /// A key pressed, as the server's input names one, or a character
    /// typed. Easy mode's Cmd keys come as the Ctrl-Alt-Shift ones Ghostty
    /// sends for them (src/mux/passthrough.rs).
    Key { on: Option<On>, key: Key },
    /// A key for the program in the pane alone, which no binding takes (one
    /// pressed with Option while Cmd is the app's `M-`).
    Program { on: Option<On>, key: Key },
    /// Text pasted.
    Paste { on: Option<On>, text: String },
    /// The window took or lost the keys.
    Focus(bool),
    /// The menu bar is opening: the commands as they are now, sent when
    /// they differ from the last.
    Commands,
    /// A command chosen in the menu bar, by its name.
    Run { on: Option<On>, name: String },
    /// A command of the row chosen in its sidebar, by its name, for the
    /// tab or the pane listed there, in front or not.
    Listed { on: On, name: String },
    /// The command its own palette ran something of, by its name, which the
    /// habits count as a pick of the palette's.
    Picked(String),
    /// Whether the client can show notifications, as macOS allows it: said
    /// once it knows and as it changes. Until then none is sent to it.
    Notices(bool),
    /// A tab to bring to the front, chosen in a notification or the menu.
    Open(TabId),
    /// An answer chosen on a notification (`Answer::reply`), for the prompt
    /// it was shown for.
    Answer {
        pane: PaneId,
        prompt: String,
        reply: String,
    },
    /// A reply typed on a notification, for the prompt it was shown for.
    Reply {
        pane: PaneId,
        prompt: Option<String>,
        text: String,
    },
    /// The window the keys and pastes after this are typed in, as you go
    /// from one to the other.
    Front(Window),
    /// What the mouse did to a box (`Boxes`), by its id. Its keys are typed
    /// as any other.
    Act { id: u64, act: Act },
    /// The mouse over a box shown as cells, at a cell of its own.
    Over { id: u64, mouse: Mouse },
    /// What the mouse did in mission control's window.
    Mission(described::Act),
    /// What a client drawing mission control's views itself
    /// (`Attach`'s `own_views`) has in front there, as it changes: none
    /// once it has closed.
    /// While it is one, a `Key` is typed there.
    Viewing(Option<Viewing>),
    /// Of the view the client has open in a tab (`ToNative::View`).
    View { tab: TabId, said: ViewSaid },
}

/// A view of a client's own mission control, and how it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viewing {
    /// By its key (`ViewId::key`), or `tabs`.
    pub view: String,
    /// The chosen item, by its id.
    pub item: Option<String>,
    /// The filter's text.
    pub filter: Option<String>,
    /// The views shown beside it, with several at once.
    pub others: Vec<String>,
    /// The day chosen in the Reminders view's month, or the one Calendar shows
    /// (`2026-11-10`), none for today.
    #[serde(default)]
    pub day: Option<String>,
}

/// A PR or a ticket the client shows in a view it draws itself, by the core
/// protocol's id (src/mux/native/views.rs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Viewed {
    Pr {
        pr: String,
        /// Whether the tab follows others to choose from, and whether this
        /// is of the branch it has checked out, which is what its conflicts
        /// and its failing checks are looked for on.
        several: bool,
        own: bool,
    },
    Ticket(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewSaid {
    /// Closed by its own key or button.
    Closed,
    /// Whether it covers its pane now, and whether it has the keys while
    /// that pane is the one in front, as either changes.
    Stands { covers: bool, keys: bool },
    /// What its menu can do now, by the names the views have for it
    /// (`read-again`), for the palette to list.
    Offers(Vec<String>),
    /// The pictures its text shows that it hasn't: Mermaid diagrams by their
    /// source, and pictures by their links. Each comes as `ViewPicture`.
    Pictures {
        diagrams: Vec<String>,
        links: Vec<String>,
    },
}

/// What the server sends a native client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToNative {
    /// The first message, and again from the build an upgrade put in place:
    /// the version the server speaks. A client of another is then ended.
    Hello { version: u32 },
    /// The client is to bring this tab to its front, or give this pane of
    /// it the keys: something it did would have moved the session there.
    Go { tab: TabId, pane: Option<PaneId> },
    /// A pane something it did opened, and where among the tab's panes it is
    /// to show it.
    Show {
        tab: TabId,
        pane: PaneId,
        place: Place,
    },
    /// A command that only moves around or arranges its screen, by its name,
    /// which it does itself (`guise::is_the_apps`).
    Do(String),
    /// How its panes are drawn and typed in, as it attaches and as it
    /// changes.
    Look(Look),
    /// A pane's page is to be opened again where it is already.
    Load(PaneId),
    /// Copy mode on the last of these words in a pane's rows, selected.
    Find { pane: PaneId, words: String },
    /// The boxes up, as they or what they hold change.
    Boxes(Boxes),
    /// Mission control as its window shows it, as it changes; none once it
    /// has closed.
    Mission(Option<Box<Mission>>),
    /// Text for the clipboard.
    Clipboard(String),
    /// Files to show together in the client's Quick Look, by their paths,
    /// which the client reads itself (src/mux/native/preview.rs).
    Preview { files: Vec<String> },
    /// Whether your notes and the open tabs are to be in Spotlight's index
    /// (Settings' `mac_spotlight`), as the client attaches and as it
    /// changes: on, the client indexes them all; off, it removes all it
    /// indexed (src/mux/native/spotlight.rs).
    Spotlight { on: bool },
    /// While that is on, a tab opened, closed, was renamed or
    /// changed directory.
    TabsChanged {},
    /// Pictures the client may let go of: the server sends one again before
    /// it places it again.
    Forget(Vec<u64>),
    /// How the keys are pressed, as the client attaches and as the bindings
    /// or `mac_meta_key` change.
    Keys(Keys),
    /// The palette's commands, for the menu bar and the app's own palette.
    Commands(Vec<Command>),
    /// The palette was asked for, by its key, a button or a command: the
    /// client opens its own.
    Palette {},
    /// Mission control was asked for on a view, by a key, a command or a
    /// step back: the client opens its own there.
    OpenView(Viewing),
    /// The client's own mission control is left, for a tab or by its key.
    CloseViews {},
    /// A notification to show.
    Notice(Notice),
    /// The tabs waiting on you, each time they change.
    Waiting(Waiting),
    /// The client is to open its own view of a PR or a ticket in a tab, have
    /// the one open there show it, or close it (`None`).
    View { tab: TabId, view: Option<AppView> },
    /// Its pane has the keys now rather than the view beside it.
    ViewLeft { tab: TabId },
    /// Something of its menu's for the view open in a tab to do itself, by
    /// its name.
    ViewRun { tab: TabId, offer: String },
    /// A picture the view open in a tab asked for, by its source or its
    /// link, and the key its pixels are sent by, none for a diagram that
    /// can't be drawn.
    ViewPicture {
        tab: TabId,
        of: String,
        key: Option<u64>,
    },
}

/// A view of a client's own open by a pane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppView {
    pub shown: Viewed,
    pub over: PaneId,
    /// Whether it goes over the pane, else in half of the pane's room.
    pub covers: bool,
    /// Whether it has the keys while the pane is the one in front.
    pub keys: bool,
}

/// Where a pane goes among those a client shows of its tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// On this side of that pane, taking this percent of the room the two
    /// have, or half. A tool may stand in for the pane it is beside.
    Beside {
        of: PaneId,
        side: Direction,
        percent: Option<u16>,
        stands_in: bool,
    },
    /// In that pane's place, which has it back once this one closes.
    Instead { of: PaneId },
}

impl Place {
    /// A pane split from another.
    pub(crate) fn split(of: PaneId, side: Direction, percent: Option<u16>) -> Place {
        Place::Beside {
            of,
            side,
            percent,
            stands_in: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// Whether the theme is for a light background, which the client's own
    /// text and background then follow, else for a dark one.
    pub light: bool,
    /// The panes that take easy mode's Cmd keys (src/mux/passthrough.rs):
    /// none while a box over them keeps the keys.
    pub easy: Vec<PaneId>,
    /// What the health light names (src/health.rs), nothing while all is well.
    pub stopped: Vec<String>,
}

/// The key the app takes as `M-`, the values of Settings' `mac_meta_key`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Meta {
    Option,
    Cmd,
}

/// How the workspace's keys are pressed in the app, `M-` written as Alt
/// (src/mux/native/mac_keys.rs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub meta: Meta,
    /// The `M-` keys left to macOS and the app's own menus.
    pub kept: Vec<Key>,
    /// Each bound key, as it is pressed and the key to send for it. One in
    /// neither is sent as it is.
    pub bound: Vec<(Key, Key)>,
    /// The keys that move a pane's edge, and by how many columns, left below
    /// none.
    pub edges: Vec<EdgeKey>,
    /// What opens the palette, which `Command` lists no command for.
    pub palette: Shortcut,
    /// The bound keys that aren't `M-`'s, and those of them whose next key
    /// is the workspace's too, whatever it is.
    pub plain: Vec<Key>,
    pub starts: Vec<Key>,
    /// The keys bound with no prefix, as they are sent.
    pub alone: Vec<Key>,
    /// What goes to each tab, the first's first, which `Command` lists for
    /// the first alone.
    pub tabs: Vec<Shortcut>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeKey {
    pub key: Key,
    pub columns: i32,
}

/// The keys something is run by, as they are pressed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    /// The one key, Cmd written as Alt; none for keys pressed one after
    /// another, or with none bound.
    pub key: Option<Key>,
    /// In the Mac's marks, empty with none.
    pub written: String,
}

/// A command of the palette's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub words: String,
    /// The menu it is in: its first tag.
    pub menu: String,
    /// The one key that runs it, as it is pressed, Cmd written as Alt.
    pub key: Option<Key>,
    /// Its key in the Mac's marks, for one `key` can't say: keys pressed
    /// one after another, or the front app's own. Empty with none.
    pub written: String,
    /// It can't be used now.
    pub hidden: bool,
    /// More on it.
    pub detail: String,
    /// All its tags.
    pub tags: Vec<String>,
    /// The core protocol's actions it is, which the app's palette runs in its
    /// place: two when it goes back and forth (`sides::core_actions`).
    pub actions: Vec<String>,
    /// Whether it is the frontend's own rather than the server's
    /// (`sides::side`): it moves around the client's screen.
    pub own: bool,
    /// For a command of the app in front, what `run-in-app` takes for it;
    /// none for one run by its name alone.
    pub in_app: Option<String>,
}

/// A notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub title: String,
    pub text: String,
    /// The tab it is about, which a click on it opens.
    pub tab: Option<TabId>,
    /// What to answer, for a Claude waiting on you.
    pub ask: Option<Ask>,
}

/// What a waiting Claude can be told from a notification: one of `answers`,
/// and always words of your own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub pane: PaneId,
    /// The prompt its screen shows, by its id, `None` when it can't be read.
    pub prompt: Option<String>,
    pub answers: Vec<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// What `FromNative::Answer` sends back.
    pub reply: String,
    pub label: String,
}

/// The tabs waiting on you, in the order of their numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// Whether the badge and the menu show at all (Settings'
    /// `notifications`).
    pub on: bool,
    pub tabs: Vec<WaitingTab>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingTab {
    pub tab: TabId,
    pub number: usize,
    pub name: String,
    /// What it waits on, in a few words; empty when nothing said.
    pub about: String,
    /// Whether you have looked at it since it began to wait, which takes it
    /// off the badge.
    pub seen: bool,
}

/// What the bytes of a `ServerMsg::NativeData` are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Data {
    /// A picture's pixels, 8-bit RGBA (not premultiplied), row by row, sent
    /// once for its key. It may come after the box that places it.
    Picture { key: u64, width: u32, height: u32 },
    /// A PDF `switchboard look` shows, whole, sent once for its key.
    Pdf { key: u64 },
}

/// The boxes a client draws itself, over or beside its panes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boxes {
    /// The window that has the keys, which the client brings to the front
    /// when it changes.
    pub front: Window,
    /// Bottom first, the last in each window taking its keys.
    pub shown: Vec<Shown>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub id: u64,
    pub window: Window,
    /// The tab it is about, as its header names it.
    pub about: Option<String>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// A menu, a question, a list or a message.
    Described(Described),
    /// A box of its own kind, as cells.
    Cells(Cells),
    /// What `switchboard look` shows beside a tab's pane.
    Looks(Looks),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cells {
    pub cols: u16,
    pub rows: u16,
    pub lines: Vec<Row>,
    pub cursor: Option<Cursor>,
    pub pictures: Vec<Placed>,
    /// Its place among the panes; in the window's middle, over them all, with
    /// none.
    pub seat: Option<Seat>,
    /// Whether what is typed goes on to what is under it: a tip, the
    /// restart's steps.
    #[serde(default)]
    pub passes_keys: bool,
}

/// The place of a box that leaves the panes around it to be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// The pane it is over; beside them all with none.
    pub pane: Option<PaneId>,
    pub has_keys: bool,
}

/// Pictures and PDFs beside a pane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looks {
    /// The pane they are for.
    pub pane: PaneId,
    /// Whether they go over that pane, a tool with nothing beside it.
    pub over: bool,
    pub title: String,
    /// The tab's name.
    pub tab: String,
    pub items: Vec<Shot>,
    /// The chosen one, while they have the keys.
    pub chosen: Option<usize>,
    /// The first of those shown, while more are up than fit.
    pub first: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    pub title: String,
    /// The `Data` it is, a picture's or a PDF's.
    pub key: u64,
    pub pdf: bool,
    /// A picture's size in pixels, as its file has it.
    pub width: u32,
    pub height: u32,
}

/// Cells of one row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub y: u32,
    pub runs: Vec<Run>,
}

/// Cells side by side that look alike.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub x: u16,
    /// Each cell's text, empty for one the wide character before it covers.
    /// U+E0B6 and U+E0B4 are the half circles at the ends of a chip, for the
    /// client to draw to the cell's edges.
    pub cells: Vec<String>,
    #[serde(default, skip_serializing_if = "Color::is_default")]
    pub fg: Color,
    #[serde(default, skip_serializing_if = "Color::is_default")]
    pub bg: Color,
    /// Bits: 1 bold, 2 dim, 4 italic, 8 underlined, 16 and 32 blinking, 64
    /// reversed, 128 hidden, 256 crossed out.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attrs: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

/// A color: null for the client's own text or background, a number for one
/// of the 256, or red, green and blue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Color {
    #[default]
    Default,
    Index(u8),
    Rgb([u8; 3]),
}

impl Color {
    pub fn of(color: ratatui::style::Color) -> Color {
        use ratatui::style::Color as C;
        let index = match color {
            C::Reset => return Color::Default,
            C::Rgb(r, g, b) => return Color::Rgb([r, g, b]),
            C::Indexed(n) => n,
            C::Black => 0,
            C::Red => 1,
            C::Green => 2,
            C::Yellow => 3,
            C::Blue => 4,
            C::Magenta => 5,
            C::Cyan => 6,
            C::Gray => 7,
            C::DarkGray => 8,
            C::LightRed => 9,
            C::LightGreen => 10,
            C::LightYellow => 11,
            C::LightBlue => 12,
            C::LightMagenta => 13,
            C::LightCyan => 14,
            C::White => 15,
        };
        Color::Index(index)
    }

    fn is_default(&self) -> bool {
        *self == Color::Default
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    pub blinks: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorShape {
    /// The client's own.
    Default,
    Block,
    Underline,
    Bar,
}

/// A part of a picture in a box. The picture fills a box of `of` cells
/// (columns, rows), of which the part from `from` (column, row) shows at
/// `x`, `y`, `cols` by `rows` cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub key: u64,
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub rows: u16,
    pub from: (u16, u16),
    pub of: (u32, u32),
    /// Whether the picture is stretched to its box, else as large as fits,
    /// its shape kept, in the box's middle.
    pub stretched: bool,
}

//! The server: `switchboard server`, started by the first `switchboard` and
//! left running when every client has gone, as tmux's server was. One task
//! owns everything (the sessions, their tabs, every pane, the clients) and
//! takes `Event`s from everything else: the connections, each pane's reader
//! thread, the timers. It handles them in order and then draws the clients
//! whose screens changed, so no state is ever shared or locked, and a slow
//! lookup elsewhere never holds up a keystroke.
//!
//! A session is a set of tabs; each attached client shows one session's
//! current tab. Tabs are sized to the session's most recently active client,
//! as tmux's `window-size latest` did.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant as TokioInstant;

use super::busy::Busy;
use super::compose::{self, Frame, Screen};
use super::input::{self, Input, Key, KeyCode, Mods, Mouse, MouseButton, MouseKind, Parser};
use super::keys::{Action, Bindings};
use super::layout::Layout;
use super::native::wire::Place as Shows;
use super::native::{Handed, Native};
use super::pane::{Pane, PaneSpawn, PaneView};
use super::proto::{self, ClientMsg, ServerMsg};
use super::scroll::leave_wheel_copy_at_bottom;
use super::terminal::Window;
use super::trail::{Place, Trail};
use super::{Direction, PaneEvent, PaneId, TabId, TermNotice, socket};
use crate::settings;
use crate::sidebar::Sidebar;
use crate::sidebar::serve::Notices;
use crate::tabs::TabNames;
use crate::ui::Ui;
use crate::ui::when::{self, Said};
use crate::{paths, util};

/// The session `switchboard` attaches to when none is named.
pub const DEFAULT_SESSION: &str = "main";
/// Lines of history each pane keeps (tmux.conf's `history-limit`).
pub const HISTORY: usize = 10_000;
/// The tab option naming the directory a tab is about when its panes work
/// elsewhere: the review tab's PR worktree (src/work/serve.rs's `review_pr`),
/// whose Claude stays in the main clone. Saved with the tab's options, and
/// taken away when a pane of the tab is handed over (`respawn`).
pub const TAB_DIR: &str = "@tab_dir";
/// A tab's number, the one it shows everywhere and `M-1` to `M-9` go to:
/// the smallest no other open tab had when it opened, kept while it is open
/// (saved with the layout and handed over with the tab's other options).
pub const TAB_NUMBER: &str = "@tab_number";
/// The tab lands without asking (`1`): queue-and-clean opens its PR or
/// pushes its landing with no question once its own checks pass, and
/// review-loop fixes rather than asks. A tab's own, saved with its options:
/// a worktree tab takes it from Settings' `land_without_asking` as it opens
/// and as the setting changes (`Server::land_as_set`), its menu turns it on or off, and autopilot's
/// "Land without asking" sets it on its tabs as that switch changes. Only
/// the server sets it (`commands::own_mark`).
pub const LAND: &str = "@land";
/// What `LAND` was called while it was autopilot's alone, read from a
/// saved layout or a handover as `LAND` (`land_renamed`).
pub const OLD_LAND: &str = "@autopilot_land";
/// The tab was opened for a worktree's work, or handed it (`land_as_set`),
/// so its `LAND` follows Settings' `land_without_asking` as it changes.
pub const LAND_WORK: &str = "@land_work";

/// A tab's options as a build before `LAND` saved them: `OLD_LAND` read
/// as `LAND`.
pub fn land_renamed(
    mut opts: std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    if let Some(v) = opts.remove(OLD_LAND) {
        opts.entry(LAND.into()).or_insert(v);
    }
    opts
}
/// How often tab names are read again from their panes' directories.
const TICK: Duration = Duration::from_secs(2);
/// Two clicks this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Idle this long counts as away (the sidebar daemon's AWAY_MS).
pub const AWAY_MS: f64 = 10.0 * 60_000.0;
/// Lines the wheel scrolls at a time.
const WHEEL_LINES: i32 = 3;
/// How long a server ending waits for its panes' programs to end once hung
/// up, before it goes and their terminals with it.
const HANG_UP_WAIT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u32);

/// Where a new tab opens, by one rule: a tab that something you did opens
/// (a key, a palette command, a menu's choice, a card's action, a command
/// run without `-d`) comes to the front, so it is what you see; one the
/// workspace opens on its own (autopilot's, the day's loop tabs, the
/// Notifications window, the Slack relay's) stays behind the one in front.
/// Several opened at once open behind and the first is fronted after
/// (`Server::front`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    Front,
    Background,
}

/// What the server task is told.
pub enum Event {
    /// A terminal attached.
    Attach {
        id: ClientId,
        session: Option<String>,
        cols: u16,
        rows: u16,
        /// What the terminal says it is (its `TERM`, `TERM_PROGRAM`,
        /// `COLORTERM` and version, and `WindowsTerminal` in Windows
        /// Terminal, `client::attaching_as`).
        term: String,
        /// Where the terminal's `switchboard` ran: a session made for it
        /// starts there.
        cwd: Option<PathBuf>,
        tx: mpsc::UnboundedSender<ServerMsg>,
        /// Its connection, for handing it to a new build.
        hold: mpsc::UnboundedSender<Hold>,
        /// How far behind its connection is (src/mux/frames.rs).
        backlog: Arc<super::frames::Backlog>,
        /// What a native client said of itself (src/mux/native).
        native: Option<Box<Handed>>,
    },
    Input(ClientId, Vec<u8>),
    /// What a native client did (src/mux/native).
    Native(ClientId, super::native::wire::FromNative),
    /// What something a native client did goes on to
    /// (src/mux/native/guise.rs).
    As(ClientId, Box<Event>),
    Resize(ClientId, u16, u16),
    /// A terminal's window as it attached or resized: its cell in pixels and
    /// its screen's scale, each where it said it (src/mux/terminal.rs).
    Window(ClientId, Window),
    /// A client left or its connection ended.
    Gone(ClientId),
    /// A command from a shell or a hook, answered on `reply`.
    Command {
        args: Vec<String>,
        cwd: PathBuf,
        pane: Option<String>,
        stdin: Option<Vec<u8>>,
        by_hand: bool,
        reply: oneshot::Sender<Answer>,
    },
    /// A browser view's frame (src/mux/frames.rs), answered once it is
    /// sent on, with whether it was.
    Frame(
        Box<super::frames::Arrived>,
        oneshot::Sender<super::frames::Taken>,
    ),
    /// A client's connection caught up after frames passed it over
    /// (src/mux/frames.rs's `Backlog`).
    FramesOwed(ClientId),
    /// Time for a client's held ESC to count as the Escape key.
    FlushInput(ClientId),
    /// Time for a client's held tab digits to go to their tab, unless
    /// another digit put the wait off (src/mux/tab_digits.rs).
    TabDigits(ClientId),
    /// Something to run on the server's task, sent from off it
    /// (`CtxExt::off_task`).
    Run(super::part::Run),
    /// One of a part's events, for the part of that type (src/mux/part.rs).
    Part(std::any::TypeId, Box<dyn std::any::Any + Send>),
    Tick,
    Quit,
}

/// How a command is answered: with its reply, or, for `switchboard
/// upgrade`, by handing its connection back to be answered by the build the
/// server restarts on (src/mux/upgrade.rs).
#[derive(Debug)]
pub enum Answer {
    Reply(Reply),
    Keep(oneshot::Sender<tokio::net::UnixStream>),
}

/// A command's answer: its exit code, what it printed and what it said went wrong.
#[derive(Debug, Default)]
pub struct Reply {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Reply {
    pub fn ok(stdout: impl Into<String>) -> Reply {
        Reply {
            code: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    pub fn fail(why: impl Into<String>) -> Reply {
        let mut stderr = why.into();
        if !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        Reply {
            code: 1,
            stdout: String::new(),
            stderr,
        }
    }
}

pub struct Session {
    pub name: String,
    pub tabs: Vec<TabId>,
    pub current: TabId,
    pub last: Option<TabId>,
    /// The places (tabs and mission control's views) visited before and
    /// after the current one, for M-{, M-} and M-Tab.
    pub trail: Trail,
    /// The size its tabs are laid out for: its latest client's.
    pub cols: u16,
    pub rows: u16,
    /// The columns the sidebar takes on the left, its line beside the panes
    /// included; 0 with none (src/sidebar).
    pub sidebar: u16,
    /// The sidebar's own width in columns, its line beside the panes apart,
    /// from a drag of its edge or the pane resize keys while it has the
    /// keys; none to take sidebar.json's. Mission control's list of views
    /// drawn in the sidebar's place takes it too.
    pub sidebar_width: Option<u16>,
}

impl Session {
    /// The area panes are laid out in: all but the sidebar and the tab's
    /// header at the top, and under the panes too with Settings'
    /// `tab_header_bottom` on (src/mux/header.rs).
    pub fn main_area(&self) -> Rect {
        self.main_area_with(true)
    }

    /// The area panes are laid out in, with or without the tab's header's
    /// rows at the top, and at the bottom when it is repeated there.
    fn main_area_with(&self, header: bool) -> Rect {
        let side = self.sidebar.min(self.cols.saturating_sub(1));
        let top = if header { super::header::ROWS } else { 0 };
        let top = top.min(self.rows.saturating_sub(1));
        let bottom = if header && super::header::at_bottom() {
            super::header::ROWS.min(self.rows.saturating_sub(top + 1))
        } else {
            0
        };
        Rect::new(
            side,
            top,
            self.cols.saturating_sub(side).max(1),
            self.rows.saturating_sub(top + bottom).max(1),
        )
    }

    /// The whole screen: a zoomed pane takes it, covering the sidebar, as a
    /// zoomed tmux pane covered the sidebar's.
    pub fn full_area(&self) -> Rect {
        Rect::new(0, 0, self.cols.max(1), self.rows.max(1))
    }

    /// What a tab's panes have to fill: the whole of it when zoomed, and
    /// the header's rows too for Notes' own tab (`headerless`).
    pub fn spread_for(&self, tab: &Tab) -> Rect {
        if tab.zoomed {
            self.full_area()
        } else {
            self.main_area_with(!self.headerless(tab))
        }
    }

    /// Whether a tab goes without its header: Notes' own tab (`@notes`)
    /// while the sidebar shows, whose app draws its own top line (board 7),
    /// the header's keys of what shows in Claude's place meaning nothing in
    /// a tab with no Claude. With the sidebar hidden it keeps the header,
    /// which then holds the sidebar's buttons.
    pub fn headerless(&self, tab: &Tab) -> bool {
        self.sidebar > 0 && tab.opts.get("@notes").is_some_and(|v| v == "1")
    }

    /// Where a tab's panes go: its spread, but for one column of panes (a
    /// lone pane, or panes stacked by M-J alone) at most the tab's own width
    /// (`@lone_width`, from a drag of its edge) or else Settings'
    /// `lone_pane_width` wide when one is chosen (it is off by default),
    /// against the sidebar, the side panel beside it, while a split side by
    /// side shares out the whole width and a zoomed pane covers the screen.
    pub fn area_for(&self, tab: &Tab) -> Rect {
        Self::area_in(
            self.spread_for(tab),
            tab,
            super::layout::width_of(tab.opts.get(super::layout::OWN_WIDTH).map(String::as_str)),
        )
    }

    /// A tab's spread and its panes' area as they are once it is zoomed
    /// out, what holds its side panel's columns while a zoomed pane covers
    /// them; the same as `spread_for` and `area_for` when it isn't zoomed.
    pub fn unzoomed_areas(&self, tab: &Tab) -> (Rect, Rect) {
        let spread = self.main_area_with(!self.headerless(tab));
        let area = if tab.layout.one_column() {
            super::layout::capped(
                spread,
                super::layout::width_of(tab.opts.get(super::layout::OWN_WIDTH).map(String::as_str)),
            )
        } else {
            spread
        };
        (spread, area)
    }

    fn area_in(spread: Rect, tab: &Tab, cap: Option<u16>) -> Rect {
        if tab.one_column() {
            super::layout::capped(spread, cap)
        } else {
            spread
        }
    }
}

impl Tab {
    /// Whether it shows one column of panes, placed as a lone pane is: it
    /// has one, or its panes are all stacked one above another, and it
    /// isn't zoomed into one, which covers the whole screen.
    pub fn one_column(&self) -> bool {
        !self.zoomed && self.layout.one_column()
    }
}

pub struct Tab {
    pub id: TabId,
    /// A name given to it; empty to name it after its pane's directory.
    pub name: String,
    /// The name from its pane's directory, read on focus and every `TICK`.
    pub auto_name: String,
    pub layout: Layout,
    pub active: PaneId,
    pub last_pane: Option<PaneId>,
    pub zoomed: bool,
    /// Options set on it by commands (`@tab_label` and the like).
    pub opts: BTreeMap<String, String>,
}

impl Tab {
    /// Its own name, as `tab_own_name` reads it (its `@tab_name`, else the
    /// one `rename-tab` gave), else its directory's.
    pub fn display_name(&self) -> &str {
        [
            self.opts.get("@tab_name").map(String::as_str).unwrap_or(""),
            &self.name,
        ]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or(&self.auto_name)
    }
}

/// Scrolling back through a pane's history, and selecting in it with the
/// keyboard (tmux's copy mode with `mode-keys vi`).
#[derive(Clone, Debug, Default)]
pub struct CopyMode {
    /// Entered with the wheel: scrolled back to the bottom, it ends, until a
    /// key moves its cursor.
    pub exit_at_bottom: bool,
    /// The last search, for n and N: what was looked for, and whether
    /// forward (`/`) or back (`?`).
    pub search: Option<(String, bool)>,
}

pub struct PaneSlot {
    pub pane: Pane,
    pub tab: TabId,
    pub opts: BTreeMap<String, String>,
    pub copy: Option<CopyMode>,
    /// When it last gave up the keys to another pane of its tab, for
    /// moving into the tab from beside it (the sidebar's `C-w l`) to the
    /// one last used; `None` for a pane that hasn't had them since the
    /// server started.
    pub left_at: Option<std::time::Instant>,
}

/// A drag in progress, by what the press landed on.
#[derive(Clone, Copy, Debug)]
enum Drag {
    /// Selecting text in a pane that doesn't take the mouse.
    Select(PaneId),
    /// A pane that takes the mouse gets the drag.
    Forward(PaneId),
    /// A scrolled-back pane's scroll bar, its thumb dragged from where
    /// (`kit::scroll_grab`).
    Scrollbar(PaneId, crate::ui::kit::Grab),
    /// A line between panes, moved with the mouse: its tab, the panes
    /// before and after it, whether it runs down, and where it is now.
    Border {
        tab: TabId,
        before: PaneId,
        after: PaneId,
        vertical: bool,
        at: u16,
    },
    /// A capped lone pane's right edge, the rule beside it, moved with the
    /// mouse: its tab, the left column and the width of the spread it is
    /// capped in, and the tab's own width as the press found it.
    Edge {
        tab: TabId,
        left: u16,
        spread: u16,
        from: Option<Option<u16>>,
    },
    /// The sidebar's edge, the line between it and the panes, moved with
    /// the mouse: the press that took it, and whether the mouse has left
    /// its column since. The line is the list's scroll bar too, so a press
    /// let go where it landed is given to the sidebar as the click it was.
    /// Whether the mouse has left the press's column since, the edge moved
    /// or not.
    Sidebar {
        press: Mouse,
        moved: bool,
        wandered: bool,
    },
}

pub struct Client {
    pub id: ClientId,
    /// The mission control view it last put on its session's trail (none:
    /// its tab), so only a client whose own view changed moves the trail,
    /// never two showing the session differently in turn.
    pub trail_view: Option<String>,
    /// Its mission control closed for a tab a menu's option leads to by a
    /// question (which directory, which tab): the view left stays its
    /// session's place until that tab comes to the front, so M-Tab from
    /// the tab comes back to the view, or until the question goes with no
    /// tab chosen. Whether the question has been up yet, which a
    /// directory's is only once they are found.
    pub view_held: Option<bool>,
    pub tx: mpsc::UnboundedSender<ServerMsg>,
    /// Its connection's task, for handing it to a new build.
    pub(super) hold: mpsc::UnboundedSender<Hold>,
    /// How far behind its connection is, for the browser view's frames
    /// (src/mux/frames.rs).
    pub(super) backlog: Arc<super::frames::Backlog>,
    pub session: String,
    pub cols: u16,
    pub rows: u16,
    /// What its terminal says it is, as it attached (`TERM`,
    /// `TERM_PROGRAM`, `COLORTERM` and version, and `WindowsTerminal` in
    /// Windows Terminal, `client::attaching_as`), by which
    /// src/mux/graphics.rs decides how it is drawn for.
    pub term: String,
    /// Its terminal's window (src/mux/terminal.rs).
    pub window: Window,
    parser: Parser,
    pub(crate) prefix: bool,
    /// The digits of a tab's number typed after M-1 to M-9, and when the
    /// wait for the next one ends (src/mux/tab_digits.rs).
    tab_digits: Option<(String, Instant)>,
    pub(super) screen: Screen,
    pub dirty: bool,
    drag: Option<Drag>,
    last_click: Option<(Instant, u16, u16, u8)>,
    /// Where UX 2.0's header drew its keys, for clicks, and the one under
    /// the mouse, with where it is, since the header repeated under the
    /// panes has the same buttons (src/mux/header.rs).
    pub header_keys: super::header::Keys,
    pub header_hover: Option<(Rect, super::header::Button)>,
    /// The mouse pointer's shape last sent to its terminal (crates/ui/src/pointer.rs),
    /// none until one is.
    pub pointer: Option<crate::ui::pointer::Pointer>,
    /// The cell its mouse was last reported at, none until it is, so the
    /// pointer follows what changes under a mouse that hasn't moved: each
    /// frame drawn (`Server::draw`), and a pane's app naming another shape
    /// (`Server::sync_pointers`).
    pub mouse_at: Option<(u16, u16)>,
    /// Where the left click being handled was pressed, while it is handled
    /// alone, so a box it opens opens beside it (`Server::open`); never
    /// set while a key is handled.
    pub pressed_at: Option<(u16, u16)>,
    /// What is shown over the tab, the top one taking the input (src/ui).
    pub overlays: crate::ui::Stack,
    pub activity: Instant,
    /// Counts the options taken in mission control's menus, so the keys read
    /// with the one that took an option are dropped rather than reaching
    /// what is in front next (the daemon's `optionsTaken`).
    pub options_taken: u32,
    /// Whether the server has set its terminal's own colors to the dark
    /// theme's (the `terminal_colors` setting), to be put back as it goes.
    pub terminal_colors: bool,
    /// What a native client holds, sent data rather than escape sequences;
    /// `None` for a terminal (src/mux/native).
    pub native: Option<Native>,
}

impl Client {
    /// Whether the mouse pointer's shape follows what is under it in this
    /// client's terminal (crates/ui/src/pointer.rs): one that takes the shapes
    /// (src/mux/graphics.rs).
    pub fn takes_pointer(&self) -> bool {
        super::graphics::pointer_shapes(&self.term)
    }

    /// Whether its terminal draws truecolor, so the dark theme is drawn in
    /// the canvas's colors for it (crates/ui/src/theme.rs), as
    /// src/mux/graphics.rs says.
    pub fn truecolor(&self) -> bool {
        super::graphics::truecolor(&self.term)
    }

    /// Tells its terminal's client to end with `message`, putting the
    /// terminal's own colors back first where the server set them, and its
    /// pointer's beam where the terminal takes `OSC 22` (a client from before
    /// an upgrade doesn't put it back itself, and the server a build took over
    /// from may have changed it).
    pub fn exit(&self, message: String) {
        if self.terminal_colors {
            let put_back = crate::status::theme::PUT_COLORS_BACK.to_vec();
            let _ = self.tx.send(ServerMsg::Output(put_back));
        }
        if super::graphics::pointer_shapes(&self.term) {
            let beam = crate::ui::pointer::Pointer::Text.osc();
            let _ = self.tx.send(ServerMsg::Output(beam));
        }
        let _ = self.tx.send(ServerMsg::Exit {
            message: Some(message),
        });
    }
}

pub struct Server {
    pub(crate) tx: mpsc::UnboundedSender<Event>,
    /// The native client whose front stands in for its session's now
    /// (src/mux/native/guise.rs).
    pub(super) guise: Option<super::native::Guise>,
    /// While a new tab opens a view beside its pane (src/tabs/beside.rs):
    /// a pane focused then becomes its tab's active one without bringing
    /// the tab to the front or taking the keys from the sidebar.
    /// Any other pane split into or opened in a tab is the tab changed by hand.
    pub(crate) opening_beside: bool,
    /// Whether that view opens by itself, asked for by nobody, which the
    /// macOS app then shows too (`pane_opened`).
    pub(crate) opening_its_own: bool,
    /// The tabs whose autopilot plan is being looked for (`find_tab_plan`),
    /// which a new tab waits for before choosing a note to open beside it.
    pub(crate) plans_looked_for: std::collections::HashSet<TabId>,
    /// The closed tabs pinned to their numbers (src/tabs/pins.rs).
    pub(crate) closed_pins: crate::tabs::pins::Pins,
    pub(super) pane_tx: mpsc::UnboundedSender<PaneEvent>,
    pub sessions: Vec<Session>,
    pub tabs: HashMap<TabId, Tab>,
    pub panes: HashMap<PaneId, PaneSlot>,
    pub clients: BTreeMap<ClientId, Client>,
    pub bindings: Bindings,
    /// What each pane's Claude is doing (src/agent).
    pub agents: crate::agent::Agents,
    pub(super) next_tab: u32,
    pub(super) next_pane: u32,
    pub quit: bool,
    /// The parts, ticked and handed their events in order (src/mux/part.rs).
    pub parts: super::part::Parts,
    /// What the terminal attached last says of itself: its cell's size
    /// (src/mux/terminal.rs).
    pub terminal: super::terminal::Terminal,
    /// The browser view's frames, the newest of each and what each
    /// terminal holds (src/mux/frames.rs).
    pub(super) frames: super::frames::Frames,
}

/// Reads the settings again when their files change (or go), so
/// `settings::is_on` follows them, as the sidebar daemon's watch did.
#[derive(Default)]
pub struct SettingsReload {
    /// The settings file's modification time when last read, the settings
    /// list's in the clone the build came from (src/assets.rs), so a
    /// default or option landed there takes effect too, and this
    /// computer's own file's, which says whether the rest come from a
    /// repository (src/files).
    seen: [Option<std::time::SystemTime>; 3],
    /// Settings' `land_without_asking` when last read (`LAND_WORK`).
    land: Option<bool>,
}

impl super::part::Part for SettingsReload {
    fn name(&self) -> &'static str {
        "the settings"
    }

    /// Settings read again when their files changed, then keys.json.
    fn on_tick(&mut self, ctx: &mut dyn super::part::Ctx) {
        self.reload(ctx);
        ctx.with(|p: &mut crate::extras::Extras, ctx| p.reload_keys_if_changed(ctx));
    }
}

impl SettingsReload {
    fn reload(&mut self, ctx: &mut dyn super::part::Ctx) {
        let modified = |file: PathBuf| std::fs::metadata(file).and_then(|m| m.modified()).ok();
        let seen = [
            modified(settings::settings_file()),
            crate::assets::dir().and_then(|dir| modified(dir.join("settings.json"))),
            modified(settings::local_settings_file()),
        ];
        if seen == self.seen {
            return;
        }
        let first = self.seen == [None; 3];
        self.seen = seen;
        settings::reload_settings();
        let land = settings::is_on(settings::Key::LAND_WITHOUT_ASKING);
        let land_changed = self.land.is_some_and(|was| was != land);
        self.land = Some(land);
        ctx.settings_reloaded(first, land_changed);
    }
}

// ── Running it ──────────────────────────────────────────────────────────────

/// `switchboard server`; with `--handover <file>`, the server a running one
/// replaced itself with (src/mux/upgrade.rs), taking up what it handed
/// over; `--handover-version` prints the handover's version this build
/// takes, which a running server asks before replacing itself with it.
pub fn main(args: Vec<String>) -> ExitCode {
    let handover = match args.as_slice() {
        [] => None,
        [flag] if flag == "--handover-version" => {
            println!("{}", super::upgrade::VERSION);
            return ExitCode::SUCCESS;
        }
        [flag, file] if flag == "--handover" => Some(PathBuf::from(file)),
        _ => {
            eprintln!("Usage: switchboard server   (started for you by switchboard)");
            return ExitCode::from(2);
        }
    };
    super::pty::raise_open_files_limit();
    let handover = handover.map(|file| super::upgrade::take_up(&file));
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("switchboard server: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(handover)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("switchboard server: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(handover: Option<Result<super::upgrade::Handover>>) -> Result<()> {
    super::upgrade::remember_binary();
    crate::util::make_private(&[
        crate::paths::local_config_dir(),
        crate::paths::state_dir(),
        crate::paths::cache_dir(),
    ]);
    let (listener, handed) = match handover {
        None => (socket::bind()?, None),
        Some(handed) => {
            let handed =
                handed.map_err(|e| anyhow!("taking over from the server before: {e:#}"))?;
            let listener = socket::adopt(handed.listener, handed.lock)?;
            (listener, Some(handed))
        }
    };
    super::nvim::write(super::upgrade::binary().as_deref());
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let (pane_tx, mut pane_rx) = mpsc::unbounded_channel::<PaneEvent>();
    let busy = Arc::new(AtomicUsize::new(0));
    let mut acceptor = Acceptor::start(listener, tx.clone(), busy.clone());
    spawn_signals(tx.clone());
    let ticker = tx.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        loop {
            every.tick().await;
            if ticker.send(Event::Tick).is_err() {
                break;
            }
        }
    });
    // Switchboard's plugin, which Claude in the panes loads, as this build
    // has it, and, on a new build's first start, what earlier versions put
    // in ~/.claude taken out (`setup::refresh_now`), said to the client
    // used last, since a tab kept through `switchboard upgrade` names no
    // plugin until it is reopened: off the server's task, and before the restored panes' Claude
    // sessions take the time a shell and Claude take to start. Not by a
    // server with a state directory of its own (a test's, or a worktree's
    // build run by hand), which shares your home: there it would write over
    // the plugin every pane of your workspace loads.
    if !crate::setup::state_of_its_own() {
        let said = tx.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = crate::setup::plugin::write_quietly() {
                eprintln!("switchboard server: Switchboard's plugin for Claude Code: {e:#}");
            }
            if let (_, true) = crate::setup::refresh_now(true) {
                // Where Claude Code can't load the plugin, why, in place of
                // saying it loads.
                let text = match crate::setup::blocked::blocked() {
                    Some(blocked) => format!(
                        "Switchboard took its hooks, skills and instructions out of ~/.claude. {}",
                        blocked.why()
                    ),
                    None => "Switchboard took its hooks, skills and instructions out of ~/.claude: it loads as a plugin in its panes now. A tab open from before has none of it until it is reopened or the workspace restarts (switchboard kill-server, then switchboard).".into(),
                };
                let _ = said.send(Event::to::<Ui>(crate::ui::UiEvent::Said {
                    client: None,
                    text,
                }));
            }
            // The cargo, npm and pnpm the panes find first, which put heavy
            // work through the queue (src/cmd/slot.rs); not in a demo,
            // whose home links nothing outside it and builds nothing.
            let demo = std::env::var_os("SWITCHBOARD_DEMO").is_some_and(|d| !d.is_empty());
            if !demo && let Err(e) = crate::cmd::slot::link_stand_ins() {
                eprintln!("switchboard server: the queue for heavy work's stand-ins: {e:#}");
            }
        });
        tokio::spawn(crate::setup::plugin::follow_clone());
    }
    // Your files, when a git repository holds them (src/files): pulled and
    // pushed by a task of its own.
    tokio::spawn(crate::files::follow(tx.clone()));
    // A setting saved under its old name is read as its new one once,
    // before anything reads them (the synced file after its first pull,
    // src/files).
    if let Err(e) = crate::settings::migrate() {
        eprintln!("switchboard server: settings: {e:#}");
    }
    // What this computer had of the settings that are its own carried into
    // its own file once, then the services a sign-in here shows are used.
    if let Err(e) = crate::settings::carry_over() {
        eprintln!("switchboard server: this computer's settings: {e:#}");
    }
    crate::settings::turn_on_found();
    crate::settings::reload_settings();
    let mut server = Server::new(tx, pane_tx);
    let (bindings, problems) = Bindings::load();
    server.bindings = bindings;
    for p in &problems {
        eprintln!("keys.json: {p}");
    }
    server
        .part_mut::<crate::extras::Extras>()
        .note_at_start(&problems);
    server.sidebar_load();
    server.notice_history_load();
    match handed {
        Some(handed) => super::upgrade::adopt(&mut server, handed),
        None => super::persist::restore(&mut server),
    }
    // repos.json's landing and the pr_merge_queue setting carried over to
    // one way per repository, once, and said in one message; never in a
    // try or the demo, whose files may be linked to yours.
    let own_home = std::env::var_os("SWITCHBOARD_CHECKOUT").is_none_or(|c| c.is_empty())
        && std::env::var_os("SWITCHBOARD_DEMO").is_none_or(|d| d.is_empty());
    if own_home {
        let tx = server.tx.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(text) = crate::repos::migrate_lands() {
                let _ = tx.send(Event::to::<Ui>(crate::ui::UiEvent::Said {
                    client: None,
                    text,
                }));
            }
        });
    }
    loop {
        // A program holding a frame back (synchronized output) that never
        // says it is done gets it shown at its deadline.
        let deadline = server.sync_deadline();
        let held = async move {
            match deadline {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            Some(event) = rx.recv() => server.handle(event),
            Some(event) = pane_rx.recv() => server.pane_event(event),
            () = held => server.flush_syncs(),
            else => break,
        }
        // Whatever else has come in meanwhile, before drawing once for all of it.
        for _ in 0..256 {
            match pane_rx.try_recv() {
                Ok(event) => server.pane_event(event),
                Err(_) => break,
            }
        }
        while let Ok(event) = rx.try_recv() {
            server.handle(event);
        }
        server.draw_dirty();
        server.frontends_screens();
        if server.upgrade_ready() {
            let mut lp = Loop {
                rx: &mut rx,
                pane_rx: &mut pane_rx,
                acceptor: &mut acceptor,
                busy: &busy,
            };
            // Returns only when the new build couldn't take over.
            super::upgrade::hand_over(&mut server, &mut lp).await;
        }
        if server.quit {
            break;
        }
    }
    server.shutdown();
    // Dropped first, so a command never handled is answered that the server
    // ended rather than waited on.
    drop((server, rx));
    super::busy::answered(&busy).await;
    let _ = std::fs::remove_file(socket::socket_path());
    Ok(())
}

fn spawn_signals(tx: mpsc::UnboundedSender<Event>) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [
        SignalKind::terminate(),
        SignalKind::interrupt(),
        SignalKind::hangup(),
    ] {
        let tx = tx.clone();
        if let Ok(mut s) = signal(kind) {
            tokio::spawn(async move {
                s.recv().await;
                let _ = tx.send(Event::Quit);
            });
        }
    }
}

static NEXT_CLIENT: AtomicU32 = AtomicU32::new(1);

/// What the server's loop lends the handover (src/mux/upgrade.rs): its
/// channels, to go on handling events while everything settles, the
/// connections' acceptor, and how many connections are under way.
pub(super) struct Loop<'a> {
    pub rx: &'a mut mpsc::UnboundedReceiver<Event>,
    pub pane_rx: &'a mut mpsc::UnboundedReceiver<PaneEvent>,
    pub acceptor: &'a mut Acceptor,
    pub busy: &'a AtomicUsize,
}

/// The task taking connections on the server's socket, which can be stopped
/// and given the socket back, for handing it to a new build. A connection
/// made meanwhile waits in the socket's queue for whoever takes it next.
pub(super) struct Acceptor {
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<tokio::net::UnixListener>>,
    tx: mpsc::UnboundedSender<Event>,
    busy: Arc<AtomicUsize>,
}

impl Acceptor {
    fn start(
        listener: tokio::net::UnixListener,
        tx: mpsc::UnboundedSender<Event>,
        busy: Arc<AtomicUsize>,
    ) -> Acceptor {
        let mut acceptor = Acceptor {
            stop: None,
            task: None,
            tx,
            busy,
        };
        acceptor.run(listener);
        acceptor
    }

    fn run(&mut self, listener: tokio::net::UnixListener) {
        let (stop, stopped) = oneshot::channel();
        self.stop = Some(stop);
        self.task = Some(tokio::spawn(accept(
            listener,
            self.tx.clone(),
            self.busy.clone(),
            stopped,
        )));
    }

    /// Stops taking connections, giving the socket back.
    pub(super) async fn stop(&mut self) -> Option<std::os::unix::net::UnixListener> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let listener = self.task.take()?.await.ok()?;
        listener.into_std().ok()
    }

    /// Takes connections again, on the socket given back (after a handover
    /// that didn't happen).
    pub(super) fn restart(&mut self, listener: Option<std::os::unix::net::UnixListener>) {
        let Some(listener) = listener else {
            return;
        };
        match tokio::net::UnixListener::from_std(listener) {
            Ok(listener) => self.run(listener),
            Err(e) => eprintln!("switchboard server: listening again: {e}"),
        }
    }
}

async fn accept(
    listener: tokio::net::UnixListener,
    tx: mpsc::UnboundedSender<Event>,
    busy: Arc<AtomicUsize>,
    mut stopped: oneshot::Receiver<()>,
) -> tokio::net::UnixListener {
    loop {
        tokio::select! {
            biased;
            _ = &mut stopped => return listener,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let busy = Busy::new(&busy);
                    tokio::spawn(connection(stream, tx.clone(), busy));
                }
                Err(e) => {
                    eprintln!("switchboard server: accepting a connection: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
        }
    }
}

async fn connection(stream: tokio::net::UnixStream, tx: mpsc::UnboundedSender<Event>, busy: Busy) {
    let (mut r, mut w) = stream.into_split();
    // A hooks module's request is HTTP (src/agent/http.rs), told from a
    // frame by its first byte, a frame's tag.
    let mut lead = [0u8; 1];
    if tokio::io::AsyncReadExt::read_exact(&mut r, &mut lead)
        .await
        .is_err()
    {
        return;
    }
    if lead[0] == crate::agent::http::FIRST {
        crate::agent::http::serve(&mut r, &mut w, tx).await;
        drop(busy);
        return;
    }
    if lead[0] == super::frontends::FIRST {
        drop(busy);
        if let Ok(stream) = r.reunite(w) {
            super::frontends::serve(stream, tx).await;
        }
        return;
    }
    let first = {
        let mut whole = tokio::io::AsyncReadExt::chain(&lead[..], &mut r);
        proto::read_client_async(&mut whole).await
    };
    let Ok(Some(first)) = first else {
        return;
    };
    match first {
        ClientMsg::Attach {
            session,
            cols,
            rows,
            term,
            xpixel,
            ypixel,
            scale,
            cwd,
            native,
            quick_look,
            own_views,
        } => {
            let id = ClientId(NEXT_CLIENT.fetch_add(1, Ordering::Relaxed));
            let (otx, orx) = mpsc::unbounded_channel::<ServerMsg>();
            let (htx, hrx) = mpsc::unbounded_channel::<Hold>();
            let backlog = Arc::new(super::frames::Backlog::default());
            if tx
                .send(Event::Attach {
                    id,
                    session,
                    cols,
                    rows,
                    term,
                    cwd: cwd.map(PathBuf::from),
                    tx: otx,
                    hold: htx,
                    backlog: backlog.clone(),
                    native: native.map(|v| Box::new(Handed::new(v, quick_look, own_views))),
                })
                .is_err()
            {
                return;
            }
            let cell = super::terminal::cell_of(cols, rows, xpixel, ypixel);
            let _ = tx.send(Event::Window(id, Window { cell, scale }));
            drop(busy);
            // The first frame was read whole and nothing past it, so the
            // rest of the stream is the attachment's.
            let Ok(stream) = r.reunite(w) else {
                return;
            };
            let (input, output) = (Vec::new(), Vec::new());
            let native = native.is_some();
            serve_client(stream, id, tx, orx, hrx, backlog, input, output, native).await;
        }
        ClientMsg::Command {
            args,
            cwd,
            pane,
            stdin,
            by_hand,
        } => {
            let (rtx, rrx) = oneshot::channel();
            if tx
                .send(Event::Command {
                    args,
                    cwd,
                    pane,
                    stdin,
                    by_hand,
                    reply: rtx,
                })
                .is_err()
            {
                return;
            }
            let reply = match rrx.await {
                Ok(Answer::Reply(reply)) => reply,
                Ok(Answer::Keep(back)) => {
                    if let Ok(stream) = r.reunite(w) {
                        let _ = back.send(stream);
                    }
                    return;
                }
                Err(_) => Reply::fail("the server ended"),
            };
            let msg = ServerMsg::Reply {
                code: reply.code,
                stdout: reply.stdout.into_bytes(),
                stderr: reply.stderr.into_bytes(),
            };
            let _ = w.write_all(&proto::encode_server(&msg)).await;
            let _ = w.shutdown().await;
            drop(busy);
        }
        ClientMsg::Frames {
            pane,
            resting,
            pauses,
            windows,
        } => {
            drop(busy);
            let takes = super::frames::Takes { pauses, windows };
            super::frames::serve(r, w, pane, resting, takes, tx).await;
        }
        _ => {}
    }
}

/// What the server asks of an attached terminal's connection, to hand it to
/// a new build (src/mux/upgrade.rs).
#[derive(Debug)]
pub enum Hold {
    /// Read nothing more from the terminal: what it sends meanwhile waits
    /// in the socket for the new build.
    Pause,
    /// Read again: the handover didn't happen.
    Resume,
    /// Write what is queued (for a moment at most) and give the connection
    /// back with what is read of a frame and not yet written; `None` for a
    /// terminal leaving anyway.
    Give(oneshot::Sender<Option<Held>>),
}

/// An attached terminal's connection, given back by its task.
#[derive(Debug)]
pub struct Held {
    pub stream: std::os::unix::net::UnixStream,
    /// Bytes read of a frame not yet whole.
    pub input: Vec<u8>,
    /// Bytes of frames not yet written.
    pub output: Vec<u8>,
}

/// How long a connection given back has to write what is queued for it; the
/// rest goes to the new build to write.
const FLUSH: Duration = Duration::from_millis(500);
/// Output held for a terminal that isn't reading before what the server
/// sends waits in the channel instead.
const OUTPUT_HELD: usize = 1 << 20;

/// An attached terminal's connection: what it sends, read into a buffer of
/// the task's own and taken off it a frame at a time, goes to the server as
/// events; what the server sends is written as frames. It ends once the
/// terminal has left and the server has let it go. Reading into a buffer,
/// and writing from one, is what lets the connection stop between two
/// frames and be handed to a new build with the frame read or written half
/// (`Hold`), and taken up there again with them (`input`, `output`). A
/// native client is written nothing meant for a terminal (`native::encode`).
#[allow(clippy::too_many_arguments)]
pub(super) async fn serve_client(
    stream: tokio::net::UnixStream,
    id: ClientId,
    tx: mpsc::UnboundedSender<Event>,
    mut out: mpsc::UnboundedReceiver<ServerMsg>,
    mut hold: mpsc::UnboundedReceiver<Hold>,
    backlog: Arc<super::frames::Backlog>,
    mut input: Vec<u8>,
    output: Vec<u8>,
    native: bool,
) {
    // Written from its front, a picture's megabytes a few KB at a time.
    let mut output = std::collections::VecDeque::from(output);
    // Taking input, until the terminal leaves or a handover stops it.
    let mut reading = true;
    let mut left = false;
    let mut out_closed = false;
    let mut hold_closed = false;
    // An Exit frame queued, and how many bytes of the output end with it;
    // once it is written nothing more is.
    let mut exit_at: Option<usize> = None;
    let mut written_up = false;
    let leave = |left: &mut bool, reading: &mut bool| {
        *reading = false;
        if !*left {
            *left = true;
            let _ = tx.send(Event::Gone(id));
        }
    };
    let take = |input: &mut Vec<u8>, left: &mut bool, reading: &mut bool| loop {
        match proto::take_client(input) {
            Ok(Some(ClientMsg::Input(bytes))) => {
                let _ = tx.send(Event::Input(id, bytes));
            }
            Ok(Some(ClientMsg::Native(sent))) => {
                let _ = tx.send(Event::Native(id, sent));
            }
            Ok(Some(ClientMsg::Resize {
                cols,
                rows,
                xpixel,
                ypixel,
                scale,
            })) => {
                let _ = tx.send(Event::Resize(id, cols, rows));
                let cell = super::terminal::cell_of(cols, rows, xpixel, ypixel);
                let _ = tx.send(Event::Window(id, Window { cell, scale }));
            }
            Ok(Some(ClientMsg::Detach)) | Err(_) => {
                input.clear();
                leave(left, reading);
                return;
            }
            Ok(Some(_)) => {}
            Ok(None) => return,
        }
    };
    take(&mut input, &mut left, &mut reading);
    loop {
        if left && out_closed && (output.is_empty() || written_up) {
            break;
        }
        if backlog.note(output.len(), out.len()) {
            let _ = tx.send(Event::FramesOwed(id));
        }
        tokio::select! {
            biased;
            asked = hold.recv(), if !hold_closed => match asked {
                Some(Hold::Pause) => reading = false,
                Some(Hold::Resume) => {
                    reading = !left;
                    take(&mut input, &mut left, &mut reading);
                }
                Some(Hold::Give(back)) => {
                    while let Ok(msg) = out.try_recv() {
                        if exit_at.is_none() {
                            output.extend(super::native::encode(&msg, native));
                            if matches!(msg, ServerMsg::Exit { .. }) {
                                exit_at = Some(output.len());
                            }
                        }
                    }
                    if left || written_up || exit_at.is_some() {
                        let _ = back.send(None);
                        return;
                    }
                    let deadline = TokioInstant::now() + FLUSH;
                    while !output.is_empty() {
                        match tokio::time::timeout_at(deadline, stream.writable()).await {
                            Ok(Ok(())) => match stream.try_write(output.as_slices().0) {
                                Ok(n) => {
                                    output.drain(..n);
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                                Err(_) => {
                                    let _ = back.send(None);
                                    return;
                                }
                            },
                            _ => break,
                        }
                    }
                    let held = stream.into_std().ok().map(|stream| Held {
                        stream,
                        input,
                        output: output.into(),
                    });
                    let _ = back.send(held);
                    return;
                }
                None => hold_closed = true,
            },
            ready = stream.readable(), if reading => {
                if ready.is_err() {
                    leave(&mut left, &mut reading);
                    continue;
                }
                let mut buf = [0u8; 16 * 1024];
                match stream.try_read(&mut buf) {
                    Ok(0) => leave(&mut left, &mut reading),
                    Ok(n) => {
                        input.extend_from_slice(&buf[..n]);
                        take(&mut input, &mut left, &mut reading);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => leave(&mut left, &mut reading),
                }
            }
            msg = out.recv(), if !out_closed && output.len() < OUTPUT_HELD => match msg {
                Some(msg) => {
                    if exit_at.is_none() && !written_up {
                        output.extend(super::native::encode(&msg, native));
                        if matches!(msg, ServerMsg::Exit { .. }) {
                            exit_at = Some(output.len());
                        }
                    }
                }
                None => out_closed = true,
            },
            ready = stream.writable(), if !output.is_empty() && !written_up => {
                if ready.is_err() {
                    written_up = true;
                    continue;
                }
                match stream.try_write(output.as_slices().0) {
                    Ok(n) => {
                        output.drain(..n);
                        if let Some(at) = exit_at.as_mut() {
                            *at = at.saturating_sub(n);
                            // The Exit written: the terminal is told it is
                            // done, and nothing more is written.
                            if *at == 0 {
                                written_up = true;
                                output.clear();
                                shut_write(&stream);
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => {
                        written_up = true;
                        output.clear();
                    }
                }
            }
            // Nothing left to wait on: the server let go of a terminal it
            // had stopped reading.
            else => break,
        }
    }
    shut_write(&stream);
}

/// Says to the peer that nothing more will be written.
fn shut_write(stream: &tokio::net::UnixStream) {
    use std::os::fd::AsRawFd;
    // SAFETY: shuts the writing half of a socket held here.
    unsafe { libc::shutdown(stream.as_raw_fd(), libc::SHUT_WR) };
}

// ── The state ───────────────────────────────────────────────────────────────

impl Server {
    pub fn new(
        tx: mpsc::UnboundedSender<Event>,
        pane_tx: mpsc::UnboundedSender<PaneEvent>,
    ) -> Server {
        Server {
            tx,
            guise: None,
            pane_tx,
            sessions: Vec::new(),
            tabs: HashMap::new(),
            panes: HashMap::new(),
            clients: BTreeMap::new(),
            bindings: Bindings::default(),
            agents: crate::agent::Agents::default(),
            opening_beside: false,
            opening_its_own: false,
            plans_looked_for: Default::default(),
            closed_pins: Default::default(),
            next_tab: 1,
            next_pane: 1,
            quit: false,
            terminal: Default::default(),
            frames: Default::default(),
            parts: super::part::registry(),
        }
    }

    pub fn handle(&mut self, event: Event) {
        let event = match event {
            Event::As(id, event) => return self.in_guise(id, |s| s.handle(*event)),
            event => event,
        };
        // A client's keys count for mission control as `dispatch` says;
        // a spinner's turn, or a Slack GIF's step, changes only its frame.
        let spin = |e: &Box<dyn std::any::Any + Send>| {
            matches!(e.downcast_ref(), Some(crate::mission::MissionEvent::Spin))
                || matches!(e.downcast_ref(), Some(crate::day::DayEvent::SlackFrame))
        };
        if !matches!(
            &event,
            Event::Input(..)
                | Event::Native(..)
                | Event::FlushInput(_)
                | Event::Frame(..)
                | Event::FramesOwed(_)
        ) && !matches!(&event, Event::Part(_, e) if spin(e))
        {
            self.mission_changed();
        }
        // The parts hear that something changed after anything but a key,
        // and their own events (what the core protocol's frontends are sent).
        match &event {
            Event::Input(..)
            | Event::Native(..)
            | Event::FlushInput(_)
            | Event::Frame(..)
            | Event::FramesOwed(_) => {}
            Event::Part(id, e) if self.parts.only_tells(*id, &**e) => {}
            Event::Part(id, _) => self.parts_changed(Some(*id)),
            _ => self.parts_changed(None),
        }
        match event {
            Event::Attach {
                id,
                session,
                cols,
                rows,
                term,
                cwd,
                tx,
                hold,
                backlog,
                native,
            } => {
                self.attach(
                    id, session, cols, rows, term, cwd, tx, hold, backlog, native,
                );
                self.frames_owed(id);
            }
            Event::Input(id, bytes) => self.input(id, &bytes),
            Event::Native(id, sent) => self.native_input(id, sent),
            Event::As(..) => {}
            Event::Resize(id, cols, rows) => self.resize_client(id, cols, rows),
            Event::Window(id, window) => self.client_window(id, window),
            Event::Frame(arrived, sent) => self.frame_arrived(*arrived, sent),
            Event::FramesOwed(id) => self.frames_owed(id),
            Event::Gone(id) => {
                self.frames.forget_client(id);
                if let Some(c) = self.clients.remove(&id) {
                    self.client_left(&c.session);
                }
            }
            Event::Command {
                args,
                cwd,
                pane,
                stdin,
                by_hand,
                reply,
            } => {
                // Answered once the build it restarts on has taken over.
                if super::upgrade::asks_latest(&args) {
                    self.latest_command(reply, &args);
                    return;
                }
                if super::upgrade::asks_upgrade(&args) {
                    self.upgrade_asked(Some(reply), None, None);
                    return;
                }
                // Answered once its place is found, off this task
                // (src/remote/serve.rs).
                if args.first().is_some_and(|a| a == "claude-tab")
                    && !matches!(args.get(1).map(String::as_str), Some("--help" | "-h"))
                {
                    self.with(|this: &mut crate::remote::serve::Remote, ctx| {
                        this.claude_tab_asked(ctx, &args[1..], reply)
                    });
                    return;
                }
                // Answered once its file is read, off this task.
                if args.first().is_some_and(|a| a == "restore-layout")
                    && !matches!(args.get(1).map(String::as_str), Some("--help" | "-h"))
                {
                    let file = args.get(1).map(|f| cwd.join(f));
                    self.restore_layout_asked(super::persist::Asker::Command(reply), file);
                    return;
                }
                // Previews, notes' index, a worktree's removal: off this task;
                // a Claude pane's keys, once the last is pressed.
                let Some(reply) = super::native::asked(&args, &cwd, &self.tx, reply)
                    .and_then(|r| self.respawn_asked(&args, &cwd, pane.as_deref(), r))
                    .and_then(|r| self.keys_asked(&args, pane.as_deref(), by_hand, r))
                else {
                    return;
                };
                // Answered once its fields are checked, off this task.
                if args.first().is_some_and(|a| a == "autopilot-start")
                    && !matches!(args.get(1).map(String::as_str), Some("--help" | "-h"))
                {
                    self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
                        this.start_asked(ctx, &args, by_hand, reply)
                    });
                    return;
                }
                let command = |s: &mut Server| {
                    s.command(&args, &cwd, pane.as_deref(), stdin.as_deref(), by_hand)
                };
                let answer = match self.commands_client(pane.as_deref()) {
                    Some(id) => self.in_guise(id, command),
                    None => command(self),
                };
                let _ = reply.send(Answer::Reply(answer));
            }
            Event::TabDigits(id) => {
                let due = self
                    .clients
                    .get(&id)
                    .and_then(|c| c.tab_digits.as_ref())
                    .is_some_and(|(_, until)| Instant::now() >= *until);
                if due {
                    self.end_tab_digits(id);
                }
            }
            Event::FlushInput(id) => {
                let parsed = match self.clients.get_mut(&id) {
                    Some(c) if c.parser.pending() => c.parser.flush(),
                    _ => return,
                };
                for p in parsed {
                    self.dispatch(id, p);
                }
                // Still held: a paste whose end hasn't come. It is let go
                // once nothing more of it has come for PASTE_TIMEOUT.
                if self.clients.get(&id).is_some_and(|c| c.parser.pending()) {
                    self.flush_later(id, input::PASTE_TIMEOUT);
                }
            }
            Event::Part(id, event) => self.part_event(id, event),
            Event::Run(run) => run(self),
            Event::Tick => self.parts_tick(),
            Event::Quit => self.quit = true,
        }
    }

    pub fn pane_event(&mut self, event: PaneEvent) {
        match event {
            PaneEvent::Output(id, generation, bytes) => {
                // Output of a program `respawn` has replaced is dropped.
                let Some(slot) = self
                    .panes
                    .get_mut(&id)
                    .filter(|s| s.pane.generation() == generation)
                else {
                    return;
                };
                let allowed = super::passthrough::graphics_allowed(&slot.opts);
                slot.pane.pass_graphics(allowed);
                let notices = slot.pane.process(&bytes);
                let tab = slot.tab;
                self.part_mut::<Sidebar>().output(id);
                self.part_mut::<crate::history::Histories>().touched(id);
                if !allowed {
                    self.part_mut::<super::sixel::Sixel>().forget_images(id);
                }
                let mut graphics = Vec::new();
                for notice in notices {
                    match notice {
                        TermNotice::Clipboard(text) => self.pane_to_clipboard(id, &text),
                        TermNotice::Graphics(command) => graphics.push(command),
                        TermNotice::Title(_) | TermNotice::Bell => {}
                    }
                }
                self.with(|s: &mut super::sixel::Sixel, ctx| {
                    s.take_graphics(ctx, id, tab, graphics)
                });
                self.dirty_tab(tab);
                #[cfg(feature = "coordinator")]
                if self.part::<crate::coordinator::Coordinator>().is(id) {
                    self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.output(ctx));
                }
            }
            PaneEvent::Exited(id, generation, code) => {
                self.mission_changed();
                match self.panes.get_mut(&id) {
                    // A program `respawn` replaced ending late leaves the
                    // new one where it is.
                    Some(slot) if slot.pane.generation() != generation => return,
                    Some(slot) => slot.pane.set_exited(code),
                    None => {}
                }
                self.remove_pane(id);
            }
        }
    }

    /// The settings read again (`SettingsReload`), drawn with everywhere:
    /// the tabs opened for work follow "Land without asking" when it
    /// changed, a tab's own menu deciding for it meanwhile.
    pub(crate) fn settings_reloaded(&mut self, first: bool, land_changed: bool) {
        self.parts_changed(None);
        self.native_keys_changed();
        if land_changed {
            let work: Vec<TabId> = self
                .tabs
                .iter()
                .filter(|(_, t)| t.opts.contains_key(LAND_WORK))
                .map(|(id, _)| *id)
                .collect();
            for tab in work {
                self.land_as_set(tab);
                self.dirty_tab(tab);
            }
        }
        // Your PRs' news follows its setting at once, and the terminals'
        // own colors theirs.
        self.pr_notices();
        self.terminal_colors_sync();
        // A lone pane's widest width may have changed.
        let tabs: Vec<TabId> = self.tabs.keys().copied().collect();
        for tab in tabs {
            self.relayout(tab);
        }
        // Mission control's views are taken again, which some settings lay
        // out (the Notifications view by source or by day).
        self.mission_changed();
        // The history's arrival times looked up again, which its setting
        // turns on or off.
        let sources: Vec<String> = self.part::<Notices>().list.keys().cloned().collect();
        for source in sources {
            self.notice_came_refresh(&source);
        }
        if !first {
            for c in self.clients.values_mut() {
                c.dirty = true;
            }
        }
    }

    /// Sets a source's notifications (an empty list takes them away) and
    /// draws every client again when they changed.
    pub fn set_notices(&mut self, source: &str, items: Vec<crate::items::Item>) {
        let notices = self.part_mut::<Notices>();
        let had = notices.list.get(source).map(Vec::as_slice).unwrap_or(&[]);
        let changed = had != items.as_slice();
        // An untimed one first seen now, or whose words changed now; an
        // unchanged list, given again on every tick, has nothing new.
        let now = crate::util::now_ms();
        if changed {
            notices
                .changed
                .retain(|(s, id), _| s != source || items.iter().any(|i| i.id == *id));
        }
        for item in items.iter().filter(|i| changed && i.time.is_none()) {
            let words = format!("{}\n{}", item.title, item.detail);
            let key = (source.to_string(), item.id.clone());
            match notices.changed.get_mut(&key) {
                None => {
                    notices.changed.insert(key, (words, now, None));
                }
                Some((was, _, changed)) if *was != words => {
                    *was = words;
                    *changed = Some(now);
                }
                Some(_) => {}
            }
        }
        if items.is_empty() {
            notices.list.remove(source);
        } else {
            notices.list.insert(source.to_string(), items);
        }
        self.notice_history_record(source);
        // An unchanged list, which sources give again on every tick, keeps
        // what was looked up, unless one of its untimed notifications has
        // none yet (the history just took it in).
        let notices = self.part::<Notices>();
        let unlooked = Self::notice_history_on()
            && notices.list.get(source).is_some_and(|items| {
                items.iter().any(|i| {
                    i.time.is_none()
                        && !notices
                            .came
                            .contains_key(&(source.to_string(), i.id.clone()))
                })
            });
        if changed || unlooked {
            self.notice_came_refresh(source);
        }
        if changed {
            self.notice_cursors_settle();
            // Mission control's Notifications view lists them too, with
            // the history off as well.
            self.mission_changed();
            for c in self.clients.values_mut() {
                c.dirty = true;
            }
        }
    }

    /// Whether you're away, for pausing the lookups that only matter while
    /// you're here (GitHub, Linear, the calendar feed; `pause_when_away`
    /// setting): no client or frontend of this computer attached, the screen locked, or idle `AWAY_MS`
    /// both by the desktop's reckoning and since a key was pressed in a
    /// client, which counts for a client on another computer, whose keys the
    /// desktop never sees (src/presence.rs).
    pub fn away(&self) -> bool {
        crate::settings::is_on(settings::Key::PAUSE_WHEN_AWAY) && self.away_now()
    }

    /// Whether you're away, whatever `pause_when_away` says, for what the
    /// daemon paused on its own reading of presence (working a note
    /// continuously).
    pub fn away_now(&self) -> bool {
        if self.clients.is_empty() && !self.frontend_is_here() {
            return true;
        }
        let w = self.part::<crate::presence::Watch>();
        let since = w.last_input.elapsed().as_secs_f64() * 1000.0;
        crate::presence::away_by(&w.desktop.with_workspace(since, w.typed), AWAY_MS)
    }

    /// The soonest a pane's held frame must be shown.
    pub fn sync_deadline(&self) -> Option<Instant> {
        self.panes
            .values()
            .filter_map(|s| s.pane.sync_deadline())
            .min()
    }

    /// Shows the frames held past their deadline.
    pub fn flush_syncs(&mut self) {
        let now = Instant::now();
        let due: Vec<PaneId> = self
            .panes
            .iter()
            .filter(|(_, s)| s.pane.sync_deadline().is_some_and(|d| d <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            let Some(slot) = self.panes.get_mut(&id) else {
                continue;
            };
            let notices = slot.pane.flush_sync();
            let tab = slot.tab;
            for notice in notices {
                if let TermNotice::Clipboard(text) = notice {
                    self.pane_to_clipboard(id, &text);
                }
            }
            self.dirty_tab(tab);
        }
    }

    pub fn shutdown(&mut self) {
        super::persist::shutdown(self);
        for client in self.clients.values() {
            client.exit("[the server ended]".into());
        }
        for slot in self.panes.values_mut() {
            slot.pane.kill();
        }
        // Each program, a closed pane's still ending too, is given a moment
        // to end while its terminal and the server are still there: one that
        // catches the hangup (the diff, Notes, the views) ends at its next
        // turn, saving what it holds and stopping what it started.
        let deadline = Instant::now() + HANG_UP_WAIT;
        while Instant::now() < deadline && super::pty::programs_running() > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // ── Sessions, tabs, panes ────────────────────────────────────────────────

    pub fn session(&self, name: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.name == name)
    }

    pub fn session_mut(&mut self, name: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.name == name)
    }

    /// The session a tab belongs to.
    pub fn session_of_tab(&self, tab: TabId) -> Option<&Session> {
        self.sessions.iter().find(|s| s.tabs.contains(&tab))
    }

    /// A tab's number (`TAB_NUMBER`), 0 for the Notifications window, which
    /// takes none.
    pub fn tab_number(&self, tab: TabId) -> usize {
        self.tabs
            .get(&tab)
            .and_then(|t| t.opts.get(TAB_NUMBER))
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    }

    /// The open tab numbered `n`, in any session.
    pub fn tab_numbered(&self, n: usize) -> Option<TabId> {
        if n == 0 {
            return None;
        }
        self.sessions
            .iter()
            .flat_map(|s| s.tabs.iter().copied())
            .find(|t| self.tab_number(*t) == n)
    }

    /// Gives every tab without a number (one just opened, or one from a
    /// build before numbers) the smallest no other open tab has and no
    /// closed tab is pinned to, as `fill_numbers` says. The Notifications window takes none.
    pub fn number_tabs(&mut self) {
        let (notices, order): (Vec<TabId>, Vec<TabId>) = self
            .sessions
            .iter()
            .flat_map(|s| s.tabs.iter().copied())
            .partition(|t| self.is_notices_tab(*t));
        for t in notices {
            if let Some(tab) = self.tabs.get_mut(&t) {
                tab.opts.remove(TAB_NUMBER);
            }
        }
        let held = self.closed_pin_numbers();
        let have: Vec<usize> = order.iter().map(|t| self.tab_number(*t)).collect();
        for ((tab, had), n) in order.into_iter().zip(&have).zip(fill_numbers(&have, &held)) {
            if *had != n
                && let Some(t) = self.tabs.get_mut(&tab)
            {
                t.opts.insert(TAB_NUMBER.into(), n.to_string());
            }
        }
    }

    fn alloc_pane(&mut self) -> PaneId {
        let id = PaneId(self.next_pane);
        self.next_pane += 1;
        id
    }

    /// Starts a pane: `command` (the login shell when `None`) in `cwd`.
    pub(crate) fn spawn_pane(
        &mut self,
        tab: TabId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        cols: u16,
        rows: u16,
    ) -> Result<PaneId> {
        let id = self.alloc_pane();
        self.spawn_pane_as(id, tab, cwd, command, cols, rows)
    }

    /// Starts a pane under an id given to it, as a restore does.
    pub(super) fn spawn_pane_as(
        &mut self,
        id: PaneId,
        tab: TabId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        cols: u16,
        rows: u16,
    ) -> Result<PaneId> {
        let pane = self.start_program(id, cwd, command, cols, rows)?;
        self.panes.insert(
            id,
            PaneSlot {
                pane,
                tab,
                opts: BTreeMap::new(),
                copy: None,
                left_at: None,
            },
        );
        Ok(id)
    }

    /// A program started for pane `id`, as every pane's is: `command` (the
    /// login shell when `None`) in `cwd`, its environment naming the server,
    /// the pane and, unless Claude Code's managed settings forbid it,
    /// Switchboard's plugin for the Claude Code that runs there.
    pub(crate) fn start_program(
        &self,
        id: PaneId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        cols: u16,
        rows: u16,
    ) -> Result<Pane> {
        let mut env = vec![
            (
                "SWITCHBOARD".to_string(),
                socket::socket_path().to_string_lossy().into_owned(),
            ),
            ("SWITCHBOARD_PANE".to_string(), id.to_string()),
            // The stand-ins first, so cargo, npm and pnpm put heavy work
            // through the queue for heavy work (src/cmd/slot.rs). A shell
            // whose startup files put the real ones before them still
            // reaches the stand-ins in Claude's commands, which
            // `claude-context` puts first again.
            (
                "PATH".to_string(),
                crate::cmd::slot::path_with_stand_ins(&std::env::var("PATH").unwrap_or_default()),
            ),
        ];
        // gh's `--web`, from any pane, opens in the Chrome profile
        // browser.json gives the site, as every link Switchboard opens does
        // (tmux.conf's `setenv -g GH_BROWSER`). GH_BROWSER, not BROWSER,
        // which other programs read too.
        if let Ok(exe) = crate::util::exe() {
            env.push((
                "GH_BROWSER".to_string(),
                format!(
                    "{} open-url",
                    crate::worktree::shell_quote(&exe.to_string_lossy())
                ),
            ));
        }
        // Claude Code loads the plugin directories this names for the
        // session (src/setup/plugin.rs): Switchboard's skills, hooks and
        // instructions, for Claude here alone. Any the server was started
        // with are kept. Left out where Claude Code's managed settings
        // forbid it (src/setup/blocked.rs), whose Claude wouldn't start.
        let plugin = crate::setup::plugin::ENV;
        let inherited = std::env::var(plugin).ok();
        let now = crate::setup::plugin::value_now(
            inherited.as_deref(),
            crate::setup::blocked::panes_load_plugin(),
            &paths::plugin_dir(),
            &paths::home(),
        );
        match now {
            Some(value) => env.push((plugin.to_string(), value)),
            None if inherited.is_some() => env.push((plugin.to_string(), String::new())),
            None => {}
        }
        env.extend(super::nvim::pane_env());
        let spec = PaneSpawn {
            id: Some(id),
            command,
            cwd,
            env,
            cols: cols.max(1),
            rows: rows.max(1),
            scrollback: HISTORY,
            extended_keys: crate::settings::is_on(settings::Key::EXTENDED_KEYS),
        };
        let mut pane = Pane::spawn(spec, self.pane_tx.clone())?;
        if let Some(cell) = self.terminal.cell {
            pane.set_cell(cell);
        }
        pane.set_colors(self.pane_colors());
        Ok(pane)
    }

    /// Makes a session with one tab, unless it is there.
    pub fn ensure_session(
        &mut self,
        name: &str,
        cols: u16,
        rows: u16,
        cwd: Option<PathBuf>,
    ) -> Result<()> {
        if self.session(name).is_some() {
            return Ok(());
        }
        let tab = TabId(self.next_tab);
        self.next_tab += 1;
        let session = Session {
            name: name.to_string(),
            tabs: vec![tab],
            current: tab,
            last: None,
            trail: Trail::default(),
            cols,
            rows,
            sidebar: self.sidebar_columns(cols, None),
            sidebar_width: None,
        };
        let area = super::layout::capped(session.main_area(), super::layout::lone_width());
        // In the directory asked from, while it is still there, else home
        // (or Settings' `new_tab_home` in its place).
        let dir = cwd.filter(|d| d.is_dir()).unwrap_or_else(paths::home);
        let dir = in_place_of_home(
            Some(dir),
            &paths::home(),
            crate::settings::folder(settings::Key::NEW_TAB_HOME),
        );
        let pane = self.spawn_pane(tab, dir, None, area.width, area.height)?;
        self.tabs.insert(tab, new_tab(tab, pane));
        self.sessions.push(session);
        self.number_tabs();
        self.refresh_name(tab);
        Ok(())
    }

    /// A tab opening a worktree's work (`worktree::opens_work`) marked to
    /// land without asking (`LAND`) as Settings' `land_without_asking`
    /// says, or no longer, as it opens or is handed the work, as the setting
    /// changes, and as an autopilot tab becomes yours; marked a work tab
    /// (`LAND_WORK`) so the setting's changes reach it.
    pub fn land_as_set(&mut self, tab: TabId) {
        let on = crate::settings::is_on(settings::Key::LAND_WITHOUT_ASKING);
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.opts.insert(LAND_WORK.into(), "1".into());
            if on {
                t.opts.insert(LAND.into(), "1".into());
            } else {
                t.opts.remove(LAND);
            }
        }
    }

    /// `new-tab -n`'s name: the tab's `@tab_name`, not the fixed name
    /// `rename-tab` gives, so `/wt` and `/shape` replace it with the work's
    /// own as they do any other.
    pub fn set_tab_name(&mut self, tab: TabId, name: &str) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.opts.insert("@tab_name".into(), name.to_string());
            self.dirty_tab(tab);
        }
    }

    /// `rename-tab`'s fixed name, taking away the `@tab_name` (`new-tab
    /// -n`'s, `/wt`'s) that would win over it, as M-p's "Rename the tab"
    /// clears the fixed name when it sets `@tab_name`.
    pub fn set_fixed_name(&mut self, tab: TabId, name: String) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.name = name;
            t.opts.remove("@tab_name");
        }
        self.dirty_tab(tab);
    }

    /// A new tab in a session, after its current one, made current when
    /// `opened` is `Opened::Front`; gives the tab and its pane.
    pub fn new_tab(
        &mut self,
        session: &str,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        name: Option<String>,
        opened: Opened,
    ) -> Result<(TabId, PaneId)> {
        let Some(s) = self.session(session) else {
            return Err(anyhow!("no session named {session}"));
        };
        let area = super::layout::capped(s.main_area(), super::layout::lone_width());
        let tab = TabId(self.next_tab);
        self.next_tab += 1;
        let work = command.as_deref().is_some_and(crate::worktree::opens_work);
        let pane = self.spawn_pane(tab, cwd, command, area.width, area.height)?;
        // A pick that made a tab has done its work: a box after it (the
        // tab's name) has no list to go back to (src/ui).
        self.forget_coming_everywhere();
        let mut t = new_tab(tab, pane);
        t.name = name.unwrap_or_default();
        self.tabs.insert(tab, t);
        if work {
            self.land_as_set(tab);
        }
        let s = self
            .session_mut(session)
            .expect("the session was just found");
        let at = s
            .tabs
            .iter()
            .position(|t| *t == s.current)
            .map(|i| i + 1)
            .unwrap_or(s.tabs.len());
        s.tabs.insert(at, tab);
        self.number_tabs();
        let s = self
            .session_mut(session)
            .expect("the session was just found");
        let left = (opened == Opened::Front).then_some(s.current);
        if opened == Opened::Front {
            s.last = Some(s.current);
            s.trail.visited_now(s.trail.here(s.current));
            s.trail.set_view(None);
            s.current = tab;
            // As `select_tab_as`: a mission control still open puts its
            // view back on the trail over the new tab.
            for c in self.clients.values_mut().filter(|c| c.session == session) {
                c.trail_view = None;
                c.view_held = None;
            }
        }
        // The tab it opened over has lost the focus.
        if let Some(left) = left {
            self.tab_focus(left, false);
        }
        // Opened from the Notifications window, it goes before it.
        self.notices_last(session);
        self.beside_on_open(tab);
        self.refresh_name(tab);
        self.dirty_session(session);
        Ok((tab, pane))
    }

    /// A new pane on a side of `target`, in `cwd` (the target's directory
    /// when `None`); focused unless `background`.
    pub fn split(
        &mut self,
        target: PaneId,
        side: Direction,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        percent: Option<u16>,
        background: bool,
    ) -> Result<PaneId> {
        let tab_id = self
            .panes
            .get(&target)
            .map(|s| s.tab)
            .ok_or_else(|| anyhow!("no pane {target}"))?;
        // The coordinator's pane is in no tab to split (src/coordinator).
        if !self.tabs.contains_key(&tab_id) {
            return Err(anyhow!("pane {target} is in no tab to split"));
        }
        // A directory asked for is kept; one taken from the pane is a fresh
        // start, which Settings' `new_tab_home` moves off home.
        let cwd = cwd.or_else(|| {
            in_place_of_home(
                self.pane_own_dir(target),
                &paths::home(),
                crate::settings::folder(settings::Key::NEW_TAB_HOME),
            )
        });
        let area = self
            .session_of_tab(tab_id)
            .map(Session::main_area)
            .unwrap_or(Rect::new(0, 0, 80, 24));
        // One the app shows may be behind a tool in the layout.
        let at = self.in_front_of(target).unwrap_or(target);
        let pane = self.spawn_pane(
            tab_id,
            cwd,
            command,
            (area.width / 2).max(1),
            (area.height / 2).max(1),
        )?;
        let tab = self.tabs.get_mut(&tab_id).expect("a pane's tab is there");
        tab.zoomed = false;
        tab.layout.split(at, pane, side, percent);
        if !self.opening_beside {
            self.beside_done(tab_id);
        }
        if !background {
            self.pane_opened(tab_id, pane, Shows::split(target, side, percent));
            self.focus_pane(pane);
        }
        self.relayout(tab_id);
        Ok(pane)
    }

    /// Moves a pane out of its tab into a tab of its own, after that one, and
    /// makes it current, as tmux's `break-pane` did; gives the new tab. The
    /// pane goes on running as it was.
    pub fn break_pane(&mut self, pane: PaneId) -> Result<TabId> {
        self.break_pane_to(pane, true)
    }

    /// `break_pane`, the new tab made current only with `select` (tmux's
    /// `break-pane -d` without it).
    pub fn break_pane_to(&mut self, pane: PaneId, select: bool) -> Result<TabId> {
        let from = self
            .panes
            .get(&pane)
            .map(|s| s.tab)
            .ok_or_else(|| anyhow!("no pane {pane}"))?;
        let session = self
            .session_of_tab(from)
            .map(|s| s.name.clone())
            .ok_or_else(|| anyhow!("{from} is in no session"))?;
        let tab = self
            .tabs
            .get_mut(&from)
            .ok_or_else(|| anyhow!("no tab {from}"))?;
        if !tab.layout.remove(pane) {
            return Err(anyhow!("{pane} is the only pane in its tab"));
        }
        if tab.active == pane {
            tab.active = tab
                .last_pane
                .filter(|p| *p != pane && tab.layout.contains(*p))
                .unwrap_or_else(|| tab.layout.panes()[0]);
        }
        if tab.last_pane == Some(pane) {
            tab.last_pane = None;
        }
        tab.zoomed = false;
        let id = TabId(self.next_tab);
        self.next_tab += 1;
        self.tabs.insert(id, new_tab(id, pane));
        if let Some(slot) = self.panes.get_mut(&pane) {
            slot.tab = id;
        }
        if let Some(s) = self.session_mut(&session) {
            let at = s
                .tabs
                .iter()
                .position(|t| *t == from)
                .map_or(s.tabs.len(), |i| i + 1);
            s.tabs.insert(at, id);
        }
        self.number_tabs();
        self.relayout(from);
        self.refresh_name(from);
        if select {
            self.select_tab(&session, id);
        } else {
            self.relayout(id);
            self.refresh_name(id);
            self.dirty_session(&session);
        }
        Ok(id)
    }

    /// Takes a pane out of its tab without ending its program, for putting
    /// it in another (tmux's `join-pane` took a pane from its window so):
    /// the tab's focus moves to another of its panes, and the tab goes when
    /// the pane was its last. Gives the tab it was in.
    pub fn take_out(&mut self, pane: PaneId) -> Option<TabId> {
        let from = self.panes.get(&pane)?.tab;
        let tab = self.tabs.get_mut(&from)?;
        if !tab.layout.remove(pane) {
            self.remove_tab(from);
            return Some(from);
        }
        if tab.active == pane {
            tab.active = tab
                .last_pane
                .filter(|p| *p != pane && tab.layout.contains(*p))
                .unwrap_or_else(|| tab.layout.panes()[0]);
        }
        if tab.last_pane == Some(pane) {
            tab.last_pane = None;
        }
        tab.zoomed = false;
        self.relayout(from);
        self.refresh_name(from);
        self.dirty_tab(from);
        Some(from)
    }

    /// Ends a pane's program and takes it out (its tab too, when it was the last).
    pub fn kill_pane(&mut self, pane: PaneId) {
        if let Some(slot) = self.panes.get_mut(&pane) {
            slot.pane.kill();
        }
        self.remove_pane(pane);
    }

    /// Takes a pane out of its tab; the tab goes when it was its last, and
    /// the session when that was its last tab.
    pub fn remove_pane(&mut self, pane: PaneId) {
        // Whichever way it goes, a pane parked behind a tool included, the
        // links you gave its Claude go with it (src/views/given.rs).
        self.notify(move |v: &mut crate::views::Views, _| v.given.forget(pane));
        self.frames_pane_gone(pane);
        // A tool in a pane's place gives the place back (src/diff/in_place.rs).
        if self.give_place_back(pane) {
            return;
        }
        let Some(slot) = self.panes.remove(&pane) else {
            return;
        };
        self.parts_pane_closed(pane);
        let tab_id = slot.tab;
        let Some(tab) = self.tabs.get_mut(&tab_id) else {
            return;
        };
        if tab.layout.remove(pane) {
            if tab.active == pane {
                tab.active = tab
                    .last_pane
                    .filter(|p| *p != pane && tab.layout.contains(*p))
                    .unwrap_or_else(|| tab.layout.panes()[0]);
            }
            if tab.last_pane == Some(pane) {
                tab.last_pane = None;
            }
            tab.zoomed = false;
            self.relayout(tab_id);
            self.dirty_tab(tab_id);
            // Notes left alone in a tab it was brought beside goes home
            // (src/notes/serve.rs).
            self.with(|p: &mut crate::notes::serve::Notes, ctx| p.orphan(ctx, tab_id));
        } else {
            // Its last pane: what it showed is the closing's last screen.
            let shot = crate::usage::shots::Shot::of_pane(&slot.pane);
            self.notify(move |u: &mut crate::usage::Usage, _| u.keep_closing_screen(tab_id, shot));
            self.remove_tab(tab_id);
        }
    }

    /// Ends every pane of a tab and takes it out.
    pub fn kill_tab(&mut self, tab: TabId) {
        let shot = self
            .part::<crate::usage::Usage>()
            .closing_screen_pane(self, tab)
            .and_then(|p| self.panes.get(&p))
            .and_then(|slot| crate::usage::shots::Shot::of_pane(&slot.pane));
        self.notify(move |u: &mut crate::usage::Usage, _| u.keep_closing_screen(tab, shot));
        let panes = self.panes_with_parked(tab);
        for p in panes {
            if let Some(mut slot) = self.panes.remove(&p) {
                slot.pane.kill();
            }
            self.frames_pane_gone(p);
            self.notify(move |v: &mut crate::views::Views, _| v.given.forget(p));
        }
        self.remove_tab(tab);
    }

    /// Takes a tab out, then sweeps its repository's landed worktrees
    /// (src/worktree_sweep), the one it was in among them.
    fn remove_tab(&mut self, tab: TabId) {
        let closed_in = self.tab_path(tab).map(Path::to_path_buf);
        self.take_tab_out(tab);
        self.with(|s: &mut crate::worktree_sweep::serve::Sweep, ctx| s.after_close(ctx, closed_in));
    }

    fn take_tab_out(&mut self, tab: TabId) {
        // Read while it still has its number.
        self.sidebar_tab_closing(tab);
        self.notify(move |p: &mut crate::usage::Usage, ctx| p.tab_closing(ctx, tab));
        // Its options as it closes, since autopilot may be told once the
        // tab is gone (a tab it closes itself).
        if let Some(opts) = self.tabs.get(&tab).map(|t| t.opts.clone()) {
            self.notify(move |this: &mut crate::autopilot::Autopilot, _| this.tab_closing(&opts));
        }
        self.tabs.remove(&tab);
        self.fronts_forget(tab);
        if self
            .part::<Notices>()
            .list
            .contains_key(crate::agent::READY_SOURCE)
        {
            self.ready_notices();
        }
        let Some(si) = self.sessions.iter().position(|s| s.tabs.contains(&tab)) else {
            return;
        };
        let s = &mut self.sessions[si];
        let at = s.tabs.iter().position(|t| *t == tab).unwrap_or(0);
        s.tabs.retain(|t| *t != tab);
        if s.last == Some(tab) {
            s.last = None;
        }
        s.trail.forget(tab);
        if s.tabs.is_empty() {
            let name = s.name.clone();
            self.sessions.remove(si);
            self.session_ended(&name);
            return;
        }
        let mut came_to = None;
        if s.current == tab {
            // As tmux does: the tab you were on before, else the one beside it.
            s.current = s.last.take().unwrap_or(s.tabs[at.min(s.tabs.len() - 1)]);
            // The tab it falls back to is a new place, as a visit is.
            s.trail.forward.clear();
            // A view over it stays the place in front, its time with it.
            if s.trail.view.is_none() {
                s.trail.came_to_front();
            }
            came_to = Some(s.current);
        }
        let name = s.name.clone();
        if let Some(tab) = came_to {
            self.tab_came(&name, tab);
        }
        self.dirty_session(&name);
    }

    /// A tab came to the front of a session as the one there closed.
    pub(super) fn tab_came(&mut self, session: &str, tab: TabId) {
        self.relayout(tab);
        self.tab_focus(tab, true);
        self.frames_owed_in(session);
        self.dirty_session(session);
    }

    /// A session has no tabs left: its clients move to another session, or
    /// end; with no sessions left, the server ends too.
    fn session_ended(&mut self, name: &str) {
        // Its Notifications window's rows as drawn go with it.
        self.part::<Sidebar>()
            .windows
            .drawn
            .borrow_mut()
            .remove(name);
        let other = self.sessions.first().map(|s| s.name.clone());
        for client in self.clients.values_mut().filter(|c| c.session == name) {
            match &other {
                Some(o) => {
                    client.session = o.clone();
                    client.screen.invalidate();
                    client.dirty = true;
                }
                None => client.exit("[exited]".into()),
            }
        }
        if other.is_none() {
            self.clients.clear();
            self.quit = true;
        }
        other.inspect(|o| self.frames_owed_in(o));
    }

    pub fn select_tab(&mut self, session: &str, tab: TabId) {
        self.select_tab_as(session, tab, false);
    }

    /// Goes `steps` back (or forward) through the places a client's
    /// session visited, as M-{ (or M-}) pressed that many times would,
    /// setting the trail's place on the way; nothing with no place that
    /// way.
    pub fn trail_step(&mut self, client: ClientId, back: bool, steps: usize) {
        self.trail_settle(client);
        let Some(session) = self.clients.get(&client).map(|c| c.session.clone()) else {
            return;
        };
        let to = self.session_mut(&session).and_then(|s| {
            // Several steps at once leave one place, the one in front: the
            // places stepped over never came to the front.
            let here = s.trail.here(s.current);
            let left = s.trail.left.clone();
            let mut to = None;
            for _ in 0..steps {
                let current = to.clone().unwrap_or_else(|| s.trail.here(s.current));
                let step = if back {
                    s.trail.back(current, place_usable)
                } else {
                    s.trail.forward(current, place_usable)
                };
                match step {
                    Some(p) => to = Some(p),
                    None => break,
                }
            }
            if to.is_some() {
                s.trail.left = left;
                s.trail.leave(&here);
            }
            to
        });
        if let Some(place) = to {
            self.go_to_place(client, &session, place, true);
        }
    }

    /// Goes to a place on the trail: onto a tab, mission control closes and
    /// the tab comes to the front; onto a view, mission control opens on it
    /// over the tab it sat over, or the tab in front when that one closed.
    /// `stepping` when it is a step back or forward, which moves along the
    /// trail rather than adding to it.
    pub fn go_to_place(&mut self, client: ClientId, session: &str, place: Place, stepping: bool) {
        let Some(s) = self.session_mut(session) else {
            return;
        };
        let left = s.trail.here(s.current);
        if !stepping && !left.same(&place) {
            s.trail.visited_now(left);
        }
        match place {
            Place::Tab(tab) => {
                s.trail.set_view(None);
                if self.mission_in_front(client) {
                    self.mission_close(client);
                }
                self.close_own_views(client);
                self.select_tab_as(session, tab, true);
            }
            Place::View { view, over, left } => {
                let over = if s.tabs.contains(&over) {
                    over
                } else {
                    s.current
                };
                self.select_tab_as(session, over, true);
                if let Some(s) = self.session_mut(session) {
                    s.trail.set_view(Some(view.clone()));
                }
                let how = if view == crate::mission::grid::TABS {
                    crate::mission::Opening::Tabs
                } else {
                    crate::mission::Opening::View(view.clone())
                };
                // Back where it was left, rather than fresh as by name.
                match left {
                    Some(left) => self.open_mission_as_left(client, how, &view, &left),
                    None => self.open_mission(client, how),
                }
            }
        }
    }

    /// Brings a client's session's trail up to the view its mission control
    /// shows (none while it is closed or a picker): moving onto a view, to
    /// another or off one to the tab is a visit. Run before each draw, so
    /// every way of moving between views counts.
    pub fn trail_sync(&mut self, client: ClientId) {
        self.trail_sync_as(client, false);
    }

    /// `trail_sync`, `walked` when the view it finds settles a walk of
    /// mission control's list of views that `trail_settle` already ended.
    fn trail_sync_as(&mut self, client: ClientId, walked: bool) {
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        // A walk of the list of views that has rested (or Enter ended)
        // settles now, once: the view on the screen joins the trail.
        let settles = c
            .overlays
            .find_mut::<crate::mission::Mission>()
            .is_some_and(crate::mission::Mission::take_settled_walk);
        let walked = walked || settles;
        let own = c.own_place().cloned();
        let mission = c.overlays.mission();
        if let Some(asked) = c.view_held {
            let asking = !c.overlays.lets_through();
            let still_held = mission.is_none() && own.is_none() && (asking || !asked);
            c.view_held = still_held.then_some(asking || asked);
            if still_held {
                return;
            }
        }
        let now = mission.and_then(crate::mission::Mission::trail_view);
        let now = now.or_else(|| Some(own.as_ref()?.0.clone()));
        let left = mission
            .filter(|m| !m.picker)
            .map(|m| (m.view_shown(), m.left_with()))
            .or_else(|| own.map(|(view, left)| (view, Some(left))));
        let session = c.session.clone();
        if c.trail_view != now {
            c.trail_view = now.clone();
            self.trail_view_is(&session, now, walked);
        }
        // What the view on the screen has now, which its place carries once
        // it is left.
        if let Some((view, left)) = left
            && let Some(s) = self.session_mut(&session)
        {
            s.trail.keep_left(&view, left);
        }
    }

    /// A client's mission control just closed for a question that leads to
    /// a tab: the view it left is held as its session's place
    /// (`Client::view_held`), when it is on one.
    pub fn hold_view_left(&mut self, client: ClientId) {
        let Some(session) = self.clients.get(&client).map(|c| c.session.clone()) else {
            return;
        };
        let on_a_view = self
            .session(&session)
            .is_some_and(|s| s.trail.view.is_some());
        if let Some(c) = self.clients.get_mut(&client)
            && on_a_view
        {
            c.view_held = Some(false);
        }
    }

    /// `trail_sync`, the view mission control's list of views was walked
    /// to counted as visited at once (`Mission::nav_held`), however briefly
    /// it rested there: run before a step along the trail, by key, click or
    /// menu, so the step goes from the view on the screen.
    pub fn trail_settle(&mut self, client: ClientId) {
        let walked = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.overlays.find_mut::<crate::mission::Mission>())
            .is_some_and(|m| m.nav_held.take().is_some());
        self.trail_sync_as(client, walked);
    }

    /// The session is on `now`'s view (none: on its tab): a visit when that
    /// is somewhere else. `walked` when `now` is a view mission control's
    /// list of views was walked to (`Mission::nav_held`), whose own rule
    /// decides it is a place, so it counts as in front long enough when it
    /// is left, however soon after the walk settles.
    pub fn trail_view_is(&mut self, session: &str, now: Option<String>, walked: bool) {
        let Some(s) = self.session_mut(session) else {
            return;
        };
        if s.trail.view == now {
            return;
        }
        let left = s.trail.here(s.current);
        s.trail.visited_now(left);
        s.trail.set_view(now);
        if walked {
            s.trail.since = None;
        }
        self.dirty_session(session);
    }

    /// Goes to a tab, as `select_tab`; `stepping` when it is a step back or
    /// forward through the tabs visited, which moves along the session's
    /// trail rather than adding to it.
    fn select_tab_as(&mut self, session: &str, tab: TabId, stepping: bool) {
        if self.goes_to_tab(session, tab, stepping) {
            return;
        }
        let Some(s) = self.session_mut(session) else {
            return;
        };
        let switched = s.current != tab && s.tabs.contains(&tab);
        let left = s.current;
        if switched {
            s.last = Some(s.current);
            if !stepping {
                s.trail.visited_now(s.trail.here(s.current));
            }
            s.trail.set_view(None);
            s.current = tab;
            // A mission control still open on the session (a command chose
            // the tab under it) puts its view back on the trail, over this
            // tab, at its next draw.
            for c in self.clients.values_mut().filter(|c| c.session == session) {
                c.trail_view = None;
                c.view_held = None;
            }
        }
        self.refresh_name(tab);
        self.relayout(tab);
        self.dirty_session(session);
        self.agent_focus(tab);
        if switched {
            self.tab_focus(left, false);
            self.tab_focus(tab, true);
            self.tab_switched(session);
            self.frames_owed_in(session);
            // A pick that went to another tab has done its work too.
            self.forget_coming_everywhere();
        }
    }

    /// Focuses a pane, its tab made current in its session, the focus taken
    /// out of the session's sidebar and of a view beside it the client draws.
    pub fn focus_pane(&mut self, pane: PaneId) {
        if !self.opening_beside {
            self.views_beside_let_go(pane);
        }
        self.focus_tab_on(pane);
    }

    /// `focus_pane`, the keys left to a view beside it that has them: for
    /// going to a tab as it was left.
    pub(crate) fn focus_tab_on(&mut self, pane: PaneId) {
        // A pane parked behind a tool in its place isn't drawn: the focus
        // goes to the tool, as it was left.
        let pane = if self.parked(pane) && !self.is_beside_in_the_app(pane) {
            match self.in_front_of(pane) {
                Some(tool) => tool,
                None => return,
            }
        } else {
            pane
        };
        let Some(tab_id) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        if self.goes_to_pane(tab_id, pane) {
            return;
        }
        if !self.opening_beside {
            self.sidebar_leave_tab(tab_id);
        }
        let Some(tab) = self.tabs.get_mut(&tab_id) else {
            return;
        };
        let old = tab.active;
        if old != pane {
            // A view opened beside a new tab never counts as visited.
            if !self.opening_beside {
                tab.last_pane = Some(old);
            }
            tab.active = pane;
            if let Some(slot) = self.panes.get_mut(&old) {
                slot.left_at = Some(std::time::Instant::now());
            }
            if tab.zoomed {
                tab.zoomed = false;
            }
            self.send_focus(old, false);
            self.send_focus(pane, true);
            self.relayout(tab_id);
        }
        if !self.opening_beside
            && let Some(name) = self.session_of_tab(tab_id).map(|s| s.name.clone())
        {
            self.select_tab(&name, tab_id);
        }
        self.refresh_name(tab_id);
        self.dirty_tab(tab_id);
    }

    /// Moves from a pane to the one beside it on `dir`'s side, or past the
    /// left edge of a tab that isn't zoomed into its session's sidebar: what
    /// `M-Left` and `C-w h` do, and what the diff and Notes ask at their
    /// edges (`switchboard select-pane -L`).
    pub fn select_pane_toward(&mut self, pane: PaneId, dir: super::Direction) {
        if self.moves_toward(dir) {
            return;
        }
        let Some(tab_id) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        let (Some(tab), Some(s)) = (self.tabs.get(&tab_id), self.session_of_tab(tab_id)) else {
            return;
        };
        // Past the edge, round to the far side, as tmux's select-pane
        // wrapped: the sidebar is the leftmost, so left from the left edge
        // and right from the right one reach it.
        let sidebar = s.sidebar > 0 && !tab.zoomed;
        let side_ways = matches!(dir, super::Direction::Left | super::Direction::Right);
        let name = s.name.clone();
        if let Some(next) = tab.layout.neighbor(s.area_for(tab), pane, dir) {
            self.focus_pane(next);
        } else if sidebar && side_ways {
            self.sidebar_enter(&name, None);
        } else if let Some(next) = tab.layout.wrap(s.area_for(tab), pane, dir) {
            self.focus_pane(next);
        }
    }

    /// The focus leaving a tab as another comes to the front, or coming
    /// to it as it does, told to its active pane as tmux told a window's
    /// with focus-events on: a program that asked hears it, as it does
    /// between a tab's panes.
    fn tab_focus(&mut self, tab: TabId, focused: bool) {
        let Some(t) = self.tabs.get(&tab) else {
            return;
        };
        let active = t.active;
        // In the guise it is the client's to hear of (`front_is`).
        if !self.is_in_guise() {
            self.send_focus(active, focused);
        }
        if focused {
            self.beside_shown(tab);
        }
    }

    pub(super) fn send_focus(&mut self, pane: PaneId, focused: bool) {
        if let Some(slot) = self.panes.get_mut(&pane)
            && let Some(bytes) = input::encode_focus(focused, &slot.pane.modes())
        {
            let _ = slot.pane.write(&bytes);
        }
    }

    /// Lays a tab's panes out for its session's size, resizing each pane.
    pub fn relayout(&mut self, tab_id: TabId) {
        if self.lays_out_later(tab_id) {
            return;
        }
        let Some(tab) = self.tabs.get(&tab_id) else {
            return;
        };
        let Some(area) = self.session_of_tab(tab_id).map(|s| s.area_for(tab)) else {
            return;
        };
        let rects: Vec<(PaneId, Rect)> = if tab.zoomed {
            vec![(tab.active, area)]
        } else {
            tab.layout.place(area).panes
        };
        for (pane, rect) in rects {
            let own = (rect.width.max(1), rect.height.max(1));
            let (cols, rows) = self.frontend_size(pane).unwrap_or(own);
            if let Some(slot) = self.panes.get_mut(&pane) {
                slot.pane.resize(cols, rows);
            }
        }
    }

    /// Names a tab from its pane's directory (src/tabs).
    pub(super) fn refresh_name(&mut self, tab_id: TabId) {
        self.name_tab(tab_id);
    }

    // ── Clients ──────────────────────────────────────────────────────────────

    #[allow(clippy::too_many_arguments)]
    fn attach(
        &mut self,
        id: ClientId,
        session: Option<String>,
        cols: u16,
        rows: u16,
        term: String,
        cwd: Option<PathBuf>,
        tx: mpsc::UnboundedSender<ServerMsg>,
        hold: mpsc::UnboundedSender<Hold>,
        backlog: Arc<super::frames::Backlog>,
        native: Option<Box<Handed>>,
    ) {
        let Ok(native) = Native::greet(native.map(|n| *n), &tx) else {
            return;
        };
        let name = session.unwrap_or_else(|| {
            self.sessions
                .first()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| DEFAULT_SESSION.to_string())
        });
        if let Err(e) = self.ensure_session(&name, cols, rows, cwd) {
            let _ = tx.send(ServerMsg::Exit {
                message: Some(format!("couldn't start a shell: {e:#}")),
            });
            return;
        }
        let client = Client {
            id,
            tx,
            hold,
            backlog,
            session: name.clone(),
            cols,
            rows,
            term: super::graphics::attached_as(&term, native.is_some()),
            native,
            parser: Parser::new(),
            prefix: false,
            tab_digits: None,
            screen: Screen::default(),
            dirty: true,
            drag: None,
            last_click: None,
            header_keys: Default::default(),
            header_hover: None,
            pointer: None,
            mouse_at: None,
            pressed_at: None,
            overlays: Default::default(),
            activity: Instant::now(),
            window: Window::default(),
            options_taken: 0,
            terminal_colors: false,
            trail_view: None,
            view_held: None,
        };
        // Its colours, for the panes' programs that ask (src/mux/terminal.rs),
        // the background's for the `system` theme too (src/status).
        Server::ask_background(&client.tx, &client.term);
        self.clients.insert(id, client);
        self.terminal_colors_sync();
        self.size_session_to(id);
        // A native client says what it has in front itself.
        let shown = self.session(&name).map(|s| s.current);
        if let Some(tab) = shown.filter(|_| !self.is_native(id)) {
            self.relayout(tab);
            self.agent_focus(tab);
            self.beside_shown(tab);
        }
        self.with(|u: &mut crate::update::Updates, ctx| u.attached(ctx, id));
        self.with(|p: &mut crate::extras::Extras, ctx| p.attached(ctx, id));
    }

    /// A terminal a server handed over as it replaced itself with a new
    /// build (src/mux/upgrade.rs), attached as it was, to its session (the
    /// first, if its session is gone) at its size, its connection going on
    /// from the frame it was at; its screen is drawn again whole.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn adopt_client(
        &mut self,
        id: ClientId,
        stream: std::os::unix::net::UnixStream,
        session: &str,
        cols: u16,
        rows: u16,
        term: String,
        idle: Duration,
        input: Vec<u8>,
        output: Vec<u8>,
        native: Option<Handed>,
    ) -> Result<()> {
        NEXT_CLIENT.fetch_max(id.0.saturating_add(1), Ordering::Relaxed);
        let name = if self.session(session).is_some() {
            session.to_string()
        } else {
            self.sessions
                .first()
                .map(|s| s.name.clone())
                .ok_or_else(|| anyhow!("no session is left to show it"))?
        };
        stream.set_nonblocking(true)?;
        let stream = tokio::net::UnixStream::from_std(stream)?;
        let (otx, orx) = mpsc::unbounded_channel::<ServerMsg>();
        let (htx, hrx) = mpsc::unbounded_channel::<Hold>();
        let backlog = Arc::new(super::frames::Backlog::default());
        tokio::spawn(serve_client(
            stream,
            id,
            self.tx.clone(),
            orx,
            hrx,
            backlog.clone(),
            input,
            output,
            native.is_some(),
        ));
        // Another version than this build speaks: told so, and let go.
        let Ok(native) = Native::greet(native, &otx) else {
            return Ok(());
        };
        // Whatever the build before asked of the terminal for hover is
        // asked off again, as a client new to this server has it.
        let _ = otx.send(ServerMsg::Output(b"\x1b[?1003l\x1b[?1002h".to_vec()));
        // The colors the build before may have set (`terminal_colors`) are
        // put back before the terminal is asked for its own, which the
        // `system` theme reads; they are set again once it is attached.
        if crate::status::theme::terminal_colors_on() {
            let put_back = crate::status::theme::PUT_COLORS_BACK.to_vec();
            let _ = otx.send(ServerMsg::Output(put_back));
        }
        Server::ask_background(&otx, &term);
        let client = Client {
            id,
            tx: otx,
            hold: htx,
            backlog,
            session: name,
            cols,
            rows,
            term: super::graphics::attached_as(&term, native.is_some()),
            native,
            parser: Parser::new(),
            prefix: false,
            tab_digits: None,
            screen: Screen::default(),
            dirty: true,
            drag: None,
            last_click: None,
            header_keys: Default::default(),
            header_hover: None,
            pointer: None,
            mouse_at: None,
            pressed_at: None,
            overlays: Default::default(),
            activity: Instant::now()
                .checked_sub(idle)
                .unwrap_or_else(Instant::now),
            window: Window::default(),
            options_taken: 0,
            terminal_colors: false,
            trail_view: None,
            view_held: None,
        };
        self.clients.insert(id, client);
        self.own_place_taken_up(id);
        self.terminal_colors_sync();
        self.size_session_to(id);
        Ok(())
    }

    /// What a terminal sent that its parser holds unfinished (a paste not
    /// yet ended, an ESC), as a frame to be read again first by the build a
    /// handover gives the terminal to.
    pub(super) fn held_keys(&self, id: ClientId) -> Vec<u8> {
        match self.clients.get(&id).map(|c| c.parser.held()) {
            Some(held) if !held.is_empty() => {
                proto::encode_client(&ClientMsg::Input(held.to_vec()))
            }
            _ => Vec::new(),
        }
    }

    /// A terminal's connection given back for a handover that didn't
    /// happen, served again as it was, its screen drawn again whole.
    pub(super) fn resume_client(&mut self, id: ClientId, held: Held) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let stream = match held
            .stream
            .set_nonblocking(true)
            .and_then(|()| tokio::net::UnixStream::from_std(held.stream))
        {
            Ok(stream) => stream,
            Err(e) => {
                eprintln!("switchboard server: taking a terminal's connection up again: {e}");
                self.clients.remove(&id);
                return;
            }
        };
        let (otx, orx) = mpsc::unbounded_channel::<ServerMsg>();
        let (htx, hrx) = mpsc::unbounded_channel::<Hold>();
        let backlog = Arc::new(super::frames::Backlog::default());
        tokio::spawn(serve_client(
            stream,
            id,
            self.tx.clone(),
            orx,
            hrx,
            backlog.clone(),
            held.input,
            held.output,
            c.native.is_some(),
        ));
        c.tx = otx;
        c.native = c.native.take().map(Native::drawn_again);
        c.hold = htx;
        c.backlog = backlog;
        c.screen.invalidate();
        c.dirty = true;
    }

    fn resize_client(&mut self, id: ClientId, cols: u16, rows: u16) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        c.cols = cols;
        c.rows = rows;
        c.screen.invalidate();
        c.dirty = true;
        c.activity = Instant::now();
        self.size_session_to(id);
    }

    /// Sizes a client's session to it, as its most recently active client.
    /// A native client's size is its boxes' alone.
    fn size_session_to(&mut self, id: ClientId) {
        let Some(c) = self.clients.get(&id).filter(|c| c.native.is_none()) else {
            return;
        };
        let (name, cols, rows) = (c.session.clone(), c.cols, c.rows);
        let kept = self.session(&name).and_then(|s| s.sidebar_width);
        let sidebar = self.sidebar_columns(cols, kept);
        let Some(s) = self.session_mut(&name) else {
            return;
        };
        if (s.cols, s.rows) == (cols, rows) {
            return;
        }
        s.cols = cols;
        s.rows = rows;
        s.sidebar = sidebar;
        let tabs = s.tabs.clone();
        for t in tabs {
            self.relayout(t);
        }
        self.dirty_session(&name);
    }

    /// Shows a client another session, as tmux's `switch-client`.
    pub fn switch_client(&mut self, id: ClientId, session: &str) {
        let Some(tab) = self.session(session).map(|s| s.current) else {
            return;
        };
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        if c.session == session {
            return;
        }
        let left = std::mem::replace(&mut c.session, session.to_string());
        if c.native.is_some() {
            c.dirty = true;
            return;
        }
        // Its mission control's view is the session's it comes to now, so
        // its next draw puts its own on that session's trail.
        c.trail_view = self
            .sessions
            .iter()
            .find(|s| s.name == session)
            .and_then(|s| s.trail.view.clone());
        c.screen.invalidate();
        c.dirty = true;
        self.size_session_to(id);
        self.client_left(&left);
        self.frames_owed(id);
        self.agent_focus(tab);
        self.beside_shown(tab);
    }

    /// A terminal left a session: the session takes the size of the one
    /// used last of those still showing it, as tmux's `window-size latest`
    /// did, rather than keeping the size of the one gone.
    pub fn client_left(&mut self, session: &str) {
        self.terminal_colors_sync();
        let latest = self
            .clients
            .values()
            .filter(|c| c.session == session && c.native.is_none())
            .max_by_key(|c| c.activity)
            .map(|c| c.id);
        if let Some(id) = latest {
            self.size_session_to(id);
        }
        // Left with mission control open and no other terminal showing a
        // view, the session is back on its tab, so back reopens the view.
        let a_view_shows = self.clients.values().any(|c| {
            c.session == session
                && c.native.is_none()
                && c.overlays
                    .mission()
                    .and_then(crate::mission::Mission::trail_view)
                    .is_some()
        });
        if !a_view_shows {
            self.trail_view_is(session, None, false);
        }
    }

    /// The client acting now: the most recently active one.
    pub fn latest_client(&self) -> Option<ClientId> {
        self.clients
            .values()
            .max_by_key(|c| c.activity)
            .map(|c| c.id)
    }

    pub fn dirty_session(&mut self, name: &str) {
        for c in self.clients.values_mut().filter(|c| c.session == name) {
            c.dirty = true;
        }
    }

    pub fn dirty_tab(&mut self, tab: TabId) {
        let shows: Vec<ClientId> = self
            .clients
            .values()
            .filter(|c| !c.dirty && self.front_tab(c) == Some(tab))
            .map(|c| c.id)
            .collect();
        for id in shows {
            if let Some(c) = self.clients.get_mut(&id) {
                c.dirty = true;
            }
        }
    }

    /// Puts text on the clipboard: through the clients' terminals (OSC 52),
    /// which reaches the computer you're at even over SSH, and the desktop's
    /// own clipboard where there is one.
    pub fn to_clipboard(&mut self, client: Option<ClientId>, text: &str) {
        let to = client.or_else(|| self.latest_client());
        if let Some(c) = to.and_then(|id| self.clients.get(&id)) {
            c.send_clipboard(text);
        }
        let text = text.to_string();
        tokio::task::spawn_blocking(move || {
            let _ = crate::platform::copy(&text);
        });
    }

    /// Puts what a pane's program stores (OSC 52) on the clipboard, only
    /// from the pane that has the focus as the client acting now draws it
    /// (the one in front, the sidebar and anything that takes the keys,
    /// mission control or a menu, not over it), showing its live output
    /// (not in copy mode or scrolled back), and while Settings'
    /// `pane_clipboard` is on, so a program in a pane you aren't looking
    /// at (a command in a background tab, output a build prints) can't
    /// change what you paste next.
    fn pane_to_clipboard(&mut self, pane: PaneId, text: &str) {
        let client = self.latest_client();
        let has_focus = client.is_some_and(|id| {
            let Some(c) = self.clients.get(&id) else {
                return false;
            };
            c.overlays.lets_through()
                && !self.sidebar_has_keys(id)
                && self.typed_pane(id) == Some(pane)
        });
        let live = self
            .panes
            .get(&pane)
            .is_some_and(|s| s.copy.is_none() && s.pane.scrolled() == 0);
        if has_focus && live && crate::settings::is_on(settings::Key::PANE_CLIPBOARD) {
            self.to_clipboard(client, text);
        }
    }

    // ── Input ────────────────────────────────────────────────────────────────

    fn input(&mut self, id: ClientId, bytes: &[u8]) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let parsed = c.parser.feed(bytes);
        self.take_input(id, parsed);
        if self.clients.get(&id).is_some_and(|c| c.parser.pending()) {
            self.flush_later(id, input::ESC_TIMEOUT);
        }
    }

    /// Handles what came in one read from a client, parsed from a
    /// terminal's bytes or as a native client sent it.
    pub(super) fn take_input(&mut self, id: ClientId, parsed: Vec<input::Parsed>) {
        let w = self.part_mut::<crate::presence::Watch>();
        (w.last_input, w.typed) = (Instant::now(), true);
        if let Some(c) = self.clients.get_mut(&id) {
            c.activity = Instant::now();
        }
        self.size_session_to(id);
        let taken = |s: &Server| s.clients.get(&id).map(|c| c.options_taken);
        for p in parsed {
            let before = taken(self);
            self.dispatch(id, p);
            // An option taken: the rest of the same read was typed ahead of
            // it, and goes nowhere.
            if taken(self) != before {
                break;
            }
        }
        if self.is_native(id) {
            self.frontends_app_used();
        } else {
            self.frontends_terminal_used();
        }
    }

    /// M-1 to M-9: the tab at once, or, while an open tab's number is
    /// longer and starts with the digit, the digit held for the ones typed
    /// after it (src/mux/tab_digits.rs).
    pub(crate) fn select_tab_key(&mut self, id: ClientId, n: usize) {
        let digits = n.to_string();
        if super::tab_digits::could_grow(&digits, self.open_tab_numbers()) {
            self.hold_tab_digits(id, digits);
        } else {
            self.act(id, Action::SelectTab(n));
        }
    }

    /// The open tabs' numbers, in every session.
    fn open_tab_numbers(&self) -> Vec<usize> {
        self.sessions
            .iter()
            .flat_map(|s| s.tabs.iter())
            .map(|t| self.tab_number(*t))
            .filter(|n| *n > 0)
            .collect()
    }

    /// Holds a client's tab digits for Settings' `tab_digit_delay`.
    fn hold_tab_digits(&mut self, id: ClientId, digits: String) {
        let delay = super::tab_digits::delay();
        if let Some(c) = self.clients.get_mut(&id) {
            c.tab_digits = Some((digits, Instant::now() + delay));
            self.send_later(delay, Event::TabDigits(id));
        }
    }

    /// Ends a client's wait for a tab's digits: the tab they name, or
    /// nothing with no tab numbered that.
    fn end_tab_digits(&mut self, id: ClientId) {
        let held = self.clients.get_mut(&id).and_then(|c| c.tab_digits.take());
        if let Some(n) = held.and_then(|(digits, _)| digits.parse().ok()) {
            self.act(id, Action::SelectTab(n));
        }
    }

    /// What a client types while its tab digits are held: a plain digit is
    /// taken for the number, going at once when no open tab's number could
    /// still grow from it; any other key or a paste goes to their tab first
    /// and is then handled as usual. True when it was taken.
    fn tab_digit_input(&mut self, id: ClientId, input: &Input) -> bool {
        let Some(digits) = self
            .clients
            .get(&id)
            .and_then(|c| c.tab_digits.as_ref())
            .map(|(d, _)| d.clone())
        else {
            return false;
        };
        match input {
            Input::Key(Key {
                code: KeyCode::Char(c @ '0'..='9'),
                mods,
            }) if mods.is_empty() => {
                let digits = format!("{digits}{c}");
                if super::tab_digits::could_grow(&digits, self.open_tab_numbers()) {
                    self.hold_tab_digits(id, digits);
                } else {
                    if let Some(c) = self.clients.get_mut(&id) {
                        c.tab_digits = Some((digits, Instant::now()));
                    }
                    self.end_tab_digits(id);
                }
                true
            }
            Input::Key(_) | Input::Paste(_) => {
                self.end_tab_digits(id);
                false
            }
            _ => false,
        }
    }

    /// Asks for what a client's parser holds to be let go after `after`.
    fn flush_later(&self, id: ClientId, after: Duration) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            let _ = tx.send(Event::FlushInput(id));
        });
    }

    /// Sends the server an event after `after`, for whatever has to look
    /// again in a moment (the agent state's "seen a second later").
    pub fn send_later(&self, after: Duration, event: Event) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            let _ = tx.send(event);
        });
    }

    /// The Claude that C-M-u and C-M-d page for a client: the
    /// coordinator's while it has the keys, else the pane in front when the
    /// sidebar reads it as running Claude (`agent::sessions`), never while
    /// the sidebar or a view the client draws itself has the keys.
    fn claude_to_page(&self, id: ClientId) -> Option<PaneId> {
        let session = &self.clients.get(&id)?.session;
        if self.sidebar_focused(session) {
            return None;
        }
        #[cfg(feature = "coordinator")]
        {
            let coordinator = self.part::<crate::coordinator::Coordinator>();
            if coordinator.focused(id) {
                return coordinator.pane;
            }
        }
        let pane = self.typed_pane(id).filter(|_| !self.app_view_has_keys(id));
        pane.filter(|p| {
            self.part::<Sidebar>()
                .panes
                .get(p)
                .is_some_and(|r| r.claude)
        })
    }

    /// PageUp or PageDown for `ClaudePageUp` or `ClaudePageDown`, encoded
    /// as the Claude `claude_to_page` finds asked for keys.
    fn page_claude(&mut self, id: ClientId, action: &Action) {
        let code = match action {
            Action::ClaudePageUp => KeyCode::PageUp,
            _ => KeyCode::PageDown,
        };
        let Some(slot) = self.claude_to_page(id).and_then(|p| self.panes.get_mut(&p)) else {
            self.say(Some(id), "The pane in front doesn't run Claude.");
            return;
        };
        let bytes = input::encode_key(&Key::plain(code), &slot.pane.modes());
        let _ = slot.pane.write(&bytes);
    }

    /// The pane a client's commands are for: its session's current one, or a
    /// native client's own (`typed_pane` is the one its keys reach).
    pub fn current_pane(&self, id: ClientId) -> Option<PaneId> {
        let c = self.clients.get(&id)?;
        if let Some(on) = self.own_front(c) {
            return on.pane.filter(|p| self.panes.contains_key(p));
        }
        let s = self.session(&c.session)?;
        let its_own = self.pane_gone_to(id, s.current);
        its_own.or_else(|| Some(self.tabs.get(&s.current)?.active))
    }

    /// The directories of a tab's panes as `pane_dir` has them, its Claude's
    /// first: where `wt` and M-W, in a pane outside a repository, find the
    /// tab's repository to offer first.
    pub fn tab_dirs(&self, tab: TabId) -> Vec<PathBuf> {
        let claude = self.tab_claude_pane(tab);
        let others = self
            .tab_panes(tab)
            .into_iter()
            .filter(|p| Some(*p) != claude);
        claude
            .into_iter()
            .chain(others)
            .filter_map(|p| self.pane_dir(p))
            .collect()
    }

    /// Handles one input from a client; a left or right click's cell is
    /// kept on the client while it is handled, so a box it opens (a right
    /// click's menu) opens beside it.
    pub(crate) fn dispatch(&mut self, id: ClientId, parsed: input::Parsed) {
        let pressed_at = match parsed.input {
            Input::Mouse(m)
                if m.kind == MouseKind::Press
                    && matches!(m.button, MouseButton::Left | MouseButton::Right) =>
            {
                Some((m.col, m.row))
            }
            _ => None,
        };
        if let Some(c) = self.clients.get_mut(&id) {
            c.pressed_at = pressed_at;
        }
        let mouse = match parsed.input {
            Input::Mouse(m) => Some(m),
            _ => None,
        };
        self.dispatch_input(id, parsed);
        if let Some(c) = self.clients.get_mut(&id) {
            c.pressed_at = None;
        }
        if let Some(m) = mouse {
            if let Some(c) = self.clients.get_mut(&id) {
                c.mouse_at = Some((m.col, m.row));
            }
            self.sync_pointer(id, m.col, m.row);
        }
    }

    /// Sets every client's pointer again where its mouse last was: a
    /// pane's app has named another shape for its pane (`@pointer`), which
    /// it does once it has read the movement the server passed it, after
    /// the server set the pointer for that movement.
    pub(crate) fn sync_pointers(&mut self) {
        let at: Vec<(ClientId, u16, u16)> = self
            .clients
            .values()
            .filter_map(|c| c.mouse_at.map(|(col, row)| (c.id, col, row)))
            .collect();
        for (id, col, row) in at {
            self.sync_pointer(id, col, row);
        }
    }

    /// Sets the mouse pointer to what a click where it is would do, when
    /// that differs from what its terminal was last sent: only for a
    /// terminal that takes `OSC 22`.
    fn sync_pointer(&mut self, id: ClientId, col: u16, row: u16) {
        let shape = if self.clients.get(&id).is_some_and(Client::takes_pointer) {
            Some(self.pointer_at(id, col, row))
        } else {
            None
        };
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let send = match (shape, c.pointer) {
            (Some(now), was) if was != Some(now) => now,
            (None, Some(_)) => crate::ui::pointer::Pointer::Text,
            _ => return,
        };
        c.pointer = shape;
        c.send_pointer(send);
    }

    /// The pointer's shape over a cell of a client's screen: the overlays'
    /// from the top down, then the sidebar's rows, the header's keys, over
    /// a pane the shape its app names
    /// for it (`@pointer`, as the diff does) and else the beam, and a
    /// resizing arrow over a line between panes (or while one is dragged).
    fn pointer_at(&self, id: ClientId, col: u16, row: u16) -> crate::ui::pointer::Pointer {
        use crate::ui::pointer::Pointer;
        let Some(c) = self.clients.get(&id) else {
            return Pointer::Arrow;
        };
        if let Some(Drag::Border { vertical, .. }) = c.drag {
            return Pointer::border(vertical);
        }
        if matches!(c.drag, Some(Drag::Edge { .. })) {
            return Pointer::border(true);
        }
        if matches!(c.drag, Some(Drag::Sidebar { .. }))
            || (self.sidebar_edge_free(id) && self.sidebar_edge_at(id, col, row))
        {
            return Pointer::border(true);
        }
        let look = *c.overlays.look();
        let over = c
            .overlays
            .main()
            .iter()
            .rev()
            .find_map(|l| l.overlay.pointer(col, row, &look));
        if let Some(shape) = over {
            return shape;
        }
        if let Some(owner) = self.sidebar_under(id, col, row) {
            return if owner.is_some() {
                Pointer::Hand
            } else {
                Pointer::Arrow
            };
        }
        if c.header_keys
            .iter()
            .any(|(r, _)| row == r.y && col >= r.x && col < r.right())
        {
            return Pointer::Hand;
        }
        if let Some((pane, col, row)) = self.pane_at(id, col, row) {
            // The Notifications window is the server's own drawing.
            // A scroll bar shows the arrow, as the boxes' and the sidebar's do.
            if self.on_pane_scrollbar(pane, col, row) {
                return Pointer::Arrow;
            }
            if !self.is_notices_pane(pane) {
                // In copy mode the clicks are the server's, selecting text.
                let named = self
                    .panes
                    .get(&pane)
                    .filter(|s| s.copy.is_none())
                    .and_then(|s| s.opts.get(crate::ui::pointer::PANE_OPTION))
                    .and_then(|name| Pointer::named(name));
                return named.unwrap_or(Pointer::Text);
            }
            return match self.notice_spot_drawn(&c.session, pane, col, row) {
                Some(_) => Pointer::Hand,
                None => Pointer::Arrow,
            };
        }
        if self.lone_edge_at(id, col, row).is_some() {
            return Pointer::border(true);
        }
        let border = self
            .session(&c.session)
            .and_then(|s| {
                let tab = self.tabs.get(&s.current).filter(|t| !t.zoomed)?;
                tab.layout.place(s.area_for(tab)).border_at(col, row)
            })
            .map(|(_, _, vertical)| vertical);
        border.map_or(Pointer::Arrow, Pointer::border)
    }

    fn dispatch_input(&mut self, id: ClientId, parsed: input::Parsed) {
        // The terminal's answers about its colours, asked as it attached,
        // are the server's (src/mux/terminal.rs, and the background's for
        // the theme in src/status), whatever is up.
        if parsed.input == Input::Unknown {
            // Its answer to "what are you", asked as it attached, says
            // whether it draws sixel (src/mux/graphics.rs).
            if let Some(sixel) = super::terminal::draws_sixel(&parsed.raw) {
                self.terminal_answered(id, sixel);
                return;
            }
            if let Some(version) = super::graphics::version_answer(&parsed.raw) {
                self.terminal_version(id, version);
                return;
            }
            let colour = self.terminal_reply(&parsed.raw);
            if self.status_reply(&parsed.raw) || colour {
                self.mission_changed();
                return;
            }
        }
        // What is typed or pressed is the workspace's now: a box opened
        // after it came from no box before it (src/ui).
        let pressed = match &parsed.input {
            Input::Key(_) | Input::Paste(_) => true,
            Input::Mouse(m) => m.kind == input::MouseKind::Press,
            _ => false,
        };
        if pressed {
            self.forget_coming(id);
        }
        // A tab's digits held after M-1 to M-9 take the next digit, and
        // any other key goes to their tab first (src/mux/tab_digits.rs).
        if self.tab_digit_input(id, &parsed.input) {
            return;
        }
        // The sidebar's edge takes a press and the drag after it, before
        // mission control, whose list of views shares that edge.
        if let Input::Mouse(m) = &parsed.input
            && self.sidebar_edge_mouse(id, *m)
        {
            return;
        }
        // Mission control takes them while it is the box on top
        // (src/mission), and says itself what changed; any other overlay
        // up takes them (src/ui), and whatever they do may change what it
        // shows.
        let Some(parsed) = self.mission_input(id, parsed) else {
            return;
        };
        // A key typed in a box over mission control (the Slack reply box's)
        // changes the box alone, so mission control stands rather than
        // building every view again on each key.
        let (parsed, held) = match self.overlay_input(id, parsed) {
            crate::ui::Handed::Left(parsed) => (parsed, false),
            crate::ui::Handed::Held(parsed) => (parsed, true),
            crate::ui::Handed::Took { only_itself } => {
                if !only_itself {
                    self.mission_changed();
                }
                return;
            }
        };
        self.mission_changed();
        match parsed.input {
            Input::Key(key) => self.key(id, key, &parsed.raw, held),
            Input::Mouse(m) => {
                #[cfg(feature = "coordinator")]
                if self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.mouse(ctx, id, m)) {
                    return;
                }
                self.mouse(id, m);
            }
            Input::Paste(text) => {
                #[cfg(feature = "coordinator")]
                if self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.paste(ctx, id, &text))
                {
                    return;
                }
                if self.sidebar_paste(id, &text) || self.app_view_has_keys(id) {
                    return;
                }
                if let Some(pane) = self.typed_pane(id) {
                    self.leave_copy(pane);
                    if let Some(slot) = self.panes.get_mut(&pane) {
                        let bytes = input::encode_paste(&text, &slot.pane.modes());
                        let _ = slot.pane.write(&bytes);
                    }
                }
            }
            Input::FocusIn | Input::FocusOut => {
                // A drag of the sidebar's edge ends with the focus: a
                // terminal may never send its release.
                if parsed.input == Input::FocusOut
                    && let Some(c) = self.clients.get_mut(&id)
                    && matches!(c.drag, Some(Drag::Sidebar { .. }))
                {
                    c.drag = None;
                }
                self.window_focus(id, parsed.input == Input::FocusIn);
            }
            Input::Unknown => {
                if let Some(slot) = self.typed_pane(id).and_then(|p| self.panes.get_mut(&p))
                    && input::passes_unknown(&parsed.raw, &slot.pane.modes())
                {
                    let _ = slot.pane.write(&parsed.raw);
                }
            }
        }
    }

    /// `held` for a key the chosen pictures beside the pane passed on,
    /// which reaches the workspace's bindings alone, never the pane.
    fn key(&mut self, id: ClientId, key: Key, raw: &[u8], held: bool) {
        let prefix_pending = self.clients.get(&id).is_some_and(|c| c.prefix);
        let for_program = self.for_program(id);
        if prefix_pending {
            if let Some(c) = self.clients.get_mut(&id) {
                c.prefix = false;
            }
            // Not counted for the habits, as tmux.conf's `used` alias was
            // on the root table's keys alone.
            if !for_program && let Some(action) = self.bindings.prefix.get(&key).cloned() {
                self.act(id, action);
            }
            return;
        }
        if !for_program && key == self.bindings.prefix_key {
            if let Some(c) = self.clients.get_mut(&id) {
                c.prefix = true;
            }
            return;
        }
        // C-w's next key, and Option's
        // characters where it isn't Alt (src/extras).
        let fate = self.with(|p: &mut crate::extras::Extras, ctx| p.key(ctx, id, key));
        if fate == crate::extras::KeyFate::Taken {
            return;
        }
        // The context-menu key opens a menu only for a sidebar row chosen;
        // in a pane it is the pane's program's.
        let menu_key_for_a_pane = |s: &Self, action: &Action| {
            *action == Action::ContextMenu
                && !s.names_no_pane(id)
                && !s
                    .clients
                    .get(&id)
                    .is_some_and(|c| s.sidebar_focused(&c.session))
        };
        // C-M-u and C-M-d page a Claude's conversation; anywhere else they
        // are the program's in front, the coordinator's or the sidebar's.
        let page_key_for_a_pane = |s: &Self, action: &Action| {
            matches!(action, Action::ClaudePageUp | Action::ClaudePageDown)
                && s.claude_to_page(id).is_none()
        };
        // A resize key pressed with the sidebar's keys moves its edge.
        if fate == crate::extras::KeyFate::Bindings
            && let Some(action) = self.bindings.root.get(&key).cloned()
            && self.sidebar_resize_pressed(id, &action)
        {
            self.part_mut::<crate::usage::Usage>()
                .count_key(&key.notation());
            return;
        }
        if fate == crate::extras::KeyFate::Bindings
            && let Some(action) = self.bindings.root.get(&key).cloned()
            && !menu_key_for_a_pane(self, &action)
            && !page_key_for_a_pane(self, &action)
        {
            // C-w, pressed all the time in shells and editors, isn't one of
            // the habits' keys, as tmux.conf counted it nowhere.
            if action != Action::part(crate::extras::commands::PANE_NAV) {
                self.part_mut::<crate::usage::Usage>()
                    .count_key(&key.notation());
            }
            // Paged where the keys are, the coordinator keeping them.
            if matches!(action, Action::ClaudePageUp | Action::ClaudePageDown) {
                self.page_claude(id, &action);
                return;
            }
            #[cfg(feature = "coordinator")]
            self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.action(ctx, id, &action));
            if let Action::SelectTab(n) = action {
                self.select_tab_key(id, n);
                return;
            }
            self.act(id, action);
            return;
        }
        // Nor one a native client's own view has no use for.
        if self.app_view_has_keys(id) {
            return;
        }
        // While a box holds the keys (a picture chosen beside the pane,
        // src/ui/pictures.rs), a key it passed on reaches the workspace's
        // bindings alone, never the pane behind it.
        if held {
            return;
        }
        // Easy mode's Cmd keys reach only a pane that takes them.
        if super::passthrough::is_cmd_key(&key) {
            self.cmd_key(id, raw);
            return;
        }
        // The coordinator while it has the keys (src/coordinator).
        #[cfg(feature = "coordinator")]
        if self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.key(ctx, id, key, raw)) {
            return;
        }
        if self.sidebar_key(id, key, raw) {
            return;
        }
        let Some(pane) = self.typed_pane(id) else {
            return;
        };
        // The Notifications window's list takes its pane's keys (src/sidebar).
        if self.notices_key(id, pane, key) {
            return;
        }
        // A terminal's copy mode: the app has one of its own.
        if self.is_native(id) {
            self.leave_copy(pane);
        }
        if self.panes.get(&pane).is_some_and(|s| s.copy.is_some()) {
            self.copy_key(id, pane, key);
            return;
        }
        if let Some(slot) = self.panes.get_mut(&pane) {
            if slot.pane.scrolled() > 0 {
                slot.pane.scroll_to_bottom();
            }
            let bytes = input::encode_key(&key, &slot.pane.modes());
            let bytes = if bytes.is_empty() {
                raw.to_vec()
            } else {
                bytes
            };
            let _ = slot.pane.write(&bytes);
        }
    }

    pub fn act(&mut self, id: ClientId, action: Action) {
        if self.app_does(id, &action) {
            return;
        }
        let Some(session) = self.clients.get(&id).map(|c| c.session.clone()) else {
            return;
        };
        let Some(s) = self.session(&session) else {
            return;
        };
        let current_tab = s.current;
        let tabs = s.tabs.clone();
        let pane = self.tabs.get(&current_tab).map(|t| t.active);
        // The sidebar's part first: M-s, and a key pressed in it (src/sidebar).
        let (done, side_focused) = self.sidebar_before_action(id, &action);
        if done {
            return;
        }
        if self.app_view_takes(id, &action) {
            return;
        }
        // A command of a service turned off in Settings does nothing but
        // say so once, as settings.sh bound every key tagged #github or
        // #linear to the service's tip.
        if let Some(service) = crate::integrations::tagged_off(&action.tags()) {
            self.with(|p: &mut crate::views::Views, ctx| p.service_off(ctx, id, service));
            return;
        }
        let after = action.clone();
        match action {
            Action::SelectPane(dir) => {
                if let Some(pane) = pane {
                    self.select_pane_toward(pane, dir);
                }
            }
            Action::PrevTab | Action::NextTab => {
                // The Notifications window, last, is no tab to go round to.
                let tabs: Vec<TabId> = tabs
                    .iter()
                    .copied()
                    .filter(|t| !self.is_notices_tab(*t))
                    .collect();
                let n = tabs.len();
                let next = match tabs.iter().position(|t| *t == current_tab) {
                    Some(at) if action == Action::NextTab => (at + 1) % n,
                    Some(at) => (at + n - 1) % n,
                    None if action == Action::NextTab => 0,
                    None => n.saturating_sub(1),
                };
                if let Some(t) = tabs.get(next) {
                    self.select_tab(&session, *t);
                }
            }
            Action::LastTab => {
                self.trail_settle(id);
                // The place before, tab or view, as a visit, so pressed
                // again it comes back; the tab before when that view is
                // off now, or the server restarted since, which keeps no
                // place. Pressed again within a second, the place left was
                // passed through and isn't the trail's `last`, so it is
                // made so here for the press to come back. Back where a pass
                // started, `last` is here, so it is the place a step back
                // goes to.
                let Some(here) = self.session(&session).map(|s| s.trail.here(s.current)) else {
                    return;
                };
                let last = self.session(&session).and_then(|s| {
                    let back_where_a_pass_started =
                        s.trail.last.as_ref().is_some_and(|p| p.same(&here));
                    s.trail
                        .last
                        .clone()
                        .filter(|p| place_usable(p) && !back_where_a_pass_started)
                        .or_else(|| {
                            back_where_a_pass_started
                                .then(|| s.trail.peek_back(&here, place_usable))
                                .flatten()
                        })
                        .or(s.last.map(Place::Tab))
                });
                if let Some(place) = last {
                    self.go_to_place(id, &session, place, false);
                    if let Some(s) = self.session_mut(&session) {
                        s.trail.last = Some(here);
                    }
                }
            }
            Action::TabBack | Action::TabForward => {
                self.trail_step(id, action == Action::TabBack, 1);
            }
            Action::SelectTab(n) => {
                if let Some(t) = self.tab_numbered(n) {
                    self.go_to_tab(id, t);
                }
            }
            Action::NewTab => {
                // A fresh start, so Settings' `new_tab_home` moves it off
                // home; a tab reopened or resumed keeps the directory it
                // names (`new_tab` itself changes none).
                let cwd = in_place_of_home(
                    pane.and_then(|p| self.pane_own_dir(p)),
                    &paths::home(),
                    crate::settings::folder(settings::Key::NEW_TAB_HOME),
                );
                if let Err(e) = self.new_tab(&session, cwd, None, None, Opened::Front) {
                    self.say(Some(id), &format!("Couldn't open a tab: {e:#}"));
                }
            }
            Action::Split(dir) => {
                if let Some(p) = pane
                    && let Err(e) = self.split(p, dir, None, None, None, false)
                {
                    self.say(Some(id), &format!("Couldn't split the pane: {e:#}"));
                }
            }
            Action::ClosePane => {
                if let Some(p) = pane {
                    self.close_pane(id, p);
                }
            }
            Action::CloseHere => {
                if let Some(p) = pane {
                    self.close_here_then(id, p, |_| {});
                }
            }
            Action::CloseTab => self.close_tab(id, current_tab),
            Action::NextPane => {
                let panes = self
                    .tabs
                    .get(&current_tab)
                    .map(|t| t.layout.panes())
                    .unwrap_or_default();
                let at = panes.iter().position(|p| Some(*p) == pane);
                if let Some(next) = at.map(|at| panes[(at + 1) % panes.len()])
                    && Some(next) != pane
                {
                    self.focus_pane(next);
                }
            }
            Action::LastPane => {
                let last = self.tabs.get(&current_tab).and_then(|t| t.last_pane);
                if let Some(last) =
                    last.filter(|p| self.panes.get(p).is_some_and(|s| s.tab == current_tab))
                {
                    self.focus_pane(last);
                }
            }
            Action::Zoom => {
                if let Some(tab) = self.tabs.get_mut(&current_tab)
                    && (tab.layout.panes().len() > 1 || tab.zoomed)
                {
                    tab.zoomed = !tab.zoomed;
                }
                self.relayout(current_tab);
                self.dirty_tab(current_tab);
            }
            Action::Resize(dir @ (Direction::Left | Direction::Right), cells)
                if self.tabs.get(&current_tab).is_some_and(Tab::one_column) =>
            {
                // A column has no divider across: the keys move its right edge.
                let Some((spread, area)) = self.tabs.get(&current_tab).and_then(|t| {
                    let s = self.session(&session)?;
                    Some((s.spread_for(t), s.area_for(t)))
                }) else {
                    return;
                };
                let by = i32::from(cells) * if dir == Direction::Right { 1 } else { -1 };
                let cap = super::layout::lone_moved(i32::from(area.width) + by, spread.width);
                // Said by no box, since a box would take the next press.
                self.set_own_width(current_tab, Some(cap));
            }
            Action::Resize(dir, cells) => {
                let area = self
                    .session(&session)
                    .zip(self.tabs.get(&current_tab))
                    .map(|(s, t)| s.area_for(t));
                if let (Some(p), Some(area), Some(tab)) =
                    (pane, area, self.tabs.get_mut(&current_tab))
                {
                    tab.layout.resize(area, p, dir, cells);
                }
                self.relayout(current_tab);
                self.dirty_tab(current_tab);
            }
            Action::Detach => {
                if let Some(c) = self.clients.remove(&id) {
                    c.exit(format!("[detached (from session {session})]"));
                    self.client_left(&c.session);
                }
            }
            Action::CopyMode => {
                if let Some(slot) = pane.and_then(|p| self.panes.get_mut(&p)) {
                    slot.copy = Some(CopyMode::default());
                    slot.pane.copy_begin();
                }
                self.dirty_tab(current_tab);
            }
            Action::SendPrefix => {
                let key = self.bindings.prefix_key;
                if let Some(slot) = pane.and_then(|p| self.panes.get_mut(&p)) {
                    let bytes = input::encode_key(&key, &slot.pane.modes());
                    let _ = slot.pane.write(&bytes);
                }
            }
            Action::ListKeys => self.list_keys(id),
            Action::NextNeedsYou => self.next_needs_you(id),
            Action::NextIdle => self.next_idle(id),
            Action::FocusClaude => self.focus_claude(current_tab),
            Action::CopyReply => self.copy_reply(id, current_tab),
            Action::ClaudePageUp | Action::ClaudePageDown => self.page_claude(id, &action),
            Action::History => {
                self.with(|h: &mut crate::history::Histories, ctx| h.open_history(ctx, id))
            }
            Action::TogglePin => self.toggle_pin(current_tab),
            Action::Palette => self.open_palette(id),
            Action::ToggleTheme => self.toggle_theme(id),
            Action::ResetTips => self.reset_tips(),
            Action::ChoosePicture => self.choose_picture(id),
            Action::NewClaudeTab
            | Action::WorkOnTickets
            | Action::WorkOnBranch
            | Action::WorkOnTask
            | Action::WorkOnPr
            | Action::WorkOnNote
            | Action::WorkOnIssue
            | Action::ContinueShaping => {
                self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                    this.action(ctx, id, action, pane)
                })
            }
            Action::ReviewPr => self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                this.review_pr(ctx, id, pane)
            }),
            Action::TryBranch => self.try_branch(id, pane),
            Action::ShapeNote => self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                this.shape_note(ctx, id, false)
            }),
            Action::ShapeNewTicket => self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                this.shape_note(ctx, id, true)
            }),
            Action::PrImage => {
                self.with(|v: &mut crate::views::Views, ctx| v.image_view(ctx, id, false))
            }
            Action::TicketImage => {
                self.with(|v: &mut crate::views::Views, ctx| v.image_view(ctx, id, true))
            }
            Action::MissionControl => self.toggle_mission(id),
            Action::FindTab => {
                // Doing what the jump tip teaches marks it shown.
                self.tip_seen("jump");
                self.open_mission(
                    id,
                    crate::mission::Opening::Picker(crate::mission::Scope::Tabs),
                )
            }
            Action::ReviveWorktree => self.open_mission(
                id,
                crate::mission::Opening::Picker(crate::mission::Scope::Reopen),
            ),
            Action::Settings => self.open_mission(id, crate::mission::Opening::Settings),
            Action::RemindTab => self.remind_tab(id, current_tab),
            Action::TabStatus => self.tab_status_menu(id, current_tab),
            Action::TabWaitOn => self.tab_waits_menu(id, current_tab),
            Action::TabNumber => self.tab_number_menu(id, current_tab),
            Action::PinTabNumber => self.pin_tab_number_asked(id, current_tab, true),
            Action::UnpinTabNumber => self.pin_tab_number_asked(id, current_tab, false),
            Action::TabTitle => self.show_tab_title(id, current_tab),
            Action::TabPrs => self.pick_from_tab_prs(id, current_tab),
            Action::ReopenLastTab => {
                self.with(|p: &mut crate::usage::Usage, ctx| p.reopen_last(ctx, id))
            }
            Action::Upgrade => self.latest_asked(id),
            Action::HideBuildRow => self.build_steps_hide(id),
            Action::RestoreLayout => {
                self.restore_layout_asked(super::persist::Asker::Client(id), None)
            }
            Action::KeepAwake => self.with(|a: &mut crate::awake::Awake, ctx| a.by_hand(ctx, id)),
            // The context-menu key is the sidebar's (`sidebar_before_action`)
            // or passed on to the pane by `key`; picked from the palette, it
            // opens mission control's or the Notifications window's menu, as
            // its key does there, and a pane has none.
            Action::ContextMenu => {
                if self.mission_in_front(id) {
                    self.mission_context_menu(id);
                } else if !pane.is_some_and(|p| self.notices_context_menu(id, p)) {
                    self.say(Some(id), "Nothing chosen here has a menu.");
                }
            }
            // Taken by `sidebar_before_action`.
            Action::FocusSidebar | Action::ToggleSidebar => {}
            #[cfg(feature = "coordinator")]
            Action::Coordinator => {
                self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.toggle(ctx, id))
            }
            // A part's command, run in the part that declares it (src/mux/part/).
            Action::Part(name) => {
                if let Some((part, _)) = super::part::command(&name) {
                    self.run_part_command(part, id, &name, pane);
                }
            }
        }
        self.sidebar_after_action(id, side_focused, &after);
    }

    /// Keys in copy mode: vi's, as tmux's copy-mode-vi had them. h j k l,
    /// w b e (W B E), 0 $ ^, g G and H M L move its cursor, C-u C-d C-b C-f
    /// (and the page keys) the view and the cursor with it, C-e and C-y the
    /// view alone; v (or Space), V and C-v start a selection of characters,
    /// lines or a rectangle, which the cursor's moves stretch; y (or Enter)
    /// copies it through the clipboard the mouse's selections go to and
    /// leaves; / and ? ask what to look for down or up, and n and N look
    /// again either way; Esc takes a selection away, else leaves, as q does.
    fn copy_key(&mut self, id: ClientId, pane: PaneId, key: Key) {
        use super::pane::{Motion, SelectKind};
        let k = key.normalized();
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        let (_, rows) = slot.pane.size();
        let half = (rows / 2).max(1) as i32;
        let page = rows.max(1) as i32;
        let plain = k.mods == Mods::NONE;
        let ctrl = k.mods == Mods::CTRL;
        let tab = slot.tab;
        // The wheel's copy mode becomes the keyboard's at its first key.
        slot.pane.copy_begin();
        if let Some(c) = slot.copy.as_mut() {
            c.exit_at_bottom = false;
        }
        let motion = match k.code {
            KeyCode::Char('h') | KeyCode::Left if plain => Some(Motion::Left),
            KeyCode::Char('l') | KeyCode::Right if plain => Some(Motion::Right),
            KeyCode::Char('k') | KeyCode::Up if plain => Some(Motion::Up),
            KeyCode::Char('j') | KeyCode::Down if plain => Some(Motion::Down),
            KeyCode::Char('w') if plain => Some(Motion::WordNext),
            KeyCode::Char('b') if plain => Some(Motion::WordBack),
            KeyCode::Char('e') if plain => Some(Motion::WordEnd),
            KeyCode::Char('W') if plain => Some(Motion::BigWordNext),
            KeyCode::Char('B') if plain => Some(Motion::BigWordBack),
            KeyCode::Char('E') if plain => Some(Motion::BigWordEnd),
            KeyCode::Char('0') | KeyCode::Home if plain => Some(Motion::LineStart),
            KeyCode::Char('$') | KeyCode::End if plain => Some(Motion::LineEnd),
            KeyCode::Char('^') if plain => Some(Motion::FirstChar),
            KeyCode::Char('g') if plain => Some(Motion::Top),
            KeyCode::Char('G') if plain => Some(Motion::Bottom),
            KeyCode::Char('H') if plain => Some(Motion::ScreenTop),
            KeyCode::Char('M') if plain => Some(Motion::ScreenMiddle),
            KeyCode::Char('L') if plain => Some(Motion::ScreenBottom),
            KeyCode::Char('u') if ctrl => Some(Motion::Scroll(half)),
            KeyCode::Char('d') if ctrl => Some(Motion::Scroll(-half)),
            KeyCode::Char('b') if ctrl => Some(Motion::Scroll(page)),
            KeyCode::Char('f') if ctrl => Some(Motion::Scroll(-page)),
            KeyCode::PageUp => Some(Motion::Scroll(page)),
            KeyCode::PageDown => Some(Motion::Scroll(-page)),
            _ => None,
        };
        if let Some(m) = motion {
            slot.pane.copy_move(m);
            self.dirty_tab(tab);
            return;
        }
        match k.code {
            KeyCode::Char('y') if ctrl => slot.pane.scroll(1),
            KeyCode::Char('e') if ctrl => slot.pane.scroll(-1),
            KeyCode::Char('v' | ' ') if plain => slot.pane.copy_select(SelectKind::Chars),
            KeyCode::Char('V') if plain => slot.pane.copy_select(SelectKind::Lines),
            KeyCode::Char('v') if ctrl => slot.pane.copy_select(SelectKind::Block),
            KeyCode::Char('y') | KeyCode::Enter if plain => {
                let Some(text) = slot.pane.selection_text() else {
                    return;
                };
                self.leave_copy(pane);
                self.to_clipboard(Some(id), &text);
            }
            KeyCode::Esc if plain && slot.pane.selection_text().is_some() => {
                slot.pane.select_clear();
            }
            KeyCode::Char('q') | KeyCode::Esc if plain => self.leave_copy(pane),
            KeyCode::Char('c') if ctrl => self.leave_copy(pane),
            KeyCode::Char(c @ ('/' | '?')) if plain => self.copy_ask_search(id, pane, c == '/'),
            KeyCode::Char(c @ ('n' | 'N')) if plain => {
                let Some((pattern, forward)) = slot.copy.as_ref().and_then(|c| c.search.clone())
                else {
                    return;
                };
                let forward = forward == (c == 'n');
                if !slot.pane.copy_search(&pattern, forward) {
                    self.say(Some(id), &format!("Pattern not found: {pattern}"));
                }
            }
            _ => {}
        }
        self.dirty_tab(tab);
    }

    /// `/` and `?` in copy mode: what to look for, asked in a box, then
    /// looked for down or up from the cursor.
    fn copy_ask_search(&mut self, id: ClientId, pane: PaneId, forward: bool) {
        let title = if forward { "Search down" } else { "Search up" };
        let ask = crate::mission::ask::Ask::new(
            title,
            "Text, or a regular expression; a capital makes case count.",
        );
        self.open(
            id,
            Box::new(ask),
            Some(Box::new(move |server: &mut Server, id, outcome| {
                let crate::ui::Outcome::Picked(p) = outcome else {
                    return;
                };
                let Some(slot) = server.panes.get_mut(&pane) else {
                    return;
                };
                let Some(copy) = slot.copy.as_mut() else {
                    return;
                };
                copy.search = Some((p.value.clone(), forward));
                let found = slot.pane.copy_search(&p.value, forward);
                let tab = slot.tab;
                if !found {
                    server.say(Some(id), &format!("Pattern not found: {}", p.value));
                }
                server.dirty_tab(tab);
            })),
        );
    }

    pub(crate) fn leave_copy(&mut self, pane: PaneId) {
        if let Some(slot) = self.panes.get_mut(&pane)
            && (slot.copy.take().is_some() || slot.pane.scrolled() > 0)
        {
            slot.pane.copy_end();
            let tab = slot.tab;
            self.dirty_tab(tab);
        }
    }

    // ── The mouse ────────────────────────────────────────────────────────────

    /// The pane under a cell of a client's screen, and the cell in that
    /// pane's own coordinates.
    fn pane_at(&self, id: ClientId, col: u16, row: u16) -> Option<(PaneId, u16, u16)> {
        let c = self.clients.get(&id)?;
        let s = self.session(&c.session)?;
        let tab = self.tabs.get(&s.current)?;
        let area = s.area_for(tab);
        let rects = if tab.zoomed {
            vec![(tab.active, area)]
        } else {
            tab.layout.place(area).panes
        };
        rects
            .into_iter()
            .find(|(_, r)| col >= r.x && col < r.right() && row >= r.y && row < r.bottom())
            .map(|(p, r)| (p, col - r.x, row - r.y))
    }

    /// Where a pane is on a client's screen, when its tab is the one shown
    /// there.
    pub(crate) fn pane_rect(&self, id: ClientId, pane: PaneId) -> Option<Rect> {
        let c = self.clients.get(&id)?;
        let s = self.session(&c.session)?;
        let tab = self.tabs.get(&s.current)?;
        // A native client places what goes over a pane itself.
        if c.native.is_some() {
            let slot = self.panes.get(&pane).filter(|slot| slot.tab == tab.id)?;
            let (cols, rows) = slot.pane.size();
            return Some(Rect::new(0, 0, cols, rows));
        }
        let area = s.area_for(tab);
        let rects = if tab.zoomed {
            vec![(tab.active, area)]
        } else {
            tab.layout.place(area).panes
        };
        rects
            .into_iter()
            .find(|(p, _)| *p == pane)
            .map(|(_, r)| r.intersection(area))
    }

    /// A cell of a client's screen in the own coordinates of the pane a
    /// drag began in, the nearest of its cells while the mouse is outside
    /// it (beside a capped pane, or over another), so the drag goes on and
    /// its release arrives.
    fn held_cell(&self, id: ClientId, pane: PaneId, col: u16, row: u16) -> Option<(u16, u16)> {
        let r = self.pane_rect(id, pane)?;
        if r.width == 0 || r.height == 0 {
            return None;
        }
        Some((
            col.clamp(r.x, r.right() - 1) - r.x,
            row.clamp(r.y, r.bottom() - 1) - r.y,
        ))
    }

    fn mouse(&mut self, id: ClientId, m: Mouse) {
        if self.sidebar_mouse(id, m) {
            return;
        }
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        // The header: a click on a key or the ⌘ Commands button does
        // what it does, and the one under the mouse is lit.
        let dragging = c.drag.is_some();
        let header_hit = c
            .header_keys
            .iter()
            .find(|(r, _)| m.row == r.y && m.col >= r.x && m.col < r.right())
            .copied();
        if m.kind == MouseKind::Move {
            let lit = header_hit;
            if c.header_hover != lit
                && let Some(c) = self.clients.get_mut(&id)
            {
                c.header_hover = lit;
                c.dirty = true;
            }
        }
        // A drag held from a pane goes on over the header, to its release.
        if let Some((_, button)) = header_hit.filter(|_| !dragging) {
            if m.kind == MouseKind::Press && m.button == MouseButton::Left {
                self.act(id, button.action());
            }
            // A right click on ← or → opens the trail, on ⊞ mission
            // control's views, as on the sidebar's, and on ● its box.
            if m.kind == MouseKind::Press && m.button == MouseButton::Right {
                let session = self.clients.get(&id).map(|c| c.session.clone());
                match button {
                    super::header::Button::Back | super::header::Button::Forward => {
                        self.sidebar_trail_menu(id, &session.unwrap_or_default())
                    }
                    super::header::Button::Mission => self.sidebar_views_menu(id),
                    super::header::Button::Health => self.health_box(id),
                    _ => {}
                }
            }
            return;
        }
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let drag = c.drag;
        match (m.kind, drag) {
            (MouseKind::Drag, Some(Drag::Scrollbar(pane, grab))) => {
                let rect = self.pane_rect(id, pane);
                if let (Some(rect), Some(slot)) = (rect, self.panes.get_mut(&pane)) {
                    let (total, _, visible) = slot.pane.scroll_extent();
                    let height = usize::from(rect.height.saturating_sub(1));
                    let row = usize::from(m.row.saturating_sub(rect.y + 1));
                    let top = crate::ui::kit::scroll_drag(total, visible, height, row, grab);
                    slot.pane.scroll_to_top_line(top);
                    // Back into the history after the bottom, as the wheel
                    // brings copy mode up again.
                    if slot.copy.is_none() && slot.pane.scrolled() > 0 {
                        slot.copy = Some(CopyMode {
                            exit_at_bottom: true,
                            search: None,
                        });
                    }
                    leave_wheel_copy_at_bottom(slot);
                    let tab = slot.tab;
                    self.dirty_tab(tab);
                }
                return;
            }
            (MouseKind::Release, Some(Drag::Scrollbar(..))) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = None;
                }
                return;
            }
            (MouseKind::Drag, Some(Drag::Border { .. })) => {
                self.drag_border(id, m);
                return;
            }
            (MouseKind::Release, Some(Drag::Border { .. })) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = None;
                }
                return;
            }
            (
                MouseKind::Drag,
                Some(Drag::Edge {
                    tab, left, spread, ..
                }),
            ) => {
                let cap = super::layout::lone_moved(i32::from(m.col) - i32::from(left), spread);
                self.set_own_width(tab, Some(cap));
                return;
            }
            (MouseKind::Release, Some(Drag::Edge { tab, from, .. })) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = None;
                }
                let now = self.own_width(tab);
                if now != from {
                    let words = match now.flatten() {
                        Some(n) => format!("This tab's pane is now {n} columns"),
                        None => "This tab's pane now fills the width".to_string(),
                    };
                    self.say(Some(id), &words);
                }
                return;
            }
            (MouseKind::Drag, Some(Drag::Select(pane))) => {
                if let Some((col, row)) = self.held_cell(id, pane, m.col, m.row)
                    && let Some(slot) = self.panes.get_mut(&pane)
                {
                    slot.pane.select_extend(col, row);
                    let tab = slot.tab;
                    self.dirty_tab(tab);
                }
                return;
            }
            (MouseKind::Drag | MouseKind::Release, Some(Drag::Forward(pane))) => {
                if let Some((col, row)) = self.held_cell(id, pane, m.col, m.row) {
                    self.forward_mouse(pane, Mouse { col, row, ..m });
                }
                if m.kind == MouseKind::Release
                    && let Some(c) = self.clients.get_mut(&id)
                {
                    c.drag = None;
                }
                return;
            }
            (MouseKind::Release, Some(Drag::Select(pane))) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = None;
                }
                let text = self
                    .panes
                    .get(&pane)
                    .and_then(|s| s.pane.selection_text())
                    .filter(|t| !t.is_empty());
                if let Some(text) = text {
                    self.to_clipboard(Some(id), &text);
                }
                return;
            }
            _ => {}
        }
        let Some((pane, col, row)) = self.pane_at(id, m.col, m.row) else {
            if m.kind == MouseKind::Press && m.button == MouseButton::Left {
                self.press_border(id, m.col, m.row);
            }
            // Off every pane (a line, or the columns beside a capped one),
            // what the mouse lit in the Notifications window goes out.
            if m.kind == MouseKind::Move
                && self
                    .part_mut::<Sidebar>()
                    .windows
                    .hover
                    .remove(&id)
                    .is_some()
                && let Some(session) = self.clients.get(&id).map(|c| c.session.clone())
            {
                self.dirty_session(&session);
            }
            return;
        };
        // The Notifications window's list takes the mouse over its pane.
        if self.notices_mouse(id, pane, col, row, m) {
            return;
        }
        let modes = match self.panes.get(&pane) {
            Some(s) => s.pane.modes(),
            None => return,
        };
        let takes_mouse = modes.mouse != super::MouseReporting::Off
            && self.panes.get(&pane).is_some_and(|s| s.copy.is_none());
        match (m.kind, m.button) {
            (MouseKind::Press, MouseButton::WheelUp | MouseButton::WheelDown) => {
                let up = m.button == MouseButton::WheelUp;
                if takes_mouse {
                    self.forward_mouse(pane, Mouse { col, row, ..m });
                } else if modes.alt_screen && modes.alternate_scroll {
                    let key = Key::new(
                        if up { KeyCode::Up } else { KeyCode::Down },
                        Mods::default(),
                    );
                    if let Some(slot) = self.panes.get_mut(&pane) {
                        let bytes = input::encode_key(&key, &modes).repeat(WHEEL_LINES as usize);
                        let _ = slot.pane.write(&bytes);
                    }
                } else {
                    self.scroll_pane(pane, if up { WHEEL_LINES } else { -WHEEL_LINES });
                }
            }
            (MouseKind::Press, MouseButton::Left) if self.on_pane_scrollbar(pane, col, row) => {
                // A press on the bar focuses its pane, as one on its text does.
                if self.current_pane(id) != Some(pane) {
                    self.focus_pane(pane);
                }
                let mut grab = (0, 0);
                if let Some(slot) = self.panes.get_mut(&pane) {
                    let (total, top, visible) = slot.pane.scroll_extent();
                    let height = usize::from(slot.pane.size().1.saturating_sub(1));
                    let row = usize::from(row - 1);
                    grab = crate::ui::kit::scroll_grab(total, top, visible, height, row);
                    if let Some(to) = crate::ui::kit::scroll_press(total, top, visible, height, row)
                    {
                        slot.pane.scroll_to_top_line(to);
                    }
                    leave_wheel_copy_at_bottom(slot);
                    let tab = slot.tab;
                    self.dirty_tab(tab);
                }
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = Some(Drag::Scrollbar(pane, grab));
                }
            }
            (MouseKind::Press, button) => {
                if self.current_pane(id) != Some(pane) {
                    self.focus_pane(pane);
                }
                if takes_mouse {
                    self.forward_mouse(pane, Mouse { col, row, ..m });
                    if let Some(c) = self.clients.get_mut(&id) {
                        c.drag = Some(Drag::Forward(pane));
                    }
                } else if button == MouseButton::Left {
                    let now = Instant::now();
                    let count = match self.clients.get(&id).and_then(|c| c.last_click) {
                        Some((at, x, y, n))
                            if now.duration_since(at) < DOUBLE_CLICK
                                && x == m.col
                                && y == m.row =>
                        {
                            n % 3 + 1
                        }
                        _ => 1,
                    };
                    if let Some(c) = self.clients.get_mut(&id) {
                        c.last_click = Some((now, m.col, m.row, count));
                        c.drag = Some(Drag::Select(pane));
                    }
                    if let Some(slot) = self.panes.get_mut(&pane) {
                        match count {
                            1 => slot.pane.select_start(col, row, m.mods.alt),
                            n => slot.pane.select_semantic(col, row, n == 3),
                        }
                        let tab = slot.tab;
                        self.dirty_tab(tab);
                    }
                }
            }
            (MouseKind::Move, _) if takes_mouse && modes.mouse == super::MouseReporting::Motion => {
                self.forward_mouse(pane, Mouse { col, row, ..m });
            }
            _ => {}
        }
    }

    /// Whether a pane's cell (`col`, `row` from its top left) is on the
    /// scroll bar it shows while scrolled back: its last column, under
    /// the `[n]` label.
    fn on_pane_scrollbar(&self, pane: PaneId, col: u16, row: u16) -> bool {
        self.panes
            .get(&pane)
            .is_some_and(|s| s.pane.scrolled() > 0 && row >= 1 && col + 1 == s.pane.size().0)
    }

    /// Whether nothing is over a client's sidebar's edge: no box is up, or
    /// mission control alone, whose list of views is drawn up to it, or the
    /// pictures beside a narrow pane, drawn right of it and passing on what
    /// isn't on them, or a picture shown full size, drawn over its pane
    /// alone.
    fn sidebar_edge_free(&self, id: ClientId) -> bool {
        self.clients.get(&id).is_some_and(|c| {
            matches!(
                c.overlays.top(),
                None | Some("mission" | "pictures" | "picture")
            )
        })
    }

    /// A mouse event for the sidebar's edge: a left press on it begins a
    /// drag, which sets the sidebar's width as it moves, the tabs laid out
    /// beside it again; a press let go without moving off its column is
    /// the sidebar's click (its scroll bar's). Nothing is said of the new
    /// width, since a box would take the next press on the edge. Gives
    /// whether the edge took it.
    fn sidebar_edge_mouse(&mut self, id: ClientId, m: Mouse) -> bool {
        let Some(c) = self.clients.get(&id) else {
            return false;
        };
        let session = c.session.clone();
        // A press while a drag still looks held is a new gesture: the old
        // one's release never came.
        if m.kind == MouseKind::Press
            && !m.button.is_wheel()
            && matches!(c.drag, Some(Drag::Sidebar { .. }))
            && let Some(c) = self.clients.get_mut(&id)
        {
            c.drag = None;
        }
        let Some(c) = self.clients.get(&id) else {
            return false;
        };
        match (m.kind, c.drag) {
            // Another button's moves and release leave the left one's drag.
            (MouseKind::Drag | MouseKind::Release, Some(Drag::Sidebar { .. }))
                if m.button != MouseButton::Left =>
            {
                true
            }
            (MouseKind::Drag, Some(Drag::Sidebar { press, moved, .. })) => {
                if m.col != press.col
                    && let Some(Some(Drag::Sidebar { wandered, .. })) =
                        self.clients.get_mut(&id).map(|c| c.drag.as_mut())
                {
                    *wandered = true;
                }
                if moved || m.col != press.col {
                    // The edge is the column after the sidebar's last, and
                    // goes only the way the mouse does: a sidebar wider than
                    // half the window (sidebar.json's) isn't pulled back to
                    // the limit by a drag outward.
                    let now = self.sidebar_width(&session).map_or(0, i32::from);
                    let cols = self.session(&session).map_or(0, |s| s.cols);
                    let to = i32::from(crate::sidebar::config::resized(i32::from(m.col), cols));
                    // Nor is anything set while it stays where it is.
                    // Moved once the edge itself has: a press dragged off its
                    // column and back with the edge left put is still the
                    // scroll bar's click.
                    if to != now
                        && (to - now).signum() == (i32::from(m.col) - now).signum()
                        && self.sidebar_set_width(&session, Some(to))
                        && let Some(c) = self.clients.get_mut(&id)
                    {
                        c.drag = Some(Drag::Sidebar {
                            press,
                            moved: true,
                            wandered: true,
                        });
                    }
                }
                true
            }
            (MouseKind::Release, Some(Drag::Sidebar { press, moved, .. })) => {
                // The release's own column counts as the drag's last, where
                // a terminal sends no move to it first, back on the press's
                // column too once the edge has moved.
                if moved || m.col != press.col {
                    self.sidebar_edge_mouse(
                        id,
                        Mouse {
                            kind: MouseKind::Drag,
                            ..m
                        },
                    );
                }
                let (moved, wandered) = match self.clients.get(&id).and_then(|c| c.drag) {
                    Some(Drag::Sidebar {
                        moved, wandered, ..
                    }) => (moved, wandered),
                    _ => (false, false),
                };
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = None;
                }
                // A click is a press let go on the column it landed on with
                // the edge left put (moved up or down the line, as before);
                // a drag held against the limit is neither a width nor a
                // click.
                // In mission control a click that never left the press's
                // column closes it, as a press beside its list does; a drag
                // that went off and came back is no click.
                if !moved && m.col == press.col {
                    if !self.mission_in_front(id) {
                        self.sidebar_mouse(id, press);
                    } else if !wandered {
                        self.mission_mouse(id, press);
                    }
                }
                true
            }
            // A left press on the edge starts a drag of it, any other
            // drag still held from a release that never reached it let go.
            (MouseKind::Press, _)
                if m.button == MouseButton::Left
                    && self.sidebar_edge_free(id)
                    && self.sidebar_edge_at(id, m.col, m.row) =>
            {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.drag = Some(Drag::Sidebar {
                        press: m,
                        moved: false,
                        wandered: false,
                    });
                }
                true
            }
            _ => false,
        }
    }

    /// The rule at the right edge of the current tab's capped lone pane or column,
    /// when (`col`, `row`) is on it: the tab, and the spread it is capped in.
    fn lone_edge_at(&self, id: ClientId, col: u16, row: u16) -> Option<(TabId, Rect)> {
        let s = self.session(&self.clients.get(&id)?.session)?;
        let tab = self.tabs.get(&s.current)?;
        let spread = s.spread_for(tab);
        let area = s.area_for(tab);
        let on_rule = area != spread && col == area.right() && row >= area.y && row < area.bottom();
        on_rule.then_some((tab.id, spread))
    }

    /// A tab's own widest width for its lone pane (`@lone_width`):
    /// `Some(None)` to fill the width, none when it takes Settings'
    /// `lone_pane_width`.
    pub(crate) fn own_width(&self, tab: TabId) -> Option<Option<u16>> {
        let opts = &self.tabs.get(&tab)?.opts;
        super::layout::own_width(opts.get(super::layout::OWN_WIDTH).map(String::as_str))
    }

    /// Gives a tab a widest width of its own for its lone pane (`Some(None)`
    /// filling the width), or none to take Settings' `lone_pane_width`
    /// again, and lays that tab alone out with it; the setting is left as
    /// it is.
    pub(crate) fn set_own_width(&mut self, tab: TabId, cap: Option<Option<u16>>) {
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        let key = super::layout::OWN_WIDTH;
        let changed = match cap {
            Some(cap) => {
                let value = super::layout::own_value(cap);
                t.opts.insert(key.into(), value.clone()) != Some(value)
            }
            None => t.opts.remove(key).is_some(),
        };
        if changed {
            self.relayout(tab);
            self.dirty_tab(tab);
        }
    }

    /// A press on a line between panes, which a drag then moves, or on the
    /// rule at a capped lone pane's right edge, which a drag moves too.
    fn press_border(&mut self, id: ClientId, col: u16, row: u16) {
        if let Some((tab, spread)) = self.lone_edge_at(id, col, row) {
            let drag = Drag::Edge {
                tab,
                left: spread.x,
                spread: spread.width,
                from: self.own_width(tab),
            };
            if let Some(c) = self.clients.get_mut(&id) {
                c.drag = Some(drag);
            }
            return;
        }
        let Some(s) = self.clients.get(&id).and_then(|c| self.session(&c.session)) else {
            return;
        };
        let Some(tab) = self.tabs.get(&s.current).filter(|t| !t.zoomed) else {
            return;
        };
        let Some((before, after, vertical)) = tab.layout.place(s.area_for(tab)).border_at(col, row)
        else {
            return;
        };
        let drag = Drag::Border {
            tab: tab.id,
            before,
            after,
            vertical,
            at: if vertical { col } else { row },
        };
        if let Some(c) = self.clients.get_mut(&id) {
            c.drag = Some(drag);
        }
    }

    /// The line a press took, moved to where the mouse is: the pane on the
    /// side it moves toward grown into the other, by the cells the other can
    /// spare, as tmux's MouseDrag1Border resized them.
    fn drag_border(&mut self, id: ClientId, m: Mouse) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let Some(Drag::Border {
            tab,
            before,
            after,
            vertical,
            at,
        }) = c.drag
        else {
            return;
        };
        let Some(area) = self
            .session(&c.session)
            .filter(|s| s.current == tab)
            .zip(self.tabs.get(&tab))
            .map(|(s, t)| s.area_for(t))
        else {
            return;
        };
        let to = if vertical { m.col } else { m.row };
        if to == at {
            return;
        }
        let (pane, dir) = match (to > at, vertical) {
            (true, true) => (before, super::Direction::Right),
            (false, true) => (after, super::Direction::Left),
            (true, false) => (before, super::Direction::Down),
            (false, false) => (after, super::Direction::Up),
        };
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        t.layout.resize(area, pane, dir, to.abs_diff(at));
        // Where the line went: the cells the other side could spare may
        // have stopped it short of the mouse.
        let now = t
            .layout
            .place(area)
            .rect(before)
            .map(|r| if vertical { r.right() } else { r.bottom() });
        if let (Some(now), Some(c)) = (now, self.clients.get_mut(&id))
            && let Some(Drag::Border { at, .. }) = &mut c.drag
        {
            *at = now;
        }
        self.relayout(tab);
        self.dirty_tab(tab);
    }

    fn forward_mouse(&mut self, pane: PaneId, m: Mouse) {
        if let Some(slot) = self.panes.get_mut(&pane)
            && let Some(bytes) = input::encode_mouse(&m, &slot.pane.modes())
        {
            let _ = slot.pane.write(&bytes);
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────────

    pub fn draw_dirty(&mut self) {
        self.sidebar_before_draw();
        let ids: Vec<ClientId> = self
            .clients
            .values()
            .filter(|c| c.dirty)
            .map(|c| c.id)
            .collect();
        for id in ids {
            self.draw(id);
        }
        self.tell_native_clients();
    }

    /// Draws a client, in the canvas's colors when its terminal draws
    /// truecolor (crates/ui/src/theme.rs's `drawing_for`).
    fn draw(&mut self, id: ClientId) {
        if self.is_native(id) {
            return self.in_guise(id, |s| s.draw_native(id));
        }
        let truecolor = self.clients.get(&id).is_some_and(Client::truecolor);
        crate::status::theme::drawing_for(truecolor, || self.draw_now(id));
        // The pointer follows what was just drawn under a mouse that stayed
        // where it was: a key may have put another tab, a box or copy mode
        // there, or closed the diff whose pane named a shape, and a box's
        // rows are known only once it is drawn.
        if let Some((col, row)) = self.clients.get(&id).and_then(|c| c.mouse_at) {
            self.sync_pointer(id, col, row);
        }
    }

    fn draw_now(&mut self, id: ClientId) {
        self.mission_before_draw(id);
        self.trail_sync(id);
        self.with(|h: &mut crate::history::Histories, ctx| h.before_draw(ctx, id));
        self.pictures_before_draw(id);
        self.looks_before_draw(id);
        #[cfg(feature = "coordinator")]
        self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.before_draw(ctx, id));
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let mut frame = Frame::new(c.cols.max(1), c.rows.max(1));
        frame.graphics = self.graphics_of(c);
        let session = c.session.clone();
        let (side, header_keys, panes) = match self.session(&c.session) {
            Some(s) => self.compose(&mut frame, s, c),
            None => Default::default(),
        };
        // The coordinator over the tab, under any box (src/coordinator).
        #[cfg(feature = "coordinator")]
        self.part::<crate::coordinator::Coordinator>()
            .draw(self, &mut frame, id);
        // How pictures and pill ends reach this terminal
        // (src/mux/graphics.rs).
        use super::graphics;
        let term = self
            .clients
            .get(&id)
            .map(|c| c.term.clone())
            .unwrap_or_default();
        let way = graphics::for_panes(&term);
        let ends = graphics::ends(&term);
        // Where a terminal needs them, the pictures' and the half circles'
        // cells as the panes drew them, before anything is drawn over them
        // (src/mux/sixel).
        let pictures = super::sixel::Sixel::pictures_drawn(self, &frame, &panes, way, ends);
        let beside = self.boxes_beside(&session);
        let c = self.clients.get_mut(&id).expect("checked above");
        frame.cover_links(|frame| c.overlays.draw(frame, beside));
        c.header_keys = header_keys;
        c.dirty = false;
        // Pictures as sixel where their placeholders still show (the
        // panes' own, and the server's images'), once everything over the
        // panes is drawn.
        if let Some(drawn) = &pictures {
            self.with(|s: &mut super::sixel::Sixel, ctx| s.fix_ends(ctx, &mut frame, drawn, ends));
        }
        let drawn = pictures.filter(|_| way == graphics::Protocol::Sixel);
        self.with(|s: &mut super::sixel::Sixel, ctx| s.place_pictures(ctx, &mut frame, drawn));
        // A terminal that draws no pictures gets their cells blank, never
        // as the placeholder's box (src/mux/graphics.rs).
        if graphics::pictures_blank(&term) {
            super::sixel::place::blank(&mut frame.buf);
        }
        let c = self.clients.get_mut(&id).expect("checked above");
        let bytes = c.screen.render(&frame);
        let _ = c.tx.send(ServerMsg::Output(bytes));
        self.sidebar_drawn(id, &session, side);
        self.sync_motion(id);
    }

    /// The empty columns beside the narrow lone pane of a session's tab in
    /// front, where a box about the tab goes as a pane.
    fn boxes_beside(&self, session: &str) -> Option<Rect> {
        let s = self.session(session)?;
        let tab = self.tabs.get(&s.current)?;
        super::beside::spare_of(s.spread_for(tab), s.area_for(tab))
    }

    /// Draws a client's session into `frame`; gives what the sidebar drew,
    /// where the header put its keys, and each pane drawn and where.
    fn compose(
        &self,
        frame: &mut Frame,
        s: &Session,
        c: &Client,
    ) -> (
        Option<crate::sidebar::Drawn>,
        super::header::Keys,
        Vec<(PaneId, Rect)>,
    ) {
        let rows = frame.area().height;
        let cols = frame.area().width;
        let palette = crate::status::theme::palette();
        // With the sidebar focused, no pane has the focus.
        let side_focused = self.sidebar_focused(&s.name);
        let mut cursor = None;
        let mut drawn = Vec::new();
        let mut spare_keys = Vec::new();
        if let Some(tab) = self.tabs.get(&s.current) {
            let area = s.area_for(tab);
            let main = area.intersection(frame.area());
            let placement = if tab.zoomed {
                super::layout::Placement {
                    panes: vec![(tab.active, area)],
                    borders: Vec::new(),
                }
            } else {
                tab.layout.place(area)
            };
            let mut focused_rect = None;
            for (pid, rect) in &placement.panes {
                let rect = rect.intersection(main);
                let Some(slot) = self.panes.get(pid) else {
                    continue;
                };
                let active = *pid == tab.active && !side_focused;
                let focused = active && c.overlays.lets_through();
                // The Notifications window's pane is drawn over with its
                // list (src/sidebar/notices.rs).
                let at = if self.is_notices_pane(*pid) {
                    self.notices_draw(&mut frame.buf, rect, &s.name, c.id);
                    None
                } else {
                    let at = slot.pane.render(
                        &mut frame.buf,
                        rect,
                        &PaneView {
                            focused,
                            dim: false,
                            live: false,
                        },
                    );
                    slot.pane.put_links(rect, frame.area(), &mut frame.links);
                    drawn.push((*pid, rect));
                    at
                };
                if active {
                    focused_rect = Some(rect);
                    if slot.copy.is_none() {
                        cursor = at;
                        frame.cursor_style = Some(slot.pane.cursor_style());
                    } else if let Some((x, y)) = slot.pane.copy_cursor().filter(|_| focused) {
                        // Copy mode's own cursor, a block, as tmux drew it.
                        let (x, y) = (rect.x + x, rect.y + y);
                        if x < rect.right() && y < rect.bottom() {
                            cursor = Some((x, y));
                            frame.cursor_style =
                                Some(crossterm::cursor::SetCursorStyle::SteadyBlock);
                        }
                    }
                } else {
                    compose::tint_inactive(&mut frame.buf, rect, palette.inactive_bg);
                }
                if slot.pane.scrolled() > 0 || slot.copy.is_some() {
                    let label = format!("[{}]", slot.pane.scrolled());
                    let x = rect.right().saturating_sub(label.len() as u16);
                    frame
                        .links
                        .clear_area(Rect::new(x, rect.y, label.len() as u16, 1));
                    compose::put(
                        &mut frame.buf,
                        x,
                        Rect::new(x, rect.y, label.len() as u16, 1),
                        &label,
                        Style::new()
                            .bg(compose::colors::ACCENT)
                            .fg(ratatui::style::Color::Indexed(232)),
                    );
                }
                // Under the label, where in the scrollback the view is,
                // gone again at the bottom.
                if slot.pane.scrolled() > 0 {
                    let (total, top, visible) = slot.pane.scroll_extent();
                    let x = rect.right().saturating_sub(1);
                    let height = rect.height.saturating_sub(1);
                    frame.links.clear_area(Rect::new(x, rect.y + 1, 1, height));
                    crate::ui::kit::draw_scrollbar(
                        &mut frame.buf,
                        (x, rect.y + 1, height),
                        (total, top, visible),
                        &c.overlays.look().theme,
                    );
                }
            }
            if placement.panes.len() > 1 {
                // The focused pane's lines in the tab's color, as
                // update-colors.sh set pane-active-border-style.
                let focus = self
                    .tab_color(s.current)
                    .map(Into::into)
                    .unwrap_or(compose::colors::ACCENT);
                compose::draw_borders(
                    &mut frame.buf,
                    &placement,
                    focused_rect,
                    focus,
                    palette.border,
                );
            }
            let spread = s.spread_for(tab);
            if spread != area {
                let theme = c.overlays.look().theme;
                compose::draw_spare(&mut frame.buf, spread, area, &theme);
                // A box about the tab hides them, since it opens in these
                // columns as a pane.
                let boxed = c.overlays.main().iter().any(|l| l.about.is_some());
                // So do pictures shown there (`switchboard look`).
                let boxed = boxed
                    || c.overlays.main().iter().any(|l| {
                        l.overlay
                            .as_any()
                            .downcast_ref::<crate::ui::pictures::Pictures>()
                            .is_some_and(|p| p.area.is_some())
                    });
                if !boxed && let Some(spare) = super::beside::spare_of(spread, area) {
                    let pr = crate::settings::is_on(settings::Key::GITHUB)
                        && self.tab_pr(s.current).is_some();
                    let ticket = self
                        .part::<crate::views::Views>()
                        .ticket_known(self, s.current);
                    let rows = super::beside::rows(pr, ticket, self.tab_map(s.current).is_some());
                    let (keyed, last) = super::beside::lines(&self.bindings, &rows);
                    let hover = match c.header_hover {
                        Some((_, super::header::Button::Beside(b))) => Some(b),
                        _ => None,
                    };
                    spare_keys = super::beside::draw(
                        &mut frame.buf,
                        spare,
                        &keyed,
                        &last,
                        hover,
                        super::graphics::round_ends(&c.term),
                        &theme,
                    );
                }
            }
        }
        // UX 2.0's header over the tab's panes (src/mux/header.rs); a
        // zoomed pane covers it, as it covers the sidebar, and Notes' own
        // tab goes without it.
        let top = super::header::ROWS;
        let header_at = self
            .tabs
            .get(&s.current)
            .filter(|t| top > 0 && !t.zoomed && !s.headerless(t))
            .map(|_| {
                let main = s.main_area();
                Rect::new(main.x, 0, main.width, top).intersection(frame.area())
            });
        // With Settings' `tab_header_bottom` on, the same header again under
        // the panes, in the rows `main_area` leaves there.
        let bottom_at = header_at.filter(|_| super::header::at_bottom()).map(|_| {
            let main = s.main_area();
            Rect::new(main.x, main.bottom(), main.width, top).intersection(frame.area())
        });
        let mut header_keys = super::header::Keys::new();
        if let Some(area) = header_at {
            let mut header = self.tab_header(s.current);
            (header.history_open, header.viewing) = self
                .part::<crate::history::Histories>()
                .shown(self, c.id, s.current);
            // With the sidebar hidden, its buttons at the header's left end.
            if !self.sidebar_shown(&s.name) {
                header.nav = Some(self.header_nav(s));
            }
            let palette_open = c
                .overlays
                .main()
                .iter()
                .any(|l| l.overlay.kind() == "palette");
            for area in std::iter::once(area).chain(bottom_at.filter(|a| a.height > 0)) {
                // Only the copy under the mouse lights its button.
                let hover = c
                    .header_hover
                    .filter(|(r, _)| area.intersects(*r))
                    .map(|(_, b)| b);
                header_keys.extend(super::header::draw(
                    &mut frame.buf,
                    area,
                    &header,
                    hover,
                    palette,
                    super::graphics::round_ends(&c.term),
                    palette_open,
                ));
            }
        }
        header_keys.extend(
            spare_keys
                .into_iter()
                .map(|(r, b)| (r, super::header::Button::Beside(b))),
        );
        let side = self.sidebar_draw(&mut frame.buf, s, c.id);
        // The prefix's mark at the header's right end; a tab without its
        // header (Notes' own, a zoomed pane) has it at the top right.
        let status = match header_at {
            Some(area) => Rect::new(area.x, 0, area.width, 1),
            None => {
                let main = s.main_area();
                Rect::new(main.x, 0, main.width, 1)
            }
        };
        if c.prefix && status.y < rows {
            compose::put(
                &mut frame.buf,
                cols.saturating_sub(3),
                status,
                " ^ ",
                Style::new()
                    .fg(compose::colors::ACCENT)
                    .add_modifier(Modifier::BOLD),
            );
        }
        frame.cursor = cursor;
        (side, header_keys, drawn)
    }
}

impl Server {
    /// What UX 2.0's header says about a tab (src/mux/header.rs), from what
    /// the server holds: its label, color and directory, its Claude's
    /// state, and what its focused pane shows.
    pub fn tab_header(&self, tab: TabId) -> super::header::Header {
        let shown = self
            .tabs
            .get(&tab)
            .and_then(|t| self.panes.get(&t.active))
            .map(|slot| super::header::Shown::of_pane(|k| slot.opts.get(k).cloned()))
            .unwrap_or(super::header::Shown::Claude);
        let state = self.tab_agent(tab);
        // How long the pane holding that state has held it.
        let since = self
            .tab_panes(tab)
            .into_iter()
            .filter_map(|p| self.agents.get(p))
            .find(|a| a.state.is_some() && a.state == state)
            .map(|a| a.since);
        let dir = self.tab_path(tab);
        super::header::Header {
            number: self.tab_number(tab),
            name: self.tab_label(tab),
            // The repository it works in, by its main clone, as tab naming
            // last worked it out: a worktree's own path, deep under the
            // clone, would push the state and M-a's next off the line.
            path: self
                .part::<TabNames>()
                .shown
                .get(&tab)
                .and_then(|shown| shown.repo_dir.as_deref())
                .or(dir)
                .map(crate::paths::tilde)
                .unwrap_or_default(),
            branch: dir
                .and_then(|d| self.part::<TabNames>().names.branch(d))
                .unwrap_or_default()
                .to_string(),
            state,
            age: when::ago(since, crate::util::now_secs(), Said::Short),
            opened: self
                .tabs
                .get(&tab)
                .and_then(|t| crate::tabs::age(&t.opts, crate::util::now_secs()))
                .unwrap_or_default(),
            color: self.tab_color(tab).map(Into::into),
            shown,
            next: self.sidebar_needs_next(tab),
            history: crate::settings::is_on(settings::Key::TAB_HISTORY),
            history_open: false,
            map: self.tab_map(tab),
            #[cfg(feature = "browser")]
            artifact: self.tab_artifact(tab),
            #[cfg(not(feature = "browser"))]
            artifact: None,
            viewing: None,
            context: self.tab_context(tab).map(|c| c.used),
            prs: self.tab_pr_place(tab),
            nav: None,
        }
    }

    /// What the statusline of the tab's Claude last said of its context.
    pub fn tab_context(&self, tab: TabId) -> Option<&crate::agent::Context> {
        self.tab_panes(tab)
            .into_iter()
            .filter_map(|p| self.agents.get(p))
            .find_map(|a| a.context.as_ref())
    }
}

/// The tabs' numbers, given the ones they have in order (0 for none): a
/// tab keeps its own, of two with the same one the first keeps it, and the
/// rest take the smallest free, in order, so the tabs of a build before
/// numbers go by their places as they did.
/// Whether back, forward or M-Tab may go to a place: a view only while
/// mission control shows it (a closed tab is already off the trail).
pub(crate) fn place_usable(place: &Place) -> bool {
    match place {
        Place::Tab(_) => true,
        Place::View { view, .. } => crate::mission::views::slug_shows(view),
    }
}

fn fill_numbers(have: &[usize], held: &[usize]) -> Vec<usize> {
    let mut used = std::collections::HashSet::new();
    let kept: Vec<bool> = have.iter().map(|n| *n > 0 && used.insert(*n)).collect();
    let mut next = 1;
    have.iter()
        .zip(kept)
        .map(|(n, kept)| {
            if kept {
                return *n;
            }
            while used.contains(&next) || held.contains(&next) {
                next += 1;
            }
            used.insert(next);
            next
        })
        .collect()
}

/// Where a fresh tab or pane starts (`M-b c`, a split, the first tab):
/// `dir`, unless it is the home folder and
/// Settings' `new_tab_home` names a folder (`chosen`), since Claude Code
/// never keeps its trust for the home folder and asks again each time.
fn in_place_of_home(dir: Option<PathBuf>, home: &Path, chosen: Option<PathBuf>) -> Option<PathBuf> {
    match (&dir, chosen) {
        (Some(d), Some(chosen)) if d == home => Some(chosen),
        _ => dir,
    }
}

pub(super) fn new_tab(id: TabId, pane: PaneId) -> Tab {
    Tab {
        id,
        name: String::new(),
        auto_name: String::new(),
        layout: Layout::new(pane),
        active: pane,
        last_pane: None,
        zoomed: false,
        // A restored tab takes its saved options in place of these.
        opts: BTreeMap::from([(
            crate::tabs::OPENED.to_string(),
            util::now_secs().to_string(),
        )]),
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneId, Rect, Session, TabId, fill_numbers, in_place_of_home, new_tab};
    use crate::mux::Direction;
    use std::path::{Path, PathBuf};

    #[test]
    fn only_a_start_at_home_moves_to_the_chosen_folder() {
        let home = Path::new("/home/me");
        let chosen = || Some(PathBuf::from("/home/me/code"));
        assert_eq!(
            in_place_of_home(Some(home.into()), home, chosen()),
            chosen()
        );
        let elsewhere = Some(PathBuf::from("/home/me/notes"));
        assert_eq!(
            in_place_of_home(elsewhere.clone(), home, chosen()),
            elsewhere
        );
        assert_eq!(
            in_place_of_home(Some(home.into()), home, None),
            Some(home.into())
        );
        assert_eq!(in_place_of_home(None, home, chosen()), None);
    }

    #[test]
    fn tabs_keep_their_numbers_and_the_rest_take_the_smallest_free() {
        assert_eq!(
            fill_numbers(&[0, 0, 0], &[]),
            [1, 2, 3],
            "by place, as before"
        );
        assert_eq!(fill_numbers(&[1, 0, 4], &[]), [1, 2, 4]);
        assert_eq!(
            fill_numbers(&[0, 1], &[]),
            [2, 1],
            "a kept one is never moved"
        );
        assert_eq!(
            fill_numbers(&[3, 3, 0], &[]),
            [3, 1, 2],
            "the first keeps a twice-held one"
        );
    }

    #[test]
    fn a_new_tab_skips_the_numbers_closed_pinned_tabs_hold() {
        assert_eq!(fill_numbers(&[1, 0], &[2]), [1, 3]);
        assert_eq!(fill_numbers(&[0, 0, 0], &[1, 3]), [2, 4, 5]);
        assert_eq!(
            fill_numbers(&[2], &[2]),
            [2],
            "an open tab keeps its own number"
        );
    }

    #[test]
    fn a_lone_pane_is_capped_while_a_split_or_a_zoomed_pane_takes_the_whole_width() {
        let spread = Rect::new(35, 1, 330, 88);
        let mut tab = new_tab(TabId(1), PaneId(1));
        let capped = Rect::new(35, 1, 165, 88);
        assert_eq!(Session::area_in(spread, &tab, Some(165)), capped);
        assert_eq!(Session::area_in(spread, &tab, None), spread, "off");
        tab.layout
            .split(PaneId(1), PaneId(2), Direction::Right, None);
        assert_eq!(Session::area_in(spread, &tab, Some(165)), spread);
        tab.zoomed = true;
        assert_eq!(
            Session::area_in(spread, &tab, Some(165)),
            spread,
            "zoomed into one of several"
        );
        tab.zoomed = false;
        tab.layout.remove(PaneId(2));
        assert_eq!(
            Session::area_in(spread, &tab, Some(165)),
            capped,
            "closed back to one"
        );
    }
}

//! A native client: an app that draws the workspace itself (a macOS window),
//! its tabs and their panes from the core protocol (src/mux/frontends), and
//! from this connection what that one doesn't hold yet. It attaches as a
//! terminal does, naming the version of this protocol it speaks
//! (`ClientMsg::Attach`'s `native`), and the server answers with its own
//! (`ToNative::Hello`), ending a client of another version. The server goes
//! on deciding what a key does; the client decides how it looks, which tab it
//! has in front and how that tab's panes are arranged, all its own: a terminal
//! attached beside it keeps the session's.
//!
//! What it is sent (`wire` has every message):
//!
//! - where something it did takes it: the tab or the pane to bring to the
//!   front, a pane it opened and where among the others it goes, and each
//!   command that only arranges its own screen (`guise`);
//! - the boxes up, and mission control in a window of its own, as what
//!   they hold rather than as cells (`boxes`), with what `switchboard look`
//!   shows beside a pane, its PDFs whole, and the pictures in a box shown as
//!   cells, each picture's pixels once for its key (`pictures`);
//! - whether the theme is light, and which panes take easy mode's Cmd keys;
//! - how the workspace's keys are pressed on a Mac (`mac_keys`), the
//!   palette's commands for its menu bar and its own palette (`commands`), and
//!   when to open that;
//! - when to open its own view of a tab's PR or ticket (`views`);
//! - the paths of files to show in its Quick Look (`preview`);
//! - when to index your notes and tabs in Spotlight (`spotlight`).
//!
//! What it sends is structured too (`FromNative`): each key, paste and
//! command names the tab and the pane it is for, and goes where a terminal's
//! goes once parsed (`Server::take_input`) with those standing in for the
//! session's (`guise`), so nothing after that knows one from the other.
//!
//! Nothing written for a terminal reaches it: its connection drops any
//! `ServerMsg::Output` (`encode`), whatever sent it, and what matters of
//! those is said as data instead (the clipboard). Everything decided by what
//! a terminal says it is (src/mux/graphics.rs) goes by a word of the server's
//! own, `graphics::NATIVE`, in its `term`.
//!
//! A page has two that may show it, the client's own view and the browser
//! view's headless Chrome, and the one moved last leads. A move in Chrome
//! sets the tab's `@tab_browse`, which the client is told of over the core
//! protocol, as its own moves come (`page_moved`), held to the addresses the
//! browser view may open. While the app has the tab in front and no terminal
//! does, nothing shows Chrome's frames, so the browser view is told to close
//! it, and to start it again once a terminal has the tab in front
//! (`Server::rest_browser_views`). In between (neither has it in front) a
//! closed one stays closed, so moving between tabs doesn't start and stop
//! Chrome, one starting there closed only while native clients alone are
//! attached; any other is told to pause, its page kept loaded and not drawn.
//!
//! Notifications, their answers and the tabs waiting on you are `notices`'s.
//!
//! An upgrade hands on that a client is native, what it has in front and the
//! pictures it holds (`Handed`); the new build says its version and sends the
//! rest whole.

pub mod boxes;
mod commands;
mod guise;
#[cfg(test)]
mod in_protocol;
mod mac_keys;
pub mod notices;
pub mod own_views;
mod pictures;
pub(crate) mod preview;
pub(crate) mod spotlight;
pub mod views;
pub mod wire;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use ratatui::buffer::{Buffer, Cell};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use unicode_width::UnicodeWidthStr;

use super::compose::{Frame, Links};
use super::frames::Takes;
use super::input::{self, Input, Parsed};
use super::part::{Ctx, Part};
use super::proto::{self, ServerMsg, ToView};
use super::server::{Answer, Client, ClientId, Event, Server};
use super::terminal::{Colors, Window};
use super::trail::Trail;
use super::upgrade::Handover;
use super::{PaneId, PaneModes, TabId};
use crate::ui::pointer::Pointer;
use alacritty_terminal::vte::ansi::Rgb;
use pictures::{Pictures, PicturesEvent, Sent};
use wire::{FromNative, On, Row, Run, ToNative};

/// The colors a native client draws in where the cells name none: the text,
/// the background and the 16 of the palette, as the macOS app has them
/// (macos/Sources/SwitchboardKit/Theme.swift).
const DARK: (u32, u32, [u32; 16]) = (
    0xC9CDD9,
    0x15161E,
    [
        0x2A2E3D, 0xFF8A94, 0x7FD18B, 0xF2C56B, 0x82AAFF, 0xC49BFF, 0x5FD7FF, 0xC9CDD9, 0x8D93A8,
        0xFFA8B0, 0xA6DA95, 0xFFD98A, 0xA6C1FF, 0xD9BDFF, 0x91E4FF, 0xFFFFFF,
    ],
);
const LIGHT: (u32, u32, [u32; 16]) = (
    0x303030,
    0xFFFFFF,
    [
        0x24262E, 0xC4314B, 0x2B7A3D, 0x8A6100, 0x2F5FD0, 0x8445C4, 0x0B7A94, 0x8A8D96, 0x5E616B,
        0xD9485F, 0x35914A, 0xA37300, 0x4774E0, 0x9A5CD8, 0x1690AD, 0x4A4D57,
    ],
);

/// What the panes' programs are told of a native client's colors.
pub fn colors(light: bool) -> Colors {
    let rgb = |hex: u32| {
        let [_, r, g, b] = hex.to_be_bytes();
        Some(Rgb { r, g, b })
    };
    let (fg, bg, ansi) = if light { LIGHT } else { DARK };
    Colors {
        fg: rgb(fg),
        bg: rgb(bg),
        ansi: ansi.map(rgb),
    }
}

pub use commands::InFront;
pub(crate) use guise::Guise;
pub use wire::VERSION;

/// The largest PDF sent whole, leaving room in a frame for what it is.
pub const MOST_FILE: u64 = (proto::MAX_FRAME - (64 << 10)) as u64;

type Tx = mpsc::UnboundedSender<ServerMsg>;

/// A server message as a client's connection writes it: for a native client,
/// nothing for bytes meant for a terminal.
pub(super) fn encode(msg: &ServerMsg, native: bool) -> Vec<u8> {
    match msg {
        ServerMsg::Output(_) if native => Vec::new(),
        msg => proto::encode_server(msg),
    }
}

/// What an attached native client holds, to send it only what changes.
#[derive(Default)]
pub struct Native {
    /// Its own tab in front and pane with the keys.
    own: guise::Own,
    /// The repository its own sidebar is filtered to, by session.
    repositories: BTreeMap<String, PathBuf>,
    /// How it was last told its panes are drawn and typed in.
    look: Option<wire::Look>,
    pictures: Sent,
    menu: commands::Menu,
    /// The key being handled is for the pane's program alone.
    for_program: bool,
    /// Whether it can show notifications, as it last said.
    notices: bool,
    /// Whether its window is without the keys.
    behind: bool,
    /// The tabs waiting on you it was last told.
    waiting: Option<wire::Waiting>,
    spotlight: spotlight::Told,
    /// Whether it shows files in its Quick Look, as it said attaching.
    quick_look: bool,
    /// What it was last sent of the boxes and mission control, and where
    /// each box sent as cells was cut from.
    boxes: boxes::Told,
    /// Whether it is to open its palette once it has the commands of what it
    /// has in front.
    opens_palette: bool,
    own_views: own_views::OwnViews,
    /// The views of its own it has open.
    views: HashMap<TabId, views::OpenView>,
}

/// A native client as an upgrade hands it on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    /// The version it speaks.
    pub version: u32,
    /// The keys of the pictures it holds, each with its size in bytes.
    #[serde(default)]
    pub pictures: Vec<(u64, usize)>,
    /// What it has in front, the tab before it and the places it visited.
    #[serde(default)]
    pub on: Option<On>,
    #[serde(default)]
    pub last: Option<TabId>,
    #[serde(default)]
    pub trail: Trail,
    #[serde(default)]
    pub panes: Vec<On>,
    /// The repository its own sidebar is filtered to, by session.
    #[serde(default)]
    pub repositories: BTreeMap<String, PathBuf>,
    /// Whether it can show notifications, and whether its window is without
    /// the keys, neither of which it says again.
    #[serde(default)]
    pub notices: bool,
    #[serde(default)]
    pub behind: bool,
    /// Whether it shows files in its Quick Look.
    #[serde(default)]
    pub quick_look: bool,
    /// Whether it draws mission control's views itself, and the one it has
    /// in front.
    #[serde(default)]
    pub own_views: own_views::OwnViews,
    /// The views of its own it has open, which it goes on showing.
    #[serde(default, deserialize_with = "views::readable")]
    pub views: Vec<(TabId, views::OpenView)>,
}

impl Handed {
    /// One attaching, holding nothing.
    pub(super) fn new(version: u32, quick_look: bool, own_views: bool) -> Handed {
        Handed {
            version,
            quick_look,
            own_views: own_views::OwnViews::new(own_views),
            ..Handed::default()
        }
    }
}

/// A native client of another version, told so and ended.
#[derive(Debug)]
pub(super) struct Refused;

impl Client {
    /// Whether the key it pressed is for the pane's program alone.
    pub(crate) fn for_program(&self) -> bool {
        self.native.as_ref().is_some_and(|n| n.for_program)
    }

    /// Sets the mouse pointer's shape in its terminal. A native client's is
    /// its own.
    pub(super) fn send_pointer(&self, shape: Pointer) {
        let _ = self.tx.send(ServerMsg::Output(shape.osc()));
    }

    /// Puts text on the clipboard of the computer it is on, a terminal's
    /// through OSC 52.
    pub(super) fn send_clipboard(&self, text: &str) {
        let osc = || format!("\x1b]52;c;{}\x07", crate::util::base64(text.as_bytes()));
        let _ = self.tx.send(match self.native {
            Some(_) => ServerMsg::Native(ToNative::Clipboard(text.to_string())),
            None => ServerMsg::Output(osc().into_bytes()),
        });
    }
}

impl Native {
    /// A client attaching, a native one (`handed`) told the server's
    /// version first, and ended when it speaks another; `None` for a
    /// terminal.
    pub(super) fn greet(handed: Option<Handed>, tx: &Tx) -> Result<Option<Native>, Refused> {
        let Some(handed) = handed else {
            return Ok(None);
        };
        let _ = tx.send(ServerMsg::Native(ToNative::Hello { version: VERSION }));
        if handed.version != VERSION {
            let message = format!(
                "this app speaks version {} of Switchboard's native protocol and the server version {VERSION}: update the older of the two",
                handed.version
            );
            let _ = tx.send(ServerMsg::Exit {
                message: Some(message),
            });
            return Err(Refused);
        }
        Ok(Some(Native {
            own: guise::Own::taken_up(&handed),
            repositories: handed.repositories,
            pictures: Sent::of(handed.pictures),
            notices: handed.notices,
            behind: handed.behind,
            quick_look: handed.quick_look,
            own_views: handed.own_views,
            views: handed.views.into_iter().collect(),
            ..Native::default()
        }))
    }

    /// Its connection taken up again after a handover that didn't happen:
    /// what is drawn for it to send whole, the rest it holds as it was.
    pub(super) fn drawn_again(self) -> Native {
        Native {
            look: None,
            menu: commands::Menu::default(),
            boxes: boxes::Told::default(),
            ..self
        }
    }

    pub(super) fn hand_over(&self) -> Handed {
        Handed {
            version: VERSION,
            pictures: self.pictures.held(),
            on: self.own.on,
            last: self.own.last,
            trail: self.own.trail.clone(),
            panes: self.own.panes.clone(),
            repositories: self.repositories.clone(),
            notices: self.notices,
            behind: self.behind,
            quick_look: self.quick_look,
            own_views: self.own_views.clone(),
            views: self.views.iter().map(|(t, v)| (*t, v.clone())).collect(),
        }
    }
}

/// A buffer with each cell a wide character covers left empty.
pub(in crate::mux) fn drawn_cells(buf: &Buffer) -> Buffer {
    let mut buf = buf.clone();
    let area = buf.area;
    for y in area.top()..area.bottom() {
        let mut covered = 0;
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if covered > 0 {
                covered -= 1;
                cell.set_symbol("");
            } else {
                covered = cell.symbol().width().saturating_sub(1);
            }
        }
    }
    buf
}

/// The rows of `buf` that differ from `before` (from blank with none), each
/// as the cells that do, numbered from `first`.
pub(in crate::mux) fn rows_of(
    buf: &Buffer,
    links: &Links,
    before: Option<&(Buffer, Links)>,
    first: u32,
) -> Vec<Row> {
    let blank = Cell::default();
    let mut rows = Vec::new();
    for y in 0..buf.area.height {
        let mut runs: Vec<Run> = Vec::new();
        for x in 0..buf.area.width {
            let (cell, link) = (&buf[(x, y)], links.get(x, y));
            let was = match before {
                Some((cells, links)) => (&cells[(x, y)], links.get(x, y)),
                None => (&blank, None),
            };
            if (cell, link) == was {
                continue;
            }
            let run = Run {
                x,
                cells: vec![cell.symbol().to_string()],
                fg: wire::Color::of(cell.fg),
                bg: wire::Color::of(cell.bg),
                attrs: cell.modifier.bits(),
                link: link.map(|l| l.to_string()),
            };
            match runs.last_mut() {
                Some(r)
                    if usize::from(r.x) + r.cells.len() == usize::from(x)
                        && (r.fg, r.bg, r.attrs) == (run.fg, run.bg, run.attrs)
                        && r.link == run.link =>
                {
                    r.cells.extend(run.cells);
                }
                _ => runs.push(run),
            }
        }
        if !runs.is_empty() {
            let y = first + u32::from(y);
            rows.push(Row { y, runs });
        }
    }
    rows
}

fn cursor_of(frame: &Frame) -> Option<wire::Cursor> {
    use crossterm::cursor::SetCursorStyle as Style;
    use wire::CursorShape as Shape;
    let (x, y) = frame.cursor?;
    let (shape, blinks) = match frame.cursor_style.unwrap_or(Style::DefaultUserShape) {
        Style::DefaultUserShape => (Shape::Default, false),
        Style::BlinkingBlock => (Shape::Block, true),
        Style::SteadyBlock => (Shape::Block, false),
        Style::BlinkingUnderScore => (Shape::Underline, true),
        Style::SteadyUnderScore => (Shape::Underline, false),
        Style::BlinkingBar => (Shape::Bar, true),
        Style::SteadyBar => (Shape::Bar, false),
    };
    Some(wire::Cursor {
        x,
        y,
        shape,
        blinks,
    })
}

/// Takes a command answered off the server's task, `preview` or
/// `notes-index`, or gives back the reply of any other.
pub(super) fn asked(
    args: &[String],
    cwd: &Path,
    tx: &mpsc::UnboundedSender<Event>,
    reply: oneshot::Sender<Answer>,
) -> Option<oneshot::Sender<Answer>> {
    let Some((name, rest)) = args.split_first() else {
        return Some(reply);
    };
    let wants_help = matches!(rest.first().map(String::as_str), Some("--help" | "-h"));
    match name.as_str() {
        "preview" if !wants_help => preview::command(rest, cwd, tx, reply),
        "notes-index" if !wants_help => spotlight::notes_index(rest.to_vec(), reply),
        _ => return Some(reply),
    }
    None
}

/// The native client used last, of those `fits` takes.
fn latest_app(
    clients: &BTreeMap<ClientId, Client>,
    fits: impl Fn(&Native) -> bool,
) -> Option<&Client> {
    clients
        .values()
        .filter(|c| c.native.as_ref().is_some_and(&fits))
        .max_by_key(|c| c.activity)
}

/// Whether an app that shows files in its Quick Look is attached.
pub(crate) fn has_quick_look(clients: &BTreeMap<ClientId, Client>) -> bool {
    latest_app(clients, |n| n.quick_look).is_some()
}

pub(crate) fn is_pdf(file: &Path) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// What the server keeps for its native clients together.
#[derive(Default)]
pub struct NativeClients {
    pictures: Pictures,
    /// Each browser view's connection, by its pane.
    views: HashMap<PaneId, View>,
    /// The terminals whose window said it is without the keys.
    behind: HashSet<ClientId>,
    /// The tab whose wait has come into sight, seen in a moment.
    looking: Option<TabId>,
}

struct View {
    tx: Tx,
    /// How its Chrome is, as it said when it connected or was last told.
    chrome: ViewChrome,
    takes: Takes,
    /// The window it was last told shows its tab.
    window: Option<Window>,
    /// Whether it was told anything: a new connection always is, since a
    /// view starting waits to hear whether to start Chrome.
    told: bool,
    /// How many moves of native clients it was told since it connected.
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    moves: u64,
}

/// How a browser view has its Chrome.
#[derive(Clone, Copy, PartialEq)]
enum ViewChrome {
    Drawing,
    /// Its page loaded and not drawn.
    Paused,
    Closed,
}

pub enum NativeEvent {
    /// A browser view's page went here, in Chrome, once it had taken so
    /// many moves of native clients.
    Went {
        pane: PaneId,
        address: String,
        moves: u64,
    },
    /// A browser view's connection opened.
    View {
        pane: PaneId,
        /// Whether the view has Chrome closed.
        resting: bool,
        takes: Takes,
        tx: Tx,
    },
    /// The browser view of this pane kept another zoom for its site.
    Zoomed(PaneId),
    Pictures(PicturesEvent),
    /// Something of a notification's to do now (src/mux/native/notices.rs).
    Later(notices::Later),
    /// A file to show in a client's Quick Look.
    Preview(preview::Asked),
    /// A picture for a view the client draws itself (src/mux/native/views.rs).
    ViewPicture(views::Drawn),
}

impl Part for NativeClients {
    fn name(&self) -> &'static str {
        "native clients"
    }

    /// The terminals whose window is without the keys, which one says only
    /// as it changes.
    fn hand_over(&self, handover: &mut Handover) {
        handover.behind = self.behind.iter().map(|id| id.0).collect();
    }

    fn take_up(&mut self, _: &mut dyn Ctx, handover: &Handover) {
        self.behind = handover.behind.iter().map(|id| ClientId(*id)).collect();
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        spotlight::tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        let Ok(event) = event.downcast::<NativeEvent>() else {
            return;
        };
        match *event {
            NativeEvent::View {
                pane,
                resting,
                takes,
                tx,
            } => {
                let view = View {
                    tx,
                    chrome: if resting {
                        ViewChrome::Closed
                    } else {
                        ViewChrome::Drawing
                    },
                    takes,
                    window: None,
                    told: false,
                    moves: 0,
                };
                self.views.insert(pane, view);
            }
            // Dropped once a native client has moved the page since, which
            // the view is about to hear of: Chrome may still be opening the
            // page before, and the page moved last leads.
            #[cfg(feature = "browser")]
            NativeEvent::Went {
                pane,
                address,
                moves,
            } => {
                use crate::browser::{TAB_BROWSE, check_address};
                if self.views.get(&pane).is_some_and(|v| v.moves == moves)
                    && let Ok(address) = check_address(&address)
                    && let Some(tab) = ctx.pane_tab(pane)
                {
                    ctx.set_tab_opt(tab, TAB_BROWSE, Some(&address));
                }
            }
            #[cfg(not(feature = "browser"))]
            NativeEvent::Went { .. } => {}
            NativeEvent::Zoomed(from) => {
                for (_, view) in self.views.iter().filter(|(pane, _)| **pane != from) {
                    if view.takes.windows {
                        let _ = view.tx.send(ServerMsg::View(ToView::Zoom));
                    }
                }
            }
            NativeEvent::Later(event) => {
                ctx.when_back::<NativeClients>(move |ctx| ctx.native_later(event));
            }
            NativeEvent::Preview(asked) => asked.send(ctx),
            NativeEvent::ViewPicture(drawn) => {
                ctx.when_back::<NativeClients>(move |ctx| ctx.native_view_drawn(drawn));
            }
            NativeEvent::Pictures(event) => {
                let is_named = matches!(event, PicturesEvent::Named { .. });
                self.pictures.event(event);
                if is_named {
                    ctx.when_back::<NativeClients>(|ctx| ctx.frontends_pictures_named());
                }
                for c in ctx.clients_mut().values_mut() {
                    c.dirty |= c.native.is_some();
                }
            }
        }
    }
}

/// Has the app open a pane's page again where it is already.
pub(crate) fn tell_page_again(c: &Client, pane: PaneId) {
    if c.native.is_some() {
        let _ = c.tx.send(ServerMsg::Native(ToNative::Load(pane)));
    }
}

/// What a message says its client has in front.
fn named(sent: &FromNative) -> Option<On> {
    match sent {
        FromNative::Here(on) => Some(*on),
        FromNative::Key { on, .. }
        | FromNative::Program { on, .. }
        | FromNative::Paste { on, .. }
        | FromNative::Run { on, .. } => *on,
        _ => None,
    }
}

impl Server {
    /// What a native client sent; from any other, nothing.
    pub(super) fn native_input(&mut self, id: ClientId, sent: FromNative) {
        if self.clients.get(&id).is_none_or(|c| c.native.is_none()) {
            return;
        }
        if let Some(on) = named(&sent) {
            self.front_is(id, on);
        }
        self.in_guise(id, |s| s.native_does(id, sent));
    }

    fn native_does(&mut self, id: ClientId, sent: FromNative) {
        let input = match sent {
            FromNative::Here(_) => return,
            FromNative::Repositories(now) => {
                if let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut()) {
                    n.repositories = now;
                }
                return;
            }
            FromNative::Key { key, .. } if self.own_views_take(id, key.normalized()) => return,
            FromNative::Viewing(now) => return self.native_viewing(id, now),
            FromNative::Key { key, .. } => Input::Key(key.normalized()),
            FromNative::Program { key, .. } => {
                return self.native_program_key(id, key.normalized());
            }
            FromNative::Paste { text, .. } => Input::Paste(text),
            FromNative::Focus(true) => Input::FocusIn,
            FromNative::Focus(false) => Input::FocusOut,
            FromNative::Commands => return self.ask_native_commands(id, 0),
            FromNative::Run { name, .. } => return self.run_native_command(id, &name),
            FromNative::Listed { on, name } => return self.does_listed(id, on, &name),
            FromNative::Picked(name) => return self.native_picked(id, &name),
            FromNative::Notices(can) => {
                if let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut()) {
                    n.notices = can;
                }
                return;
            }
            FromNative::Open(tab) => return self.native_open(id, tab),
            FromNative::Answer {
                pane,
                prompt,
                reply,
            } => return self.native_answer(pane, prompt, &reply),
            FromNative::Reply { pane, prompt, text } => {
                return self.native_reply(pane, prompt, text);
            }
            FromNative::View { tab, said } => return self.native_view_said(id, tab, said),
            FromNative::Front(window) => return self.native_front(id, window),
            FromNative::Act { id: on, act } => return self.native_act(id, on, act),
            FromNative::Over { id: on, mouse } => return self.native_over(id, on, mouse),
            FromNative::Mission(act) => {
                // Said by the app itself, with nobody there.
                if !matches!(act, crate::mission::described::Act::Fits { .. }) {
                    self.take_input(id, Vec::new());
                }
                return self.mission_act(id, act);
            }
        };
        let raw = raw_of(&input);
        self.take_input(id, vec![Parsed { input, raw }]);
    }

    /// A key past the bindings, to whatever has the keys: a box, else the
    /// pane's program.
    fn native_program_key(&mut self, id: ClientId, key: input::Key) {
        self.set_for_program(id, true);
        let input = Input::Key(key);
        let raw = raw_of(&input);
        self.take_input(id, vec![Parsed { input, raw }]);
        self.set_for_program(id, false);
    }

    /// Whether the key a client pressed is for the pane's program alone.
    pub(crate) fn for_program(&self, id: ClientId) -> bool {
        self.clients.get(&id).is_some_and(Client::for_program)
    }

    fn set_for_program(&mut self, id: ClientId, is: bool) {
        if let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut()) {
            n.for_program = is;
        }
    }

    /// The panes of a client's tab easy mode's Cmd keys would reach: none
    /// under a box that keeps the keys, which has each as it is, a tip's go
    /// on.
    fn easy_panes(&self, id: ClientId) -> Vec<PaneId> {
        let Some(c) = self.clients.get(&id) else {
            return Vec::new();
        };
        if !c.overlays.passes_chords_on() {
            return Vec::new();
        }
        let tab = self.front_tab(c);
        let mut panes = tab.map_or_else(Vec::new, |tab| self.tab_panes(tab));
        panes.retain(|pane| self.takes_cmd_keys(*pane));
        panes
    }

    /// Has a native client open its palette, on what it has in front.
    pub(crate) fn open_native_palette(&mut self, id: ClientId) {
        if let Some(c) = self.clients.get_mut(&id)
            && let Some(n) = c.native.as_mut()
        {
            n.opens_palette = true;
            c.dirty = true;
        }
    }

    /// Sends a native client what is drawn for it of the server's: its boxes,
    /// mission control, its menu bar and how its panes look.
    pub(super) fn draw_native(&mut self, id: ClientId) {
        self.mission_before_draw(id);
        self.trail_sync(id);
        self.views_hold(id);
        self.with(|h: &mut crate::history::Histories, ctx| h.before_draw(ctx, id));
        self.pictures_before_draw(id);
        self.looks_before_draw(id);
        #[cfg(feature = "coordinator")]
        self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.before_draw(ctx, id));
        let mut pictures = self.draw_boxes(id);
        pictures.extend(self.view_pictures(id));
        self.pictures_let_go(id, pictures.into_iter());
        self.native_menu(id);
        let look = wire::Look {
            light: crate::status::theme::light(),
            easy: self.easy_panes(id),
            stopped: {
                let health = self.part::<crate::health::Health>();
                health.problems.iter().map(|p| p.what.clone()).collect()
            },
        };
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        c.dirty = false;
        let Some(n) = c.native.as_mut() else {
            return;
        };
        if n.look.as_ref() != Some(&look) {
            n.look = Some(look.clone());
            let _ = c.tx.send(ServerMsg::Native(ToNative::Look(look)));
        }
        if std::mem::take(&mut n.opens_palette) {
            let _ = c.tx.send(ServerMsg::Native(ToNative::Palette {}));
        }
    }

    /// A browser view's page is at an address from now on, or is to go there
    /// (`is_there` false), where the view may open it.
    #[cfg(feature = "browser")]
    pub(in crate::mux) fn page_moved(&mut self, pane: PaneId, address: &str, is_there: bool) {
        use crate::browser::{TAB_BROWSE, cdp, check_address, serve};
        let tab = self.panes.get(&pane).map(|slot| slot.tab);
        let tab = tab.filter(|tab| serve::open_in(self, *tab) == Some(pane));
        let (Ok(address), Some(tab)) = (check_address(address), tab) else {
            return;
        };
        if self.tab_opt(tab, TAB_BROWSE).as_ref() == Some(&address) {
            return;
        }
        // One it is told to go to is counted as it is told.
        if is_there {
            let counted = address.clone();
            tokio::task::spawn_blocking(move || cdp::count(&counted));
        }
        self.set_tab_opt(tab, TAB_BROWSE, Some(&address));
        if let Some(view) = self.part_mut::<NativeClients>().views.get_mut(&pane) {
            view.moves += 1;
            let go = ToView::Go(address, view.moves);
            let _ = view.tx.send(ServerMsg::View(go));
        }
    }

    /// Has each browser view close Chrome while a native client has its tab
    /// in front and no terminal does, stop drawing its page while nobody has,
    /// and start again once a terminal does; and tells it the window of that
    /// terminal, the one used last of several.
    pub(in crate::mux) fn rest_browser_views(&mut self) {
        if self.part::<NativeClients>().views.is_empty() {
            return;
        }
        // Each tab in front of the app or a terminal, and that terminal.
        let mut fronts: HashMap<TabId, Option<&Client>> = HashMap::new();
        for tab in self.app_fronts() {
            fronts.entry(tab).or_default();
        }
        for c in self.clients.values().filter(|c| c.native.is_none()) {
            if let Some(tab) = self.front_tab(c) {
                let front = fronts.entry(tab).or_default();
                if front.is_none_or(|f| f.activity <= c.activity) {
                    *front = Some(c);
                }
            }
        }
        let fronts: HashMap<TabId, Option<Window>> = fronts
            .into_iter()
            .map(|(tab, front)| (tab, front.map(|c| c.window)))
            .collect();
        let tabs: HashMap<PaneId, TabId> = self.panes.iter().map(|(p, s)| (*p, s.tab)).collect();
        // One starting in a tab nobody has in front rests while the app
        // alone shows its session.
        let for_app = |tab: &TabId| {
            let session = self.session_of_tab(*tab).map(|s| &s.name);
            let mut on = self
                .clients
                .values()
                .filter(|c| Some(&c.session) == session);
            on.clone().next().is_some() && on.all(|c| c.native.is_some())
        };
        let starting = self.part::<NativeClients>().views.iter();
        let starting: HashSet<PaneId> = starting
            .filter(|(pane, view)| !view.told && tabs.get(pane).is_some_and(for_app))
            .map(|(pane, _)| *pane)
            .collect();
        let at: HashMap<PaneId, String> = self
            .part::<NativeClients>()
            .views
            .iter()
            .filter(|(_, view)| !view.told)
            .filter_map(|(pane, _)| Some((*pane, self.page_of(*tabs.get(pane)?)?)))
            .collect();
        self.part_mut::<NativeClients>().views.retain(|pane, view| {
            let Some(tab) = tabs.get(pane) else {
                return false;
            };
            let closed = view.chrome == ViewChrome::Closed || starting.contains(pane);
            let front = fronts.get(tab);
            let chrome = match front {
                Some(Some(_)) => ViewChrome::Drawing,
                Some(None) => ViewChrome::Closed,
                None if closed => ViewChrome::Closed,
                None if view.takes.pauses => ViewChrome::Paused,
                None => ViewChrome::Drawing,
            };
            // Kept as it was while no terminal shows it.
            let window = front.copied().flatten().or(view.window).unwrap_or_default();
            let new_window = (view.takes.windows && view.window != Some(window)).then(|| {
                view.window = Some(window);
                ToView::Window(window)
            });
            if view.told && view.chrome == chrome {
                return new_window.is_none_or(|w| view.tx.send(ServerMsg::View(w)).is_ok())
                    && !view.tx.is_closed();
            }
            (view.told, view.chrome) = (true, chrome);
            let say = match chrome {
                ViewChrome::Drawing => ToView::Wake,
                ViewChrome::Paused => ToView::Pause,
                ViewChrome::Closed => ToView::Rest,
            };
            // Whether to have Chrome is said first, as a starting view waits
            // for it.
            let at = at.get(pane).map(|at| ToView::At(at.clone()));
            [Some(say), at, new_window]
                .into_iter()
                .flatten()
                .all(|say| view.tx.send(ServerMsg::View(say)).is_ok())
        });
    }

    /// A tab's page, held to the addresses the browser view may open, since
    /// a command in one of its panes can set the option to anything.
    #[cfg(feature = "browser")]
    pub(in crate::mux) fn page_of(&self, tab: TabId) -> Option<String> {
        use crate::browser::{BLANK, TAB_BROWSE, check_address};
        let address = self.tab_opt(tab, TAB_BROWSE)?;
        match address.as_str() {
            BLANK => Some(address),
            _ => check_address(&address).ok(),
        }
    }

    #[cfg(not(feature = "browser"))]
    fn page_of(&self, _tab: TabId) -> Option<String> {
        None
    }
}

/// The bytes a terminal would have sent for an input, which the few places
/// that hand a key on as it came use: a Cmd key as Ghostty sends it.
fn raw_of(input: &Input) -> Vec<u8> {
    let Input::Key(key) = input else {
        return Vec::new();
    };
    let modes = PaneModes {
        modify_other_keys: if super::passthrough::is_cmd_key(key) {
            2
        } else {
            0
        },
        ..PaneModes::default()
    };
    input::encode_key(key, &modes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use ratatui::style::Color;
    use ratatui::style::{Modifier, Style};

    #[test]
    fn the_colors_are_the_apps_own() {
        let swift = include_str!("../../../macos/Sources/SwitchboardKit/Theme.swift");
        let theirs: Vec<u32> = swift
            .split("0x")
            .skip(1)
            .filter_map(|rest| u32::from_str_radix(rest.get(..6)?, 16).ok())
            .collect();
        let ours: Vec<u32> = [DARK, LIGHT]
            .into_iter()
            .flat_map(|(fg, bg, ansi)| [fg, bg].into_iter().chain(ansi))
            .collect();
        assert_eq!(theirs, ours);
    }

    #[test]
    fn rows_are_the_cells_that_changed_in_runs_that_look_alike() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        buf.set_string(0, 0, "ab", Style::new().fg(Color::Indexed(4)));
        buf.set_string(2, 0, "日c", Style::new().add_modifier(Modifier::BOLD));
        let mut links = Links::default();
        links.set(4, 0, "https://example.com/".into());
        let was = (drawn_cells(&buf), links.clone());
        let rows = rows_of(&was.0, &links, None, 0);
        assert_eq!(rows.len(), 1, "the second row is blank");
        let runs = &rows[0].runs;
        assert_eq!(runs[0].cells, ["a", "b"]);
        assert_eq!(runs[0].fg, wire::Color::Index(4));
        assert_eq!((runs[1].x, runs[1].attrs), (2, 1));
        assert_eq!(runs[1].cells[0], "日");
        assert_eq!(runs.last().unwrap().cells, ["c"]);
        assert_eq!(
            runs.last().unwrap().link.as_deref(),
            Some("https://example.com/")
        );
        // The same again is nothing; one cell is that cell.
        assert!(rows_of(&drawn_cells(&buf), &links, Some(&was), 0).is_empty());
        buf.set_string(9, 1, "z", Style::new());
        let rows = rows_of(&drawn_cells(&buf), &links, Some(&was), 0);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].y, rows[0].runs[0].x), (1, 9));
    }

    #[test]
    fn a_color_goes_as_a_number_three_or_null() {
        let json = |c| serde_json::to_string(&wire::Color::of(c)).unwrap();
        assert_eq!(json(Color::Reset), "null");
        assert_eq!(json(Color::LightBlue), "12");
        assert_eq!(json(Color::Rgb(1, 2, 3)), "[1,2,3]");
        for c in [Color::Reset, Color::Indexed(200), Color::Rgb(9, 8, 7)] {
            let back: wire::Color = serde_json::from_str(&json(c)).unwrap();
            assert_eq!(back, wire::Color::of(c));
        }
    }

    #[test]
    fn a_client_of_another_version_is_told_the_servers_and_ended() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handed = |version| Handed {
            version,
            pictures: vec![(7, 40)],
            repositories: BTreeMap::from([("main".into(), "/home/sam/web".into())]),
            quick_look: true,
            ..Handed::default()
        };
        assert!(matches!(Native::greet(None, &tx), Ok(None)));
        assert!(Native::greet(Some(handed(VERSION + 1)), &tx).is_err());
        let hello = ServerMsg::Native(ToNative::Hello { version: VERSION });
        assert_eq!(rx.try_recv().unwrap(), hello);
        assert!(matches!(rx.try_recv(), Ok(ServerMsg::Exit { .. })));
        let native = Native::greet(Some(handed(VERSION)), &tx).unwrap().unwrap();
        assert_eq!(rx.try_recv().unwrap(), hello);
        assert!(rx.try_recv().is_err());
        assert_eq!(native.hand_over(), handed(VERSION));
    }

    #[test]
    fn nothing_for_a_terminal_is_written_to_a_native_client() {
        let bytes = ServerMsg::Output(b"\x1b[2J".to_vec());
        assert!(encode(&bytes, true).is_empty());
        assert!(!encode(&bytes, false).is_empty());
        assert!(!encode(&ServerMsg::Exit { message: None }, true).is_empty());
    }

    #[test]
    fn a_cmd_key_is_handed_on_as_ghostty_sends_it() {
        let raw = |k: &str| raw_of(&Input::Key(input::Key::parse(k).unwrap()));
        assert_eq!(raw("C-M-S-s"), b"\x1b[115;8u");
        assert_eq!(raw("C-a"), b"\x01");
        assert_eq!(raw("x"), b"x");
    }
}

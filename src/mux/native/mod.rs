//! A native client: an app that draws the workspace itself (a macOS window),
//! sent what the server composed as data rather than as escape sequences. It
//! attaches as a terminal does, naming the version of this protocol it
//! speaks (`ClientMsg::Attach`'s `native`), and the server answers with its
//! own (`ToNative::Hello`), ending a client of another version. The server
//! goes on deciding what is shown and what a key does; the client decides
//! only how it looks. A terminal attached beside it is served as ever.
//!
//! What it is sent (`wire` has every message):
//!
//! - its screen, the frame every client's is composed into, as the cells
//!   that changed, the cursor, and where the panes are (`Native::show`);
//! - the pictures in it, by where they show and a key, and each picture's
//!   pixels once for its key (`pictures`), the panes' among them, whose
//!   commands and the files they name are read here, as for a terminal that
//!   gets sixel (src/mux/sixel), so no kitty command and no path reaches it;
//! - a pane's rows around its view while it is scrolled back, so the client
//!   can move them by less than a row (`History`). The place itself is the
//!   pane's, one for every client, as with the wheel in a terminal;
//! - the boxes up, and mission control in a window of its own, as what
//!   they hold rather than as cells (`boxes`), with what `switchboard look`
//!   shows in the side panel, its PDFs whole;
//! - the address of the page a tab's browser view shows, which the client
//!   opens in a view of its own: it gets none of the browser view's frames;
//! - for one that draws mission control's views itself (`own_views`), which
//!   to open its window on, M-j's and M-o's pickers still sent as above;
//! - how the workspace's keys are pressed on a Mac (`mac_keys`), the
//!   palette's commands for its menu bar and its own palette (`commands`), and
//!   when to open that;
//! - when to open its own view of a tab's PR or ticket (`views`);
//! - the paths of files to show in its Quick Look (`preview`);
//! - when to index your notes and tabs in Spotlight (`spotlight`).
//!
//! What it sends is structured too (`FromNative`): keys, the mouse and
//! pastes go where a terminal's go once parsed (`Server::take_input`), so
//! nothing after that knows one from the other.
//!
//! Nothing written for a terminal reaches it: its connection drops any
//! `ServerMsg::Output` (`encode`), whatever sent it, and what matters of
//! those is said as data instead (the pointer's shape, the clipboard).
//! Everything decided by what a terminal says it is (src/mux/graphics.rs)
//! goes by a word of the server's own, `graphics::NATIVE`, in its `term`.
//!
//! A page has two that may show it, the client's own view and the browser
//! view's headless Chrome, and the one moved last leads. A move in Chrome
//! sets the tab's `@tab_browse`, which the client is told of; a move in the
//! client comes as `FromNative::Page`, held to the addresses the browser
//! view may open, sets it too and is passed to the browser view on its
//! frames' connection. While a native client has the tab in front and no
//! terminal does, nothing shows Chrome's frames, so the browser view is told
//! to close it, and to start it again once a terminal has the tab in front
//! (`Server::rest_browser_views`). In between (neither has it in front) a
//! closed one stays closed, so moving between tabs doesn't start and stop
//! Chrome, one starting there closed only while native clients alone are
//! attached; any other is told to pause, its page kept loaded and not drawn.
//!
//! Notifications, their answers and the tabs waiting on you are `notices`'s.
//!
//! An upgrade hands on that a client is native and the pictures it holds
//! (`Handed`); the new build says its version and sends the screen whole.

pub mod boxes;
mod commands;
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
use std::path::Path;

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use unicode_width::UnicodeWidthStr;

use super::compose::{Frame, Links};
use super::frames::Takes;
use super::input::{self, Input, Parsed};
use super::part::{Ctx, Part};
use super::proto::{self, ServerMsg, ToView};
use super::server::{Answer, Client, ClientId, Event, Server};
use super::sixel::place::Drawn;
use super::terminal::{Colors, Window};
use super::upgrade::Handover;
use super::{MouseReporting, PaneId, PaneModes, TabId};
use crate::ui::pointer::Pointer;
use alacritty_terminal::vte::ansi::Rgb;
use pictures::{Pictures, PicturesEvent, Sent};
use wire::{FromNative, History, PaneArea, Row, Run, Screen, ToNative};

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
    /// The cells it was last sent, a wide character's second cell empty.
    cells: Option<(Buffer, Links)>,
    /// The rest of the screen it was last sent.
    screen: Screen,
    /// The page it knows of in each tab.
    pages: HashMap<TabId, wire::Page>,
    /// The rows it was last sent of each pane scrolled back, and the panes
    /// it asked for the rows of.
    histories: HashMap<PaneId, History>,
    asked: HashSet<PaneId>,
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
    /// Whether it is to open its palette once it has the next screen, whose
    /// tab and pane the palette is for.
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
    /// The panes it was last told are scrolled back, which the new build
    /// has at their live rows.
    #[serde(default)]
    pub scrolled: Vec<PaneId>,
    /// The page it knows of in each tab, which isn't told it again.
    #[serde(default)]
    pub pages: Vec<(TabId, wire::Page)>,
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
    #[serde(default)]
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

    /// Sets the mouse pointer's shape, as its terminal or a native client
    /// takes it.
    pub(super) fn send_pointer(&self, shape: Pointer) {
        let _ = self.tx.send(match self.native {
            Some(_) => ServerMsg::Native(ToNative::Pointer(shape.name().to_string())),
            None => ServerMsg::Output(shape.osc()),
        });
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
            pictures: Sent::of(handed.pictures),
            asked: handed.scrolled.into_iter().collect(),
            pages: handed.pages.into_iter().collect(),
            notices: handed.notices,
            behind: handed.behind,
            quick_look: handed.quick_look,
            own_views: handed.own_views,
            views: handed.views.into_iter().collect(),
            ..Native::default()
        }))
    }

    /// Its connection taken up again after a handover that didn't happen:
    /// the screen to send whole, the rest it holds as it was.
    pub(super) fn drawn_again(self) -> Native {
        Native {
            cells: None,
            screen: Screen::default(),
            menu: commands::Menu::default(),
            boxes: boxes::Told::default(),
            ..self
        }
    }

    pub(super) fn hand_over(&self) -> Handed {
        Handed {
            version: VERSION,
            pictures: self.pictures.held(),
            scrolled: self.histories.keys().copied().collect(),
            pages: self.pages.iter().map(|(t, p)| (*t, p.clone())).collect(),
            notices: self.notices,
            behind: self.behind,
            quick_look: self.quick_look,
            own_views: self.own_views.clone(),
            views: self.views.iter().map(|(t, v)| (*t, v.clone())).collect(),
        }
    }

    /// The screen that turns what it was last sent into this one, or `None`
    /// when nothing of it changed. `now` is the screen but for its cells.
    fn show(&mut self, buf: &Buffer, links: &Links, mut now: Screen) -> Option<Screen> {
        let buf = drawn_cells(buf);
        let before = self.cells.take().filter(|(b, _)| b.area == buf.area);
        now.whole = before.is_none();
        let changed = rows_of(&buf, links, before.as_ref(), 0);
        self.cells = Some((buf, links.clone()));
        let was = std::mem::replace(&mut self.screen, now.clone());
        if changed.is_empty() && !now.whole {
            // `whole` alone, after the first, is no change.
            let was = Screen {
                whole: false,
                ..was
            };
            if was == now {
                return None;
            }
        }
        now.changed = changed;
        Some(now)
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

/// Whether something was drawn over some of `area` between two drawings: by
/// the characters alone, since a box dims the colors of all behind it.
fn covered(under: &Buffer, over: &Buffer, area: Rect) -> bool {
    let area = area.intersection(under.area).intersection(over.area);
    area.positions()
        .any(|at| under[at].symbol() != over[at].symbol())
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
                self.pictures.event(event);
                for c in ctx.clients_mut().values_mut() {
                    c.dirty |= c.native.is_some();
                }
            }
        }
    }
}

/// Has a native client told a tab's page once more even where it is that
/// already, which loads it again. Known still, by no address, so it is told
/// when the page is gone.
#[cfg(feature = "browser")]
pub(crate) fn tell_page_again(c: &mut Client, tab: TabId) {
    if let Some(page) = c.native.as_mut().and_then(|n| n.pages.get_mut(&tab)) {
        page.address.clear();
        c.dirty = true;
    }
}

impl Server {
    /// What a native client sent; from any other, nothing.
    pub(super) fn native_input(&mut self, id: ClientId, sent: FromNative) {
        if self.clients.get(&id).is_none_or(|c| c.native.is_none()) {
            return;
        }
        let input = match sent {
            FromNative::Key(key) if self.own_views_take(id, key.normalized()) => return,
            FromNative::Viewing(now) => return self.native_viewing(id, now),
            FromNative::ClosedViews {} => return self.own_views_closed(id),
            FromNative::Key(key) => Input::Key(key.normalized()),
            FromNative::Program(key) => return self.native_program_key(id, key.normalized()),
            FromNative::Mouse(m) => {
                if m.kind == input::MouseKind::Press && !m.button.is_wheel() {
                    self.native_pressed(id, (m.col, m.row));
                }
                return self.native_mouse(id, m);
            }
            FromNative::Paste(text) => Input::Paste(text),
            FromNative::Focus(true) => Input::FocusIn,
            FromNative::Focus(false) => Input::FocusOut,
            FromNative::Scroll { pane, rows } => return self.native_scroll(id, pane, rows),
            #[cfg(feature = "browser")]
            FromNative::Page { tab, address } => return self.native_page(id, tab, &address, true),
            #[cfg(feature = "browser")]
            FromNative::Go { tab, typed } => return self.native_go(id, tab, &typed),
            #[cfg(feature = "browser")]
            FromNative::Shut(tab) => return self.native_shut(id, tab),
            #[cfg(not(feature = "browser"))]
            FromNative::Page { .. } | FromNative::Go { .. } | FromNative::Shut(_) => return,
            FromNative::Copy => return self.native_copy(id),
            FromNative::Commands => return self.ask_native_commands(id, 0),
            FromNative::Run(name) => return self.run_native_command(id, &name),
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
            FromNative::Pane(pane) => return self.native_pane(id, pane),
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

    /// Whether easy mode's Cmd keys would reach the pane in front: a box
    /// over it that keeps the keys has each as it is, a tip's go on.
    fn takes_easy_keys(&self, id: ClientId) -> bool {
        let is_under_a_box = self
            .clients
            .get(&id)
            .is_some_and(|c| !c.overlays.passes_chords_on());
        !is_under_a_box && self.cmd_keys_pane(id).is_some()
    }

    fn native_copy(&mut self, id: ClientId) {
        let selected = self
            .current_pane(id)
            .and_then(|p| self.panes.get(&p))
            .and_then(|s| s.pane.selection_text())
            .filter(|t| !t.is_empty());
        if let Some(text) = selected {
            self.to_clipboard(Some(id), &text);
        }
    }

    /// Whether a pane is in the tab the client has in front.
    fn shows_pane(&self, id: ClientId, pane: PaneId) -> bool {
        let shown = self.clients.get(&id).map(|c| c.session.as_str());
        self.pane_tab(pane)
            .and_then(|tab| self.session_of_tab(tab).filter(|s| s.current == tab))
            .is_some_and(|s| Some(s.name.as_str()) == shown)
    }

    fn native_pane(&mut self, id: ClientId, pane: PaneId) {
        self.take_input(id, Vec::new());
        self.native_front(id, wire::Window::Main);
        let boxed = self
            .clients
            .get(&id)
            .is_none_or(|c| !c.overlays.lets_through());
        if !boxed && self.shows_pane(id, pane) {
            if let Some(session) = self.clients.get(&id).map(|c| c.session.clone()) {
                self.sidebar_leave(&session);
            }
            self.focus_pane(pane);
        }
    }

    fn native_scroll(&mut self, id: ClientId, pane: PaneId, rows: i32) {
        // In use, as by the wheel, though it is no key and no mouse.
        self.take_input(id, Vec::new());
        if !self.shows_pane(id, pane) || !self.scrolls(pane) {
            return;
        }
        if let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut()) {
            n.asked.insert(pane);
        }
        self.scroll_pane(pane, rows);
    }

    /// Whether the wheel over a pane scrolls its history, rather than going
    /// to its program.
    fn scrolls(&self, pane: PaneId) -> bool {
        self.panes.get(&pane).is_some_and(|s| {
            let modes = s.pane.modes();
            s.copy.is_some() || modes.mouse == MouseReporting::Off && !modes.alt_screen
        })
    }

    /// Has a native client open its palette, on what it is about to show.
    pub(crate) fn open_native_palette(&mut self, id: ClientId) {
        if let Some(c) = self.clients.get_mut(&id)
            && let Some(n) = c.native.as_mut()
        {
            n.opens_palette = true;
            c.dirty = true;
        }
    }

    /// Sends a native client its screen, once everything is drawn into
    /// `frame`: `panes`, each drawn and where, `under` the frame before
    /// anything was drawn over them, and `drawn` the cells of the panes'
    /// pictures as they were then.
    pub(super) fn draw_native(
        &mut self,
        id: ClientId,
        mut frame: Frame,
        under: &Buffer,
        panes: &[(PaneId, Rect)],
        drawn: Option<Drawn>,
    ) {
        let focused = self.clients.get(&id).and_then(|c| {
            let boxed = c.overlays.main().iter().any(|l| !l.overlay.lets_through());
            let elsewhere = boxed || self.sidebar_focused(&c.session);
            self.current_pane(id)
                .filter(|_| !elsewhere && !self.app_view_has_keys(id))
        });
        let areas: Vec<PaneArea> = panes
            .iter()
            .map(|(pane, r)| PaneArea {
                pane: *pane,
                x: r.x,
                y: r.y,
                cols: r.width,
                rows: r.height,
                scrolls: self.scrolls(*pane),
                covered: covered(under, &frame.buf, *r),
                focused: focused == Some(*pane),
            })
            .collect();
        let view = self.native_view(id, panes).map(|v| {
            let area = Rect::new(v.x, v.y, v.cols, v.rows);
            wire::ViewArea {
                covered: covered(under, &frame.buf, area),
                ..v
            }
        });
        let pictures = self.native_pictures(id, &mut frame, &drawn.unwrap_or_default());
        let mut more = self.draw_boxes(id);
        more.extend(self.view_pictures(id));
        self.pictures_let_go(id, pictures.iter().map(|p| p.key).chain(more));
        let tab = self
            .clients
            .get(&id)
            .and_then(|c| self.session(&c.session))
            .map(|s| s.current);
        let page = tab.and_then(|t| self.page_shown(t));
        let screen = Screen {
            cols: frame.buf.area.width,
            rows: frame.buf.area.height,
            whole: false,
            changed: Vec::new(),
            cursor: cursor_of(&frame),
            pictures,
            tab,
            panes: areas,
            pane: self.current_pane(id),
            title: tab.map(|t| self.tab_label(t)).unwrap_or_default(),
            light: crate::status::theme::light(),
            easy: self.takes_easy_keys(id),
            view,
        };
        self.native_menu(id);
        // A tab since closed, in front no more, still has its page open there.
        let known = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let is_gone = |tab: &TabId, page: &wire::Page| {
            self.tab(*tab).is_none() || !self.panes.contains_key(&page.pane)
        };
        let gone: Vec<TabId> = known.map_or_else(Vec::new, |n| {
            let pages = n.pages.iter().filter(|(t, p)| is_gone(t, p));
            pages.map(|(t, _)| *t).collect()
        });
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        for tab in gone.into_iter().filter(|t| Some(*t) != tab) {
            n.pages.remove(&tab);
            let said = ToNative::Page { tab, shown: None };
            let _ = c.tx.send(ServerMsg::Native(said));
        }
        if let Some(screen) = n.show(&frame.buf, &frame.links, screen) {
            let _ = c.tx.send(ServerMsg::Native(ToNative::Frame(screen)));
        }
        if std::mem::take(&mut n.opens_palette) {
            let _ = c.tx.send(ServerMsg::Native(ToNative::Palette {}));
        }
        if let Some(tab) = tab
            && n.pages.get(&tab) != page.as_ref()
        {
            // Counted as the app opens it.
            #[cfg(feature = "browser")]
            if let Some(page) = &page {
                let address = page.address.clone();
                tokio::task::spawn_blocking(move || crate::browser::cdp::count(&address));
            }
            match &page {
                Some(page) => n.pages.insert(tab, page.clone()),
                None => n.pages.remove(&tab),
            };
            let said = ToNative::Page { tab, shown: page };
            let _ = c.tx.send(ServerMsg::Native(said));
        }
        // The rows around the panes scrolled back, or asked for, and once
        // more as one said scrolled back is at its live rows again.
        n.histories.retain(|p, _| self.panes.contains_key(p));
        for (pane, _) in panes {
            let Some(slot) = self.panes.get(pane) else {
                continue;
            };
            let (asked, before) = (n.asked.remove(pane), n.histories.remove(pane));
            let live = slot.pane.scrolled() == 0;
            if live && !asked && before.is_none() {
                continue;
            }
            let history = history_of(&slot.pane);
            if asked || before.as_ref() != Some(&history) {
                let said = ToNative::History(history.clone());
                let _ = c.tx.send(ServerMsg::Native(said));
            }
            if !live {
                n.histories.insert(*pane, history);
            }
        }
    }

    #[cfg(feature = "browser")]
    fn page_shown(&self, tab: TabId) -> Option<wire::Page> {
        Some(wire::Page {
            pane: crate::browser::serve::open_in(self, tab)?,
            address: self.page_of(tab)?,
        })
    }

    #[cfg(not(feature = "browser"))]
    fn page_shown(&self, _tab: TabId) -> Option<wire::Page> {
        None
    }

    /// What was typed in a native client's address bar goes where it goes
    /// in the browser view's own.
    #[cfg(feature = "browser")]
    fn native_go(&mut self, id: ClientId, tab: TabId, typed: &str) {
        use crate::browser::address;
        match address::go(typed, &address::search_page()) {
            Ok(to) => self.native_page(id, tab, to.url(), false),
            Err(why) => self.say(Some(id), &why),
        }
    }

    /// A native client's page closed, and the browser view it stands for.
    #[cfg(feature = "browser")]
    fn native_shut(&mut self, id: ClientId, tab: TabId) {
        self.take_input(id, Vec::new());
        if let Some(view) = crate::browser::serve::open_in(self, tab) {
            crate::views::Views::close_view(self, view);
        }
    }

    /// A native client's page moved, or is to (`is_there`): the tab's from
    /// now on, where its browser view may open it, which goes there too.
    #[cfg(feature = "browser")]
    fn native_page(&mut self, id: ClientId, tab: TabId, address: &str, is_there: bool) {
        use crate::browser::{TAB_BROWSE, check_address, serve};
        let (Ok(address), Some(pane)) = (check_address(address), serve::open_in(self, tab)) else {
            return;
        };
        if !is_there && let Some(c) = self.clients.get_mut(&id) {
            tell_page_again(c, tab);
        }
        if self.tab_opt(tab, TAB_BROWSE).as_ref() == Some(&address) {
            return;
        }
        if is_there && let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut()) {
            // It is there already, so it isn't told.
            let address = address.clone();
            n.pages.insert(tab, wire::Page { pane, address });
        }
        self.page_moved(pane, &address, is_there);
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
    fn rest_browser_views(&mut self) {
        if self.part::<NativeClients>().views.is_empty() {
            return;
        }
        // Each tab in front of a client, and the terminal it is in front of.
        let mut fronts: HashMap<TabId, Option<&Client>> = HashMap::new();
        for c in self.clients.values() {
            if let Some(tab) = self.session(&c.session).map(|s| s.current) {
                let front = fronts.entry(tab).or_default();
                if c.native.is_none() && front.is_none_or(|f| f.activity <= c.activity) {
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

/// A pane's rows from a view above its view to a view below.
fn history_of(pane: &super::pane::Pane) -> History {
    let (total, top, visible) = pane.scroll_extent();
    let first = top.saturating_sub(visible);
    let given = (top + 2 * visible).min(total) - first;
    let (cells, links) = pane.lines(first, given);
    History {
        pane: pane.id(),
        total: total as u32,
        top: top as u32,
        visible: visible as u32,
        first: first as u32,
        given: given as u32,
        rows: rows_of(&drawn_cells(&cells), &links, None, first as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    fn screen(buf: &Buffer) -> Screen {
        Screen {
            cols: buf.area.width,
            rows: buf.area.height,
            ..Screen::default()
        }
    }

    #[test]
    fn a_screen_is_the_cells_that_changed_in_runs_that_look_alike() {
        let mut native = Native::default();
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        buf.set_string(0, 0, "ab", Style::new().fg(Color::Indexed(4)));
        buf.set_string(2, 0, "日c", Style::new().add_modifier(Modifier::BOLD));
        let mut links = Links::default();
        links.set(4, 0, "https://example.com/".into());
        let sent = native.show(&buf, &links, screen(&buf)).unwrap();
        assert!(sent.whole);
        assert_eq!(sent.changed.len(), 1, "the second row is blank");
        let runs = &sent.changed[0].runs;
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
        assert_eq!(native.show(&buf, &links, screen(&buf)), None);
        buf.set_string(9, 1, "z", Style::new());
        let sent = native.show(&buf, &links, screen(&buf)).unwrap();
        assert!(!sent.whole);
        assert_eq!(sent.changed.len(), 1);
        assert_eq!((sent.changed[0].y, sent.changed[0].runs[0].x), (1, 9));
        // The cursor alone moved is a screen with no cells.
        let moved = Screen {
            cursor: Some(wire::Cursor {
                x: 1,
                y: 1,
                shape: wire::CursorShape::Bar,
                blinks: true,
            }),
            ..screen(&buf)
        };
        let sent = native.show(&buf, &links, moved.clone()).unwrap();
        assert_eq!(sent, moved);
        // Another size is whole again.
        let small = Buffer::empty(Rect::new(0, 0, 4, 1));
        assert!(
            native
                .show(&small, &Links::default(), screen(&small))
                .unwrap()
                .whole
        );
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

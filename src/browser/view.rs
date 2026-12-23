//! The browser view, `switchboard browse-view`, in the side panel: a
//! header line (`super::header`: back, forward, reload, the address bar
//! and close), and under it the page, each frame Chrome's
//! screencast sends drawn as a kitty picture on the pane's cells.
//!
//! Nothing here looks at anything on a timer: one channel brings the
//! terminal's input (read on a thread of its own) and the page's updates
//! (from `cdp::drive` on a task of its own), and the view waits on it, so
//! an idle page costs nothing and a changing one is drawn as each frame
//! comes, the newest sent to the server on a channel of their own
//! (`super::frames`, src/mux/frames.rs), which sends the terminals only
//! what changed.
//!
//! While only native clients show the tab, which draw its page themselves,
//! the server has the view close Chrome (`ToView::Rest`, src/mux/native),
//! and start it again on the page the tab has by then once a terminal shows
//! it; the view, its pane and its address stay. While nobody has the tab in
//! front, the page is kept loaded and not drawn (`ToView::Pause`), its last
//! picture left on the cells. A page a native client goes to is opened here
//! too (`ToView::Go`), and where Chrome is redirected from it isn't the
//! tab's page until you use the page here.
//!
//! The page has the keys while the view has them, Tab and Esc included,
//! but for M-Esc, which closes the view, M-[ and M-], which go back and
//! forward, C-l, which edits the address, C-c and y, which copy what is
//! chosen, j and k, which scroll, f and M-;, which label what can be clicked
//! (`super::hints`), j, k, f and y the page's while a field of it is being
//! typed in, and F6, which moves the keys to the header's buttons, where Tab
//! and the arrows step between them, Enter or Space presses one, and Esc or
//! F6 go back to the page; each button takes a click and lights under the
//! mouse. A click on the page lands in the middle of its cell
//! (`super::click_point`), the wheel scrolls it, and the workspace's M-g
//! gives the keys back to the tab's pane.
//!
//! The page is sized to the pane's cells in pixels as the terminal reports
//! them (the PTY's pixel size), two device pixels to a CSS pixel on a
//! screen whose cells are 14 pixels wide or more, and again when the pane
//! resizes. Each address the page goes to is kept as the tab's
//! `@tab_browse`, when the view may open it, and counted in the request
//! audit.

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::terminal;
use tokio::sync::mpsc::UnboundedSender;

use super::cdp::{self, Ask, KeyPress, Size, Update, Vim};
use super::frames::{Frames, Heard};
use super::header::{Header, Press};
use super::hints::{self, Hints};
use crate::mux::graphics;
use crate::mux::proto::ToView;
use crate::ui::pointer::Pointer;

/// Whether an ask reloads the page: the header's button, or `r`.
fn reloads(ask: &Ask) -> bool {
    matches!(
        ask,
        Ask::Reload
            | Ask::Vim {
                key: Vim::Reload,
                ..
            }
    )
}

/// Whether an ask may take the page to another address: a key, a click or
/// one of the header's buttons, rather than looking around the page.
fn leads(ask: &Ask) -> bool {
    match ask {
        Ask::Navigate(_) | Ask::Back | Ask::Forward | Ask::Key(_) => true,
        Ask::Paste(_) | Ask::Click { .. } => true,
        Ask::Vim { .. } => !scrolls(ask) && !reloads(ask),
        Ask::Mouse { kind, .. } => *kind != "mouseMoved",
        _ => false,
    }
}

/// Whether an ask moves the page under you, as the wheel, j and k and a
/// drag do, while which its frames come at half size.
fn scrolls(ask: &Ask) -> bool {
    match ask {
        Ask::Wheel { .. } => true,
        Ask::Vim { key, .. } => matches!(key, Vim::By(_) | Vim::HalfPage(_) | Vim::End(_)),
        Ask::Mouse { kind, button, .. } => *kind == "mouseMoved" && *button != "none",
        _ => false,
    }
}

/// The find field's words: what is typed after a `/`, and once the page
/// answers, how many matches it has.
fn find_note(typed: &str, answer: Option<(bool, usize)>) -> String {
    match answer {
        _ if typed.is_empty() => "/ Find on the page: type, Enter to keep, Esc to close".into(),
        Some((true, n)) => format!("/{typed}▏ {n} matches"),
        Some((false, _)) => format!("/{typed}▏ no matches"),
        None => format!("/{typed}▏"),
    }
}

/// How long after you last scrolled the page's frames come at full size
/// again.
const SETTLE: Duration = Duration::from_millis(250);

/// How far j and k scroll the page, in CSS pixels.
const SCROLL: f64 = 80.0;

/// What the view waits on.
enum In {
    Term(Event),
    /// An update of the page, by the number of the Chrome it is open in
    /// (`Chrome::nth`), so one closed says nothing more.
    Page(u32, Update),
    /// Why that Chrome didn't start.
    Unstarted(u32, String),
    /// The workspace hung the pane up or ended it (SIGHUP, SIGTERM).
    Hangup,
    /// What the server said of the frames sent it (`super::frames`).
    Frames(Heard),
}

/// The page's cells switched to image `id`, in one synchronized update
/// written at once, so the workspace draws them together, the address
/// bar's keys line over the page's top row staying; the header drawn too
/// once the first frame is.
fn show(viewer: &mut Viewer, id: u32) {
    let mut out = io::stdout().lock();
    let switch = format!("\x1b[?2026h{}{}\x1b[?2026l", viewer.body(id), viewer.over());
    let _ = out.write_all(switch.as_bytes());
    if !viewer.head.drawn {
        viewer.head.drawn = true;
        let _ = out.write_all(viewer.header().as_bytes());
    }
    let _ = out.flush();
}

/// Where the hangup handler writes, to wake the view.
static WAKE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Whether the workspace hung the pane up or ended it, for the screens
/// that wait for a key rather than on the view's channel.
static HUNG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn on_hangup(_signal: libc::c_int) {
    HUNG.store(true, std::sync::atomic::Ordering::SeqCst);
    let fd = WAKE.load(std::sync::atomic::Ordering::SeqCst);
    if fd >= 0 {
        // SAFETY: write is async-signal-safe, the byte a static.
        unsafe {
            libc::write(fd, b"h".as_ptr().cast(), 1);
        }
    }
}

/// The workspace hanging the pane up or ending it caught, rather than
/// ending the view at once, so it closes its page in the views' Chrome
/// (and Chrome, with the last) as M-Esc does: the end of a pipe that says
/// so, read once the view waits.
fn catch_hangup() -> Option<i32> {
    catch_signals();
    let mut fds = [0; 2];
    // SAFETY: a pipe of two descriptors, which the handler writes to.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return None;
        }
    }
    WAKE.store(fds[1], std::sync::atomic::Ordering::SeqCst);
    Some(fds[0])
}

/// SIGHUP and SIGTERM caught as `HUNG` (and a byte on the pipe, once
/// `catch_hangup` has made one), so the view ends as it chooses, with the
/// terminal given back.
fn catch_signals() {
    // SAFETY: a handler that only stores to atomics and writes a byte.
    unsafe {
        for signal in [libc::SIGHUP, libc::SIGTERM] {
            libc::signal(signal, on_hangup as *const () as libc::sighandler_t);
        }
    }
}

/// Whether the terminal on `fd` is gone: its other end closed, as when
/// the pane closes, where a read neither waits nor brings an event.
fn terminal_gone(fd: i32) -> bool {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd, on the stack, and no wait.
    let ready = unsafe { libc::poll(&raw mut poll, 1, 0) };
    ready > 0 && poll.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

/// How a screen that waits for a key ended.
#[derive(Debug, PartialEq)]
enum Closed {
    /// A key or a click.
    ByYou,
    /// The pane hung up or was ended, or its terminal is gone.
    Hangup,
    /// What it waited for came.
    Ready,
}

/// How often a waiting screen looks for a hangup and for what it waits for.
const LOOK: Duration = Duration::from_millis(250);

/// Waits on the terminal `tty` until a key or a click, a hangup, or
/// `ready`, taking events from `next` (an event, or none within the
/// time given), so it never spins once the terminal is gone.
fn wait_to_close(
    tty: i32,
    mut ready: impl FnMut() -> bool,
    mut next: impl FnMut(Duration) -> io::Result<Option<Event>>,
) -> Closed {
    loop {
        if HUNG.load(std::sync::atomic::Ordering::SeqCst) || terminal_gone(tty) {
            return Closed::Hangup;
        }
        if ready() {
            return Closed::Ready;
        }
        match next(LOOK) {
            Ok(Some(Event::Key(k))) if k.kind != KeyEventKind::Release => return Closed::ByYou,
            Ok(Some(Event::Mouse(m))) if matches!(m.kind, MouseEventKind::Down(_)) => {
                return Closed::ByYou;
            }
            Ok(_) => {}
            Err(_) => return Closed::Hangup,
        }
    }
}

/// The pane's next event within `within`, from crossterm.
fn term_event(within: Duration) -> io::Result<Option<Event>> {
    if event::poll(within)? {
        event::read().map(Some)
    } else {
        Ok(None)
    }
}

/// The hangup told to the view as it comes.
fn start_hangup(fd: i32, tx: Sender<In>) {
    std::thread::spawn(move || {
        let mut byte = 0u8;
        // SAFETY: a read of one byte into a local.
        let read = unsafe { libc::read(fd, (&raw mut byte).cast(), 1) };
        if read == 1 {
            let _ = tx.send(In::Hangup);
        }
    });
}

/// What came of a key or the mouse.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Same,
    /// The header drawn again.
    Redraw,
    /// The header and the page drawn again (the keys line under the
    /// header came or went).
    Repaint,
    Ask(Ask),
    /// The header and the page drawn again, and this asked of the page.
    RepaintAsk(Ask),
    /// The header drawn again, and this asked of the page.
    RedrawAsk(Ask),
    Quit,
}

/// The view's state, apart from the terminal and Chrome.
pub struct Viewer {
    pub cols: u16,
    pub rows: u16,
    /// A cell's size in device pixels.
    pub cell: (u16, u16),
    /// The header line: its buttons and the address bar.
    pub head: Header,
    /// The pointer the page's CSS gives what the mouse is over.
    pub page_pointer: Pointer,
    /// Where the mouse moved to on the page, whose cursor is asked next.
    pub hover_at: Option<(f64, f64)>,
    /// Whether the mouse is over the header, and the pointer last set.
    pub over_header: bool,
    pub pointer: Option<Pointer>,
    held: Option<MouseButton>,
    /// The link hints over the page, while they are up.
    pub hints: Option<Hints>,
    /// Whether a `g` was typed, waiting for the second of `gg`.
    g: bool,
    /// What is typed in the find field (`/`), while it is open.
    pub find: Option<String>,
    /// What was last found, for `n` and `N`.
    pub found: Option<String>,
}

/// A cell's size from the terminal's size in cells and pixels: none
/// reported is taken as 8 by 16.
pub fn cell_of(cols: u16, rows: u16, width: u16, height: u16) -> (u16, u16) {
    if cols == 0 || rows == 0 || width == 0 || height == 0 {
        return (8, 16);
    }
    ((width / cols).max(1), (height / rows).max(1))
}

impl Viewer {
    pub fn new(cols: u16, rows: u16, cell: (u16, u16), address: String) -> Viewer {
        Viewer {
            cols,
            rows,
            cell,
            head: Header::new(cols, address),
            page_pointer: Pointer::Arrow,
            hover_at: None,
            over_header: false,
            pointer: None,
            held: None,
            hints: None,
            g: false,
            find: None,
            found: None,
        }
    }

    /// Device pixels to a CSS pixel.
    pub fn scale(&self) -> f64 {
        if self.cell.0 >= 14 { 2.0 } else { 1.0 }
    }

    /// The page's rows: all but the header, as many as the placeholders
    /// can mark.
    pub fn page_rows(&self) -> u16 {
        self.rows
            .saturating_sub(1)
            .min(switchboard_ui::placeholder::MARKS.len() as u16)
    }

    pub fn page_cols(&self) -> u16 {
        self.cols
            .min(switchboard_ui::placeholder::MARKS.len() as u16)
    }

    /// The page's size for the pane as it is.
    pub fn size(&self) -> Size {
        let device = (
            u32::from(self.page_cols()) * u32::from(self.cell.0),
            u32::from(self.page_rows().max(1)) * u32::from(self.cell.1),
        );
        let scale = self.scale();
        Size {
            css: (
                (f64::from(device.0) / scale) as u32,
                (f64::from(device.1) / scale) as u32,
            ),
            scale,
            device,
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell: (u16, u16)) -> Ask {
        self.cols = cols;
        self.rows = rows;
        self.cell = cell;
        self.head.cols = cols;
        Ask::Resize(self.size())
    }

    /// What the header asked, as the view's act.
    fn act(press: Press) -> Act {
        match press {
            Press::Back => Act::Ask(Ask::Back),
            Press::Forward => Act::Ask(Ask::Forward),
            Press::Reload => Act::Ask(Ask::Reload),
            Press::Go(url) => Act::Ask(Ask::Navigate(url)),
            // The zoom arrives with the next commit; until then 100% stays.
            Press::ZoomReset => Act::Same,
            Press::Close => Act::Quit,
            Press::Redraw => Act::Redraw,
            Press::Repaint => Act::Repaint,
            Press::Same => Act::Same,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Act {
        // What was said of a copy goes with the next key.
        let said = self.hints.is_none() && self.head.note.take().is_some();
        let act = self.key_on(key);
        if !said {
            return act;
        }
        match act {
            Act::Ask(a) => Act::RedrawAsk(a),
            Act::Same => Act::Redraw,
            act => act,
        }
    }

    fn key_on(&mut self, key: KeyEvent) -> Act {
        if key.kind == KeyEventKind::Release {
            return Act::Same;
        }
        if key.code == KeyCode::Esc && key.modifiers.contains(KeyModifiers::ALT) {
            return Act::Quit;
        }
        if let Some(hints) = &mut self.hints {
            return match hints.key(key) {
                hints::Did::Narrowed => Act::Repaint,
                hints::Did::Gone => {
                    self.put_hints_away();
                    Act::Repaint
                }
                hints::Did::Click(x, y) => {
                    self.put_hints_away();
                    Act::RepaintAsk(Ask::Click { x, y })
                }
                hints::Did::Same => Act::Same,
            };
        }
        if self.find.is_some() {
            return self.find_key(key);
        }
        if key.code == KeyCode::F(6) && self.head.editing.is_none() {
            return Self::act(self.head.toggle_focus());
        }
        let was_editing = self.head.editing.is_some();
        if let Some(press) = self.head.key(key) {
            return Self::ended(was_editing, self.head.editing.is_some(), Self::act(press));
        }
        if key.code == KeyCode::Char('l') && key.modifiers == KeyModifiers::CONTROL {
            return Self::act(self.head.edit());
        }
        // What the drag chose, copied, as ⌘C does in a browser (⌘ doesn't
        // reach a terminal's programs); with nothing chosen the page gets it.
        if key.code == KeyCode::Char('c')
            && key.modifiers == KeyModifiers::CONTROL
            && let Some(k) = key_press(key)
        {
            return Act::Ask(Ask::Copy {
                or_key: k,
                typed: false,
            });
        }
        // Back and forward, as ⌘[ and ⌘] are in a browser, with Alt, since
        // ⌘ doesn't reach a terminal's programs (M-Left and M-Right move
        // between the workspace's panes).
        if key.modifiers == KeyModifiers::ALT {
            match key.code {
                KeyCode::Char(';') => return Act::Ask(Ask::Hints { or_key: None }),
                KeyCode::Char('[') => return Act::Ask(Ask::Back),
                KeyCode::Char(']') => return Act::Ask(Ask::Forward),
                _ => {}
            }
        }
        let after_g = std::mem::take(&mut self.g);
        // Vimium's keys, unless a field of the page is being typed in,
        // which the page answers, and then gets the key.
        let vim = |key: Vim, or_key: KeyPress| Act::Ask(Ask::Vim { key, or_key });
        if key.modifiers == KeyModifiers::CONTROL
            && let Some(k) = key_press(key)
        {
            match key.code {
                KeyCode::Char('d') => return vim(Vim::HalfPage(true), k),
                KeyCode::Char('u') => return vim(Vim::HalfPage(false), k),
                _ => {}
            }
        }
        if (key.modifiers - KeyModifiers::SHIFT).is_empty()
            && let Some(k) = key_press(key)
        {
            match key.code {
                // `gg` to the top: the first waits for the second.
                KeyCode::Char('g') if after_g => return vim(Vim::End(false), k),
                KeyCode::Char('g') => {
                    self.g = true;
                    return vim(Vim::Nothing, k);
                }
                KeyCode::Char('G') => return vim(Vim::End(true), k),
                KeyCode::Char('r') => return vim(Vim::Reload, k),
                KeyCode::Char('/') => return vim(Vim::Find, k),
                // The next match and the one before, once something was
                // found.
                KeyCode::Char(c @ ('n' | 'N')) if let Some(q) = self.found.clone() => {
                    return vim(Vim::Again(q, c == 'N'), k);
                }
                KeyCode::Char('H') => return vim(Vim::Back, k),
                KeyCode::Char('L') => return vim(Vim::Forward, k),
                _ => {}
            }
        }
        if key.modifiers.is_empty()
            && let Some(k) = key_press(key)
        {
            match key.code {
                KeyCode::Char('f') => return Act::Ask(Ask::Hints { or_key: Some(k) }),
                // Copied as Vim yanks, as C-c copies.
                KeyCode::Char('y') => {
                    return Act::Ask(Ask::Copy {
                        or_key: k,
                        typed: true,
                    });
                }
                // As Vimium scrolls, a short way down or up.
                KeyCode::Char('j') => return vim(Vim::By(SCROLL), k),
                KeyCode::Char('k') => return vim(Vim::By(-SCROLL), k),
                _ => {}
            }
        }
        key_press(key).map_or(Act::Same, |k| Act::Ask(Ask::Key(k)))
    }

    /// `/` reached the page: the find field opens in the address bar's
    /// place.
    pub fn open_find(&mut self) -> Act {
        self.find = Some(String::new());
        self.head.note = Some(find_note("", None));
        Act::Redraw
    }

    /// A key in the find field: typing searches as it goes, Enter keeps
    /// the match for `n` and `N`, Esc (or Backspace with nothing typed)
    /// closes it.
    fn find_key(&mut self, key: KeyEvent) -> Act {
        let Some(query) = &mut self.find else {
            return Act::Same;
        };
        let typed = match key.code {
            KeyCode::Esc => {
                self.find = None;
                self.head.note = None;
                return Act::Redraw;
            }
            KeyCode::Enter => {
                let query = self.find.take().unwrap_or_default();
                self.head.note =
                    (!query.is_empty()).then(|| format!("/{query} · n next, N previous"));
                self.found = Some(query).filter(|q| !q.is_empty());
                return Act::Redraw;
            }
            KeyCode::Backspace if query.is_empty() => {
                self.find = None;
                self.head.note = None;
                return Act::Redraw;
            }
            KeyCode::Backspace => {
                query.pop();
                query.clone()
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                query.push(c);
                query.clone()
            }
            _ => return Act::Same,
        };
        self.head.note = Some(find_note(&typed, None));
        Act::RedrawAsk(Ask::Find(typed))
    }

    /// What finding found, said in the find field while it is open, else
    /// in the address bar's place.
    pub fn found(&mut self, query: &str, found: bool, matches: usize) -> Act {
        match &self.find {
            Some(typed) if typed == query => {
                self.head.note = Some(find_note(query, Some((found, matches))));
            }
            Some(_) => return Act::Same,
            None if found => {
                self.head.note = Some(format!("/{query} · {matches} matches · n next, N previous"));
            }
            None => self.head.note = Some(format!("No matches for {query}")),
        }
        Act::Redraw
    }

    /// The labels for what the page said can be clicked, or why there are
    /// none.
    pub fn show_hints(&mut self, at: &[cdp::Clickable]) -> Act {
        self.hints = Hints::new(
            at,
            self.cell,
            self.scale(),
            self.page_cols(),
            self.page_rows(),
        );
        if self.hints.is_some() {
            self.head.note = Some(hints::NOTE.into());
        } else {
            self.head.said = Some("Nothing on the page in sight can be clicked".into());
        }
        Act::Repaint
    }

    pub fn put_hints_away(&mut self) {
        self.hints = None;
        self.head.note = None;
    }

    /// What is drawn over the page: the labels, and the address bar's
    /// keys line while it is edited.
    pub fn over(&self) -> String {
        let mut out = self
            .hints
            .as_ref()
            .map(|h| h.draw(self.page_cols()))
            .unwrap_or_default();
        if self.head.editing.is_some() {
            out.push_str(&self.header());
        }
        out
    }

    /// Text pasted: into the address bar while it is edited, else into
    /// the page, unless a button has the keys.
    pub fn paste(&mut self, text: &str) -> Act {
        if self.head.editing.is_some() {
            Self::act(self.head.paste(text))
        } else if self.head.focus.is_some() || text.is_empty() {
            Act::Same
        } else {
            Act::Ask(Ask::Paste(text.to_string()))
        }
    }

    /// An act that ended the address bar's edit draws the page again too,
    /// so its keys line goes whatever the page answers.
    fn ended(was_editing: bool, still: bool, act: Act) -> Act {
        match act {
            Act::Ask(ask) if was_editing && !still => Act::RepaintAsk(ask),
            Act::Redraw if was_editing && !still => Act::Repaint,
            act => act,
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) -> Act {
        // A click or the wheel puts the labels away, and still acts.
        let away = matches!(
            m.kind,
            MouseEventKind::Down(_) | MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
        );
        if away && self.hints.is_some() {
            self.put_hints_away();
            return match self.mouse(m) {
                Act::Ask(a) | Act::RedrawAsk(a) | Act::RepaintAsk(a) => Act::RepaintAsk(a),
                Act::Quit => Act::Quit,
                _ => Act::Repaint,
            };
        }
        let modifiers = modifiers_of(m.modifiers);
        self.over_header = m.row < self.head.rows();
        if m.row < self.head.rows() {
            let was_editing = self.head.editing.is_some();
            let act = Self::act(self.head.mouse(m));
            return Self::ended(was_editing, self.head.editing.is_some(), act);
        }
        let lit = self.head.hover.take().is_some() | std::mem::take(&mut self.head.hint_hover);
        let ended = matches!(m.kind, MouseEventKind::Down(_)) && self.head.page_clicked();
        let (col, row) = (m.column, m.row - 1);
        let (x, y) = super::click_point(col, row, self.cell, self.scale());
        let name = |b: MouseButton| match b {
            MouseButton::Left => "left",
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
        };
        let ask = match m.kind {
            MouseEventKind::Down(b) => {
                self.held = Some(b);
                Ask::Mouse {
                    kind: "mousePressed",
                    x,
                    y,
                    button: name(b),
                    modifiers,
                }
            }
            MouseEventKind::Up(b) => {
                self.held = None;
                Ask::Mouse {
                    kind: "mouseReleased",
                    x,
                    y,
                    button: name(b),
                    modifiers,
                }
            }
            MouseEventKind::Drag(b) => Ask::Mouse {
                kind: "mouseMoved",
                x,
                y,
                button: name(b),
                modifiers,
            },
            MouseEventKind::Moved => {
                self.hover_at = Some((x, y));
                Ask::Mouse {
                    kind: "mouseMoved",
                    x,
                    y,
                    button: "none",
                    modifiers,
                }
            }
            MouseEventKind::ScrollDown => Ask::Wheel { x, y, dy: 120.0 },
            MouseEventKind::ScrollUp => Ask::Wheel { x, y, dy: -120.0 },
            _ => return if lit { Act::Redraw } else { Act::Same },
        };
        if ended {
            // The keys line goes, and the click still reaches the page.
            return Act::RepaintAsk(ask);
        }
        if lit {
            // The button the mouse left goes dark as the page gets it.
            return Act::RedrawAsk(ask);
        }
        Act::Ask(ask)
    }

    /// The header as it is drawn.
    pub fn header(&self) -> String {
        self.head.draw()
    }

    /// The page's cells as kitty's placeholders for image `id`, or what was
    /// said where nothing can be drawn yet.
    pub fn body(&self, id: u32) -> String {
        let mut out = String::from("\x1b[0m");
        let (r, g, b) = ((id >> 16) & 0xff, (id >> 8) & 0xff, id & 0xff);
        for row in 0..self.page_rows() {
            out.push_str(&format!("\x1b[{};1H\x1b[38;2;{r};{g};{b}m", row + 2));
            for col in 0..self.page_cols() {
                out.push_str(&switchboard_ui::placeholder::placeholder(row, col));
            }
        }
        out.push_str("\x1b[0m");
        out
    }
}

/// Chrome's modifiers: Alt 1, Ctrl 2, Meta 4, Shift 8.
fn modifiers_of(m: KeyModifiers) -> u32 {
    let mut n = 0;
    if m.contains(KeyModifiers::ALT) {
        n |= 1;
    }
    if m.contains(KeyModifiers::CONTROL) {
        n |= 2;
    }
    if m.contains(KeyModifiers::SUPER) || m.contains(KeyModifiers::META) {
        n |= 4;
    }
    if m.contains(KeyModifiers::SHIFT) {
        n |= 8;
    }
    n
}

/// A key as Chrome takes it, or none for one it has no use for.
pub fn key_press(key: KeyEvent) -> Option<KeyPress> {
    let modifiers = modifiers_of(key.modifiers);
    let named = |key: &str, code: &str, vk: u32, text: Option<&str>| KeyPress {
        key: key.into(),
        code: code.into(),
        text: text.map(str::to_string),
        vk,
        modifiers,
    };
    Some(match key.code {
        KeyCode::Char(c) => {
            let plain = modifiers & 0b0111 == 0;
            let vk = if c.is_ascii_alphanumeric() {
                u32::from(c.to_ascii_uppercase())
            } else if c == ' ' {
                32
            } else {
                0
            };
            let code = if c.is_ascii_alphabetic() {
                format!("Key{}", c.to_ascii_uppercase())
            } else if c.is_ascii_digit() {
                format!("Digit{c}")
            } else if c == ' ' {
                "Space".into()
            } else {
                String::new()
            };
            KeyPress {
                key: c.to_string(),
                code,
                text: plain.then(|| c.to_string()),
                vk,
                modifiers,
            }
        }
        KeyCode::Enter => named("Enter", "Enter", 13, Some("\r")),
        KeyCode::Tab => named("Tab", "Tab", 9, None),
        KeyCode::BackTab => KeyPress {
            modifiers: modifiers | 8,
            ..named("Tab", "Tab", 9, None)
        },
        KeyCode::Backspace => named("Backspace", "Backspace", 8, None),
        KeyCode::Esc => named("Escape", "Escape", 27, None),
        KeyCode::Delete => named("Delete", "Delete", 46, None),
        KeyCode::Left => named("ArrowLeft", "ArrowLeft", 37, None),
        KeyCode::Up => named("ArrowUp", "ArrowUp", 38, None),
        KeyCode::Right => named("ArrowRight", "ArrowRight", 39, None),
        KeyCode::Down => named("ArrowDown", "ArrowDown", 40, None),
        KeyCode::Home => named("Home", "Home", 36, None),
        KeyCode::End => named("End", "End", 35, None),
        KeyCode::PageUp => named("PageUp", "PageUp", 33, None),
        KeyCode::PageDown => named("PageDown", "PageDown", 34, None),
        _ => return None,
    })
}

/// The terminal as the view wants it while it runs, put back however it
/// ends: the mouse reported with its moves, for the buttons to light, and
/// keys told apart (kitty's `>1u`), so M-Esc arrives as itself rather than
/// as two Escapes.
struct Screen;

impl Screen {
    fn enter() -> io::Result<Screen> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1003h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[>1u")?;
        out.flush()?;
        Ok(Screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(
            b"\x1b[<u\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[0m\x1b[?25h\x1b[?1049l",
        );
        let _ = out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// The pane's size in cells and a cell's in pixels, as the PTY says.
fn pane_size() -> (u16, u16, (u16, u16)) {
    match terminal::window_size() {
        Ok(w) => (
            w.columns,
            w.rows,
            cell_of(w.columns, w.rows, w.width, w.height),
        ),
        Err(_) => {
            let (c, r) = terminal::size().unwrap_or((80, 24));
            (c, r, (8, 16))
        }
    }
}

/// The mouse pointer over the view, as the pane's option the workspace
/// shows over it (`ui::pointer::PANE_OPTION`): the header's, or the one
/// the page's CSS gives what the mouse is over. Set only as it changes.
fn point(viewer: &mut Viewer) {
    let shape = if viewer.over_header {
        viewer.head.pointer()
    } else {
        viewer.page_pointer
    };
    if viewer.pointer == Some(shape) {
        return;
    }
    viewer.pointer = Some(shape);
    if let Ok(pane) = std::env::var("SWITCHBOARD_PANE") {
        let _ = crate::mux::socket::ask(&[
            "set",
            "-t",
            &pane,
            crate::ui::pointer::PANE_OPTION,
            shape.name(),
        ]);
    }
}

/// Keeps an address the page went to as the tab's page, `tabs`, when the
/// view may open it (`cdp` counted its request as it was made): said on the
/// frames' connection with the native clients' moves taken so far, so the
/// server drops one a later move overtook, or, with none open or a server
/// from before it took them, set as the option it is.
fn went_to(address: &str, tabs: &mut String, moves: u64, frames: &mut Frames) {
    if let Ok(ok) = super::check_address(address)
        && (frames.went(&ok, moves)
            || crate::mux::socket::ask(&["set", super::TAB_BROWSE, &ok]).is_ok())
    {
        *tabs = ok;
    }
}

/// Shows what went wrong in the pane until a key or a click, for a view
/// that couldn't start.
fn say_and_wait(words: &str) -> ExitCode {
    let Ok(_screen) = Screen::enter() else {
        eprintln!("switchboard browse-view: {words}");
        return ExitCode::FAILURE;
    };
    let mut out = io::stdout();
    let _ = write!(
        out,
        "\x1b[2J\x1b[2;3H\x1b[38;5;203m{words}\x1b[0m\x1b[4;3H\x1b[38;5;244mA key or a click closes this\x1b[0m"
    );
    let _ = out.flush();
    catch_signals();
    wait_to_close(libc::STDIN_FILENO, || false, term_event);
    ExitCode::FAILURE
}

/// Waits, saying why, for a terminal that shows pictures, as after a
/// restart no client has attached to yet: true once one has, or once
/// `resting` says a native client draws the page itself, false when a key or
/// a click closes the view first.
fn wait_for_graphics(mut resting: impl FnMut() -> bool) -> bool {
    let Ok(_screen) = Screen::enter() else {
        return false;
    };
    let mut out = io::stdout();
    let _ = write!(
        out,
        "\x1b[2J\x1b[2;3H\x1b[38;5;203mThe browser view draws the page as a picture, which this terminal doesn't show (kitty's graphics or sixel are needed)\x1b[0m\x1b[4;3H\x1b[38;5;244mIt opens once one attaches; a key or a click closes this\x1b[0m"
    );
    let _ = out.flush();
    catch_signals();
    // The workspace asked once a second, as it answers over its socket.
    let mut asked = Instant::now();
    let attached = || {
        if resting() {
            return true;
        }
        if asked.elapsed() < Duration::from_secs(1) {
            return false;
        }
        asked = Instant::now();
        graphics::apps_draw()
    };
    wait_to_close(libc::STDIN_FILENO, attached, term_event) == Closed::Ready
}

/// What the view says once Chrome's connection has closed.
const LOST: &str = "Chrome stopped answering: reloading starts it again, and M-Esc closes the view";

/// Runs the view on this terminal until it is closed, on the page the
/// tab's `@tab_browse` names.
pub fn run() -> ExitCode {
    if !crate::settings::is_on(crate::settings::Key::BROWSER_VIEW) {
        return say_and_wait(super::OFF);
    }
    // Marked before anything waits, so another view replaces it, and one
    // Chrome stays the rule, while it waits for a terminal (after a restart).
    crate::notes::app::mark_pane(super::serve::BROWSE_VIEW, true);
    let said = crate::mux::socket::ask_ok(&["show", super::TAB_BROWSE]).unwrap_or_default();
    let address = match said.trim() {
        super::BLANK => super::BLANK.to_string(),
        said => match super::check_address(said) {
            Ok(a) => a,
            Err(e) => return say_and_wait(&e),
        },
    };
    let (cols, rows, cell) = pane_size();
    let mut viewer = Viewer::new(cols, rows, cell, address.clone());
    // A blank page opens with its address bar edited, for where to go.
    if address == super::BLANK {
        viewer.head.edit();
    }
    let (tx, rx) = channel::<In>();
    let heard: std::sync::Arc<dyn Fn(Heard) + Send + Sync> = {
        let tx = tx.clone();
        std::sync::Arc::new(move |h| {
            let _ = tx.send(In::Frames(h));
        })
    };
    // Two images the cells show in turn (`super::frames`). Neither is
    // deleted until the view closes, since the cells reach the terminal
    // after the frame does.
    let ids = [
        crate::views::pictures::id_for(std::process::id(), "browser"),
        crate::views::pictures::id_for(std::process::id(), "browser-next"),
    ];
    let pane = std::env::var("SWITCHBOARD_PANE").unwrap_or_default();
    let mut frames = Frames::new(pane, ids, heard);
    // Whether Chrome is to be closed is said as the connection opens, so
    // it isn't started for nothing; a server that says nothing in a moment
    // is one from before it did.
    frames.open();
    let first = rx.recv_timeout(Duration::from_millis(500));
    let mut resting = matches!(first, Ok(In::Frames(Heard::View(ToView::Rest))));
    frames.paused = matches!(first, Ok(In::Frames(Heard::View(ToView::Pause))));
    // A page a native client draws needs neither a terminal that shows
    // pictures nor Chrome. What else is said while waiting for one is taken
    // once the view is up.
    let mut later = std::collections::VecDeque::new();
    if !resting && !graphics::apps_draw() {
        let told = || {
            for said in rx.try_iter() {
                match said {
                    In::Frames(Heard::View(ToView::Rest)) => resting = true,
                    In::Frames(Heard::View(said @ (ToView::Wake | ToView::Pause))) => {
                        (resting, frames.paused) = (false, said == ToView::Pause);
                    }
                    other => later.push_back(other),
                }
            }
            resting
        };
        if !wait_for_graphics(told) {
            return ExitCode::FAILURE;
        }
    }
    let (cols, rows, cell) = pane_size();
    viewer.resize(cols, rows, cell);
    let hangup = catch_hangup();
    // The terminal taken first, so Ctrl-C while Chrome starts is a key
    // rather than a signal that would leave Chrome holding the profile.
    let screen = match Screen::enter() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("switchboard: can't take the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The tab's page as the server has it, and whether the page is there
    // because a native client led it: where Chrome lands then (a sign-in its
    // own profile is sent to) is no move of yours, which would take the
    // native client there too, until you use the page here.
    let mut tabs = address.clone();
    let mut led = false;
    // The last of the native clients' moves taken.
    let mut moves = 0;
    // Whether Chrome is to be open: one that is and didn't start is tried
    // again as the page is next moved or reloaded.
    let mut awake = !resting;
    let mut page = Chrome::closed(tx.clone(), !frames.paused);
    if resting {
        frames.rest(true);
        viewer.head.said = None;
    } else {
        page.start(address, viewer.size());
    }
    crate::notes::app::mark_pane("@allow_passthrough", true);
    if let Some(fd) = hangup {
        start_hangup(fd, tx.clone());
    }
    start_input(tx);
    let mut hung = false;
    let draw_all = |v: &Viewer, id: u32| {
        let mut out = io::stdout().lock();
        let _ = out.write_all(b"\x1b[2J");
        let _ = out.write_all(v.body(id).as_bytes());
        let _ = out.write_all(v.over().as_bytes());
        let _ = out.write_all(v.header().as_bytes());
        let _ = out.flush();
    };
    draw_all(&viewer, ids[frames.shown]);

    // Whether frames come at half size, as you scroll, and when you last
    // did: once SETTLE has passed, a sharp frame is asked for. An animation
    // alone keeps its frames sharp.
    let mut rough = false;
    let mut last_move = Instant::now();
    loop {
        // A frame's turn, and the sharp frames' once you stop scrolling,
        // whichever is sooner.
        let settle = rough.then(|| last_move + SETTLE);
        let wake = match (frames.due(), settle) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // What came while a frame was being folded in is taken first,
        // without waiting.
        let got = if !later.is_empty() {
            None
        } else {
            match wake {
                Some(wake) => match rx.recv_timeout(wake.saturating_duration_since(Instant::now()))
                {
                    Ok(got) => Some(got),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(got) => Some(got),
                    Err(_) => break,
                },
            }
        };
        // The frames already come take their turn together, the newest
        // kept, so a frame newer than the one sent never waits behind it.
        // Everything already queued, other updates among them, kept in
        // order but for the frames.
        later.extend(got);
        while let Ok(more) = rx.try_recv() {
            later.push_back(more);
        }
        let mut rest = std::collections::VecDeque::with_capacity(later.len());
        for item in later.drain(..) {
            match item {
                In::Page(nth, _) if nth != page.nth => {}
                In::Page(_, Update::Frame(jpeg)) => frames.take(jpeg),
                other => rest.push_back(other),
            }
        }
        later = rest;
        // Whether or not a frame waits, since a page that keeps changing
        // (a spinner) always has one.
        if rough && Instant::now() >= last_move + SETTLE {
            rough = false;
            page.ask(Ask::Sharp(true));
        }
        let mut out = io::stdout().lock();
        let switched = frames.tick(viewer.page_cols(), viewer.page_rows(), &mut out);
        drop(out);
        if let Some(to) = switched {
            show(&mut viewer, ids[to]);
        }
        let Some(got) = later.pop_front() else {
            continue;
        };
        let act = match got {
            In::Page(nth, _) if nth != page.nth => Act::Same,
            In::Frames(Heard::View(ToView::Rest)) => {
                awake = false;
                if page.open {
                    page.close();
                    frames.rest(true);
                    rough = false;
                }
                viewer.head.said = None;
                Act::Redraw
            }
            In::Frames(Heard::View(said @ (ToView::Wake | ToView::Pause))) => {
                frames.paused = said == ToView::Pause;
                page.shown = !frames.paused;
                page.ask(Ask::Shown(page.shown));
                // One that didn't start, or ended, stays as it says.
                if !awake && !page.open && !frames.paused {
                    frames.rest(false);
                    led = true;
                    page.start(tabs.clone(), viewer.size());
                }
                awake |= !frames.paused;
                Act::Same
            }
            In::Unstarted(nth, _) if nth != page.nth => Act::Same,
            In::Unstarted(_, why) => {
                page.open = false;
                frames.rest(true);
                viewer.head.said = Some(why);
                Act::Redraw
            }
            In::Frames(Heard::View(ToView::At(to))) if to == tabs => {
                (moves, frames.counts) = (0, true);
                Act::Same
            }
            In::Frames(Heard::View(said @ (ToView::Go(..) | ToView::At(_)))) => {
                let to = match said {
                    ToView::Go(to, nth) => {
                        moves = nth;
                        to
                    }
                    ToView::At(to) => {
                        (moves, frames.counts) = (0, true);
                        to
                    }
                    ToView::Rest | ToView::Pause | ToView::Wake => continue,
                };
                viewer.put_hints_away();
                viewer.head.address = to.clone();
                viewer.head.said = None;
                tabs = to.clone();
                led = true;
                if awake && !page.open {
                    frames.rest(false);
                    page.start(to, viewer.size());
                } else {
                    page.ask(Ask::Navigate(to));
                }
                Act::Redraw
            }
            In::Frames(heard) => {
                if let Some(to) = frames.heard(heard) {
                    show(&mut viewer, ids[to]);
                }
                Act::Same
            }
            In::Term(Event::Key(k)) => viewer.key(k),
            In::Term(Event::Mouse(m)) => {
                let act = viewer.mouse(m);
                if let Some((x, y)) = viewer.hover_at.take() {
                    page.ask(Ask::Hover { x, y });
                }
                point(&mut viewer);
                act
            }
            In::Term(Event::Resize(..)) => {
                let (c, r, cell) = pane_size();
                viewer.put_hints_away();
                let ask = viewer.resize(c, r, cell);
                draw_all(&viewer, ids[frames.shown]);
                Act::Ask(ask)
            }
            In::Term(Event::Paste(text)) => viewer.paste(&text),
            In::Hangup => {
                hung = true;
                Act::Quit
            }

            In::Term(_) => Act::Same,
            In::Page(_, Update::Frame(..)) => Act::Same,
            In::Page(_, Update::Title(t)) => {
                viewer.head.title = t;
                Act::Redraw
            }
            In::Page(_, Update::Hints(at)) => viewer.show_hints(&at),
            In::Page(_, Update::Find) => viewer.open_find(),
            In::Page(
                _,
                Update::Found {
                    query,
                    found,
                    matches,
                },
            ) => viewer.found(&query, found, matches),
            In::Page(_, Update::Chosen(text)) => {
                viewer.head.note = Some(match crate::platform::copy(&text) {
                    Ok(()) => format!("Copied {} characters", text.chars().count()),
                    Err(e) => format!("Couldn't copy: {e:#}"),
                });
                Act::Redraw
            }
            In::Page(_, Update::Address(a)) => {
                if !led {
                    went_to(&a, &mut tabs, moves, &mut frames);
                }
                viewer.put_hints_away();
                viewer.head.address = a;
                viewer.head.said = None;
                Act::Redraw
            }
            In::Page(_, Update::History { back, forward }) => {
                viewer.head.history = (back, forward);
                Act::Redraw
            }
            In::Page(_, Update::Cursor(c)) => {
                viewer.page_pointer = Pointer::named(&c).unwrap_or(Pointer::Arrow);
                point(&mut viewer);
                Act::Same
            }
            In::Page(_, Update::Loaded) => {
                if viewer.head.said.as_deref() == Some("Loading…") {
                    viewer.head.said = None;
                }
                Act::Redraw
            }
            In::Page(_, Update::Failed(e)) => {
                viewer.head.said = Some(e);
                Act::Redraw
            }
            // The page is left as it was drawn, with why, until you reload
            // it, go elsewhere or close the view, and the tab keeps its
            // address for the next one.
            In::Page(_, Update::Gone) => {
                page.open = false;
                frames.rest(true);
                // What went wrong before it had a page stays said.
                if viewer.head.drawn
                    || matches!(viewer.head.said.as_deref(), None | Some("Loading…"))
                {
                    viewer.head.said = Some(LOST.into());
                }
                Act::Redraw
            }
        };
        // With Chrome closed the address alone moves, for when it starts,
        // which is now when it is to be open.
        if let Act::Ask(ask) | Act::RedrawAsk(ask) | Act::RepaintAsk(ask) = &act
            && (matches!(ask, Ask::Navigate(_)) || reloads(ask))
            && !page.open
        {
            if let Ask::Navigate(to) = ask {
                viewer.head.address = to.clone();
                viewer.head.said = None;
                went_to(to, &mut tabs, moves, &mut frames);
            }
            if awake {
                viewer.head.said = None;
                frames.rest(false);
                page.start(viewer.head.address.clone(), viewer.size());
            }
        }
        if let Act::Ask(a) | Act::RedrawAsk(a) | Act::RepaintAsk(a) = &act
            && leads(a)
        {
            led = false;
        }
        if let Act::Ask(a) | Act::RedrawAsk(a) | Act::RepaintAsk(a) = &act
            && page.open
            && scrolls(a)
        {
            last_move = Instant::now();
            if !rough {
                rough = true;
                page.ask(Ask::Sharp(false));
            }
        }
        match act {
            Act::Quit => break,
            Act::Redraw => {
                let mut out = io::stdout().lock();
                let _ = out.write_all(viewer.header().as_bytes());
                let _ = out.flush();
            }
            Act::Repaint => draw_all(&viewer, ids[frames.shown]),
            Act::RepaintAsk(ask) => {
                draw_all(&viewer, ids[frames.shown]);
                page.ask(ask);
            }
            Act::RedrawAsk(ask) => {
                let mut out = io::stdout().lock();
                let _ = out.write_all(viewer.header().as_bytes());
                let _ = out.flush();
                drop(out);
                page.ask(ask);
            }
            Act::Ask(ask) => page.ask(ask),
            Act::Same => {}
        }
    }
    // The view's page closed, and Chrome with the last view's, before the
    // view ends.
    // Hung up, the pane may be starting another view in its place.
    page.ask(Ask::Close { grace: hung });
    page.wait_closed();
    // Hung up, the pane and maybe the workspace are gone, and the tab keeps
    // its page for the next view.
    if hung {
        return ExitCode::SUCCESS;
    }
    if let Ok(pane) = std::env::var("SWITCHBOARD_PANE") {
        let _ =
            crate::mux::socket::ask(&["set", "-t", &pane, "-u", crate::ui::pointer::PANE_OPTION]);
    }
    let mut out = io::stdout().lock();
    for id in ids {
        let _ = out.write_all(&graphics::delete_placed(id));
    }
    let _ = out.flush();
    drop(out);
    crate::notes::app::mark_pane("@allow_passthrough", false);
    // Closed by you (the loop's one way out): the tab's page goes with it.
    let _ = crate::mux::socket::ask(&["set", "-u", super::TAB_BROWSE]);
    drop(screen);
    ExitCode::SUCCESS
}

/// This computer's Chrome started for the views, or found running.
fn launch(size: Size) -> Result<cdp::Launched, String> {
    let chrome = cdp::find_chrome().ok_or(cdp::NEEDS_CHROME)?;
    cdp::launch(&chrome, &super::profile_dir(), size.css, size.scale)
}

/// The view's page in Chrome, which may be closed and started again.
struct Chrome {
    tx: Sender<In>,
    /// Counts the times it was started.
    nth: u32,
    open: bool,
    /// Whether the page is drawn once it has loaded, asked again as it starts.
    shown: bool,
    asks: UnboundedSender<Ask>,
    /// The last page's thread.
    task: Option<JoinHandle<()>>,
    /// Whether that thread is still starting Chrome.
    starting: Arc<AtomicBool>,
}

impl Chrome {
    fn closed(tx: Sender<In>, shown: bool) -> Chrome {
        Chrome {
            tx,
            nth: 0,
            open: false,
            shown,
            asks: tokio::sync::mpsc::unbounded_channel().0,
            task: None,
            starting: Arc::default(),
        }
    }

    /// Asks the page something; nothing while it is closed.
    fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// Starts Chrome, or finds it running, and opens the page, on the page's
    /// thread, once the last page has closed; why it couldn't be is said in
    /// the header, the view still hearing the server.
    fn start(&mut self, address: String, size: Size) {
        let before = self.task.take();
        let start = move || {
            if let Some(before) = before {
                let _ = before.join();
                cdp::wait_closed(&super::profile_dir());
            }
            launch(size)
        };
        self.run(start, address, size);
    }

    /// The page driven on a runtime of its own in the Chrome `launch`
    /// gives, its updates sent to the view.
    fn run(
        &mut self,
        launch: impl FnOnce() -> Result<cdp::Launched, String> + Send + 'static,
        address: String,
        size: Size,
    ) {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel::<Ask>();
        self.asks = asks;
        self.ask(Ask::Shown(self.shown));
        self.nth += 1;
        self.open = true;
        let (nth, tx) = (self.nth, self.tx.clone());
        let starting = Arc::new(AtomicBool::new(true));
        self.starting = starting.clone();
        self.task = Some(std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Couldn't start the view's runtime".to_string());
            let launched = launch();
            starting.store(false, Ordering::Relaxed);
            match launched.and_then(|l| Ok((l, rt?))) {
                Ok((l, rt)) => {
                    rt.block_on(cdp::drive(l.ws, l.launched, address, size, asked, |u| {
                        let _ = tx.send(In::Page(nth, u));
                    }));
                }
                Err(e) => {
                    let _ = tx.send(In::Unstarted(nth, e));
                }
            }
        }));
    }

    /// Closes the page, and Chrome with the last view's; nothing more is
    /// heard from it.
    fn close(&mut self) {
        self.ask(Ask::Close { grace: false });
        self.open = false;
        self.nth += 1;
    }

    /// Waits for the page asked to close to have, 2 seconds at most once
    /// Chrome has started, since one left as it starts would hold the
    /// profile, and as long as a start may take at most.
    fn wait_closed(&self) {
        let now = Instant::now();
        let (mut until, last) = (now + Duration::from_secs(2), now + cdp::START_TIMEOUT);
        while self.task.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
            if self.starting.load(Ordering::Relaxed) {
                until = (Instant::now() + Duration::from_secs(2)).min(last);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The terminal's input read on a thread of its own.
fn start_input(tx: Sender<In>) {
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if tx.send(In::Term(e)).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::header::Button;

    /// A pseudo-terminal's two ends: the one the view reads, and the other.
    fn pty() -> (i32, i32) {
        let (mut main, mut other) = (-1, -1);
        // SAFETY: openpty fills the two descriptors, no name, termios or size.
        let made = unsafe {
            libc::openpty(
                &raw mut main,
                &raw mut other,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(made, 0, "openpty");
        // Not held open by a Chrome another test starts meanwhile.
        for fd in [main, other] {
            // SAFETY: a flag set on a descriptor just made.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        (other, main)
    }

    #[test]
    fn the_wait_ends_once_the_terminal_closes() {
        let (tty, other) = pty();
        let start = Instant::now();
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            // SAFETY: the descriptor openpty made, closed once.
            unsafe { libc::close(other) };
        });
        let mut reads = 0;
        // A closed terminal's read: no event, and no wait.
        let said = wait_to_close(
            tty,
            || false,
            |_| {
                reads += 1;
                std::thread::sleep(Duration::from_millis(5));
                Ok(None)
            },
        );
        closer.join().unwrap();
        // SAFETY: the descriptor openpty made, closed once.
        unsafe { libc::close(tty) };
        assert_eq!(said, Closed::Hangup);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
        assert!(reads > 0);
    }

    #[test]
    fn a_key_or_a_click_still_closes_the_wait() {
        let (tty, other) = pty();
        let events = [
            Event::Key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
            Event::Mouse(click(3, 3)),
        ];
        for e in events {
            let mut e = Some(e);
            let said = wait_to_close(tty, || false, |_| Ok(e.take()));
            assert_eq!(said, Closed::ByYou);
        }
        let said = wait_to_close(tty, || true, |_| Ok(None));
        assert_eq!(said, Closed::Ready);
        // SAFETY: the descriptors openpty made, each closed once.
        unsafe {
            libc::close(tty);
            libc::close(other);
        }
    }

    fn key(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn the_page_is_sized_to_the_cells_below_the_header_in_pixels() {
        let v = Viewer::new(80, 41, (16, 32), "https://example.com/".into());
        let s = v.size();
        assert_eq!(s.device, (1280, 1280));
        assert_eq!(s.scale, 2.0);
        assert_eq!(s.css, (640, 640));
        let v = Viewer::new(80, 25, (8, 16), "https://example.com/".into());
        assert_eq!(v.size().css, (640, 384));
        assert_eq!(cell_of(80, 24, 0, 0), (8, 16));
        assert_eq!(cell_of(80, 24, 1280, 768), (16, 32));
    }

    #[test]
    fn a_click_on_the_page_reaches_it_in_css_pixels_and_one_on_the_header_presses_a_button() {
        let mut v = Viewer::new(80, 41, (16, 32), "https://example.com/".into());
        assert_eq!(
            v.mouse(click(3, 1)),
            Act::Ask(Ask::Mouse {
                kind: "mousePressed",
                x: 28.0,
                y: 8.0,
                button: "left",
                modifiers: 0,
            })
        );
        assert_eq!(v.mouse(click(1, 0)), Act::Ask(Ask::Back));
        assert_eq!(v.mouse(click(3, 0)), Act::Ask(Ask::Forward));
        assert_eq!(v.mouse(click(5, 0)), Act::Ask(Ask::Reload));
        assert_eq!(v.mouse(click(78, 0)), Act::Quit);
        assert_eq!(
            v.mouse(click(30, 0)),
            Act::Repaint,
            "a click on the address edits it"
        );
        assert!(v.head.editing.is_some());
        let fresh = |v: &Viewer| v.head.editing.as_ref().is_some_and(|t| t.fresh);
        assert!(fresh(&v), "the first click chooses the whole address");
        v.key(key(KeyCode::F(6), KeyModifiers::NONE));
        assert!(fresh(&v), "a key the field ignores keeps it chosen");
        assert_eq!(v.mouse(click(30, 0)), Act::Redraw);
        assert!(
            !fresh(&v),
            "a click in the edited address places the cursor"
        );
        assert_eq!(
            v.mouse(click(74, 0)),
            Act::RepaintAsk(Ask::Navigate("https://example.com/".into())),
            "a click on what Enter does does it"
        );
    }

    #[test]
    fn vimiums_keys_ask_the_page_first() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/".into());
        let mut ask = |c: char, m: KeyModifiers| match v.key(key(KeyCode::Char(c), m)) {
            Act::Ask(Ask::Vim { key, .. }) => Some(key),
            _ => None,
        };
        assert_eq!(ask('r', KeyModifiers::NONE), Some(Vim::Reload));
        assert_eq!(ask('d', KeyModifiers::CONTROL), Some(Vim::HalfPage(true)));
        assert_eq!(ask('u', KeyModifiers::CONTROL), Some(Vim::HalfPage(false)));
        assert_eq!(ask('G', KeyModifiers::SHIFT), Some(Vim::End(true)));
        assert_eq!(ask('H', KeyModifiers::SHIFT), Some(Vim::Back));
        assert_eq!(ask('L', KeyModifiers::SHIFT), Some(Vim::Forward));
        // `gg`: the first waits, another key between starts it again.
        assert_eq!(ask('g', KeyModifiers::NONE), Some(Vim::Nothing));
        assert_eq!(ask('g', KeyModifiers::NONE), Some(Vim::End(false)));
        assert_eq!(ask('g', KeyModifiers::NONE), Some(Vim::Nothing));
        assert_eq!(ask('j', KeyModifiers::NONE), Some(Vim::By(SCROLL)));
        assert_eq!(ask('g', KeyModifiers::NONE), Some(Vim::Nothing));
    }

    #[test]
    fn slash_finds_as_you_type_and_n_goes_on() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/".into());
        let plain = |c| key(KeyCode::Char(c), KeyModifiers::NONE);
        assert!(matches!(
            v.key(plain('/')),
            Act::Ask(Ask::Vim { key: Vim::Find, .. })
        ));
        // n types itself until something is found.
        assert!(matches!(v.key(plain('n')), Act::Ask(Ask::Key(_))));
        v.open_find();
        assert_eq!(v.key(plain('h')), Act::RedrawAsk(Ask::Find("h".into())));
        assert_eq!(v.key(plain('i')), Act::RedrawAsk(Ask::Find("hi".into())));
        v.found("hi", true, 3);
        assert_eq!(v.head.note.as_deref(), Some("/hi▏ 3 matches"));
        assert_eq!(v.key(key(KeyCode::Enter, KeyModifiers::NONE)), Act::Redraw);
        assert_eq!(v.find, None);
        assert!(matches!(
            v.key(plain('n')),
            Act::RedrawAsk(Ask::Vim { key: Vim::Again(q, false), .. }) if q == "hi"
        ));
        assert!(matches!(
            v.key(key(KeyCode::Char('N'), KeyModifiers::SHIFT)),
            Act::Ask(Ask::Vim {
                key: Vim::Again(_, true),
                ..
            })
        ));
        v.open_find();
        assert_eq!(v.key(key(KeyCode::Esc, KeyModifiers::NONE)), Act::Redraw);
        assert_eq!(v.head.note, None);
    }

    #[test]
    fn scrolling_and_dragging_move_the_page_and_a_hover_doesnt() {
        assert!(scrolls(&Ask::Wheel {
            x: 1.0,
            y: 1.0,
            dy: 120.0
        }));
        let mouse = |button| Ask::Mouse {
            kind: "mouseMoved",
            x: 1.0,
            y: 1.0,
            button,
            modifiers: 0,
        };
        assert!(scrolls(&mouse("left")));
        assert!(!scrolls(&mouse("none")));
        assert!(!scrolls(&Ask::Reload));
    }

    #[test]
    fn f_j_and_k_ask_the_page_first_and_m_semicolon_labels_at_once() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/".into());
        let ask = |v: &mut Viewer, c: char, m: KeyModifiers| v.key(key(KeyCode::Char(c), m));
        assert!(matches!(
            ask(&mut v, 'j', KeyModifiers::NONE),
            Act::Ask(Ask::Vim { key: Vim::By(dy), or_key }) if dy > 0.0 && or_key.text.as_deref() == Some("j")
        ));
        assert!(matches!(
            ask(&mut v, 'k', KeyModifiers::NONE),
            Act::Ask(Ask::Vim { key: Vim::By(dy), .. }) if dy < 0.0
        ));
        assert!(matches!(
            ask(&mut v, 'f', KeyModifiers::NONE),
            Act::Ask(Ask::Hints { or_key: Some(_) })
        ));
        assert_eq!(
            ask(&mut v, ';', KeyModifiers::ALT),
            Act::Ask(Ask::Hints { or_key: None })
        );
        assert!(matches!(
            ask(&mut v, 'c', KeyModifiers::CONTROL),
            Act::Ask(Ask::Copy { or_key, typed: false }) if or_key.modifiers == 2
        ));
        assert!(matches!(
            ask(&mut v, 'y', KeyModifiers::NONE),
            Act::Ask(Ask::Copy { typed: true, .. })
        ));
        // What was said of the copy goes with the next key.
        v.head.note = Some("Copied 3 characters".into());
        assert!(matches!(
            ask(&mut v, 'a', KeyModifiers::NONE),
            Act::RedrawAsk(Ask::Key(_))
        ));
        assert_eq!(v.head.note, None);
        // A capital J is the page's.
        assert!(matches!(
            ask(&mut v, 'J', KeyModifiers::SHIFT),
            Act::Ask(Ask::Key(_))
        ));
    }

    #[test]
    fn keys_go_to_the_page_but_m_esc_closes_and_f6_reaches_the_buttons() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/".into());
        let Act::Ask(Ask::Key(k)) = v.key(key(KeyCode::Char('a'), KeyModifiers::NONE)) else {
            panic!("a typed key goes to the page");
        };
        assert_eq!(k.text.as_deref(), Some("a"));
        assert!(matches!(
            v.key(key(KeyCode::Tab, KeyModifiers::NONE)),
            Act::Ask(Ask::Key(_))
        ));
        assert_eq!(v.key(key(KeyCode::Esc, KeyModifiers::ALT)), Act::Quit);
        assert_eq!(
            v.key(key(KeyCode::Char('['), KeyModifiers::ALT)),
            Act::Ask(Ask::Back)
        );
        assert_eq!(
            v.key(key(KeyCode::Char(']'), KeyModifiers::ALT)),
            Act::Ask(Ask::Forward)
        );

        assert_eq!(v.key(key(KeyCode::F(6), KeyModifiers::NONE)), Act::Redraw);
        assert_eq!(v.head.focus, Some(Button::Back));
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(v.head.focus, Some(Button::Forward));
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(
            v.key(key(KeyCode::Enter, KeyModifiers::NONE)),
            Act::Ask(Ask::Reload)
        );
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(v.head.focus, Some(Button::Address));
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(
            v.head.focus,
            Some(Button::Close),
            "the zoom chip is passed over at 100%"
        );
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(v.head.focus, None, "Tab past × goes back to the page");
    }

    #[test]
    fn c_l_edits_the_address_and_enter_goes_or_searches() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/".into());
        v.head.search = super::super::address::DUCKDUCKGO.into();
        assert_eq!(
            v.key(key(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            Act::Repaint
        );
        assert_eq!(v.head.rows(), 2, "its keys line comes under the header");
        for c in "rust docs".chars() {
            v.key(key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(v.header().contains("search DuckDuckGo"));
        assert_eq!(
            v.key(key(KeyCode::Enter, KeyModifiers::NONE)),
            Act::RepaintAsk(Ask::Navigate("https://duckduckgo.com/?q=rust+docs".into())),
            "what is typed replaces the address, and the keys line goes"
        );
        assert!(v.head.editing.is_none());

        v.key(key(KeyCode::Char('l'), KeyModifiers::CONTROL));
        v.paste("file:///etc/passwd");
        assert_eq!(v.key(key(KeyCode::Enter, KeyModifiers::NONE)), Act::Redraw);
        assert!(
            v.head.refused.is_some(),
            "a refused address is said, not searched"
        );
        assert_eq!(
            v.key(key(KeyCode::Esc, KeyModifiers::NONE)),
            Act::Redraw,
            "Esc goes to Normal mode"
        );
        assert_eq!(v.head.editing.as_ref().map(|t| t.mode()), Some("NORMAL"));
        assert_eq!(v.key(key(KeyCode::Esc, KeyModifiers::NONE)), Act::Repaint);
        assert!(v.head.editing.is_none(), "and Esc there back to the page");
    }

    #[test]
    fn a_ctrl_key_reaches_the_page_with_no_text() {
        let k = key_press(key(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(k.text, None);
        assert_eq!(k.modifiers, 2);
        assert_eq!(k.vk, u32::from(b'C'));
    }

    #[test]
    fn the_header_names_the_page_and_says_what_failed() {
        let mut v = Viewer::new(80, 24, (8, 16), "https://example.com/a".into());
        v.head.drawn = true;
        v.head.said = None;
        v.head.title = "Example".into();
        assert!(v.header().contains("example.com/a · Example"));
        v.head.said = Some("The page didn't load: net::ERR_NAME_NOT_RESOLVED".into());
        assert!(v.header().contains("ERR_NAME_NOT_RESOLVED"));
    }
}

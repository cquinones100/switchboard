//! The browser view, `switchboard browse-view`, in the side panel: a
//! header line holding ← (back), ↻ (reload) and × (close) and the page's
//! title and address, and under it the page, each frame Chrome's
//! screencast sends drawn as a kitty picture on the pane's cells.
//!
//! Nothing here looks at anything on a timer: one channel brings the
//! terminal's input (read on a thread of its own) and the page's updates
//! (from `cdp::drive` on a task of its own), and the view waits on it, so
//! an idle page costs nothing and a changing one is drawn as each frame
//! comes, acked once it is written.
//!
//! The page has the keys while the view has them, Tab and Esc included,
//! but for M-Esc, which closes the view, and F6, which moves the keys to
//! the header's buttons, where Tab and the arrows step between them, Enter
//! or Space presses one, and Esc or F6 go back to the page; each button
//! takes a click and lights under the mouse. A click on the page lands in
//! the middle of its cell (`super::click_point`), the wheel scrolls it, and
//! the workspace's M-g gives the keys back to the tab's pane.
//!
//! The page is sized to the pane's cells in pixels as the terminal reports
//! them (the PTY's pixel size), two device pixels to a CSS pixel on a
//! screen whose cells are 14 pixels wide or more, and again when the pane
//! resizes. Each address the page goes to is kept as the tab's
//! `@tab_browse`, when the view may open it, and counted in the request
//! audit.

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::terminal;
use tokio::sync::mpsc::UnboundedSender;

use super::cdp::{self, Ask, KeyPress, Size, Update};
use crate::mux::graphics;

/// What the view waits on.
enum In {
    Term(Event),
    Page(Update),
}

/// The header's buttons, in their Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Back,
    Reload,
    Close,
}

const BUTTONS: [Button; 3] = [Button::Back, Button::Reload, Button::Close];

impl Button {
    fn mark(self) -> &'static str {
        match self {
            Button::Back => "←",
            Button::Reload => "↻",
            Button::Close => "×",
        }
    }

    /// Its column on the header: ` ← ↻ × `.
    fn col(self) -> u16 {
        match self {
            Button::Back => 1,
            Button::Reload => 3,
            Button::Close => 5,
        }
    }
}

/// What came of a key or the mouse.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Same,
    Redraw,
    Ask(Ask),
    Quit,
}

/// The view's state, apart from the terminal and Chrome.
pub struct Viewer {
    pub cols: u16,
    pub rows: u16,
    /// A cell's size in device pixels.
    pub cell: (u16, u16),
    pub title: String,
    pub address: String,
    pub said: Option<String>,
    /// The button with the keys, when the header has them.
    pub focus: Option<Button>,
    pub hover: Option<Button>,
    /// Whether a frame has been drawn yet.
    pub drawn: bool,
    held: Option<MouseButton>,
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
            title: String::new(),
            address,
            said: Some("Loading…".into()),
            focus: None,
            hover: None,
            drawn: false,
            held: None,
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
        Ask::Resize(self.size())
    }

    fn press(&self, button: Button) -> Act {
        match button {
            Button::Back => Act::Ask(Ask::Back),
            Button::Reload => Act::Ask(Ask::Reload),
            Button::Close => Act::Quit,
        }
    }

    fn step(&mut self, by: isize) -> Act {
        let at = self
            .focus
            .and_then(|f| BUTTONS.iter().position(|b| *b == f))
            .unwrap_or(0) as isize;
        let next = at + by;
        // Past either end goes back to the page.
        self.focus = usize::try_from(next)
            .ok()
            .and_then(|i| BUTTONS.get(i))
            .copied();
        Act::Redraw
    }

    pub fn key(&mut self, key: KeyEvent) -> Act {
        if key.kind == KeyEventKind::Release {
            return Act::Same;
        }
        if key.code == KeyCode::Esc && key.modifiers.contains(KeyModifiers::ALT) {
            return Act::Quit;
        }
        if key.code == KeyCode::F(6) {
            self.focus = match self.focus {
                Some(_) => None,
                None => Some(Button::Back),
            };
            return Act::Redraw;
        }
        if let Some(button) = self.focus {
            return match key.code {
                KeyCode::Tab | KeyCode::Right => self.step(1),
                KeyCode::BackTab | KeyCode::Left => self.step(-1),
                KeyCode::Enter | KeyCode::Char(' ') => self.press(button),
                KeyCode::Esc => {
                    self.focus = None;
                    Act::Redraw
                }
                _ => Act::Same,
            };
        }
        key_press(key).map_or(Act::Same, |k| Act::Ask(Ask::Key(k)))
    }

    /// The header's button at a column.
    fn button_at(col: u16) -> Option<Button> {
        BUTTONS.iter().copied().find(|b| b.col() == col)
    }

    pub fn mouse(&mut self, m: MouseEvent) -> Act {
        let modifiers = modifiers_of(m.modifiers);
        if m.row == 0 {
            let over = Self::button_at(m.column);
            return match m.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    over.map_or(Act::Same, |b| self.press(b))
                }
                MouseEventKind::Moved if over != self.hover => {
                    self.hover = over;
                    Act::Redraw
                }
                _ => Act::Same,
            };
        }
        let lit = self.hover.take().is_some();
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
                self.focus = None;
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
            MouseEventKind::Moved => Ask::Mouse {
                kind: "mouseMoved",
                x,
                y,
                button: "none",
                modifiers,
            },
            MouseEventKind::ScrollDown => Ask::Wheel { x, y, dy: 120.0 },
            MouseEventKind::ScrollUp => Ask::Wheel { x, y, dy: -120.0 },
            _ => return if lit { Act::Redraw } else { Act::Same },
        };
        Act::Ask(ask)
    }

    /// The header line as it is drawn: the buttons, the one with the keys
    /// reversed and the one under the mouse bold, then the title and the
    /// address, or what was said, cut to the width.
    pub fn header(&self) -> String {
        let mut out = String::from("\x1b[1;1H\x1b[0;48;5;236;38;5;252m\x1b[2K ");
        for b in BUTTONS {
            let style = if self.focus == Some(b) {
                "\x1b[7m"
            } else if self.hover == Some(b) {
                "\x1b[1;38;5;220m"
            } else {
                ""
            };
            out.push_str(&format!("{style}{}\x1b[0;48;5;236;38;5;252m ", b.mark()));
        }
        let room = usize::from(self.cols).saturating_sub(8);
        let (words, color) = match &self.said {
            Some(s) if !self.drawn || s != "Loading…" => (s.clone(), "38;5;203"),
            _ => {
                let host = url::Url::parse(&self.address)
                    .ok()
                    .map(|u| {
                        let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
                        let query = u.query().map(|q| format!("?{q}")).unwrap_or_default();
                        let part = u.fragment().map(|p| format!("#{p}")).unwrap_or_default();
                        format!(
                            "{}{port}{}{query}{part}",
                            u.host_str().unwrap_or(""),
                            u.path()
                        )
                    })
                    .unwrap_or_else(|| self.address.clone());
                let words = if self.title.is_empty() {
                    host
                } else {
                    format!("{host} · {}", self.title)
                };
                (words, "38;5;252")
            }
        };
        let words: String = words.chars().filter(|c| !c.is_control()).collect();
        out.push_str(&format!(
            " \x1b[{color}m{}\x1b[0m",
            switchboard_ui::text::cut(&words, room)
        ));
        out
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
        out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1003h\x1b[?1006h\x1b[>1u")?;
        out.flush()?;
        Ok(Screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[<u\x1b[?1006l\x1b[?1003l\x1b[0m\x1b[?25h\x1b[?1049l");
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

/// Keeps an address the page went to as the tab's page, when the view may
/// open it (`cdp` counted its request as it was made).
fn went_to(address: &str) {
    if let Ok(ok) = super::check_address(address) {
        let _ = crate::mux::socket::ask(&["set", super::TAB_BROWSE, &ok]);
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
    loop {
        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => break,
            Ok(Event::Mouse(m)) if matches!(m.kind, MouseEventKind::Down(_)) => break,
            Err(_) => break,
            _ => {}
        }
    }
    ExitCode::FAILURE
}

/// Waits, saying why, for a terminal that shows pictures, as after a
/// restart no client has attached to yet: true once one has, false when a
/// key or a click closes the view first.
fn wait_for_graphics() -> bool {
    let Ok(_screen) = Screen::enter() else {
        return false;
    };
    let mut out = io::stdout();
    let _ = write!(
        out,
        "\x1b[2J\x1b[2;3H\x1b[38;5;203mThe browser view draws the page as a picture, which this terminal doesn't show (kitty's graphics or sixel are needed)\x1b[0m\x1b[4;3H\x1b[38;5;244mIt opens once one attaches; a key or a click closes this\x1b[0m"
    );
    let _ = out.flush();
    loop {
        match event::poll(Duration::from_secs(1)) {
            Ok(true) => match event::read() {
                Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => return false,
                Ok(Event::Mouse(m)) if matches!(m.kind, MouseEventKind::Down(_)) => return false,
                Err(_) => return false,
                _ => {}
            },
            Ok(false) if graphics::apps_draw() => return true,
            Ok(false) => {}
            Err(_) => return false,
        }
    }
}

/// What the view says once Chrome's connection has closed.
const LOST: &str =
    "Chrome stopped answering: M-Esc closes the view, and opening the page again starts it afresh";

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
    let address = match super::check_address(said.trim()) {
        Ok(a) => a,
        Err(e) => return say_and_wait(&e),
    };
    if !graphics::apps_draw() && !wait_for_graphics() {
        return ExitCode::FAILURE;
    }
    let Some(chrome) = cdp::find_chrome() else {
        return say_and_wait(cdp::NEEDS_CHROME);
    };
    let (cols, rows, cell) = pane_size();
    let mut viewer = Viewer::new(cols, rows, cell, address.clone());
    crate::views::image::render::stop_on_hangup();
    // The terminal taken first, so Ctrl-C while Chrome starts is a key
    // rather than a signal that would leave Chrome holding the profile.
    let screen = match Screen::enter() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("switchboard: can't take the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut launched = match cdp::launch(
        &chrome,
        &super::profile_dir(),
        viewer.size().css,
        viewer.size().scale,
    ) {
        Ok(l) => l,
        Err(e) => {
            drop(screen);
            return say_and_wait(&e);
        }
    };
    crate::notes::app::mark_pane("@allow_passthrough", true);
    let (tx, rx) = channel::<In>();
    let (asks, asks_rx) = tokio::sync::mpsc::unbounded_channel::<Ask>();
    start_page(
        launched.ws.clone(),
        address,
        viewer.size(),
        asks_rx,
        tx.clone(),
    );
    start_input(tx);
    // Two images taken in turn: each frame replaces the one the cells
    // aren't showing, then the cells are pointed at it, so the picture never
    // blanks while a frame loads. Neither is deleted until the view closes,
    // since the cells reach the terminal after the frame does.
    let ids = [
        crate::views::pictures::id_for(std::process::id(), "browser"),
        crate::views::pictures::id_for(std::process::id(), "browser-next"),
    ];
    let mut shown = 0;
    let draw_all = |v: &Viewer, id: u32| {
        let mut out = io::stdout().lock();
        let _ = out.write_all(b"\x1b[2J");
        let _ = out.write_all(v.body(id).as_bytes());
        let _ = out.write_all(v.header().as_bytes());
        let _ = out.flush();
    };
    draw_all(&viewer, ids[shown]);
    let send = |asks: &UnboundedSender<Ask>, ask: Ask| {
        let _ = asks.send(ask);
    };
    // A frame waiting for its turn: frames are written FRAME_GAP apart, so
    // the workspace has drawn one's cells before the next replaces the
    // image they no longer show, and a newer frame takes a waiting one's
    // place.
    let mut waiting: Option<(Vec<u8>, i64)> = None;
    let mut written = Instant::now()
        .checked_sub(cdp::FRAME_GAP)
        .unwrap_or_else(Instant::now);
    loop {
        let due = written + cdp::FRAME_GAP;
        let got = match &waiting {
            Some(_) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(got) => Some(got),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(got) => Some(got),
                Err(_) => break,
            },
        };
        // The frames already come take their turn together, the newest
        // kept, so a frame newer than the one written never waits behind it.
        let mut got = got;
        while let Some(In::Page(Update::Frame(png, frame))) = got {
            if let Some((_, older)) = waiting.replace((png, frame)) {
                send(&asks, Ask::Ack(older));
            }
            got = rx.try_recv().ok();
        }
        if Instant::now() >= due
            && let Some((png, frame)) = waiting.take()
        {
            let next = 1 - shown;
            let mut out = io::stdout().lock();
            let _ = out.write_all(&graphics::png_placed(
                ids[next],
                viewer.page_cols(),
                viewer.page_rows(),
                &png,
            ));
            // The cells switched in one synchronized update, written at
            // once, so the workspace draws them together.
            let switch = format!("\x1b[?2026h{}\x1b[?2026l", viewer.body(ids[next]));
            let _ = out.write_all(switch.as_bytes());
            let _ = out.flush();
            shown = next;
            written = Instant::now();
            send(&asks, Ask::Ack(frame));
            if !viewer.drawn {
                viewer.drawn = true;
                let _ = out.write_all(viewer.header().as_bytes());
                let _ = out.flush();
            }
        }
        let Some(got) = got else { continue };
        let act = match got {
            In::Term(Event::Key(k)) => viewer.key(k),
            In::Term(Event::Mouse(m)) => viewer.mouse(m),
            In::Term(Event::Resize(..)) => {
                let (c, r, cell) = pane_size();
                let ask = viewer.resize(c, r, cell);
                draw_all(&viewer, ids[shown]);
                Act::Ask(ask)
            }
            In::Term(_) => Act::Same,
            In::Page(Update::Frame(..)) => Act::Same,
            In::Page(Update::Title(t)) => {
                viewer.title = t;
                Act::Redraw
            }
            In::Page(Update::Address(a)) => {
                went_to(&a);
                viewer.address = a;
                viewer.said = None;
                Act::Redraw
            }
            In::Page(Update::Loaded) => {
                if viewer.said.as_deref() == Some("Loading…") {
                    viewer.said = None;
                }
                Act::Redraw
            }
            In::Page(Update::Failed(e)) => {
                viewer.said = Some(e);
                Act::Redraw
            }
            // The page is left as it was drawn, with why, until you close
            // the view, and the tab keeps its address for the next one.
            In::Page(Update::Gone) => {
                // What went wrong before it had a page stays said.
                if viewer.drawn || matches!(viewer.said.as_deref(), None | Some("Loading…")) {
                    viewer.said = Some(LOST.into());
                }
                Act::Redraw
            }
        };
        match act {
            Act::Quit => break,
            Act::Redraw => {
                let mut out = io::stdout().lock();
                let _ = out.write_all(viewer.header().as_bytes());
                let _ = out.flush();
            }
            Act::Ask(ask) => send(&asks, ask),
            Act::Same => {}
        }
    }
    send(&asks, Ask::Close);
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
    cdp::stop(&mut launched.child);
    ExitCode::SUCCESS
}

/// The page driven on a runtime of its own, its updates sent to the view.
fn start_page(
    ws: String,
    address: String,
    size: Size,
    asks: tokio::sync::mpsc::UnboundedReceiver<Ask>,
    tx: Sender<In>,
) {
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            let _ = tx.send(In::Page(Update::Failed(
                "Couldn't start the view's runtime".into(),
            )));
            return;
        };
        rt.block_on(cdp::drive(ws, address, size, asks, |u| {
            let _ = tx.send(In::Page(u));
        }));
    });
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
        assert_eq!(v.mouse(click(3, 0)), Act::Ask(Ask::Reload));
        assert_eq!(v.mouse(click(5, 0)), Act::Quit);
        assert_eq!(v.mouse(click(30, 0)), Act::Same);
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

        assert_eq!(v.key(key(KeyCode::F(6), KeyModifiers::NONE)), Act::Redraw);
        assert_eq!(v.focus, Some(Button::Back));
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(v.focus, Some(Button::Reload));
        assert_eq!(
            v.key(key(KeyCode::Enter, KeyModifiers::NONE)),
            Act::Ask(Ask::Reload)
        );
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        v.key(key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(v.focus, None, "Tab past × goes back to the page");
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
        v.drawn = true;
        v.said = None;
        v.title = "Example".into();
        assert!(v.header().contains("example.com/a · Example"));
        v.said = Some("The page didn't load: net::ERR_NAME_NOT_RESOLVED".into());
        assert!(v.header().contains("ERR_NAME_NOT_RESOLVED"));
    }
}

//! The server's side of the overlays: opening one on a client, handing it
//! the client's input, telling its opener how it ended, closing the ones
//! whose time is up, and asking the client's terminal for every mouse
//! movement while one is up (the server's own
//! 1003, which the client turns off again as it leaves). On top of that,
//! what Switchboard's scripts did with popups: `say` (say.sh), `tip`
//! (tip.sh), asking before M-w closes a busy pane (confirm.sh), M-p's
//! palette (palette.sh) and the list of keys, and the `say` and `tip`
//! commands.

use crate::mux::part::Ctx as _;
use crate::mux::part::{Answers, CtxExt};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use super::draw;
use super::palette::{self, Entry};
use super::picker::Order;
use super::picture::{self, Picture};
use super::pictures::{self, Pictures};
use super::windows::Window;
use super::{
    Back, Came, Coming, Confirm, Layer, Look, Menu, Message, Outcome, Overlay, PickItem, Picked,
    Picker, Step, Then, Tip, Ui, UiEvent, keylist, message, tip,
};
use crate::mux::input::{Input, KeyCode, Mouse, MouseButton, MouseKind, Parsed};
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Event, Reply, Server};
use crate::mux::{PaneId, TabId};
use crate::sidebar::Sidebar;
use crate::sidebar::serve::Notices;
use crate::{paths, settings, util};

/// Where pictures shown beside a tab's pane go on a client
/// (`Server::look_spare`).
enum Spare {
    /// Nowhere any more: no such columns, tab or client, and why, as
    /// `look` says it.
    Gone(&'static str),
    /// The columns are behind another tab or mission control for now: the
    /// tab would have them were it in front with nothing over it.
    Hidden,
    /// The columns, and the tab's pane beside them.
    At { room: Rect, pane: Rect },
}

/// Why pictures can't go beside a tab no client shows.
const NO_TAB: &str = "no workspace on screen shows the tab";

/// Why pictures aren't shown on a client the server draws no images for.
const NO_IMAGES: &str = "this terminal doesn't draw the workspace's images";

/// Why a PDF past what a frame to the app holds isn't shown in it.
const TOO_BIG: &str = "the PDF is too large to show in the app";

/// Why pictures can't go beside a tab whose pane leaves no room.
const NO_SIDE_PANEL: &str =
    "the tab has no side panel (a split side by side, or a pane too wide to leave room beside it)";

mod looks;

/// What `switchboard look` does with a file, by its name's ending.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// One the server may draw itself.
    Picture,
    /// A PDF: beside the pane on a native client, else the desktop's viewer.
    Pdf,
    /// A picture it doesn't decode or a video: the desktop's viewer.
    Viewer,
}

impl Kind {
    fn of(file: &std::path::Path) -> Option<Kind> {
        let ending = file.extension()?.to_str()?.to_ascii_lowercase();
        match ending.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" => Some(Kind::Picture),
            // No SVG: one may carry a script, and a browser may be what
            // the desktop opens it with.
            "pdf" => Some(Kind::Pdf),
            "heic" | "avif" | "mp4" | "mov" | "m4v" | "webm" => Some(Kind::Viewer),
            _ => None,
        }
    }
}

/// Whether the macOS app shows a file in its Quick Look while attached: one
/// the server can't draw, or nothing on a client that draws no images
/// (`draws`), but a PDF. Reads the file, so from a task of its own.
fn is_for_quick_look(file: &std::path::Path, draws: bool) -> bool {
    let is_drawn =
        || draws && Kind::of(file) == Some(Kind::Picture) && picture::decode(file).is_ok();
    !crate::mux::native::is_pdf(file) && !is_drawn()
}

/// Opens a file with what the desktop opens it with, from a task of its
/// own; one it couldn't open is said on the client, since whoever asked
/// was already told it would show.
fn open_file(file: &std::path::Path, tx: &Answers, client: Option<ClientId>) {
    if let Err(why) = crate::platform::open(&file.to_string_lossy()) {
        tx.send(Event::to::<Ui>(UiEvent::Said {
            client,
            text: format!("{why:#}"),
        }));
    }
}

/// Whether a file is in a worktree holding someone else's PR
/// (`trust::is_untrusted`, which runs git, so from a task of its own),
/// said on the client when it is: nothing of such a worktree is decoded
/// or handed to the desktop.
pub(crate) fn untrusted(file: &std::path::Path, tx: &Answers, client: Option<ClientId>) -> bool {
    let held = file.parent().is_some_and(crate::trust::is_untrusted);
    if held {
        tx.send(Event::to::<Ui>(UiEvent::Said {
            client,
            text: format!("look: {} is in a PR's untrusted worktree", file.display()),
        }));
    }
    held
}

/// Opens files with what the desktop opens them with, in order, off the
/// server's task, each as a copy titled with the number of the tab it was
/// shown in (`looks::open_titled`); `vetted` for files a task already found
/// in no untrusted worktree, `draws` where the client draws images.
pub(crate) fn open_outside(
    files: Vec<std::path::PathBuf>,
    number: usize,
    tx: Answers,
    client: Option<ClientId>,
    vetted: bool,
    draws: bool,
) {
    tokio::task::spawn_blocking(move || {
        let files: Vec<_> = files
            .into_iter()
            .filter(|file| vetted || !untrusted(file, &tx, client))
            .map(|file| {
                let quick_look = is_for_quick_look(&file, draws);
                (file, quick_look)
            })
            .collect();
        looks::open_titled(&files, number, &tx, client);
    });
}

/// The pictures beside a pane a layer holds, if it holds them.
fn pictures_of(layer: &Layer) -> Option<&Pictures> {
    layer.overlay.as_any().downcast_ref::<Pictures>()
}

/// What became of input handed to a client's overlays.
pub enum Handed {
    /// None of them took it: it is the tab's.
    Left(Parsed),
    /// A key the chosen pictures beside the pane passed on: the workspace's
    /// bindings' alone, never the greyed pane's.
    Held(Parsed),
    /// One took it; `only_itself` while all it changed was that box (a key
    /// typed in it), not anything a box closing hands its opener.
    Took { only_itself: bool },
}

/// Boxes that never go back with Esc, nor take where the box before them
/// came from: a message (`say`), which tells what a pick did rather than
/// asking anything, a tip, a hover's peek, mission control, the pictures
/// beside a pane and the restart's steps.
const NEVER_COMES: &[&str] = &[
    "message",
    crate::mission::hand_off::ASKING,
    "tip",
    "peek",
    "mission",
    "pictures",
    "build-steps",
];

/// How long a pick's box may take to open (a lookup) and still go back to
/// the box it was picked in.
const COMING_FOR: Duration = Duration::from_secs(30);

/// How long after a pick from the palette its key's tip comes, so it shows
/// over what the command opened rather than before it (tip.sh's `-d 1`).
const KEY_TIP_DELAY: Duration = Duration::from_secs(1);

/// Whether an on/off option is on, read from the file now: these are read
/// on rare events (a box opening, a pane closing), so a change made by hand
/// applies at once.
fn setting_on(key: settings::Key) -> bool {
    settings::setting(key) != Some(serde_json::Value::Bool(false))
}

impl Ui {
    /// The tips shown, read from their file the first time.
    fn seen(&mut self) -> &mut BTreeSet<String> {
        self.tips_seen.get_or_insert_with(tip::read_seen)
    }
}

impl Server {
    // ── Overlays ─────────────────────────────────────────────────────────────

    /// Puts an overlay over a client's screen, above any already up; `then`
    /// is told how it ends.
    /// One a click opens (a menu, a question) opens beside the click.
    pub fn open(&mut self, client: ClientId, mut overlay: Box<dyn Overlay>, then: Option<Then>) {
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        let near = c.pressed_at;
        if let Some(at) = near {
            overlay.open_near(at);
        }
        c.overlays.look = Look::read_for(c.truecolor());
        let about = c.overlays.about_next.take();
        let mut came = Came::default();
        let takes_coming = !NEVER_COMES.contains(&overlay.kind());
        if takes_coming
            && let Some(coming) = c.overlays.coming.take()
            && coming.at.elapsed() < COMING_FOR
        {
            if let Some(kept) = &coming.kept {
                overlay.restore(kept);
            }
            came = coming.came;
        }
        c.overlays.layers.push(Layer {
            then,
            about,
            came,
            near,
            ..Layer::new(overlay)
        });
        self.overlays_changed(client);
    }

    /// Opens a box about a tab with `open` (its links, renaming it,
    /// answering its Claude, which note is its, its menu and full title,
    /// sending its Claude's last reply on, Work on this item), marked so that it goes beside a narrow lone pane as a pane
    /// when the tab is the one in front of the client (UX 2.0 board 111);
    /// every other box goes in the middle.
    pub fn about_tab(&mut self, client: ClientId, tab: TabId, open: impl FnOnce(&mut Server)) {
        self.about_next(client, tab);
        open(self);
        // A box `open` didn't open leaves nothing for the next one.
        if let Some(c) = self.clients.get_mut(&client) {
            c.overlays.about_next = None;
        }
    }

    /// Marks the next box a client opens as about `tab` (`about_tab`):
    /// its header, while the tab is the one in front.
    pub(crate) fn about_next(&mut self, client: ClientId, tab: TabId) {
        let in_front = self
            .clients
            .get(&client)
            .and_then(|c| self.session(&c.session))
            .is_some_and(|s| s.current == tab);
        let header =
            in_front.then(|| format!("tab {} · {}", self.tab_number(tab), self.tab_label(tab)));
        if let Some(c) = self.clients.get_mut(&client) {
            c.overlays.about_next = header;
        }
    }

    /// Asks a question; `then` is told whether it was answered yes.
    pub fn ask(
        &mut self,
        client: ClientId,
        question: Confirm,
        then: impl FnOnce(&mut Server, ClientId, bool) + Send + 'static,
    ) {
        let then: Then = Box::new(move |s, c, o| then(s, c, o == Outcome::Yes));
        self.open(client, Box::new(question), Some(then));
    }

    /// Shows a menu; `then` is told the option chosen, by its place, or
    /// `None` when it was closed without one.
    pub fn choose(
        &mut self,
        client: ClientId,
        menu: Menu,
        then: impl FnOnce(&mut Server, ClientId, Option<usize>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |s, c, o| {
            let chose = match o {
                Outcome::Chose(i) => Some(i),
                _ => None,
            };
            then(s, c, chose)
        });
        self.open(client, Box::new(menu), Some(then));
    }

    /// Shows a list to pick from; `then` is told the item picked, or `None`.
    pub fn pick(
        &mut self,
        client: ClientId,
        picker: Picker,
        then: impl FnOnce(&mut Server, ClientId, Option<Picked>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |s, c, o| {
            let picked = match o {
                Outcome::Picked(p) => Some(p),
                _ => None,
            };
            then(s, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// As `pick`, for a list whose rows can be marked with Tab and taken
    /// together (`Picker::multi`): `then` is told the rows marked, or the
    /// one chosen when none is, or nothing.
    pub fn pick_many(
        &mut self,
        client: ClientId,
        picker: Picker,
        then: impl FnOnce(&mut Server, ClientId, Vec<Picked>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |s, c, o| {
            let picked = match o {
                Outcome::Picked(p) => vec![p],
                Outcome::PickedMany(many) => many,
                _ => Vec::new(),
            };
            then(s, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// As `pick`, for a list that does a second thing with a row
    /// (`Picker::also`): `then` is told the item, and whether it was taken
    /// with Ctrl-O for that.
    pub fn pick_also(
        &mut self,
        client: ClientId,
        picker: Picker,
        then: impl FnOnce(&mut Server, ClientId, Option<(Picked, bool)>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |s, c, o| {
            let picked = match o {
                Outcome::Picked(p) => Some((p, false)),
                Outcome::PickedAlso(p) => Some((p, true)),
                _ => None,
            };
            then(s, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// Closes every overlay of a kind on a client, each opener told it was
    /// dismissed.
    pub fn close_overlays(&mut self, client: ClientId, kind: &str) {
        self.close_layers(client, |l| l.overlay.kind() == kind);
    }

    /// Closes the overlays `which` picks, as `close_overlays` does.
    pub(crate) fn close_layers(&mut self, client: ClientId, which: impl FnMut(&Layer) -> bool) {
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        let gone = c.overlays.take(which);
        for layer in gone {
            self.finished(client, layer, Outcome::Dismissed);
        }
        self.overlays_changed(client);
    }

    /// Hands a client's input to its overlays: the top one takes keys, the
    /// mouse and pastes, and one that closes on a key can pass it on, to the
    /// one under it or, past the last, to the tab. Gives back the input
    /// nothing took, for the tab, or whether what took it changed only the
    /// box itself (a key typed in it), which nothing behind it can show.
    pub fn overlay_input(&mut self, id: ClientId, parsed: Parsed) -> Handed {
        if !matches!(
            parsed.input,
            Input::Key(_) | Input::Mouse(_) | Input::Paste(_)
        ) {
            return Handed::Left(parsed);
        }
        let mut closed = false;
        let navigating = self.part::<crate::extras::Extras>().nav.contains(&id);
        // A key may have moved the focus since the last draw.
        self.pictures_focus(id);
        loop {
            let Some(c) = self.clients.get_mut(&id) else {
                return Handed::Took { only_itself: false };
            };
            let look = c.overlays.look;
            let Some(top) = c.overlays.layers.last_mut() else {
                return Handed::Left(parsed);
            };
            // The key after the prefix (or C-w) is the bindings', never the
            // pictures' nor a full-size picture's, which pass the prefix
            // itself on.
            let waiting = c.prefix || navigating;
            let passes_bindings =
                top.overlay.as_any().is::<Pictures>() || top.overlay.as_any().is::<Picture>();
            if waiting && matches!(parsed.input, Input::Key(_)) && passes_bindings {
                // Still held from the pane while a picture is chosen.
                if !top.overlay.lets_through() {
                    return Handed::Held(parsed);
                }
                return Handed::Left(parsed);
            }
            let let_through = top.overlay.lets_through();
            let step = match &parsed.input {
                Input::Key(k) => top.overlay.key(*k, &look),
                // A right press on a box does nothing inside it and outside
                // what a left press there does (closing it), so it never
                // picks an option nor reaches what is under the box.
                Input::Mouse(m)
                    if m.kind == MouseKind::Press
                        && m.button == MouseButton::Right
                        && let Some(area) = top.overlay.stands_out() =>
                {
                    let inside = m.col >= area.x
                        && m.col < area.right()
                        && m.row >= area.y
                        && m.row < area.bottom();
                    if inside {
                        Step::Same
                    } else {
                        let left = Mouse {
                            button: MouseButton::Left,
                            ..*m
                        };
                        top.overlay.mouse(left, &look)
                    }
                }
                Input::Mouse(m) => top.overlay.mouse(*m, &look),
                Input::Paste(text) => top.overlay.paste(text, &look),
                _ => Step::Same,
            };
            // A box's own keys change nothing but the box (they reach no
            // more than it), until it closes and its opener acts.
            let only_itself = !closed;
            match step {
                Step::Same => return Handed::Took { only_itself },
                Step::Redraw => {
                    c.dirty = true;
                    let took_keys = let_through
                        && c.overlays
                            .layers
                            .last()
                            .is_some_and(|l| !l.overlay.lets_through());
                    if took_keys {
                        self.pictures_took_keys(id);
                    }
                    if self.picture_menu_asked(id) || self.picture_focus_asked(id) {
                        return Handed::Took { only_itself: false };
                    }
                    return Handed::Took { only_itself };
                }
                Step::Close(outcome) => {
                    let esc = matches!(&parsed.input, Input::Key(k) if k.code == KeyCode::Esc && k.mods.is_empty());
                    self.finish_top_by(id, outcome, esc);
                    return Handed::Took { only_itself: false };
                }
                Step::Pass => {
                    closed = true;
                    self.finish_top(id, Outcome::Dismissed);
                }
                Step::Through => {
                    let now = c.overlays.layers.last().map(|l| l.overlay.lets_through());
                    // A click past the pictures gives the tab its keys back,
                    // which shows.
                    if now != Some(let_through) {
                        c.dirty = true;
                    }
                    // A box passing keys on over a picture shown full size
                    // that has its pane's keys (the restart's steps)
                    // passes them to the bindings alone, never to the pane
                    // under the picture, and a paste nowhere.
                    let mut own = c.overlays.layers.iter();
                    let picture =
                        own.find_map(|l| l.overlay.as_ref().as_any().downcast_ref::<Picture>());
                    let held_under =
                        !c.overlays.lets_through() && picture.is_some_and(|p| p.focused);
                    if (now == Some(false) || held_under) && matches!(parsed.input, Input::Key(_)) {
                        return Handed::Held(parsed);
                    }
                    if held_under && matches!(parsed.input, Input::Paste(_)) {
                        return Handed::Took { only_itself: true };
                    }
                    return Handed::Left(parsed);
                }
            }
        }
    }

    /// What an act on the box on top asked for, which let the keys through
    /// before it or didn't: pictures beside a pane, the keys or a menu.
    pub(crate) fn pictures_acted(&mut self, id: ClientId, let_through: bool) {
        let holds = |c: &crate::mux::server::Client| !c.overlays.lets_through();
        if let_through && self.clients.get(&id).is_some_and(holds) {
            self.pictures_took_keys(id);
        }
        self.picture_menu_asked(id);
    }

    pub(crate) fn finish_top(&mut self, id: ClientId, outcome: Outcome) {
        self.finish_top_by(id, outcome, false);
    }

    /// As `finish_top`, closed by Esc when `esc`: a box that came from
    /// another (`Came`) and closed with nothing chosen opens that one
    /// again, as it was.
    fn finish_top_by(&mut self, id: ClientId, outcome: Outcome, esc: bool) {
        let mut back = None;
        if let Some(mut layer) = self
            .clients
            .get_mut(&id)
            .and_then(|c| c.overlays.layers.pop())
        {
            if esc && matches!(outcome, Outcome::Dismissed | Outcome::No) {
                back = layer.came.back.take();
            }
            self.finished(id, layer, outcome);
        }
        self.overlays_changed(id);
        if let Some(back) = back {
            self.go_back(id, back);
        }
    }

    /// Opens again the box Esc went back to, with its search and row, it
    /// going back in turn to the one it came from.
    fn go_back(&mut self, id: ClientId, back: Back) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Back {
            reopen,
            kept,
            before,
        } = back;
        c.overlays.coming = Some(Coming {
            came: Came {
                back: before.map(|b| *b),
                reopen: Some(reopen.clone()),
            },
            kept,
            at: Instant::now(),
        });
        reopen(self, id);
    }

    /// How the next box opened on a client opens again, for one opened from
    /// it to go back to it: M-p's palette, and the command picked in it.
    pub(crate) fn reopens_with(&mut self, client: ClientId, reopen: super::Reopen) {
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        match &mut c.overlays.coming {
            Some(coming) => coming.came.reopen = Some(reopen),
            None => {
                c.overlays.coming = Some(Coming {
                    came: Came {
                        back: None,
                        reopen: Some(reopen),
                    },
                    kept: None,
                    at: Instant::now(),
                })
            }
        }
    }

    /// The next box opened takes the place of the one Esc would go back to
    /// (a box come back with what was typed in it and why), so Esc in it
    /// goes back where that one did, never to that one.
    pub(crate) fn in_place_of_last(&mut self, client: ClientId) {
        if let Some(coming) = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.overlays.coming.as_mut())
            && let Some(back) = coming.came.back.take()
        {
            coming.came.back = back.before.map(|b| *b);
        }
    }

    /// A pick acted on the workspace (made a tab, went to another): a box
    /// opened after it, on any client, has nothing to go back to.
    pub(crate) fn forget_coming_everywhere(&mut self) {
        for c in self.clients.values_mut() {
            c.overlays.coming = None;
        }
    }

    /// Input reached the workspace (a key, a press, a paste): the next box
    /// opened came from nothing before it.
    pub(crate) fn forget_coming(&mut self, client: ClientId) {
        if let Some(c) = self.clients.get_mut(&client) {
            c.overlays.coming = None;
        }
    }

    /// An overlay taken off the stack: its opener is told how it ended. A
    /// pick in a box that came from M-p (or is M-p) leaves where the next
    /// box comes from first, for one its opener opens.
    fn finished(&mut self, id: ClientId, layer: Layer, outcome: Outcome) {
        let picked = !matches!(outcome, Outcome::Dismissed | Outcome::No);
        let Came { back, reopen } = layer.came;
        let back = match reopen {
            Some(reopen) => Some(Back {
                reopen,
                kept: layer.overlay.kept(),
                before: back.map(Box::new),
            }),
            None => back,
        };
        if picked
            && let Some(back) = back
            && let Some(c) = self.clients.get_mut(&id)
        {
            c.overlays.coming = Some(Coming {
                came: Came {
                    back: Some(back),
                    reopen: None,
                },
                kept: None,
                at: Instant::now(),
            });
        }
        if let Some(then) = layer.then {
            then(self, id, outcome);
        }
    }

    /// After overlays open or close: the client is drawn again, its terminal
    /// reports every mouse movement while one is up (for hover), and the
    /// soonest that closes by itself is timed.
    pub(crate) fn overlays_changed(&mut self, id: ClientId) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        c.dirty = true;
        c.overlays.settle();
        let deadline = c.overlays.deadline();
        self.sync_motion(id);
        if let Some(at) = deadline {
            let after = at.saturating_duration_since(Instant::now()) + Duration::from_millis(10);
            self.send_later(after, Event::to::<Ui>(UiEvent::Due(id)));
        }
    }

    /// Asks a client's terminal for every mouse movement while something
    /// lights what is under the mouse (an overlay, or the sidebar's rows) or the pointer follows it (`Client::takes_pointer`),
    /// and stops asking when nothing does. Turning
    /// 1003 off leaves a terminal reporting no mouse at all, so the presses
    /// and drags the client asked for (1002) are asked for again with it.
    pub fn sync_motion(&mut self, id: ClientId) {
        let sidebar = self.sidebar_wants_motion(id);
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let header = !c.header_keys.is_empty();
        let motion = !c.overlays.main().is_empty() || sidebar || header || c.takes_pointer();
        // A pointer that stops following the mouse (its terminal no longer
        // takes the shapes) is put back to the beam now.
        if !c.takes_pointer() && c.pointer.take().is_some() {
            let _ =
                c.tx.send(ServerMsg::Output(super::pointer::Pointer::Text.osc()));
        }
        if motion != c.overlays.motion {
            c.overlays.motion = motion;
            let mode: &[u8] = if motion {
                b"\x1b[?1003h"
            } else {
                b"\x1b[?1003l\x1b[?1002h"
            };
            let _ = c.tx.send(ServerMsg::Output(mode.to_vec()));
        }
    }

    /// What the overlays' timers say.
    pub fn ui_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::Due(id) => self.overlays_due(id),
            // Only on the client the pick was made on: one that has gone
            // (the pick was Detach) gets none, and nobody else does.
            UiEvent::Tip { name, key, client } => {
                if self.clients.contains_key(&client) {
                    self.show_tip(&name, key.as_deref(), Some(client));
                }
            }
            UiEvent::Picture {
                client,
                pane,
                title,
                read,
            } => {
                if !self.clients.contains_key(&client) || !self.panes.contains_key(&pane) {
                    return;
                }
                match read {
                    Ok(img) => {
                        self.close_overlays(client, "picture");
                        let shown = Picture::new(pane, &title, img);
                        // Over its pane, whichever window has the keys.
                        self.in_window(client, Some(Window::Main), |server| {
                            server.open(client, Box::new(shown), None);
                        });
                    }
                    Err(why) => self.say(Some(client), &why),
                }
            }
            // Said with no client attached yet: said to the first to attach.
            UiEvent::Said { client: None, text } if self.latest_client().is_none() => {
                self.part_mut::<crate::extras::Extras>().say_on_attach(text)
            }
            UiEvent::Said { client, text } => self.say(client, &text),
            UiEvent::Look {
                client,
                tab,
                shown,
                before_after,
                brought_back,
                over,
            } => {
                if shown.is_empty() {
                    return;
                }
                // The columns may have gone while the pictures were read.
                // Ones behind another tab or mission control keep them,
                // hidden until the tab is in front again; ones M-g brings
                // back say so instead of opening outside, and only those
                // shown beside the pane are kept for it.
                let pdfs = shown.iter().all(|s| s.pdf.is_some());
                let spare = self.look_spare(client, tab, over, pdfs);
                if let Spare::Gone(why) = spare {
                    if brought_back {
                        return self.say(Some(client), &looks::not_here(why));
                    }
                    let files = shown.into_iter().map(|s| s.file).collect();
                    let number = self.tab_number(tab);
                    open_outside(
                        files,
                        number,
                        self.answers(client),
                        Some(client),
                        true,
                        true,
                    );
                    return;
                }
                if !brought_back {
                    self.keep_looks(tab, shown.iter().map(|s| s.file.as_path()));
                }
                // Each tab keeps its own: ones asked for from a tab behind
                // never take those beside the tab in front.
                self.close_pictures(client, |p| p.tab == tab);
                let (number, name) = (self.tab_number(tab), self.tab_label(tab));
                let mut pictures = Pictures::new(tab, number, &name, shown, before_after);
                pictures.over = over;
                if brought_back {
                    pictures.bring_back();
                }
                // Under every box already up: they pass keys on to the tab,
                // which would take them from a menu or a question open
                // when Claude shows them, were they on top of it.
                if let Some(c) = self.clients.get_mut(&client) {
                    c.overlays.look = Look::read_for(c.truecolor());
                    let under = c.overlays.of_mut(Window::Main);
                    under.insert(0, Layer::new(Box::new(pictures)));
                }
                if brought_back && matches!(spare, Spare::At { .. }) {
                    self.pictures_took_keys(client);
                }
                self.overlays_changed(client);
            }
        }
    }

    /// `look [-t pane] [--before-after] <file>...`: pictures shown to you
    /// beside the pane's tab (the two `--before-after` takes, and only two,
    /// headed "tab-<n> Before and after" in that order), in the empty columns at the right of its narrow lone pane, read
    /// off the server's task. Where there
    /// are no such columns on a terminal that draws the server's images (a
    /// split, a wide pane), or with more than `pictures::MOST` of them, each opens with what the desktop opens it with, printing why,
    /// as a video always does and a PDF does but in a native client, which
    /// draws its pages itself, and a picture this can't decode, from a
    /// copy named `tab-<n> <file name>` (`looks::open_titled`), the video and that
    /// picture in the macOS app's Quick Look while it is attached. Anything else is
    /// refused, by the ending of the file a name leads to with links
    /// followed, and so is a file in a PR's untrusted worktree, since Claude
    /// may run this without asking and the desktop runs some kinds of file
    /// it is handed. Asked from a tab behind another or mission control
    /// whose pane would have the columns in front, they wait there, hidden
    /// until the tab is in front with nothing over it. In a tab running
    /// Claude, the pictures go to its channel on the phone too
    /// (`Phone::look`), wherever they show here, but for those the pane asks
    /// for itself for you (`--over`, the diff's), which show over it where
    /// there are no such columns.
    pub fn cmd_look(
        &mut self,
        args: &[String],
        cwd: &std::path::Path,
        caller: Option<PaneId>,
    ) -> Reply {
        let mut target = None;
        let mut before_after = false;
        let mut asked_by_the_pane = false;
        let mut rest = args;
        loop {
            match rest {
                [flag, t, more @ ..] if flag == "-t" => {
                    target = Some(t.as_str());
                    rest = more;
                }
                [flag, more @ ..] if flag == "--before-after" => {
                    before_after = true;
                    rest = more;
                }
                [flag, more @ ..] if flag == "--over" => {
                    asked_by_the_pane = true;
                    rest = more;
                }
                _ => break,
            }
        }
        if rest.is_empty() || (before_after && rest.len() != 2) {
            return Reply::fail(
                "usage: switchboard look [-t pane] [--over] [--before-after <before> <after> | <file>...]",
            );
        }
        let pane = match target {
            Some(t) => match t.strip_prefix('%').and_then(|p| p.parse::<PaneId>().ok()) {
                Some(p) if self.panes.contains_key(&p) => Some(p),
                _ => return Reply::fail(format!("no pane {t}")),
            },
            None => caller,
        };
        let over = pane.filter(|_| asked_by_the_pane);
        let mut files = Vec::new();
        for name in rest {
            let named = crate::mux::commands::resolve(cwd, name);
            // The file a name leads to, links followed, is what is read
            // or opened, so its own ending decides its kind: a link named
            // as a picture may lead to a file the desktop would run.
            let file = match named.canonicalize() {
                Ok(real) if real.is_file() => real,
                _ => return Reply::fail(format!("look: no file {}", named.display())),
            };
            // A PR checked out untrusted is its author's: nothing of it is
            // handed to the desktop. One marked so elsewhere is found off
            // this task, before its file is read or opened (`untrusted`).
            if crate::trust::in_review_dir(&file) {
                return Reply::fail(format!(
                    "look: {} is in a PR's untrusted worktree",
                    file.display()
                ));
            }
            let Some(kind) = Kind::of(&file) else {
                return Reply::fail(format!(
                    "look: {} isn't a picture, a video or a PDF",
                    file.display()
                ));
            };
            files.push((file, kind));
        }
        let client = self.client_for(pane);
        let tab = pane
            .and_then(|p| self.panes.get(&p))
            .map(|slot| slot.tab)
            .or_else(|| {
                let c = self.clients.get(&client?)?;
                Some(self.session(&c.session)?.current)
            });
        let number = tab.map_or(0, |t| self.tab_number(t));
        // Shown in the tab's channel on the phone too, wherever they go
        // here, but for ones you asked the diff for, which Claude didn't show.
        #[cfg(feature = "phone")]
        if over.is_none() {
            let files = files.iter().map(|(f, _)| f.clone()).collect();
            crate::phone::serve::Phone::look(self, tab, files, before_after);
        }
        // A native client shows a PDF beside the pane too, drawing its pages
        // itself with the server's images off, when only its pictures go
        // elsewhere.
        let native = client.is_some_and(|id| self.is_native(id));
        let on = client.and_then(|c| self.clients.get(&c));
        let draws = on.is_none_or(|c| self.graphics_of(c).is_some());
        let has = |kind: Kind| files.iter().any(|(_, k)| *k == kind);
        let left_out = native && !draws && has(Kind::Picture);
        let too_big = native
            && files
                .iter()
                .any(|(f, k)| *k == Kind::Pdf && !looks::holds(f));
        let beside = |(file, kind): &&(std::path::PathBuf, Kind)| match kind {
            Kind::Picture => !left_out,
            Kind::Pdf => native && looks::holds(file),
            Kind::Viewer => false,
        };
        let quick_look = !draws && crate::mux::native::has_quick_look(&self.clients);
        let place = match quick_look && (has(Kind::Picture) || has(Kind::Viewer)) {
            false => "the desktop's viewer",
            true if has(Kind::Pdf) => "the app's Quick Look, a PDF in the desktop's viewer",
            true => "the app's Quick Look",
        };
        let pictures = files.iter().filter(beside).count();
        #[cfg(feature = "browser")] // A page beside the pane closes for them.
        crate::browser::serve::room_for_pictures(self, tab, pictures, over.is_none());
        // Why the pictures can't go beside the pane, said back so whoever
        // asked (Claude, mostly) can tell you where they went.
        let outside = match (client, tab) {
            _ if pictures == 0 => Err(match (left_out, too_big) {
                (true, _) => Some(NO_IMAGES.to_string()),
                (_, true) => Some(TOO_BIG.to_string()),
                _ => None,
            }),
            _ if pictures > pictures::MOST => {
                Err(Some(format!("more than {} pictures", pictures::MOST)))
            }
            (Some(client), Some(tab)) => match self.look_spare(client, tab, over, native) {
                Spare::Gone(why) => Err(Some(why.to_string())),
                _ => Ok((client, tab)),
            },
            _ => Err(Some(NO_TAB.to_string())),
        };
        let (client, tab) = match outside {
            Ok(beside) => beside,
            Err(why) => {
                let files = files.into_iter().map(|(f, _)| f).collect();
                open_outside(files, number, self.answers(client), client, false, draws);
                return Reply::ok(
                    why.map(|why| format!("Opening in {place}: {why}\n"))
                        .unwrap_or_default(),
                );
            }
        };
        let tx = self.answers(client);
        tokio::task::spawn_blocking(move || {
            let (mut shown, mut outside) = (Vec::new(), Vec::new());
            for (file, kind) in files {
                if untrusted(&file, &tx, Some(client)) {
                    continue;
                }
                match looks::read(&file, kind, native, draws) {
                    Some(read) => shown.push(read),
                    // In Quick Look a picture this couldn't decode too.
                    None => {
                        let quick_look = !crate::mux::native::is_pdf(&file);
                        outside.push((file, quick_look));
                    }
                }
            }
            looks::open_titled(&outside, number, &tx, Some(client));
            tx.send(Event::to::<Ui>(UiEvent::Look {
                client,
                tab,
                shown,
                before_after,
                brought_back: false,
                over,
            }));
        });
        let place = match quick_look {
            true => "the app's Quick Look",
            false => "the desktop's viewer",
        };
        let mut said = String::new();
        if left_out {
            said += &format!("Opening the pictures in {place}: {NO_IMAGES}\n");
        }
        if too_big {
            said += &format!("Opening the PDF in the desktop's viewer: {TOO_BIG}\n");
        }
        Reply::ok(said)
    }

    /// Where pictures shown beside a tab's pane go on a client: the empty
    /// columns at the right of its narrow lone pane, while the tab is the
    /// one in front, nothing fills the screen over it and the terminal
    /// draws the server's images; hidden while another tab or something
    /// over the screen is in front of columns the tab has. With no such
    /// columns, a tool the pictures were asked for from (`over`: the diff,
    /// which takes the side panel itself, or stands in a pane's place)
    /// holds them over it until they are closed. `pdfs` where they are all
    /// PDFs, whose pages a native client draws with the server's images off.
    fn look_spare(&self, client: ClientId, tab: TabId, over: Option<PaneId>, pdfs: bool) -> Spare {
        let Some(c) = self.clients.get(&client) else {
            return Spare::Gone(NO_TAB);
        };
        let (Some(s), Some(t)) = (self.session(&c.session), self.tabs.get(&tab)) else {
            return Spare::Gone(NO_TAB);
        };
        // A client of another session never brings the tab to the front.
        if !s.tabs.contains(&tab) {
            return Spare::Gone(NO_TAB);
        }
        if self.graphics_of(c).is_none() && !(pdfs && self.is_native(client)) {
            return Spare::Gone(NO_IMAGES);
        }
        // A zoomed pane covers the side panel the tab has once zoomed out.
        let (spread, pane) = s.unzoomed_areas(t);
        let holds =
            |r: &Rect| r.width >= pictures::LEAST_COLS && r.height >= pictures::LEAST_HEIGHT;
        let beside = crate::mux::beside::spare_of(spread, pane).filter(holds);
        let tool = over.filter(|p| t.layout.contains(*p));
        if beside.is_none() && tool.is_none() {
            return Spare::Gone(NO_SIDE_PANEL);
        }
        let covered = c.overlays.main().iter().any(|l| l.overlay.covers_screen());
        if s.current != tab || covered || (t.zoomed && beside.is_some()) {
            return Spare::Hidden;
        }
        match (beside, tool.and_then(|p| self.pane_rect(client, p))) {
            (Some(room), _) => Spare::At { room, pane },
            // No pane beside them to grey.
            (None, Some(room)) if holds(&room) => Spare::At {
                room,
                pane: Rect::default(),
            },
            _ => Spare::Gone(NO_SIDE_PANEL),
        }
    }

    /// Whether a client shows `switchboard look`'s pictures beside the
    /// tab's pane, on the columns a view opened there would take.
    pub(crate) fn looks_beside(&self, tab: TabId) -> bool {
        self.clients.values().any(|c| {
            c.overlays
                .main()
                .iter()
                .any(|l| pictures_of(l).is_some_and(|p| p.tab == tab))
        })
    }

    /// Keeps the pictures shown beside each tab's pane on its spare columns
    /// before a client is drawn: hidden while another tab or mission
    /// control is in front, closed once the columns have gone.
    pub fn looks_before_draw(&mut self, id: ClientId) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let tabs: Vec<(TabId, Option<PaneId>, bool)> = c
            .overlays
            .main()
            .iter()
            .filter_map(|l| pictures_of(l).map(|p| (p.tab, p.over, p.only_pdfs())))
            .collect();
        if tabs.is_empty() {
            return;
        }
        let spares: Vec<(TabId, Spare)> = tabs
            .into_iter()
            .map(|(tab, over, pdfs)| (tab, self.look_spare(id, tab, over, pdfs)))
            .collect();
        let gone: Vec<TabId> = spares
            .iter()
            .filter(|(_, s)| matches!(s, Spare::Gone(_)))
            .map(|(t, _)| *t)
            .collect();
        if !gone.is_empty() {
            self.close_pictures(id, |p| gone.contains(&p.tab));
        }
        // The sidebar or the coordinator taken into has the keys, so a
        // chosen picture gives them up.
        #[cfg(feature = "coordinator")]
        let coordinator_has_keys = self.part::<crate::coordinator::Coordinator>().focused(id);
        #[cfg(not(feature = "coordinator"))]
        let coordinator_has_keys = false;
        let keys_elsewhere = coordinator_has_keys
            || self
                .clients
                .get(&id)
                .is_some_and(|c| self.sidebar_focused(&c.session));
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        // A box over them that passes keys on (the restart's steps) is
        // another place the keys go, so they give them up too; the
        // picture's own menu takes the keys and leaves the choice.
        let covered_by_through = c
            .overlays
            .main()
            .last()
            .is_some_and(|l| l.overlay.lets_through() && !l.overlay.as_any().is::<Pictures>());
        for layer in c.overlays.of_mut(Window::Main) {
            let Some(p) = layer.overlay.as_any_mut().downcast_mut::<Pictures>() else {
                continue;
            };
            if keys_elsewhere || covered_by_through {
                p.release();
            }
            if let Some((_, spare)) = spares.iter().find(|(t, _)| *t == p.tab) {
                (p.area, p.pane) = match spare {
                    Spare::At { room, pane } => (Some(*room), Some(*pane)),
                    _ => (None, None),
                };
                // Hidden behind another tab or mission control, they give
                // the keys back for good, so coming back to the tab finds
                // its pane with them.
                if p.area.is_none() {
                    p.release();
                }
            }
        }
        // Input reaches the top layer only, so hidden pictures go under
        // the ones shown, which then take M-Esc, a click and the wheel.
        let layers = c.overlays.of_mut(Window::Main);
        let (hidden, rest): (Vec<Layer>, Vec<Layer>) = std::mem::take(layers)
            .into_iter()
            .partition(|l| pictures_of(l).is_some_and(|p| p.area.is_none()));
        layers.extend(hidden.into_iter().chain(rest));
    }

    /// Opens the menu of the picture chosen beside a pane (UX 2.0 board
    /// 171), when the pictures on top asked for it (Enter, Space or a right
    /// click, which it opens beside): showing its file in the desktop's
    /// file manager, opening it in its viewer, copying its path and
    /// closing the pictures. Whether it opened.
    fn picture_menu_asked(&mut self, client: ClientId) -> bool {
        let Some((tab, (file, title))) = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.overlays.layers.last_mut())
            .and_then(|l| l.overlay.as_any_mut().downcast_mut::<Pictures>())
            .and_then(|p| Some((p.tab, p.take_asked()?)))
        else {
            return false;
        };
        let number = self.tab_number(tab);
        let options = [
            crate::platform::REVEAL_LABEL,
            crate::platform::VIEWER_LABEL,
            "Copy its path",
            "Close the pictures",
        ];
        self.choose(
            client,
            Menu::of(title, &options),
            move |server, client, chose| {
                let tx = server.answers(client);
                match chose {
                    Some(0) => {
                        tokio::task::spawn_blocking(move || {
                            if let Err(e) = crate::platform::reveal(&file) {
                                tx.send(Event::to::<Ui>(UiEvent::Said {
                                    client: Some(client),
                                    text: format!("Couldn't show it: {e:#}"),
                                }));
                            }
                        });
                    }
                    Some(1) => {
                        tokio::task::spawn_blocking(move || {
                            looks::open_titled(&[(file, false)], number, &tx, Some(client))
                        });
                    }
                    Some(2) => {
                        let path = file.to_string_lossy();
                        server.to_clipboard(Some(client), &path);
                        server.say(Some(client), &format!("Copied {path}"));
                    }
                    Some(3) => server.close_pictures(client, |p| p.tab == tab),
                    _ => {}
                }
            },
        );
        true
    }

    /// A picture chosen beside the pane takes the keys from the sidebar
    /// and the coordinator, which would otherwise give it up on the next
    /// draw (`looks_before_draw`).
    pub(super) fn pictures_took_keys(&mut self, client: ClientId) {
        if let Some(session) = self.clients.get(&client).map(|c| c.session.clone())
            && self.sidebar_focused(&session)
        {
            self.sidebar_leave(&session);
        }
        #[cfg(feature = "coordinator")]
        self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.unfocus(ctx, client));
    }

    /// Closes a client's pictures beside a pane that `which` picks.
    fn close_pictures(&mut self, client: ClientId, which: impl Fn(&Pictures) -> bool) {
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        let gone = c.overlays.take(|l| pictures_of(l).is_some_and(&which));
        if gone.is_empty() {
            return;
        }
        for layer in gone {
            self.finished(client, layer, Outcome::Dismissed);
        }
        self.overlays_changed(client);
    }

    /// `picture [-t pane] <file>`: the picture shown full size over the
    /// pane (the one it is asked from), read off the server's task. Fails
    /// at once, saying so, where the terminal doesn't draw the server's
    /// images, so the asker can open it another way (the notes app in
    /// Quick Look). A file that turns out to be no picture it can draw
    /// opens in Quick Look (or the desktop's viewer) from here instead.
    pub fn cmd_picture(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        let (target, rest) = match args {
            [flag, t, rest @ ..] if flag == "-t" => (Some(t.as_str()), rest),
            rest => (None, rest),
        };
        let [file] = rest else {
            return Reply::fail("usage: switchboard picture [-t pane] <file>");
        };
        let pane = match target {
            Some(t) => match t.strip_prefix('%').and_then(|p| p.parse::<PaneId>().ok()) {
                Some(p) if self.panes.contains_key(&p) => Some(p),
                _ => return Reply::fail(format!("no pane {t}")),
            },
            None => caller,
        };
        let client = self.client_for(pane);
        let Some(pane) = pane.or_else(|| client.and_then(|c| self.current_pane(c))) else {
            return Reply::fail("picture: no pane to show it over");
        };
        let Some(client) = client.filter(|c| {
            self.clients
                .get(c)
                .is_some_and(|c| self.graphics_of(c).is_some())
        }) else {
            return Reply::fail("picture: this terminal doesn't draw the server's images");
        };
        if self.pane_rect(client, pane).is_none() {
            return Reply::fail(format!("picture: pane {pane} isn't on the screen"));
        }
        let file = std::path::PathBuf::from(file);
        if !file.is_absolute() || !file.is_file() {
            return Reply::fail(format!("picture: no file {}", file.display()));
        }
        let title = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tx = self.answers(client);
        tokio::task::spawn_blocking(move || {
            let read = picture::decode(&file);
            // A file this can't draw (a kind the decoder doesn't read)
            // opens in Quick Look or the desktop's viewer, as it did
            // before, since the asker was already told it would show.
            if read.is_err() && crate::mux::native::preview::show(&file, tx.queue()).is_ok() {
                return;
            }
            tx.send(Event::to::<Ui>(UiEvent::Picture {
                client,
                pane,
                title,
                read,
            }));
        });
        Reply::ok("")
    }

    /// Closes a client's overlays whose time is up.
    fn overlays_due(&mut self, id: ClientId) {
        let now = Instant::now();
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let is_due = |l: &Layer| l.overlay.deadline().is_some_and(|d| d <= now);
        let due = c.overlays.take(is_due);
        if due.is_empty() {
            return;
        }
        for layer in due {
            self.finished(id, layer, Outcome::Dismissed);
        }
        self.overlays_changed(id);
    }

    /// The client acting now in a session: its most recently active one.
    pub fn latest_client_of(&self, session: &str) -> Option<ClientId> {
        self.clients
            .values()
            .filter(|c| c.session == session)
            .max_by_key(|c| c.activity)
            .map(|c| c.id)
    }

    /// The client a command from a pane speaks to: the one used last on the
    /// pane's session, else the one used last anywhere.
    fn client_for(&self, caller: Option<PaneId>) -> Option<ClientId> {
        caller
            .and_then(|p| self.panes.get(&p))
            .and_then(|slot| self.session_of_tab(slot.tab))
            .and_then(|s| self.latest_client_of(&s.name))
            .or_else(|| self.latest_client())
    }

    // ── Messages ─────────────────────────────────────────────────────────────

    /// Says something in a box in the middle of a client's screen (the one
    /// used last when `None`), which any key closes and which closes itself
    /// after five seconds.
    pub fn say(&mut self, client: Option<ClientId>, text: &str) {
        self.say_for(client, text, message::SECONDS);
    }

    /// `say`, up for this many seconds.
    pub fn say_for(&mut self, client: Option<ClientId>, text: &str, seconds: u64) {
        self.say_as(client, text, seconds, "message");
    }

    /// `say_for` in a box of a kind of its own, which only one of that kind
    /// takes the place of: another message shows over it and leaves it up.
    pub fn say_as(
        &mut self,
        client: Option<ClientId>,
        text: &str,
        seconds: u64,
        kind: &'static str,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let Some(id) = client
            .filter(|c| self.clients.contains_key(c))
            .or_else(|| self.latest_client())
        else {
            return;
        };
        // One message at a time in a window: a new one takes the place of
        // one still up there.
        self.close_own(id, kind);
        self.open(id, Box::new(Message::new(text, seconds).named(kind)), None);
    }

    /// `say` with a list under the text (the commits a restart brought
    /// in), up until a key closes it; with no list, `say` itself.
    pub fn say_list(&mut self, client: Option<ClientId>, text: &str, list: Vec<message::ListRow>) {
        if list.is_empty() {
            return self.say(client, text);
        }
        let Some(id) = client
            .filter(|c| self.clients.contains_key(c))
            .or_else(|| self.latest_client())
        else {
            return;
        };
        self.close_own(id, "message");
        self.open(id, Box::new(Message::with_list(text, list)), None);
    }

    // ── Tips ─────────────────────────────────────────────────────────────────

    /// Shows a tip on a client (the one used last when `None`), unless it
    /// has been shown, the tips setting is off, or a box is up there already
    /// (a tip, a message, a menu, mission control), in which case it is left
    /// for another time, as tip.sh's tip that couldn't open behind another
    /// popup was. Gives whether it showed.
    pub fn tip(&mut self, name: &str, client: Option<ClientId>) -> bool {
        self.show_tip(name, None, client)
    }

    fn show_tip(&mut self, name: &str, key: Option<&str>, client: Option<ClientId>) -> bool {
        if self.tip_was_seen(name) {
            return false;
        }
        let Some(tip) = Tip::new(name, key) else {
            return false;
        };
        if !setting_on(settings::Key::TIPS) {
            return false;
        }
        let Some(id) = client
            .filter(|c| self.clients.contains_key(c))
            .or_else(|| self.latest_client())
        else {
            return false;
        };
        if !self.clients[&id].overlays.kinds().is_empty() {
            return false;
        }
        self.tip_seen(name);
        self.open(id, Box::new(tip), None);
        true
    }

    /// Whether a tip has been shown.
    pub fn tip_was_seen(&mut self, name: &str) -> bool {
        self.part_mut::<Ui>().seen().contains(name)
    }

    /// Marks a tip shown without showing it, as doing what it teaches does.
    pub fn tip_seen(&mut self, name: &str) {
        if self.part_mut::<Ui>().seen().insert(name.to_string()) {
            util::append_quietly(tip::seen_file(), format!("{name}\n"));
        }
    }

    /// Every tip shows again, once more ("Show the tips again" in M-p).
    pub fn reset_tips(&mut self) {
        let _ = std::fs::remove_file(tip::seen_file());
        self.part_mut::<Ui>().tips_seen = Some(BTreeSet::new());
    }

    /// The palette's "next time, press" a moment after a pick that has a
    /// key of its own, once for each key.
    fn key_tip_later(&mut self, client: ClientId, key: &str) {
        let (name, shown) = tip::key_tip(key);
        if self.tip_was_seen(&name) {
            return;
        }
        self.send_later(
            KEY_TIP_DELAY,
            Event::to::<Ui>(UiEvent::Tip {
                name,
                key: Some(shown),
                client,
            }),
        );
    }

    /// A tab switch: with five tabs or more, the tip on finding one (the
    /// `session-window-changed` hook's), once.
    pub fn tab_switched(&mut self, session: &str) {
        if self.session(session).is_none_or(|s| s.tabs.len() < 5) || self.tip_was_seen("jump") {
            return;
        }
        if let Some(client) = self.latest_client_of(session) {
            self.tip("jump", Some(client));
        }
    }

    // ── What the keys open ──────────────────────────────────────────────────

    /// The list of keys.
    pub fn list_keys(&mut self, client: ClientId) {
        let rows = self.bindings.list();
        self.open(client, Box::new(keylist::KeyList::new(rows)), None);
    }

    /// M-p: every command, to type in and pick from; the pick runs as its
    /// key would, then is remembered, and its key's tip comes a moment later.
    /// With an app that has commands of its own in front (Notes, the PR
    /// view, the ticket view, the diff), the app is asked first on its
    /// socket, off the server's task, for what it offers where it is (and
    /// Notes for the note it shows), listed ahead of the rest
    /// (`palette::front_entries`); with no answer, they are left out.
    pub fn open_palette(&mut self, client: ClientId) {
        let in_front = self
            .app_in_front(client)
            .filter(|_| tokio::runtime::Handle::try_current().is_ok());
        let Some((app, socket)) = in_front else {
            self.open_palette_with(client, None);
            return;
        };
        self.off_task(
            client,
            move || palette::ask(app, &socket),
            |server, client, front| server.open_palette_with(client, front),
        );
    }

    /// The app with commands of its own in front of the client, with the
    /// socket it answers M-p on, with neither the sidebar nor mission
    /// control over it: the notes app (one started by hand found by the
    /// notes' lock), the PR view or the ticket view with the keys, or the
    /// diff in place of the pane.
    pub(crate) fn app_in_front(
        &mut self,
        client: ClientId,
    ) -> Option<(palette::Front, std::path::PathBuf)> {
        let session = self.clients.get(&client).map(|c| c.session.clone())?;
        if self.sidebar_focused(&session) || self.mission_in_front(client) {
            return None;
        }
        let here = self.current_pane(client)?;
        let tab = self.panes.get(&here)?.tab;
        if self.with(|p: &mut crate::notes::serve::Notes, ctx| p.in_tab(ctx, tab)) == Some(here) {
            return Some((palette::Front::Notes, crate::notes::serve::socket_of(here)));
        }
        if let Some((view, app)) = crate::views::Views::view_in_front(self, client) {
            let socket = crate::views::follow::socket_for(&view.to_string());
            return Some((palette::Front::View(app), socket));
        }
        // The diff's own pane with the keys, never one it sits beside.
        let diff = self
            .part::<crate::diff::serve::Diff>()
            .here(self, client)
            .filter(|d| *d == here)?;
        Some((
            palette::Front::Diff,
            crate::views::follow::socket_for(&diff.to_string()),
        ))
    }

    /// Every command for a client, the app in front's from what it answered
    /// (`front`), each with its words, its key and whether it is hidden.
    pub(crate) fn commands_for(
        &self,
        client: ClientId,
        front: Option<&palette::Answered>,
    ) -> palette::Commands {
        let all = settings::read_settings();
        let on = |key: settings::Key| {
            all.iter()
                .find(|s| s.key == key.as_str())
                .is_none_or(|s| s.value != serde_json::Value::Bool(false))
        };
        let reviews = self
            .current_pane(client)
            .and_then(|p| self.pane_dir(p))
            .is_some_and(|dir| crate::work::serve::review_repo(&dir).is_some());
        let diff = self.part::<crate::diff::serve::Diff>();
        let mode = self.autopilot_mode();
        let here = palette::Here {
            github: on(settings::Key::GITHUB),
            linear: on(settings::Key::LINEAR),
            autopilot: on(settings::Key::AUTOPILOT),
            from_clone: crate::dev::build_is_from_clone(),
            diff_lists: diff.palette(self, client),
            reviews,
            pin_not_offered: self.pin_not_offered(client),
            again: crate::views::Views::again_listed(self, client),
            working: mode.on.then(|| mode.note.clone()),
        };
        let plugins = self.part::<crate::usage::Usage>().plugin_views();
        let front = front.map(|(app, front, _)| (*app, front));
        palette::commands(&self.bindings, &plugins, &here, front)
    }

    /// The palette, with what the app in front answered (`front`).
    pub(crate) fn open_palette_with(&mut self, client: ClientId, front: Option<palette::Answered>) {
        let palette::Commands {
            front: mut notes,
            mut entries,
        } = self.commands_for(client, front.as_ref());
        notes.retain(|n| !n.hidden);
        entries.retain(|e| !e.hidden);
        let socket = front.map(|(_, _, socket)| socket);
        let recent = palette::read_recent();
        let entries = palette::recent_first(entries, &recent);
        let picks = palette::read_queries();
        let firsts = notes.len();
        let front_values: Vec<String> = notes.iter().map(|n| n.item.value.clone()).collect();
        let items: Vec<PickItem> = notes
            .iter()
            .map(|n| n.item.clone())
            .chain(entries.iter().map(Entry::item))
            .collect();
        let rows: Vec<(String, String)> = items
            .iter()
            .map(|i| (i.value.clone(), i.haystack()))
            .collect();
        let order: Order = Box::new(move |query, matched| {
            let sub: Vec<(String, String)> = matched.iter().map(|&i| rows[i].clone()).collect();
            palette::order(query, &sub, &recent, &picks, &front_values)
                .into_iter()
                .map(|j| matched[j])
                .collect()
        });
        let mut picker = Picker::new("Actions", items)
            .named("palette")
            .prompt("action> ")
            .exact()
            .order(order);
        // Drawn as board 15: the input atom, and the chosen
        // command's preview under the list.
        let caps = self
            .clients
            .get(&client)
            .is_some_and(|c| crate::mux::graphics::round_ends(&c.term));
        let previews = notes
            .iter()
            .map(|n| n.preview.clone())
            .chain(entries.iter().map(Entry::preview))
            .collect();
        picker = picker.previews(previews).kit(caps);
        // Esc in a box a command picked here opened opens the palette again.
        self.reopens_with(client, std::sync::Arc::new(|s, c| s.open_palette(c)));
        self.pick(client, picker, move |server, client, picked| {
            let Some(picked) = picked else {
                return;
            };
            if let Some(n) = notes.get(picked.index) {
                palette::remember(&picked.value, &picked.query);
                server.run_front(client, &n.pick, socket.as_deref());
                return;
            }
            let Some(entry) = entries.get(picked.index - firsts) else {
                return;
            };
            palette::remember(&picked.value, &picked.query);
            server.part_mut::<crate::usage::Usage>().count_pick(entry);
            server.run_entry(client, entry);
            if let Some(key) = entry.keys.first() {
                server.key_tip_later(client, key);
            }
        });
    }

    /// The prefix's `&`: the tab closed once you say so, as tmux's
    /// `confirm-before kill-window`, the programs running in its panes
    /// listed under the question.
    pub fn close_tab(&mut self, client: ClientId, tab: TabId) {
        self.close_tab_then(client, tab, |_| {});
    }

    /// As `close_tab`, running `closed` once a yes has closed the tab;
    /// the question offers to remove the tab's worktree too when its work
    /// hasn't landed (src/ui/close_offer.rs).
    fn close_tab_then(
        &mut self,
        client: ClientId,
        tab: TabId,
        closed: impl FnOnce(&mut Server) + Send + 'static,
    ) {
        let closed = crate::ui::close_offer::Closed::Key(Box::new(closed));
        self.ask_close_tab(client, tab, closed);
    }

    /// The sidebar's select mode's "Close these tabs": asked once, each
    /// tab's number and name listed with the programs running in its panes;
    /// yes closes each still open, the one in front last, so the focus goes
    /// where closing it alone would, and leaves select mode and the
    /// sidebar. No keeps the selection.
    pub fn close_tabs(&mut self, client: ClientId, session: &str, mut tabs: Vec<TabId>) {
        let front = self.session(session).map(|s| s.current);
        tabs.sort_by_key(|t| Some(*t) == front);
        // A line a tab, its programs after its name (a program parked
        // behind the diff too, which closing it ends), and no more lines
        // than a box fits on a small screen, so Yes and No stay in sight.
        const SHOWN: usize = 8;
        // What the question's box shows of a line on this client
        // (`Confirm::draw`'s width less 12), 68 when its size isn't known.
        let width = self
            .clients
            .get(&client)
            .map_or(68, |c| usize::from(c.cols).saturating_sub(12));
        let mut list: Vec<String> = Vec::new();
        for &tab in &tabs {
            if !self.tabs.contains_key(&tab) {
                continue;
            }
            let index = self.tab_number(tab);
            let running: Vec<String> = self
                .panes_with_parked(tab)
                .into_iter()
                .filter_map(|p| self.running_name(p))
                .collect();
            // The programs by name, whole, and the tab's name cut to what
            // is left of the line, so no program is cut away.
            let programs = running.join(", ");
            // The programs and their ` · ` only when there are any.
            let taken = if running.is_empty() {
                0
            } else {
                draw::width(&programs) + 3
            };
            // At least the tab's number and an `…` for its name.
            let room = width
                .saturating_sub(taken)
                .max(draw::width(&index.to_string()) + 2);
            let mut line = draw::cut(&format!("{index} {}", self.tab_label(tab)), room);
            if !running.is_empty() {
                line.push_str(" · ");
                line.push_str(&programs);
            }
            list.push(line);
        }
        if list.len() > SHOWN {
            let more = list.len() - (SHOWN - 1);
            list.truncate(SHOWN - 1);
            list.push(format!("… and {more} more"));
        }
        let n = tabs.len();
        let session = session.to_string();
        self.ask(
            client,
            Confirm::new(format!("Close {n} tabs?")).list(list),
            move |server, client, yes| {
                if !yes {
                    return;
                }
                let (closed, let_go) = server.kill_tabs_saying(&tabs);
                // Back to the pane of the tab now in front, select mode and
                // any / filter ended, as leaving the sidebar ends them, so
                // no cursor is left on a tab that is gone or hidden.
                server.part_mut::<Sidebar>().side(&session).select = None;
                server.sidebar_leave(&session);
                server.dirty_session(&session);
                let tabs = if closed == 1 { "tab" } else { "tabs" };
                let said = format!("Closed {closed} {tabs}.{let_go}");
                server.say(Some(client), &said);
            },
        );
    }

    /// M-w on a tab's sidebar row, or in its Claude pane: the tab, asked as
    /// the prefix's `&` asks, or at once with confirm_close off.
    pub fn close_tab_from_key(&mut self, client: ClientId, tab: TabId) {
        self.close_tab_from_key_then(client, tab, |_| {});
    }

    /// As `close_tab_from_key`, running `closed` once the tab has
    /// closed.
    pub fn close_tab_from_key_then(
        &mut self,
        client: ClientId,
        tab: TabId,
        closed: impl FnOnce(&mut Server) + Send + 'static,
    ) {
        if setting_on(settings::Key::CONFIRM_CLOSE) {
            self.close_tab_then(client, tab, closed);
        } else if self.tabs.contains_key(&tab) {
            self.kill_tab(tab);
            closed(self);
        }
    }

    /// M-w: closes the pane, asking first when its program isn't a shell at
    /// its prompt (confirm.sh's question), unless the confirm_close setting
    /// is off; in the tab's Claude pane, or in a tab whose one pane it is,
    /// it closes the tab instead, since a lone pane closed alone would only
    /// get a fresh shell in its place. The pane
    /// is the one M-w was pressed in, whatever has the focus by the time it
    /// is answered.
    pub fn close_here(&mut self, client: ClientId, pane: PaneId) {
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        let is_tabs_one_pane = self
            .tabs
            .get(&tab)
            .is_some_and(|t| t.layout.panes() == [pane])
            && !self.closes_as_before(pane);
        if self.tab_claude_pane(tab) == Some(pane) || is_tabs_one_pane {
            self.close_tab_from_key(client, tab);
            return;
        }
        self.close_pane_keeping(client, pane, true);
    }

    /// The prefix's `x` and the palette's "Close the pane": the pane alone,
    /// asked about as M-w asks, its tab closing with its last pane.
    pub fn close_pane(&mut self, client: ClientId, pane: PaneId) {
        self.close_pane_keeping(client, pane, false);
    }

    fn close_pane_keeping(&mut self, client: ClientId, pane: PaneId, keep_tab: bool) {
        // Notes beside a pane goes back to its own tab instead (notes-open.sh
        // away, src/notes/serve.rs).
        if self.with(|p: &mut crate::notes::serve::Notes, ctx| p.close(ctx, pane)) {
            return;
        }
        let running = self.running(pane);
        if running.is_none() || !setting_on(settings::Key::CONFIRM_CLOSE) {
            self.close_only_pane(pane, keep_tab);
            return;
        }
        let list: Vec<String> = running.into_iter().filter(|r| !r.is_empty()).collect();
        self.ask(
            client,
            Confirm::new("Close pane?").list(list),
            move |server, _, yes| {
                if yes {
                    server.close_only_pane(pane, keep_tab);
                }
            },
        );
    }

    /// Ends a pane M-w closed and takes it out, leaving its tab: the tab's
    /// last pane (beside Notes, or left last while M-w's question waited)
    /// gets a shell in its place rather than closing the tab, which M-w
    /// closes from its Claude pane, its one pane or its sidebar row. A tool
    /// in a pane's place gives the place back, and Notes' own tab closes
    /// with its last pane, as before. With `keep_tab` off, the last pane closes its
    /// tab.
    pub(crate) fn close_only_pane(&mut self, pane: PaneId, keep_tab: bool) {
        let Some(slot) = self.panes.get(&pane) else {
            return;
        };
        // Notes brought beside it doesn't count: left alone, it would go
        // home and take the tab with it (Notes::orphan).
        let is_tabs_last_pane = self.tabs.get(&slot.tab).is_some_and(|t| {
            let notes_beside = t.opts.get("@notes_beside").map(String::as_str) == Some("1")
                && t.opts.get("@notes").map(String::as_str) != Some("1");
            t.layout.panes().into_iter().all(|p| {
                p == pane
                    || notes_beside
                        && self
                            .panes
                            .get(&p)
                            .is_some_and(|s| s.opts.contains_key("@notes_pane"))
            })
        });
        if keep_tab && is_tabs_last_pane && !self.closes_as_before(pane) {
            // A fresh shell, not other work handed the tab: what the tab is
            // about (its directory, a sealed review) stays, which
            // respawn_pane clears.
            let tab = slot.tab;
            let kept: Vec<(String, String)> = self
                .tabs
                .get(&tab)
                .map(|t| {
                    t.opts
                        .iter()
                        .filter(|(k, _)| crate::mux::respawn::HANDED_OVER.contains(&k.as_str()))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default();
            if let Err(e) = self.respawn_pane(pane, None, None, true) {
                self.say(None, &format!("Couldn't start a shell in the pane: {e:#}"));
            }
            if let Some(t) = self.tabs.get_mut(&tab) {
                t.opts.extend(kept);
            }
            return;
        }
        self.kill_pane(pane);
    }

    /// A tool in a pane's place, Notes, or anything in Notes' own tab: M-w
    /// closes it as the prefix's `x` does, never its tab.
    fn closes_as_before(&self, pane: PaneId) -> bool {
        self.panes.get(&pane).is_some_and(|slot| {
            slot.opts.contains_key(crate::diff::in_place::IN_PLACE)
                || slot.opts.contains_key("@notes_pane")
                || self
                    .tabs
                    .get(&slot.tab)
                    .is_some_and(|t| t.opts.get("@notes").map(String::as_str) == Some("1"))
        })
    }

    /// What a pane runs in front, its command line as `program_line` writes
    /// it, or `None` when it is a
    /// shell at its prompt or its program has ended. A shell running a
    /// command puts it in a process group of its own in front, so the
    /// group in front being the pane's own process, and a shell, is a
    /// prompt.
    pub(crate) fn running(&self, pane: PaneId) -> Option<String> {
        let slot = self.panes.get(&pane)?;
        if slot.pane.exited().is_some() {
            return None;
        }
        let front = slot.pane.foreground_pgid();
        let command = slot.pane.foreground_command().unwrap_or_default();
        if front.is_some() && front == slot.pane.pid() && is_shell(&command) {
            return None;
        }
        let args = front
            .and_then(crate::mux::procinfo::args_of)
            .filter(|args| args.first().is_some_and(|a| !a.trim().is_empty()))
            .unwrap_or_else(|| vec![command]);
        let own_exe = self.own_exe(pane, &args);
        Some(program_line(&args, &own_exe))
    }

    /// The path of the Switchboard that started what a pane runs, for
    /// `app_of`: the pane's own program when the server marked it as one
    /// of its views or tools and it is named as Switchboard is, whatever
    /// binary started it (one a restart moved away from among them), else
    /// the binary the server runs.
    fn own_exe(&self, pane: PaneId, args: &[String]) -> String {
        // src/views/serve.rs's marks, the notes pane's and a tool in a
        // pane's place.
        const MARKS: [&str; 7] = [
            "@pr_view",
            "@ticket_view",
            "@link_view",
            "@checks_view",
            "@notes_pane",
            "@aws_login",
            crate::diff::in_place::IN_PLACE,
        ];
        let marked = self
            .panes
            .get(&pane)
            .is_some_and(|s| MARKS.iter().any(|m| s.opts.contains_key(*m)));
        match args.first() {
            // Still a binary named as Switchboard's, so a mark alone (which
            // a pane's program may set) names no other program a view.
            Some(first) if marked && program_name(first).starts_with("switchboard") => {
                first.clone()
            }
            _ => crate::util::exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    /// What a pane runs in front, by its program's name alone (`claude`
    /// for `/usr/local/bin/claude --resume`), from its first argument as
    /// the kernel has it, never from a command line cut short; `None` as
    /// for `running`.
    fn running_name(&self, pane: PaneId) -> Option<String> {
        self.running(pane)?;
        let slot = self.panes.get(&pane)?;
        let args = slot
            .pane
            .foreground_pgid()
            .and_then(crate::mux::procinfo::args_of)
            .unwrap_or_default();
        // One of Switchboard's apps by what it is, as the close-pane
        // question names it, in a word or two, since every program of a
        // tab shares one line.
        let own_exe = self.own_exe(pane, &args);
        if let Some(app) = app_of(&args, &own_exe, true) {
            return Some(app);
        }
        // Another command of Switchboard's by its subcommand too
        // (`switchboard update`), so it reads as more than Switchboard; only
        // one of its own commands, never another word an argument could be.
        if let [first, sub, ..] = args.as_slice()
            && (program_name(first) == "switchboard" || *first == own_exe)
            && crate::cmd::is_command(sub)
        {
            return Some(format!("switchboard {sub}"));
        }
        let first = args
            .into_iter()
            .next()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| slot.pane.foreground_command())?;
        Some(match title_of(&first) {
            Some((exe, _)) if has_link(exe) => scheme_only(exe),
            Some((exe, _)) => program_name(exe),
            None if has_link(&first) => scheme_only(&first),
            None => program_name(&first),
        })
    }

    // ── Commands ─────────────────────────────────────────────────────────────

    /// `say [-t seconds] [--] text...`: a message on the client used last on
    /// the caller's session.
    pub fn cmd_say(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        let mut seconds = message::SECONDS;
        let mut rest = args;
        while let Some(first) = rest.first() {
            match first.as_str() {
                "-t" => {
                    let Some(n) = rest.get(1).and_then(|n| n.parse::<u64>().ok()) else {
                        return Reply::fail("say: -t needs a number of seconds");
                    };
                    seconds = n;
                    rest = &rest[2..];
                }
                "--" => {
                    rest = &rest[1..];
                    break;
                }
                _ => break,
            }
        }
        let text = rest.join(" ");
        if text.trim().is_empty() {
            return Reply::fail("Usage: switchboard say [-t seconds] <text>");
        }
        let client = self.client_for(caller);
        self.say_for(client, &text, seconds);
        Reply::ok("")
    }

    /// `notice text...`: a notification of its own (`notices::NOTIFY`),
    /// the newest `notices::NOTIFY_KEPT` kept in the list, which the
    /// history keeps past a restart as it keeps every notification.
    pub fn cmd_notice(&mut self, args: &[String]) -> Reply {
        use crate::sidebar::notices::{NOTIFY, NOTIFY_KEPT};
        let text = args.join(" ");
        let text = text.trim();
        if text.is_empty() {
            return Reply::fail("Usage: switchboard notice <text>");
        }
        let now = crate::util::now_ms();
        let mut items = self
            .part::<Notices>()
            .list
            .get(NOTIFY)
            .cloned()
            .unwrap_or_default();
        let id = match items
            .iter()
            .filter(|i| i.id.starts_with(&now.to_string()))
            .count()
        {
            0 => now.to_string(),
            n => format!("{now}-{n}"),
        };
        items.insert(0, crate::items::Item::new(id, text).time(now));
        items.truncate(NOTIFY_KEPT);
        self.set_notices(NOTIFY, items);
        Reply::ok("")
    }

    /// `tip <name>` shows a tip (once), `tip seen <name>` marks it shown,
    /// `tip reset` shows every tip again.
    pub fn cmd_tip(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        match args {
            [what] if what == "reset" => {
                self.reset_tips();
                Reply::ok("")
            }
            [what, name] if what == "seen" => {
                self.tip_seen(name);
                Reply::ok("")
            }
            [name] => {
                if tip::text_of(name, None).is_none() {
                    return Reply::fail(format!("tip: no tip named {name}"));
                }
                let client = self.client_for(caller);
                self.tip(name, client);
                Reply::ok("")
            }
            _ => Reply::fail(format!(
                "Usage: switchboard tip <name> | seen <name> | reset  (tips kept in {})",
                paths::tilde(tip::seen_file())
            )),
        }
    }
}

/// A program's name without its folder: `claude` for
/// `/usr/local/bin/claude`.
fn program_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// A command line as the close questions list it: the program by its name
/// rather than its path, its arguments after it with paths under the home
/// written from `~`, cut to 60 columns (`npm run dev`, `vim ~/code/a.rs`),
/// and Switchboard's own apps by what they are (Notes, the diff, the PR
/// view).
fn program_line(args: &[String], own_exe: &str) -> String {
    let Some((first, rest)) = args.split_first() else {
        return String::new();
    };
    if let Some(app) = app_of(args, own_exe, false) {
        return draw::cut(&app, 60);
    }
    let name = match title_of(first) {
        // A title that starts with a link, by its scheme alone.
        Some((exe, _)) if has_link(exe) => scheme_only(exe),
        Some((exe, title)) => {
            // Up to the first word holding a link, which may run on past a
            // space the title lost its boundary at, so nothing after it.
            let words: Vec<&str> = title.split(' ').collect();
            let shown = match words.iter().position(|w| has_link(w)) {
                Some(at) => {
                    let mut kept: Vec<String> = words[..at].iter().map(|w| w.to_string()).collect();
                    // Only its scheme: where its user or host ends is lost
                    // with the boundaries.
                    kept.push(scheme_only(words[at]));
                    kept.join(" ")
                }
                None => title.to_string(),
            };
            format!("{} {shown}", program_name(exe))
        }
        None if has_link(first) => scheme_only(first),
        None => program_name(first),
    };
    // A local path: an argument of its own, or an option's value after `=`
    // (`--dir=/…`). Nothing after a `:`, which may name a path on another
    // host (`scp host:/…`).
    // From `~`, the rest kept exactly as written (a trailing slash, or
    // rsync's `/./`, says what is copied).
    // The home without a trailing slash, so `HOME=/home/me/` matches too.
    let home = crate::paths::home().display().to_string();
    let home = home.trim_end_matches('/');
    let from_home = |path: &str| match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
            format!("~{rest}")
        }
        _ => path.to_string(),
    };
    // A link's word first, so no path rule shows what follows its host.
    let short = |arg: &String| {
        let arg = without_query(arg);
        match arg.split_once('=') {
            Some((key, value)) if key.starts_with('-') && value.starts_with('/') => {
                format!("{key}={}", from_home(value))
            }
            _ if arg.starts_with('/') => from_home(&arg),
            _ => arg,
        }
    };
    // Claude's settings given as JSON (Switchboard's statusline among them,
    // `plugin::settings_args`) left out, so its session shows.
    // Claude however it runs (its version's name, npm's script under node),
    // as the agents know it.
    let is_claude = crate::agent::sessions::is_claude_name(&name, || Some(args.to_vec()));
    let mut shown: Vec<&String> = Vec::new();
    let mut words_left = rest.iter();
    let json = |v: &str| matches!(serde_json::from_str(v), Ok(serde_json::Value::Object(_)));
    while let Some(arg) = words_left.next() {
        // After `--`, the prompt's words, shown as they are.
        if arg == "--" {
            shown.push(arg);
            shown.extend(words_left.by_ref());
            break;
        }
        if is_claude && arg == "--settings" {
            match words_left.next() {
                Some(v) if json(v) => continue,
                Some(v) => shown.extend([arg, v]),
                None => shown.push(arg),
            }
            continue;
        }
        if is_claude && arg.strip_prefix("--settings=").is_some_and(json) {
            continue;
        }
        shown.push(arg);
    }
    let words = std::iter::once(name.clone()).chain(shown.into_iter().map(short));
    draw::cut(&words.collect::<Vec<_>>().join(" "), 60)
}

/// What one of Switchboard's own apps is, by its command line, as the
/// close questions name it: whole for the close-pane question (`the diff
/// of uncommitted changes`), and in a word or two with `short` for the
/// close-tabs one, where a tab's programs share a line (`uncommitted
/// diff`); `None` for any other program, the pager among them, which
/// lists by its command and file.
fn app_of(args: &[String], own_exe: &str, short: bool) -> Option<String> {
    let (first, rest) = args.split_first()?;
    // A rewritten title (`npm exec @team/switchboard-notes`, or one holding
    // a link) is never one, unless it is the very path of the binary the
    // server runs.
    if first != own_exe && (title_of(first).is_some() || has_link(first)) {
        return None;
    }
    // Switchboard's own command and its words: `switchboard`, or the
    // binary the server runs by its path, which starts the views under
    // whatever name it has.
    let mut words: Vec<&str> = match program_name(first).as_str() {
        "switchboard-notes" => vec!["notes"],
        "switchboard-diff" => vec!["diff"],
        _ if first == own_exe => vec![],
        "switchboard" => vec![],
        _ => return None,
    };
    words.extend(rest.iter().map(String::as_str));
    let (long, brief) = match words.as_slice() {
        // The app itself, which takes no words; `open`, `shown` and the
        // rest only ask it something.
        ["notes"] => ("Notes", "Notes"),
        // Not the story told in the background (`--ahead`, `--plan`),
        // which draws nothing.
        ["diff", rest @ ..] if rest.iter().any(|a| *a == "--ahead" || *a == "--plan") => {
            return None;
        }
        ["diff", rest @ ..] if rest.contains(&"--working") => {
            ("the diff of uncommitted changes", "uncommitted diff")
        }
        ["diff", ..] => ("the diff", "diff"),
        ["pr-view", "--checks", ..] => ("the PR's failing checks", "PR checks"),
        ["pr-view", ..] => ("the PR view", "PR view"),
        ["ticket-view", ..] => ("the ticket view", "ticket view"),
        ["link-view", ..] => ("the link view", "link view"),
        ["pr-image", "--ticket", ..] => ("the ticket's images", "ticket images"),
        ["pr-image", ..] => ("the PR's images", "PR images"),
        ["aws-login", ..] => ("the AWS sign-in", "AWS sign-in"),
        ["setup", ..] => ("Switchboard's setup", "setup"),
        ["update", rest @ ..] if rest.contains(&"--setup") => ("Switchboard's setup", "setup"),
        _ => return None,
    };
    Some(if short { brief } else { long }.to_string())
}

/// Whether a word holds a link (`http://` or `https://`, in any case).
fn has_link(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    lower.contains("http://") || lower.contains("https://")
}

/// A word holding a link up to the link's scheme, then `…`
/// (`next=https://…`), when nothing of the rest can be told apart safely.
fn scheme_only(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    let end = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| lower.find(scheme).map(|at| at + scheme.len()))
        .min()
        .unwrap_or(word.len());
    format!("{}…", &word[..end])
}

/// A word holding a link (`http://`, `https://`, in any case, anywhere
/// in it) up to the link's host, its user and password left out and an
/// `…` for whatever follows the host, where a link keeps its credentials
/// (`--url=https://a.dev/…`); any other word as it is.
fn without_query(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    let Some((start, scheme)) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| lower.find(scheme).map(|at| (at, scheme.len())))
        .min()
    else {
        return word.to_string();
    };
    let authority_at = start + scheme;
    let rest = &word[authority_at..];
    // Its host, to the first character a host or port can't hold; none
    // when an `@` comes before the link's path, query or fragment, since
    // whatever is before it is a user and password, which may hold any
    // punctuation, so nothing of it is shown.
    let path_at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host_end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || ".-_:[]".contains(c)))
        .unwrap_or(rest.len());
    // Shown only when it ends cleanly, at a path, a query, a fragment or
    // the word's end, so an escaped `@` or a quote can't hide a user.
    let ends_cleanly = host_end == path_at;
    let host = if rest[..path_at].contains('@') || !ends_cleanly {
        ""
    } else {
        &rest[..host_end]
    };
    let more = match () {
        _ if host.len() == rest.len() => "",
        _ if host.is_empty() => "…",
        _ => "/…",
    };
    format!("{}{host}{more}", &word[..authority_at])
}

/// A title a program wrote over its arguments (npm on Linux: `npm exec
/// @scope/x` all in its first one), as its program and the rest; `None`
/// for a word alone or a path, one with a space in a folder's name
/// included (`./Build Tools/bin/worker`), whose first word holds a `/`.
fn title_of(first: &str) -> Option<(&str, &str)> {
    // A path's title too when a link follows it, so the link's words are
    // shown as a title's are, never as part of the program's name.
    first
        .split_once(' ')
        .filter(|(exe, rest)| !exe.contains('/') || has_link(rest))
}

/// Whether a program is a shell, by its name (a login shell's has a `-`
/// before it).
fn is_shell(command: &str) -> bool {
    const SHELLS: &[&str] = &[
        "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "oksh", "yash", "ash", "tcsh", "csh",
        "nu", "elvish", "xonsh", "pwsh",
    ];
    let name = command.trim_start_matches('-');
    let name = name.rsplit('/').next().unwrap_or(name);
    SHELLS.contains(&name)
}

crate::mux::part::core_part!(crate::ui::Ui, "the overlays", crate::ui::UiEvent => ui_event);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_close_question_lists_a_program_by_its_name() {
        let line = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            program_line(&args, "/opt/sb/switchboard-0.2.0")
        };
        // As the formatter matches it, without a trailing slash.
        let home = crate::paths::home().display().to_string();
        let home = home.trim_end_matches('/');
        assert_eq!(line(&["/usr/local/bin/npm", "run", "dev"]), "npm run dev");
        // Claude's JSON settings, Switchboard's statusline among them, left
        // out so its session shows; a settings file's path kept.
        assert_eq!(
            line(&[
                "claude",
                "--settings",
                "{\"statusLine\":{}}",
                "--resume",
                "ab-1"
            ]),
            "claude --resume ab-1"
        );
        assert_eq!(
            line(&["claude", "--settings={\"a\":1}", "--resume", "ab-1"]),
            "claude --resume ab-1"
        );
        assert_eq!(
            line(&[
                "node",
                "/opt/bin/claude",
                "--settings",
                "{}",
                "--resume",
                "ab-1"
            ]),
            "node /opt/bin/claude --resume ab-1"
        );
        assert_eq!(
            line(&[
                "node",
                "--no-warnings",
                "/opt/bin/claude",
                "--settings",
                "{}",
                "-c"
            ]),
            "node --no-warnings /opt/bin/claude -c"
        );
        assert_eq!(
            line(&[
                "node",
                "/n/@anthropic-ai/claude-code/cli.js",
                "--settings",
                "{}",
                "-c"
            ]),
            "node /n/@anthropic-ai/claude-code/cli.js -c"
        );
        assert_eq!(
            line(&["claude", "--settings", "s.json", "-c"]),
            "claude --settings s.json -c"
        );
        assert_eq!(
            line(&["claude", "--settings", "{team}.json", "--", "--settings={}"]),
            "claude --settings {team}.json -- --settings={}"
        );
        assert_eq!(
            line(&["/usr/bin/vim", &format!("{home}/code/a.rs")]),
            "vim ~/code/a.rs"
        );
        assert_eq!(
            line(&["node", &format!("--dir={home}/code")]),
            "node --dir=~/code"
        );
        // A literal holding `=` and a path on another host stay as they
        // are (however long the home, which the 60 columns may cut).
        let literal = line(&["grep", &format!("p={home}/x")]);
        assert!(literal.starts_with("grep p=/") && !literal.contains('~'));
        let remote = line(&["scp", &format!("host:{home}/f"), "."]);
        assert!(remote.starts_with("scp host:/") && !remote.contains('~'));
        assert_eq!(line(&["lazygit"]), "lazygit");
        assert_eq!(
            line(&["rsync", &format!("{home}/p/"), "b:d"]),
            "rsync ~/p/ b:d"
        );
        assert_eq!(
            line(&["rsync", "-R", &format!("{home}/./d/"), "b/"]),
            "rsync -R ~/./d/ b/"
        );
        // A word holding a link shows it up to its host, nothing of its
        // user, password, path or query.
        let link = |args: &[&str], shown: &str| assert_eq!(line(args), shown);
        link(
            &["link-view", "https://a.dev/f?token=secret"],
            "link-view https://a.dev/…",
        );
        link(&["worker https://a.dev/f?token=secret"], "worker https://…");
        link(&["/usr/bin/worker https://a.dev"], "worker https://…");
        link(&["https://a.dev/f?token=secret"], "https://…");
        link(&["https://a.dev/f?sig=x https://b.dev/"], "https://…");
        link(
            &["worker https://a.dev/?q=two words&token=secret"],
            "worker https://…",
        );
        link(
            &["/usr/bin/worker https://a.dev/f?token=secret"],
            "worker https://…",
        );
        link(&["curl", "-4xhttp://u:pw@p.dev"], "curl -4xhttp://…");
        link(
            &["curl", "-d", "one=https://a.dev/&two=https://u:pw@b.dev/"],
            "curl -d one=https://a.dev/…",
        );
        link(
            &["wget", "--post-data=next=https://a.dev/?sig=x"],
            "wget --post-data=next=https://a.dev/…",
        );
        link(
            &["git", "-c", "http.proxy=https://u:pw@p.dev", "fetch"],
            "git -c http.proxy=https://… fetch",
        );
        link(
            &["curl", "--url=HTTPS://me:pw@a.dev"],
            "curl --url=HTTPS://…",
        );
        link(&["curl", "https://a.dev"], "curl https://a.dev");
        link(
            &["curl", "https://a.dev:8080/x"],
            "curl https://a.dev:8080/…",
        );
        link(
            &["curl", "next=https://me:s%40a.dev/f"],
            "curl next=https://…",
        );
        link(
            &["curl", "-d", "{\"u\":\"https://al:s\\u0040a.dev/f\"}"],
            "curl -d {\"u\":\"https://…",
        );
        link(&["curl", "https://w:s!@a.test/f"], "curl https://…");
        link(
            &["curl", "-d", "{\"url\":\"https://a.dev\",\"token\":\"x\"}"],
            "curl -d {\"url\":\"https://…",
        );
        link(
            &["curl", "--request-target=/r?next=https://a.dev/?sig=x"],
            "curl --request-target=/r?next=https://a.dev/…",
        );
        link(&["rg", "https?://a.dev"], "rg https?://a.dev");
        link(&["rg", "https:/a.dev/v1?"], "rg https:/a.dev/v1?");
        assert_eq!(line(&["./Build Tools/bin/worker", "-v"]), "worker -v");
        assert_eq!(
            line(&["npm exec @angular/cli serve"]),
            "npm exec @angular/cli serve"
        );
        let bin = "/usr/local/bin/switchboard".to_string();
        assert_eq!(line(&[&bin, "notes"]), "Notes");
        assert_eq!(line(&[&bin, "notes", "shown"]), "switchboard notes shown");
        assert_eq!(line(&[&bin, "diff"]), "the diff");
        assert_eq!(
            line(&[&bin, "diff", "--working"]),
            "the diff of uncommitted changes"
        );
        assert_eq!(line(&[&bin, "diff", "--ahead"]), "switchboard diff --ahead");
        assert_eq!(line(&[&bin, "pr-view", "/x"]), "the PR view");
        assert_eq!(
            line(&[&bin, "pr-view", "--checks", "/x"]),
            "the PR's failing checks"
        );
        assert_eq!(line(&[&bin, "ticket-view", "X-1"]), "the ticket view");
        assert_eq!(
            line(&[&bin, "link-view", "https://a.dev/x"]),
            "the link view"
        );
        assert_eq!(
            line(&[&bin, "pr-image", "--ticket", "X-1"]),
            "the ticket's images"
        );
        assert_eq!(
            line(&[&bin, "view", "--log", &format!("{home}/job.log")]),
            "switchboard view --log ~/job.log"
        );
        assert_eq!(line(&[&bin, "tabs"]), "switchboard tabs");
        assert_eq!(line(&[&bin, "aws-login"]), "the AWS sign-in");
        assert_eq!(line(&[&bin, "setup", "--check"]), "Switchboard's setup");
        assert_eq!(
            line(&[&bin, "update", "--setup", "--hold"]),
            "Switchboard's setup"
        );
        assert_eq!(line(&["/opt/sb/switchboard-0.2.0", "diff"]), "the diff");
        assert_eq!(
            line(&["switchboard-backup", "notes"]),
            "switchboard-backup notes"
        );
        assert_eq!(line(&["/opt/x/pr-view", "--checks"]), "pr-view --checks");
        let brief = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            app_of(&args, "/opt/sb/switchboard-0.2.0", true)
        };
        assert_eq!(
            brief(&[&bin, "diff", "--working"]).as_deref(),
            Some("uncommitted diff")
        );
        assert_eq!(brief(&["vim"]), None);
        assert_eq!(brief(&["npm exec @team/switchboard-notes"]), None);
        assert_eq!(brief(&["https://a.test/switchboard-notes"]), None);
        let spaced = "/opt/Sb Tools/switchboard".to_string();
        let diff = [spaced.clone(), "diff".to_string(), "--working".to_string()];
        let spaced_diff = [
            "/opt/Sb Tools/switchboard-diff".to_string(),
            "--working".to_string(),
        ];
        assert_eq!(
            app_of(&spaced_diff, "", true).as_deref(),
            Some("uncommitted diff")
        );
        assert_eq!(
            app_of(&diff, &spaced, true).as_deref(),
            Some("uncommitted diff")
        );
        let notes = "/x/switchboard-notes".to_string();
        assert_eq!(
            app_of(std::slice::from_ref(&notes), &notes, false).as_deref(),
            Some("Notes")
        );
        assert_eq!(line(&["/usr/bin/diff", "a", "b"]), "diff a b");
        let long = line(&["/bin/sleep", &"9".repeat(80)]);
        assert_eq!(draw::width(&long), 60);
        assert!(long.starts_with("sleep 999"));
    }

    #[test]
    fn a_program_is_named_without_its_folder() {
        assert_eq!(program_name("/usr/local/bin/claude"), "claude");
        assert_eq!(
            program_name("/Applications/Visual Studio Code.app/Contents/MacOS/Electron"),
            "Electron"
        );
        assert_eq!(program_name("sleep"), "sleep");
    }

    #[test]
    fn shells_are_known_by_name() {
        assert!(is_shell("zsh"));
        assert!(is_shell("-zsh"));
        assert!(is_shell("/bin/sh"));
        assert!(!is_shell("sleep"));
        assert!(!is_shell("claude"));
        assert!(!is_shell(""));
    }
}

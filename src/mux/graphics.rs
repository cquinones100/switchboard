//! How every picture Switchboard draws reaches a terminal: the one place
//! that decides it, and the one that writes kitty's graphics commands.
//!
//! A picture is one of two kinds. The server's own (src/ui/images.rs:
//! UX 2.0's image atoms, board 6's lane and chart, mission control's
//! diagrams and Slack pictures, the picture shown full size by
//! src/ui/picture.rs) are described into a frame: each writes kitty's
//! Unicode placeholder cells where it goes (U+10EEEE, marked with their
//! row and column and colored with its id) and adds a `Placed` to the
//! frame's `images`, saying how to raster it, or draws its text form where
//! the frame carries no `Graphics`. The panes' (Notes, the image view, the
//! PR and ticket views: crates/notes/src/images.rs, src/views/) are given by a
//! pane's program as kitty's graphics commands and its placeholder cells,
//! which reach the server through the pane, only from the panes allowed to
//! send them (src/mux/passthrough.rs). Either way a picture's placeholders
//! ride in the frame as text, so it is placed, scrolled, cut off and
//! covered exactly as they are.
//!
//! Which way it reaches a terminal is chosen here, never by a caller, by
//! Settings' "Image protocol" (`image_protocol`, `for_terminal`): `kitty`
//! or `sixel` gives every terminal that way, as chosen, whatever it is;
//! `auto`, the default and the only choice that looks at the terminal,
//! gives each attached the way it says it takes: kitty's where it speaks
//! it (Ghostty, kitty), sixel where it says it draws sixel when asked as it
//! attaches (its DA1 answer), as Windows Terminal from 1.22 and the
//! VT340's other heirs do, and neither elsewhere.
//!
//! - kitty (`Protocol::Kitty`): the panes' commands passed on as they came,
//!   and the server's images sent inline (`t=d`) by each client's
//!   `ImageCache`, placed by their placeholders, which the terminal draws
//!   them on, or, for the shadow under a box, directly under the text
//!   (`z=-1`);
//! - sixel (`Protocol::Sixel`): the panes' commands kept rather than
//!   passed on, and every picture of either kind drawn by the server as
//!   sixel where its placeholders still show once everything is drawn,
//!   beside the frame's cells, the placeholders blanked (src/mux/sixel). A
//!   sixel is drawn over its cells and can't sit under text, so the shadow
//!   under a box is its text form there, half blocks along the box's edges;
//! - neither (`auto`, for a terminal that takes neither): each of the
//!   server's images is its text form (as with Settings' `server_images`
//!   off), a picture's cells blank rather than the placeholder's box
//!   (`pictures_blank`), the panes' commands are still passed on, as a
//!   terminal drops a string it doesn't know, and the apps in panes draw
//!   their pictures as text (`apps_draw`).
//!
//! A native client (src/mux/native) is no terminal: the setting says
//! nothing of it, and either kind of picture reaches it as pixels by a key
//! (`Protocol::Native`), the panes' commands kept as for sixel.
//!
//! So with `auto` a Ghostty and a Windows Terminal attached at once each
//! get the pictures their own way. `switchboard headless`, which reads
//! kitty's alone, says it is Ghostty, so it shows them with `auto` or
//! `kitty` chosen.
//!
//! Everything else drawn one way for one terminal and another for the rest
//! is decided here too, so a terminal without a feature gets a stand-in
//! rather than whatever a caller assumed: the rounded ends of kit's objects
//! (a chip, a keycap, a cell, an input), the half circles U+E0B6 and
//! U+E0B4, as sixel pictures of them for a terminal that gets sixel (the
//! frame's glyphs read back and drawn as pictures once it is drawn, as its
//! images are, src/mux/sixel), as the glyphs for one that draws them
//! itself (Ghostty) otherwise, and as a space of the object's fill
//! elsewhere (`ends`); the mouse pointer's shapes, sent only to a terminal that takes
//! them (`pointer_shapes`); and the canvas's truecolor, for a terminal that
//! draws it, Windows Terminal among them by the word its client adds when
//! `WT_SESSION` is set, else the 256-color palette (`truecolor`). Callers
//! ask these and never read a terminal's name; tests/it/graphics.rs fails
//! on any file that does, outside those that say what a terminal is (the
//! client, the headless reader) or set one up.
//!
//! Nothing else writes kitty's graphics commands or a sixel: this module
//! writes the one, src/mux/sixel/encode.rs the other, and
//! tests/it/graphics.rs fails on any other file in src/ whose source writes
//! either out (or any DCS, tmux's passthrough among them), as an escape in
//! a string or the byte in an array. The server's images are
//! always sent with their data inline, never a file's path, which would
//! have the terminal read any file of yours: only the pictures Notes and
//! the image view give by their PNG's path (`by_path`) name one, and only
//! their own panes may pass those on. The browser view's frames, which
//! come on a channel of their own (src/mux/frames.rs), may go to a
//! terminal on this computer by the name of a shared-memory object
//! (`t=s`, `frames_way`), always one the server made for it
//! (`shared_memory`), never a name a pane gives.
//!
//! Each client keeps what its terminal was sent (`ImageCache`, in its
//! `compose::Screen`), by a stable id its caller names, with a key made of
//! what the image is drawn from: one whose key is unchanged isn't sent
//! again, one that changed replaces the old under the same id, and one no
//! longer placed is deleted, so the terminal never collects images.
//! Anything that may have cleared the terminal (an attach, a resize,
//! `Screen::invalidate`, a new build after `switchboard upgrade`, whose
//! screen starts empty) sends them all again, as it does the sixels.
//!
//! New with the Rust port, with no tmux-version file behind it (tmux passed
//! the notes pane's commands on and the server drew no pictures of its
//! own): its code was gathered here from where each kind of picture chose
//! its own way, `ImageCache` and its commands from src/ui/images.rs, the
//! commands given by a path and tmux's wrapping from crates/notes/src/images.rs
//! and src/views/image/mod.rs, and `apps_draw` from Notes' `terminal_can`.

use crate::settings::Key;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::server::{Client, Server};
use crate::ui::images::{Placed, Spot, png};
use crate::util;

/// How pictures reach a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// kitty's graphics protocol, placed by Unicode placeholders.
    Kitty,
    /// Sixel, drawn by the server over the placeholders' cells.
    Sixel,
    /// Pixels by a key, which a native client draws itself
    /// (src/mux/native).
    Native,
}

/// How a frame's images reach its client: by which protocol, and the
/// cell's size in the pixels they are rastered at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Graphics {
    pub protocol: Protocol,
    pub cell: (u16, u16),
}

impl Graphics {
    pub fn kitty(cell: (u16, u16)) -> Graphics {
        Graphics {
            protocol: Protocol::Kitty,
            cell,
        }
    }

    pub fn sixel(cell: (u16, u16)) -> Graphics {
        Graphics {
            protocol: Protocol::Sixel,
            cell,
        }
    }

    pub fn native(cell: (u16, u16)) -> Graphics {
        Graphics {
            protocol: Protocol::Native,
            cell,
        }
    }

    /// Whether a picture can sit under the frame's text (the shadow under
    /// a box): kitty places one there; a sixel is drawn over its cells.
    pub fn under_text(&self) -> bool {
        self.protocol == Protocol::Kitty
    }
}

/// What Settings' "Image protocol" (`image_protocol`) chooses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chosen {
    /// By the terminal, the only choice that looks at it: kitty's protocol
    /// where it speaks it (Ghostty, kitty), sixel where its answer to
    /// "what are you" (DA1) says it draws sixel (Windows Terminal from
    /// 1.22, foot, WezTerm, xterm with sixel, mlterm), neither elsewhere.
    #[default]
    Auto,
    /// Kitty's protocol for every terminal, as chosen.
    Kitty,
    /// Sixel for every terminal, as chosen.
    Sixel,
}

fn chosen_of(value: Option<serde_json::Value>) -> Chosen {
    match value.as_ref().and_then(|v| v.as_str()) {
        Some("kitty") => Chosen::Kitty,
        Some("sixel") => Chosen::Sixel,
        _ => Chosen::Auto,
    }
}

/// What is chosen, from the settings as the server last read them.
pub fn chosen() -> Chosen {
    chosen_of(crate::settings::cached(Key::IMAGE_PROTOCOL))
}

/// The same from the settings file as it is now, for a program that reads
/// them once (Notes, the views).
pub fn chosen_now() -> Chosen {
    chosen_of(crate::settings::setting(Key::IMAGE_PROTOCOL))
}

/// The word the server adds to what a client attached as once its
/// terminal's answer to "what are you" (DA1) says it draws sixel
/// (`Server::terminal_answered`), asked as it attaches.
pub const ANSWERS_SIXEL: &str = "answers-sixel";

/// The word added once that answer says it doesn't.
pub const ANSWERS_NO_SIXEL: &str = "answers-no-sixel";

/// The word the server gives what a native client (src/mux/native) attached
/// as, and takes out of any other's: it draws everything itself, whatever
/// "Image protocol" chooses for terminals.
pub const NATIVE: &str = "switchboard-native";

/// What a client attached as, with `NATIVE` in it only for a native one.
pub fn attached_as(term: &str, native: bool) -> String {
    let words = term.split_whitespace().filter(|w| *w != NATIVE);
    words
        .chain(native.then_some(NATIVE))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether what a client attached as carries `word` (`ANSWERS_SIXEL`,
/// `ANSWERS_NO_SIXEL`, `NATIVE`).
fn says(term: &str, word: &str) -> bool {
    term.split_whitespace().any(|w| w == word)
}

/// How pictures reach a terminal that says it is `term`, with `chosen`:
/// `kitty` or `sixel` that way for every terminal, as chosen; only `auto`
/// goes by the terminal, kitty's where it speaks it, sixel where its DA1
/// answer said it draws sixel, neither elsewhere. A native client is no
/// terminal and has one way.
fn way(term: &str, chosen: Chosen) -> Option<Protocol> {
    if says(term, NATIVE) {
        return Some(Protocol::Native);
    }
    match chosen {
        Chosen::Kitty => Some(Protocol::Kitty),
        Chosen::Sixel => Some(Protocol::Sixel),
        Chosen::Auto if speaks_kitty(term) => Some(Protocol::Kitty),
        Chosen::Auto if says(term, ANSWERS_SIXEL) => Some(Protocol::Sixel),
        Chosen::Auto => None,
    }
}

/// The way an app in a pane guesses for its terminal when the server is
/// too old to say what the session's terminals get (`workspace_draws`),
/// since it can't see their answers: `way`, and, with `auto`, sixel for
/// Windows Terminal (by the `WT_SESSION` the panes keep) unless it answered
/// that it doesn't draw it. Also the server's own count of a Windows
/// Terminal that hasn't answered yet (`may_get_sixel`).
fn guessed_way(term: &str, chosen: Chosen) -> Option<Protocol> {
    way(term, chosen).or_else(|| {
        (chosen == Chosen::Auto
            && !says(term, ANSWERS_NO_SIXEL)
            && term
                .to_lowercase()
                .contains(&WINDOWS_TERMINAL.to_lowercase()))
        .then_some(Protocol::Sixel)
    })
}

/// What the terminal an app runs in says it is, as a client attaching from
/// it would (src/mux/client.rs's `attaching_as`); in a pane, the workspace's
/// terminal's `TERM_PROGRAM` and `WT_SESSION`, which the panes keep.
fn this_terminal() -> String {
    super::client::attaching_as(|name| std::env::var(name).ok())
}

/// Whether a terminal, by its `TERM` or `TERM_PROGRAM`, speaks kitty's
/// graphics protocol with placeholders: Ghostty and kitty do.
pub fn speaks_kitty(term: &str) -> bool {
    is_ghostty(term) || term.to_lowercase().contains("kitty")
}

/// Whether a terminal, by its `TERM` or `TERM_PROGRAM`, is Ghostty.
fn is_ghostty(term: &str) -> bool {
    term.to_lowercase().contains("ghostty")
}

/// The word for a terminal program's version in what a client attaches as
/// (`ghostty=1.4.0`); `None` where either isn't said, or isn't one word.
pub fn version_word(program: &str, version: &str) -> Option<String> {
    let one_word = |w: &str| !w.is_empty() && !w.contains(char::is_whitespace);
    (one_word(program) && one_word(version)).then(|| format!("{program}={version}"))
}

/// Ghostty's version in what a client attached as, where it says one.
fn ghostty_version(term: &str) -> Option<&str> {
    term.split_whitespace().find_map(|w| {
        let (program, version) = w.split_once('=')?;
        program.eq_ignore_ascii_case("ghostty").then_some(version)
    })
}

/// Whether a terminal is asked its version as it attaches: a Ghostty whose
/// client didn't say it, since its frames go by it (`takes_updates`).
pub fn asks_version(term: &str) -> bool {
    is_ghostty(term) && ghostty_version(term).is_none()
}

/// What asks a terminal its name and version (XTVERSION, `CSI > 0 q`).
pub const VERSION_QUERY: &[u8] = b"\x1b[>0q";

/// A terminal's answer to `VERSION_QUERY`, `DCS > | <text> ST`: its text,
/// `ghostty 1.4.0`.
pub fn version_answer(raw: &[u8]) -> Option<&str> {
    let body = raw.strip_prefix(b"\x1bP>|")?;
    let body = body
        .strip_suffix(b"\x1b\\")
        .or_else(|| body.strip_suffix(b"\x07"))?;
    std::str::from_utf8(body).ok()
}

/// Whether a terminal takes kitty's frame updates (`a=f`): kitty, and
/// Ghostty from 1.4 on, a build on the way to 1.4.0 (`1.4.0-main+…`), which
/// may not, and one whose version isn't known counting as older.
fn takes_updates(term: &str) -> bool {
    if !is_ghostty(term) {
        return speaks_kitty(term);
    }
    let Some(version) = ghostty_version(term) else {
        return false;
    };
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts = numbers.split('.').map(|n| n.parse::<u32>().ok());
    let (Some(Some(major)), Some(Some(minor))) = (parts.next(), parts.next()) else {
        return false;
    };
    let said = (major, minor, parts.next().flatten().unwrap_or(0));
    said > (1, 4, 0) || (said == (1, 4, 0) && !version.contains('-'))
}

/// Whether a terminal gets sixel or may once it answers DA1: one that does,
/// or, with `auto`, Windows Terminal (`guessed_way`), whose answer comes a
/// moment after it attaches, by when a view may already have given a
/// picture again, which would otherwise be dropped.
pub fn may_get_sixel(term: &str) -> bool {
    guessed_way(term, chosen()) == Some(Protocol::Sixel)
}

/// Whether a terminal's picture cells are blanked rather than sent as the
/// placeholder's box: one that gets neither way. The apps in panes draw
/// pictures only where the server said a terminal showing their session
/// gets them (`show @graphics`), so cells left for one that doesn't are
/// for another, or for one that has gone since they asked, and a program
/// of yours never has its pictures passed on.
pub fn pictures_blank(term: &str) -> bool {
    for_terminal(term).is_none()
}

/// How pictures reach a terminal that says it is `term` (what it attached
/// as), by Settings' "Image protocol" (`way`): the protocol chosen, or,
/// with `auto`, the default, the one the terminal takes.
pub fn for_terminal(term: &str) -> Option<Protocol> {
    way(term, chosen())
}

/// How the pictures of the panes allowed to send them reach a terminal:
/// their commands passed on (to one that draws neither protocol too, which
/// drops them), or, for one that gets sixel, kept and drawn by the server.
pub fn for_panes(term: &str) -> Protocol {
    match for_terminal(term) {
        Some(Protocol::Sixel) => Protocol::Sixel,
        Some(Protocol::Native) => Protocol::Native,
        _ => Protocol::Kitty,
    }
}

/// How the server's own images reach a terminal: as `for_terminal` says,
/// with Settings' `server_images` on; `None`, their text forms, otherwise.
pub fn for_server(term: &str) -> Option<Protocol> {
    if crate::settings::is_on(Key::SERVER_IMAGES) {
        for_terminal(term)
    } else {
        None
    }
}

/// What the workspace an app runs in draws for the terminals showing its
/// pane's session, as the server says (`show @graphics`,
/// `Server::graphics_for_pane`): the words `kitty`, `sixel`, `round`, or
/// `none`. `None` outside the workspace, or from a server too old to say.
fn workspace_draws() -> Option<String> {
    if !super::socket::in_pane() {
        return None;
    }
    let said = super::socket::ask_ok(&["show", "@graphics"]).ok()?;
    let said = said.trim();
    (!said.is_empty()).then(|| said.to_string())
}

/// Whether an app (Notes, the views) draws its pictures: in the workspace,
/// where a terminal showing its pane's session gets them, kitty's or sixel,
/// as the server says, since only it has the terminals' answers; outside
/// it, or with a server too old to say, by the way the terminal it runs in
/// gets (`guessed_way`, from `$TERM` and `$TERM_PROGRAM`, which the panes
/// keep as the workspace's): kitty's, which the app writes itself, or
/// sixel in a pane, which the workspace draws from what the app gives it.
pub fn apps_draw() -> bool {
    match workspace_draws() {
        Some(said) => said
            .split_whitespace()
            .any(|w| w == "kitty" || w == "sixel"),
        None => match guessed_way(&this_terminal(), chosen_now()) {
            Some(Protocol::Kitty | Protocol::Native) => true,
            Some(Protocol::Sixel) => super::socket::in_pane(),
            None => false,
        },
    }
}

/// The word a client adds to what it attaches as when it runs in Windows
/// Terminal (`WT_SESSION` set), whose `TERM` says only `xterm-256color`.
pub const WINDOWS_TERMINAL: &str = "WindowsTerminal";

/// Whether a terminal draws truecolor, so the dark theme is drawn in the
/// UX 2.0 canvas's colors for it (crates/ui/src/theme.rs): it says so
/// (`COLORTERM`'s `truecolor` or `24bit`), or it is Ghostty, kitty or
/// Windows Terminal, which always do; else the 256-color palette.
pub fn truecolor(term: &str) -> bool {
    let term = term.to_lowercase();
    let windows_terminal = WINDOWS_TERMINAL.to_lowercase();
    says(&term, NATIVE)
        || ["truecolor", "24bit", "ghostty", "kitty", &windows_terminal]
            .iter()
            .any(|w| term.contains(w))
}

/// Whether a terminal takes the mouse pointer's shapes (`OSC 22 ; <name>
/// ST`, crates/ui/src/pointer.rs): Ghostty and kitty do; any other is never sent
/// one, its pointer left as it is.
pub fn pointer_shapes(term: &str) -> bool {
    says(term, NATIVE) || crate::ui::pointer::takes_shapes(term)
}

/// How the rounded ends of kit's objects (crates/ui/src/kit.rs: a chip, a keycap,
/// a cell, an input), the half circles U+E0B6 and U+E0B4, reach a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// Sixel pictures of the half circles, drawn by the server where the
    /// frame's glyphs are once it is drawn (src/mux/sixel): a terminal that
    /// gets sixel, by Image protocol.
    Pictures,
    /// The glyphs, which the terminal draws itself, never from a font that
    /// may not have them: Ghostty, where it doesn't get sixel.
    Glyphs,
    /// A space of the object's fill, square, the object keeping its width:
    /// any other.
    Spaces,
}

/// How the rounded ends reach a terminal that says it is `term`.
pub fn ends(term: &str) -> Ends {
    ends_way(draws_half_circles(term), for_panes(term) == Protocol::Sixel)
}

/// Whether a terminal draws the half circles itself: Ghostty does, as does
/// a native client.
fn draws_half_circles(term: &str) -> bool {
    says(term, NATIVE) || term.to_lowercase().contains("ghostty")
}

/// The way for a terminal that gets sixel or not, and that draws the half
/// circles itself or not: as sixel wherever pictures go as sixel, as
/// Image protocol says.
fn ends_way(draws_them: bool, sixel: bool) -> Ends {
    if sixel {
        Ends::Pictures
    } else if draws_them {
        Ends::Glyphs
    } else {
        Ends::Spaces
    }
}

/// Whether the drawing for a terminal writes the half circles (kit's
/// `caps`): where it draws them itself, and where they become pictures;
/// elsewhere kit writes a space of the fill.
pub fn round_ends(term: &str) -> bool {
    ends(term) != Ends::Spaces
}

/// The same for an app in a pane (Notes, the views), which draws into a
/// terminal of its own: in the workspace, where a terminal showing its
/// pane's session has round ends, as the server says; else by the terminal
/// it runs in (`$TERM` and `$TERM_PROGRAM`), or, in a pane, by its guess
/// at sixel.
pub fn apps_round_ends() -> bool {
    if let Some(said) = workspace_draws() {
        return said.split_whitespace().any(|w| w == "round");
    }
    let term = this_terminal();
    ends_way(
        draws_half_circles(&term),
        super::socket::in_pane() && guessed_way(&term, chosen_now()) == Some(Protocol::Sixel),
    ) != Ends::Spaces
}

impl Server {
    /// A cell's size in the pixels pictures are drawn in: the terminal's
    /// answer when asked, else what its window's pixels make, else the
    /// VT340's.
    pub fn picture_cell(&self) -> (u16, u16) {
        self.terminal
            .asked_cell
            .or(self.terminal.cell)
            .unwrap_or(super::sixel::STAND_IN)
    }

    /// What the terminals showing a pane's session get, for an app in the
    /// pane to draw by (`show @graphics`): `kitty` where one gets kitty's
    /// pictures, `sixel` where one gets sixel or may once it answers DA1,
    /// `round` where one's pill ends are round, `none` for none of them.
    /// Nothing (unknown) while no terminal shows the session, so an app
    /// started then goes by the terminal it runs in.
    pub(super) fn graphics_for_pane(&self, pane: super::PaneId) -> String {
        let session = self
            .panes
            .get(&pane)
            .and_then(|slot| self.session_of_tab(slot.tab))
            .map(|s| s.name.clone());
        let (mut kitty, mut sixel, mut round, mut any) = (false, false, false, false);
        for c in self
            .clients
            .values()
            .filter(|c| Some(&c.session) == session.as_ref())
        {
            any = true;
            let may = may_get_sixel(&c.term);
            match for_terminal(&c.term) {
                // The apps give a native client's as kitty's commands too.
                Some(Protocol::Kitty | Protocol::Native) => kitty = true,
                Some(Protocol::Sixel) => sixel = true,
                None => sixel |= may,
            }
            round |= ends(&c.term) != Ends::Spaces || may;
        }
        if !any {
            return String::new();
        }
        let words: Vec<&str> = [(kitty, "kitty"), (sixel, "sixel"), (round, "round")]
            .into_iter()
            .filter_map(|(on, w)| on.then_some(w))
            .collect();
        if words.is_empty() {
            "none".into()
        } else {
            words.join(" ")
        }
    }

    /// A client's terminal answered "what are you" (DA1), asked as it
    /// attached: whether it draws sixel kept with what it attached as
    /// (`ANSWERS_SIXEL`), and, where that changes how pictures reach it,
    /// its screen drawn again whole and, for sixel, its cell asked for.
    pub(super) fn terminal_answered(&mut self, id: super::server::ClientId, sixel: bool) {
        let Some(c) = self.clients.get_mut(&id).filter(|c| c.native.is_none()) else {
            return;
        };
        let before = for_panes(&c.term);
        let mut words: Vec<&str> = c
            .term
            .split_whitespace()
            .filter(|w| *w != ANSWERS_SIXEL && *w != ANSWERS_NO_SIXEL)
            .collect();
        words.push(if sixel {
            ANSWERS_SIXEL
        } else {
            ANSWERS_NO_SIXEL
        });
        c.term = words.join(" ");
        let now = for_panes(&c.term);
        if now != before {
            c.screen.invalidate();
            c.dirty = true;
            if now == Protocol::Sixel {
                let query = super::sixel::CELL_QUERY.to_vec();
                let _ = c.tx.send(super::proto::ServerMsg::Output(query));
            }
        }
    }

    /// A client's terminal said its name and version (`ghostty 1.4.0`),
    /// asked as it attached (`asks_version`): kept with what it attached as,
    /// so its next frames go the way that version takes them.
    pub(super) fn terminal_version(&mut self, id: super::server::ClientId, said: &str) {
        let Some(c) = self.clients.get_mut(&id).filter(|c| asks_version(&c.term)) else {
            return;
        };
        let word = said
            .split_once(' ')
            .and_then(|(program, version)| version_word(program, version));
        if let Some(word) = word {
            c.term = format!("{} {word}", c.term);
        }
    }

    /// How the server's images reach a client, and the cell they are
    /// rastered at: for kitty the cell the terminal's window makes (or the
    /// panes' stand-in), for sixel the cell its sixel works in
    /// (`picture_cell`). `None` draws their text forms.
    pub fn graphics_of(&self, c: &Client) -> Option<Graphics> {
        Some(match for_server(&c.term)? {
            Protocol::Kitty => Graphics::kitty(self.terminal.cell.unwrap_or(super::pane::CELL)),
            Protocol::Sixel => Graphics::sixel(self.picture_cell()),
            Protocol::Native => Graphics::native(self.terminal.cell.unwrap_or(super::pane::CELL)),
        })
    }
}

// ── kitty's graphics commands ───────────────────────────────────────────────

/// One kitty graphics command carrying `data` base64'd in chunks of 4096
/// bytes, `keys` on the first; with no data, the keys alone.
fn command(keys: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if data.is_empty() {
        out.extend_from_slice(format!("\x1b_G{keys}\x1b\\").as_bytes());
        return out;
    }
    let encoded = util::base64(data);
    let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(4096).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        out.extend_from_slice(b"\x1b_G");
        if i == 0 {
            out.extend_from_slice(format!("{keys},m={more};").as_bytes());
        } else {
            out.extend_from_slice(format!("m={more};").as_bytes());
        }
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

fn delete(id: u32) -> Vec<u8> {
    command(&format!("a=d,d=I,i={id},q=2"), &[])
}

/// A picture an app already has sent inline to be drawn on its
/// placeholders, `cols` by `rows` cells, taking the place of the image it
/// had under that id: the browser view's frames as PNG through its pane,
/// with a server too old for their channel (src/browser/view.rs), and as
/// Chrome's JPEG for `switchboard headless` (`FramesWay::Jpeg`), which shows
/// a picture as a browser does; `delete_placed` takes it back. Under the
/// placement id `frame_again` gives, so the frames after it, on the
/// channel, replace its placement too.
pub fn png_placed(id: u32, cols: u16, rows: u16, png: &[u8]) -> Vec<u8> {
    command(
        &format!("a=T,U=1,f=100,t=d,q=2,i={id},c={cols},r={rows},p=1"),
        png,
    )
}

/// What takes back an image `png_placed` sent.
pub fn delete_placed(id: u32) -> Vec<u8> {
    delete(id)
}

// ── The browser view's frames ───────────────────────────────────────────────

/// How a browser view's frames, which come on a channel of their own
/// (src/mux/frames.rs), reach a terminal that gets kitty's pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramesWay {
    /// Each whole frame's pixels in a shared-memory object the server
    /// makes, named in the command (`t=s`), which the terminal reads and
    /// removes; the changed rectangles inline. kitty, and Ghostty from 1.4
    /// on (`takes_updates`), on this computer.
    Shared,
    /// Every frame's pixels inline (`t=d`), the changed rectangles alone
    /// where the terminal holds the frame before: the same two reached over
    /// SSH, or whose client doesn't say it is local.
    Inline,
    /// Each whole frame as a new image, with no frame updates (`a=f`), to
    /// the one of the view's two images its cells don't show
    /// (`frames::SWAP`), its pixels in shared memory as `Shared`'s where
    /// `shared`, else inline and compressed: Ghostty on this computer,
    /// `shared`, from before 1.4, which refuses kitty's animation commands and
    /// so would keep its first picture, or of a version not known; and any
    /// other terminal kitty's protocol is chosen for, which may not take
    /// them either, never `shared`.
    Whole { shared: bool },
    /// Each whole frame as a new image, inline and compressed, in place of
    /// the one its cells show: such a Ghostty over SSH, or whose client
    /// doesn't say it is local. Ghostty puts a new image in the old one's
    /// place only once all of it has come, so the picture doesn't blank,
    /// and a frame passed over (`frames::Backlog`) leaves the last one
    /// showing, where `Whole` would switch the cells to an image it was
    /// never sent.
    InPlace,
    /// Each whole frame as the JPEG Chrome sent, inline, with no frame
    /// updates: `switchboard headless`, which shows a picture's bytes as a
    /// browser does, whatever their format.
    Jpeg,
}

impl FramesWay {
    /// Whether the terminal gets each frame as a new image, never as a
    /// frame update.
    pub fn is_whole(self) -> bool {
        self.switches() || self == FramesWay::InPlace
    }

    /// Whether the view switches its cells between two images on every
    /// frame for the terminal, where the others showing its pane let it
    /// (`cells_switch`).
    pub fn switches(self) -> bool {
        matches!(self, FramesWay::Whole { .. })
    }
}

/// Whether a view switches its cells between two images on every frame
/// (`frames::SWAP`), by the ways of the terminals showing its pane, which
/// all show the same cells. A Ghostty from before 1.4 on this computer has
/// them switched only where no terminal is sent its frames inline (Ghostty
/// or kitty over SSH), which would be switched to an image it was never
/// sent whenever a frame passes it over; with one there, each frame
/// replaces the image shown, in both. A terminal that is neither, which may
/// blank as an image is replaced, always has them switched.
pub fn cells_switch(ways: &[FramesWay]) -> bool {
    let has = |way| ways.contains(&way);
    let any_inline = has(FramesWay::Inline) || has(FramesWay::InPlace);
    has(FramesWay::Whole { shared: false })
        || (has(FramesWay::Whole { shared: true }) && !any_inline)
}

/// The word a client adds to what it attaches as when it runs on this
/// computer, outside SSH, a pane and another multiplexer
/// (`client::attaching_as`), whose terminal can read this computer's shared
/// memory; a client too old to say is taken as not local.
pub const LOCAL: &str = "local";

/// The word `switchboard headless` adds to what it attaches as.
pub const HEADLESS: &str = "headless";

/// How a browser view's frames reach a terminal that says it is `term`:
/// `None` where it doesn't get kitty's pictures (one that gets sixel has
/// them drawn by the server, src/mux/sixel).
pub fn frames_way(term: &str) -> Option<FramesWay> {
    if for_terminal(term) != Some(Protocol::Kitty) {
        return None;
    }
    Some(if says(term, HEADLESS) {
        FramesWay::Jpeg
    } else if is_ghostty(term) && !takes_updates(term) {
        if says(term, LOCAL) {
            FramesWay::Whole { shared: true }
        } else {
            FramesWay::InPlace
        }
    } else if !speaks_kitty(term) {
        FramesWay::Whole { shared: false }
    } else if says(term, LOCAL) {
        FramesWay::Shared
    } else {
        FramesWay::Inline
    })
}

/// Where a frame's pixels are, for a command that carries them.
pub enum Pixels<'a> {
    /// In the shared-memory object of this name (`shared_memory`).
    Shared(&'a str),
    /// Here, sent inline.
    Inline(&'a [u8]),
    /// Here, compressed with zlib, sent inline (`o=z`).
    Compressed(&'a [u8]),
}

/// A command whose data is `pixels`: the name base64'd (`t=s`), or the
/// bytes themselves in chunks (`t=d`).
fn with_pixels(keys: &str, pixels: Pixels) -> Vec<u8> {
    match pixels {
        Pixels::Shared(name) => command(&format!("{keys},t=s"), name.as_bytes()),
        Pixels::Inline(data) => command(&format!("{keys},t=d"), data),
        Pixels::Compressed(data) => command(&format!("{keys},o=z,t=d"), data),
    }
}

/// A frame of `size` pixels, RGB, sent as image `id` placed on its
/// placeholders, `cols` by `rows` cells, in place of whatever the id held.
pub fn frame_new(id: u32, cols: u16, rows: u16, size: (u32, u32), pixels: Pixels) -> Vec<u8> {
    with_pixels(&new_keys(id, cols, rows, size), pixels)
}

/// `frame_new` for a terminal sent every frame that way
/// (`FramesWay::Whole` and `InPlace`): under one placement id (`p=1`), since Ghostty
/// before 1.4 keeps the placements of an image replaced under its id, so
/// they would pile up, one a frame, those of an old size among them.
pub fn frame_again(id: u32, cols: u16, rows: u16, size: (u32, u32), pixels: Pixels) -> Vec<u8> {
    with_pixels(&format!("{},p=1", new_keys(id, cols, rows, size)), pixels)
}

fn new_keys(id: u32, cols: u16, rows: u16, (w, h): (u32, u32)) -> String {
    format!("a=T,U=1,f=24,s={w},v={h},q=2,i={id},c={cols},r={rows}")
}

/// The rectangle `w` by `h` at `x`, `y` of image `id` drawn anew from
/// `pixels`, RGB: kitty's frame update (`a=f`) onto its first frame, so
/// the cells showing it change with no moment empty.
pub fn frame_update(id: u32, at: (u32, u32), size: (u32, u32), pixels: Pixels) -> Vec<u8> {
    let ((x, y), (w, h)) = (at, size);
    with_pixels(
        &format!("a=f,r=1,f=24,x={x},y={y},s={w},v={h},q=2,i={id}"),
        pixels,
    )
}

/// `bytes` put in a new shared-memory object, readable only by you, for a
/// terminal to read and remove (`t=s`): its name, or `None` when it
/// couldn't be made. The name is the server's own, never one a pane gives,
/// so no program can have the terminal read memory of its choosing.
pub fn shared_memory(bytes: &[u8]) -> Option<String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // macOS takes names of 31 bytes at most.
    let name = format!(
        "/sbf{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let c_name = std::ffi::CString::new(name.clone()).ok()?;
    let len = libc::off_t::try_from(bytes.len()).ok()?;
    if bytes.is_empty() {
        return None;
    }
    // SAFETY: a name of our own, made new (O_EXCL); the mapping is the
    // object's length, written within it and unmapped before it is closed.
    unsafe {
        let fd = libc::shm_open(
            c_name.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_RDWR,
            0o600,
        );
        if fd < 0 {
            return None;
        }
        let gone = |fd| {
            libc::close(fd);
            libc::shm_unlink(c_name.as_ptr());
            None
        };
        if libc::ftruncate(fd, len) != 0 {
            return gone(fd);
        }
        let at = libc::mmap(
            std::ptr::null_mut(),
            bytes.len(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        );
        if at == libc::MAP_FAILED {
            return gone(fd);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
        libc::munmap(at, bytes.len());
        libc::close(fd);
    }
    Some(name)
}

/// Whether shared memory `shared_memory` made is still there: a terminal
/// removes it once it has read it.
pub fn shared_memory_unread(name: &str) -> bool {
    let Ok(c_name) = std::ffi::CString::new(name) else {
        return false;
    };
    // SAFETY: opened read-only and closed at once.
    unsafe {
        let fd = libc::shm_open(c_name.as_ptr(), libc::O_RDONLY, 0);
        if fd < 0 {
            return false;
        }
        libc::close(fd);
    }
    true
}

/// Shared memory `shared_memory` made removed, where no terminal read it.
pub fn shared_memory_remove(name: &str) {
    if let Ok(c_name) = std::ffi::CString::new(name) {
        // SAFETY: a name of the server's own.
        unsafe {
            libc::shm_unlink(c_name.as_ptr());
        }
    }
}

/// The images one terminal holds, by id, each with its key: a client's
/// (in its `compose::Screen`), or a view's in its pane (src/views/pictures.rs).
#[derive(Default, Debug)]
pub struct ImageCache {
    sent: HashMap<u32, u64>,
}

impl ImageCache {
    /// The commands that bring the terminal from what it holds to what the
    /// frame places: an id new, or placed with another key, is sent (the
    /// old under it deleted first), and one no longer placed is deleted.
    pub fn commands(&mut self, placed: &[Placed]) -> Vec<u8> {
        let mut out = Vec::new();
        let now: HashMap<u32, &Placed> = placed.iter().map(|p| (p.id, p)).collect();
        let mut gone: Vec<u32> = self
            .sent
            .keys()
            .filter(|id| !now.contains_key(id))
            .copied()
            .collect();
        gone.sort_unstable();
        for id in gone {
            out.extend(delete(id));
            self.sent.remove(&id);
        }
        let mut done = HashSet::new();
        for p in placed {
            if !done.insert(p.id) || self.sent.get(&p.id) == Some(&p.key) {
                continue;
            }
            if self.sent.contains_key(&p.id) {
                out.extend(delete(p.id));
            }
            let data = png(&(p.draw)());
            match p.spot {
                Spot::Placeholders => out.extend(command(
                    &format!("a=T,U=1,f=100,t=d,q=2,i={},c={},r={}", p.id, p.cols, p.rows),
                    &data,
                )),
                Spot::Under { x, y, dx, dy } => {
                    out.extend_from_slice(format!("\x1b7\x1b[{};{}H", y + 1, x + 1).as_bytes());
                    out.extend(command(
                        &format!("a=T,f=100,t=d,q=2,i={},X={dx},Y={dy},z=-1,C=1", p.id),
                        &data,
                    ));
                    out.extend_from_slice(b"\x1b8");
                }
            }
            self.sent.insert(p.id, p.key);
        }
        out
    }

    /// Every image deleted, and nothing taken as held, so the next frame
    /// sends them all again (the terminal may have lost them).
    pub fn forget(&mut self) -> Vec<u8> {
        let mut ids: Vec<u32> = self.sent.drain().map(|(id, _)| id).collect();
        ids.sort_unstable();
        ids.into_iter().flat_map(delete).collect()
    }
}

/// What Notes and the image view give the terminal to show a PNG by its
/// path: a virtual placement `id`, `cols` by `rows` cells, drawn where its
/// placeholders are. Only their panes may pass it on (a command naming a
/// file has the terminal read it), and with sixel chosen the server keeps
/// it and draws the picture itself (src/mux/sixel/kitty.rs reads it).
pub fn by_path(id: u32, cols: u16, rows: u16, png: &Path) -> String {
    for_tmux(&given_by_path(id, cols, rows, png), in_tmux())
}

fn given_by_path(id: u32, cols: u16, rows: u16, png: &Path) -> String {
    format!(
        "\x1b_Ga=T,U=1,f=100,t=f,q=2,i={id},c={cols},r={rows};{}\x1b\\",
        util::base64(png.to_string_lossy().as_bytes())
    )
}

/// What takes back a picture an app gave by `by_path`.
pub fn take_back(id: u32) -> String {
    for_tmux(&taken_back(id), in_tmux())
}

fn taken_back(id: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
}

/// Whether the app runs inside tmux, which passes a command on to the
/// terminal only wrapped in its passthrough.
fn in_tmux() -> bool {
    std::env::var_os("TMUX").is_some_and(|t| !t.is_empty())
}

/// A command as it reaches the terminal: wrapped in tmux's passthrough,
/// each of its ESCs doubled, inside tmux.
fn for_tmux(seq: &str, inside: bool) -> String {
    if inside {
        format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b"))
    } else {
        seq.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::compose::Frame;
    use crate::ui::images::{id_of, meter, picture, shadow};
    use image::RgbaImage;
    use ratatui::layout::Rect;
    use ratatui::style::Color;

    fn graphics_frame(cols: u16, rows: u16) -> Frame {
        let mut f = Frame::new(cols, rows);
        f.graphics = Some(Graphics::kitty((8, 16)));
        f
    }

    fn text(out: &[u8]) -> String {
        String::from_utf8_lossy(out).into_owned()
    }

    fn red() -> Color {
        Color::Rgb(220, 50, 50)
    }

    #[test]
    fn a_kitty_or_ghostty_terminal_speaks_the_protocol_and_others_do_not() {
        assert!(speaks_kitty("xterm-ghostty"));
        assert!(speaks_kitty("xterm-kitty"));
        assert!(speaks_kitty("ghostty"));
        assert!(!speaks_kitty("xterm-256color"));
        assert!(!speaks_kitty("tmux-256color"));
        assert!(!speaks_kitty(""));
    }

    #[test]
    fn a_chosen_protocol_is_every_terminal_s_and_only_auto_goes_by_the_terminal() {
        let ghostty = "xterm-ghostty";
        let wt = "xterm-256color WindowsTerminal answers-sixel";
        let plain = "xterm-256color";
        for term in [ghostty, wt, plain] {
            assert_eq!(way(term, Chosen::Kitty), Some(Protocol::Kitty), "{term}");
            assert_eq!(way(term, Chosen::Sixel), Some(Protocol::Sixel), "{term}");
            assert_eq!(guessed_way(term, Chosen::Kitty), Some(Protocol::Kitty));
            assert_eq!(guessed_way(term, Chosen::Sixel), Some(Protocol::Sixel));
        }
        assert_eq!(way(ghostty, Chosen::Auto), Some(Protocol::Kitty));
        assert_eq!(way(wt, Chosen::Auto), Some(Protocol::Sixel));
        assert_eq!(way(plain, Chosen::Auto), None);
    }

    #[test]
    fn truecolor_pointer_shapes_and_round_ends_follow_the_terminal() {
        for term in [
            "xterm-256color  truecolor",
            "xterm-256color  24bit",
            "xterm-ghostty",
            "xterm-kitty",
            "xterm-256color  WindowsTerminal",
        ] {
            assert!(truecolor(term), "{term}");
        }
        assert!(!truecolor("xterm-256color Apple_Terminal"));
        assert!(!truecolor(""));
        for term in [
            "xterm-ghostty",
            "xterm-256color ghostty truecolor",
            "xterm-kitty",
        ] {
            assert!(pointer_shapes(term), "{term}");
        }
        for term in [
            "xterm-256color WindowsTerminal",
            "xterm-256color Apple_Terminal",
            "screen-256color",
        ] {
            assert!(!pointer_shapes(term), "{term}");
        }
        assert_eq!(ends_way(true, false), Ends::Glyphs);
        assert_eq!(
            ends_way(true, true),
            Ends::Pictures,
            "Ghostty with sixel chosen"
        );
        assert_eq!(ends_way(false, true), Ends::Pictures, "Windows Terminal");
        assert_eq!(ends_way(false, false), Ends::Spaces);
    }

    #[test]
    fn chosen_by_the_terminal_one_that_answers_sixel_gets_it() {
        let wt = "xterm-256color WindowsTerminal";
        let answered = "xterm-256color WindowsTerminal answers-sixel";
        assert_eq!(way(answered, Chosen::Auto), Some(Protocol::Sixel));
        assert_eq!(way(wt, Chosen::Auto), None, "an older one, until it says");
        let no = "xterm-256color WindowsTerminal answers-no-sixel";
        assert_eq!(way(no, Chosen::Auto), None);
        // An app can't see the answer: Windows Terminal is its guess.
        assert_eq!(guessed_way(wt, Chosen::Auto), Some(Protocol::Sixel));
        assert_eq!(guessed_way(no, Chosen::Auto), None);
        assert_eq!(guessed_way("xterm-256color", Chosen::Auto), None);
        assert_eq!(chosen_of(None), Chosen::Auto);
        assert_eq!(chosen_of(Some("auto".into())), Chosen::Auto);
        assert_eq!(chosen_of(Some("kitty".into())), Chosen::Kitty);
        assert_eq!(chosen_of(Some("sixel".into())), Chosen::Sixel);
    }

    #[test]
    fn only_kitty_places_a_picture_under_the_text() {
        assert!(Graphics::kitty((8, 16)).under_text());
        assert!(!Graphics::sixel((10, 20)).under_text());
    }

    #[test]
    fn the_cache_sends_once_replaces_a_change_and_deletes_what_goes() {
        let mut cache = ImageCache::default();
        let mut f = graphics_frame(20, 3);
        meter(&mut f, "m", Rect::new(0, 0, 10, 1), 0.4, red(), None);
        let id = id_of("m");
        let first = text(&cache.commands(&f.images));
        assert!(first.starts_with(&format!("\x1b_Ga=T,U=1,f=100,t=d,q=2,i={id},c=10,r=1,m=")));
        assert_eq!(first.matches("a=T").count(), 1);

        let mut same = graphics_frame(20, 3);
        meter(&mut same, "m", Rect::new(0, 0, 10, 1), 0.4, red(), None);
        assert!(cache.commands(&same.images).is_empty());

        let mut changed = graphics_frame(20, 3);
        meter(&mut changed, "m", Rect::new(0, 0, 10, 1), 0.9, red(), None);
        let again = text(&cache.commands(&changed.images));
        assert!(again.starts_with(&format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\\x1b_Ga=T")));

        let empty = graphics_frame(20, 3);
        assert_eq!(
            text(&cache.commands(&empty.images)),
            format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
        );
        assert!(cache.commands(&empty.images).is_empty());

        cache.commands(&f.images);
        assert!(!cache.forget().is_empty());
        assert!(cache.commands(&f.images).windows(3).any(|w| w == b"a=T"));
    }

    #[test]
    fn a_large_image_is_sent_in_chunks_and_every_command_carries_its_data_inline() {
        let mut cache = ImageCache::default();
        let mut f = graphics_frame(60, 20);
        let noise = RgbaImage::from_fn(200, 200, |x, y| {
            image::Rgba([
                (x * 7 % 256) as u8,
                (y * 13 % 256) as u8,
                ((x ^ y) % 256) as u8,
                255,
            ])
        });
        picture(&mut f, "p", Rect::new(0, 0, 40, 15), "shot.png", &noise);
        shadow(&mut f, "box", Rect::new(5, 5, 10, 4));
        let out = text(&cache.commands(&f.images));
        let commands: Vec<&str> = out.split("\x1b_G").skip(1).collect();
        assert!(commands.len() > 2);
        assert!(out.contains(",m=1;"));
        assert!(commands.last().unwrap().starts_with("m=0;"));
        for c in &commands {
            let keys = c.split(';').next().unwrap();
            assert!(!keys.contains("t=f") && !keys.contains("t=t") && !keys.contains("t=s"));
        }
        assert!(out.contains("z=-1,C=1"));
    }

    #[test]
    fn a_frame_s_pixels_in_shared_memory_read_back_as_a_terminal_reads_them() {
        let pixels: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8).collect();
        let name = shared_memory(&pixels).expect("shared memory");
        assert!(name.len() <= 31, "macOS's longest name");
        let c_name = std::ffi::CString::new(name.clone()).unwrap();
        // SAFETY: the object just made, read whole and removed.
        let read = unsafe {
            let fd = libc::shm_open(c_name.as_ptr(), libc::O_RDONLY, 0);
            assert!(fd >= 0);
            let at = libc::mmap(
                std::ptr::null_mut(),
                pixels.len(),
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            );
            assert_ne!(at, libc::MAP_FAILED);
            let read = std::slice::from_raw_parts(at.cast::<u8>(), pixels.len()).to_vec();
            libc::munmap(at, pixels.len());
            libc::close(fd);
            libc::shm_unlink(c_name.as_ptr());
            read
        };
        assert_eq!(read, pixels);
        assert_ne!(shared_memory(&[1]), Some(name), "a new name each time");
        assert_eq!(shared_memory(&[]), None);
        let new = text(&frame_new(4, 10, 5, (2, 1), Pixels::Shared("/sbf1-2")));
        assert_eq!(
            new,
            format!(
                "\x1b_Ga=T,U=1,f=24,s=2,v=1,q=2,i=4,c=10,r=5,t=s,m=0;{}\x1b\\",
                util::base64(b"/sbf1-2")
            )
        );
    }

    #[test]
    fn frames_go_by_shared_memory_only_here_and_whole_to_a_ghostty_before_1_4() {
        assert_eq!(
            frames_way("xterm-kitty truecolor local"),
            Some(FramesWay::Shared)
        );
        assert_eq!(
            frames_way("xterm-kitty truecolor"),
            Some(FramesWay::Inline),
            "over SSH, or a client too old to say"
        );
        // No version said, one before 1.4, and a build on the way to it.
        for ghostty in [
            "xterm-ghostty ghostty",
            "xterm-256color ghostty",
            "xterm-ghostty ghostty ghostty=1.3.1",
            "xterm-ghostty ghostty ghostty=1.4.0-main+abc1234",
            "xterm-ghostty ghostty ghostty=tip",
        ] {
            assert_eq!(
                frames_way(&format!("{ghostty} truecolor local")),
                Some(FramesWay::Whole { shared: true })
            );
            assert_eq!(
                frames_way(&format!("{ghostty} truecolor")),
                Some(FramesWay::InPlace),
                "over SSH, or a client too old to say"
            );
        }
        for ghostty in [
            "xterm-ghostty ghostty ghostty=1.4.0",
            "xterm-256color ghostty Ghostty=1.4.1",
            "xterm-ghostty ghostty=1.5.0-main+abc1234",
            "xterm-ghostty ghostty=1.10",
            "xterm-ghostty ghostty=2.0.0",
        ] {
            assert_eq!(
                frames_way(&format!("{ghostty} truecolor local")),
                Some(FramesWay::Shared),
                "{ghostty}"
            );
            assert_eq!(
                frames_way(&format!("{ghostty} truecolor")),
                Some(FramesWay::Inline),
                "{ghostty} over SSH"
            );
        }
        assert_eq!(
            frames_way("xterm-ghostty ghostty truecolor headless"),
            Some(FramesWay::Jpeg)
        );
        assert_eq!(frames_way("xterm-256color"), None);
    }

    #[test]
    fn a_terminal_s_version_is_read_from_its_answer() {
        let mut parser = crate::mux::input::Parser::new();
        let read = parser.feed(b"\x1bP>|ghostty 1.4.0\x1b\\");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].input, crate::mux::input::Input::Unknown);
        assert_eq!(version_answer(&read[0].raw), Some("ghostty 1.4.0"));
        assert_eq!(version_answer(b"\x1bP1$r0m\x1b\\"), None);
        assert_eq!(version_answer(b"\x1b[?62;22c"), None);
    }

    #[test]
    fn the_cells_switch_on_every_frame_only_where_no_terminal_over_ssh_shows_them() {
        let here = FramesWay::Whole { shared: true };
        let other = FramesWay::Whole { shared: false };
        assert!(cells_switch(&[here]));
        assert!(cells_switch(&[here, FramesWay::Shared, FramesWay::Jpeg]));
        assert!(!cells_switch(&[FramesWay::InPlace]));
        assert!(!cells_switch(&[here, FramesWay::InPlace]));
        assert!(!cells_switch(&[here, FramesWay::Inline]));
        assert!(cells_switch(&[other, FramesWay::InPlace]));
        assert!(!cells_switch(&[FramesWay::Shared, FramesWay::Inline]));
        assert!(!cells_switch(&[]));
    }

    #[test]
    fn an_app_gives_a_picture_by_its_path_and_takes_it_back_by_its_id() {
        let given = given_by_path(7, 4, 2, Path::new("/tmp/n/a.png"));
        let c = crate::mux::sixel::kitty::parse(given.as_bytes()).expect("one whole command");
        assert_eq!(
            (c.action, c.id, c.medium, c.format, c.cols, c.rows),
            (b'T', Some(7), b'f', 100, Some(4), Some(2))
        );
        assert!(c.virtual_placement);
        assert_eq!(util::unbase64(&c.payload).unwrap(), b"/tmp/n/a.png");
        let back = crate::mux::sixel::kitty::parse(taken_back(7).as_bytes()).unwrap();
        assert_eq!((back.action, back.delete, back.id), (b'd', b'I', Some(7)));
        // Inside tmux, wrapped in its passthrough, each ESC doubled.
        assert_eq!(for_tmux(&given, false), given);
        assert_eq!(
            for_tmux("\x1b_Gi=1\x1b\\", true),
            "\x1bPtmux;\x1b\x1b_Gi=1\x1b\x1b\\\x1b\\"
        );
    }
}

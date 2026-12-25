//! Switchboard's core protocol: everything the server and a frontend (the
//! terminal, the macOS app, the phone) say to each other, as plain serde
//! types with a version.
//!
//! The server is the one source of truth. It says what exists and what can
//! be done; a frontend decides how to show it. So what is true whichever
//! frontend looks is here (tabs, panes, prompts, PRs, settings, which actions
//! are allowed), and what is a frontend's own is not: which row is lit, which
//! tab is in front, which panes are on its screen and where. Nothing here
//! names a color, a place on the screen or a key, but for a pane's grid
//! (`grid`) and what is typed to a pane's program (`input`), which are the
//! program's, and the hue a tab is told by (`state::TabColor`), the same in
//! every frontend. Everything else says what it means ("waiting on you"), and each
//! frontend picks its look.
//!
//! How a connection goes:
//!
//! 1. The frontend says `Hello`: its kind, the version it speaks, the parts
//!    of the state it wants and, connecting again, the parts it still holds
//!    and the last change it has of them.
//! 2. With another version than the server's (`Speaks`), the server names its own
//!    (`ServerMessage::Version`) and ends the connection. With the same, it
//!    says what the connection may see and do (`Welcome`), then sends each
//!    part whole (`State`), or only the changes missed of one still held.
//! 3. Each change follows, numbered (`Changed`).
//! 4. The frontend runs an action by its name on a thing by its exact id
//!    (`Run`), and is answered with an `Outcome` carrying its request's
//!    number.
//!
//! A connection is one to the server's Unix socket, and each message on it a
//! frame, both ways: the byte `TAG`, the length of what follows as a
//! big-endian `u32` (`MAX_FRAME` at most), then the message as JSON. The
//! server tells a frontend of this protocol from everything else that
//! connects to that socket by the first byte. The framing is the same in
//! every version, and a peer that sends anything else is disconnected.
//!
//! Every message is one JSON object, its `type` naming it. `examples/` has
//! one of each, which `tests/examples.rs` reads and writes back unchanged, so
//! a frontend in another language is tested against the same files.
//!
//! - `frontend`: what a frontend sends.
//! - `server`: what the server sends.
//! - `slack`: a row of the Slack view and its thread.
//! - `state`: the parts of the server's state.
//! - `whole`: a PR and a ticket read whole.
//! - `grid`: a pane's screen.
//! - `action`: actions, what they need, their outcomes, questions and jobs.
//! - `input`: what is typed to a pane's program.

pub mod action;
pub mod calendar;
pub mod frontend;
pub mod grid;
pub mod input;
pub mod restart;
pub mod server;
pub mod settings;
pub mod slack;
pub mod state;
pub mod whole;
pub mod work_map;

use serde::{Deserialize, Serialize};

pub use frontend::FrontendMessage;
pub use server::ServerMessage;

/// The protocol's version. Both sides speak exactly the same one, so any
/// change to a message bumps it and no field needs a default, but for what
/// says the version itself (`Speaks`).
pub const VERSION: u32 = 26;

/// The first byte of every message's frame.
pub const TAG: u8 = 4;

/// The longest message, in bytes of its JSON.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;

/// The version a `Hello` or `ServerMessage::Version` names, which is read
/// this way first: the rest of a `Hello` of another version may not read at
/// all. Both keep their `type` and `version` in every version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speaks {
    pub version: u32,
}

/// A moment, in milliseconds since the epoch.
pub type Millis = i64;

macro_rules! ids {
    ($($(#[$about:meta])* $name:ident($of:ty);)*) => {$(
        $(#[$about])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub $of);
    )*};
}

ids! {
    /// A tab, never given to another while the server runs.
    TabId(u32);
    /// A pane, never given to another while the server runs.
    PaneId(u32);
    /// A prompt, made from its pane, its question and its options, so an answer
    /// reaches the one Claude it is for though another asks the same, and is
    /// refused once another prompt shows there.
    PromptId(String);
    /// A pull request, `owner/repo#41`.
    PrId(String);
    /// A ticket: `ABC-123`, or a GitHub issue's `owner/repo#163`.
    TicketId(String);
    /// A note, by its file under the notes folder.
    NoteId(String);
    /// One of mission control's views.
    ViewId(String);
    /// An item of a view, the same each time the view is read.
    ItemId(String);
    NotificationId(String);
    /// A question of the server's.
    QuestionId(u64);
    JobId(u64);
    /// A picture or a PDF, asked for by this (`Wanted::Picture`).
    PictureId(String);
    /// A frontend's own number for what it asks, which the answer carries.
    RequestId(u64);
}

//! What a frontend sends the server.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::action::{Answer, Target};
use crate::input::Input;
use crate::state::Part;
use crate::{ItemId, NoteId, PaneId, PictureId, PrId, QuestionId, RequestId, TabId, TicketId};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FrontendMessage {
    /// The first message.
    Hello(Hello),
    /// The parts wanted from now on, in place of the ones before: a new one is
    /// sent whole (`State`), and one the connection may not see refuses the
    /// lot.
    Follow {
        request: RequestId,
        parts: Vec<Part>,
    },
    /// Something read once, answered with a `Reply`.
    Ask { request: RequestId, wanted: Wanted },
    /// An action run, answered with an `Outcome`.
    Run(Run),
    /// A question answered, which is itself answered with an `Outcome`.
    Answer {
        request: RequestId,
        question: QuestionId,
        answer: Answer,
    },
    /// What is in front, as it changes.
    Looking(Looking),
    /// For the program in a pane.
    Input { pane: PaneId, input: Input },
    /// Whether the frontend can show notifications.
    Notifications { shows: bool },
    /// The frontend's own web view of a pane's page went to this address, or,
    /// with no pane, one it shows beside an item of a view (`Work::page`).
    Page {
        pane: Option<PaneId>,
        address: String,
    },
    /// A picture to send a Claude, kept on the computer until a message names
    /// it. Answered with `Reply::Kept`.
    Picture {
        request: RequestId,
        name: String,
        /// The file, in base64.
        data: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub frontend: Frontend,
    /// Read before the rest, as `Speaks`.
    pub version: u32,
    pub parts: Vec<Part>,
    /// What it has already, when it was connected before.
    pub last: Option<Last>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frontend {
    Terminal,
    Mac,
    Phone,
}

/// A change's number, and the run of the server that counted it
/// (`Welcome::run`): another run's numbers say nothing of this one's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub run: String,
    pub change: u64,
    /// The parts it was sent whole and has every change of up to this one.
    /// Any other in `Hello::parts` is sent whole.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Wanted {
    /// Rows of a pane's history, from its oldest.
    History {
        pane: PaneId,
        first: u32,
        rows: u32,
    },
    /// The messages of a pane's Claude before this place: where the ones
    /// held start (`Conversation::from`, `Reply::Earlier`'s).
    Earlier {
        pane: PaneId,
        before: u64,
    },
    /// One whole, its checks and text too.
    Pr {
        pr: PrId,
    },
    Ticket {
        ticket: TicketId,
    },
    Note {
        note: NoteId,
    },
    Picture {
        picture: PictureId,
    },
    /// The part of a failed check's log that says why: the item of the CI
    /// view it is in, and its `FailedCheck::id`.
    CheckLog {
        item: ItemId,
        check: String,
    },
    /// More of a process the Resources view lists.
    Process {
        pid: u32,
    },
    /// The last lines a closed tab's screen showed, by its item in the Reopen
    /// view.
    LastScreen {
        item: ItemId,
    },
    /// The messages of a row of the Slack view, whose thread is read again
    /// when what is kept of it is old.
    SlackThread {
        item: ItemId,
    },
    /// An item of the notifications whole.
    Notice {
        item: ItemId,
    },
    /// What can be done to a thing now.
    Offers {
        on: Target,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub request: RequestId,
    pub action: String,
    pub on: Target,
    /// What it needs, by each need's name (`Need::name`): a choice's value,
    /// words, or pictures' ids.
    pub given: BTreeMap<String, Vec<String>>,
}

/// What the frontend shows, which decides what counts as seen, which
/// notifications are held back and which frontend was used last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looking {
    /// The tab in front.
    pub tab: Option<TabId>,
    /// Whether the frontend's window has the focus.
    pub focused: bool,
    /// The panes on its screen. One on two frontends' screens takes the size
    /// of the one used last.
    pub panes: Vec<OnScreen>,
}

/// A pane on the screen, and the size the frontend gives it in cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnScreen {
    pub pane: PaneId,
    pub cols: u16,
    pub rows: u16,
}

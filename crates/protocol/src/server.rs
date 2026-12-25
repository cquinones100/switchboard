//! What the server sends a frontend.

use serde::{Deserialize, Serialize};

use crate::action::{Action, Job, Offer, Outcome, Question};
use crate::grid::{GridChange, Row};
use crate::settings::Setting;
use crate::slack::SlackThread;
use crate::state::{
    CheckLog, Group, Holds, Note, Notification, Pane, PartKind, Pr, ProcessDetail, Prompt, Said,
    Tab, Ticket, View, WholeNote, WholePr, WholeTicket,
};
use crate::whole::WholeNotice;
use crate::{
    JobId, NoteId, NotificationId, PaneId, PictureId, PrId, PromptId, QuestionId, RequestId, TabId,
    TicketId, ViewId,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// The version the server speaks, to a frontend of another, which can
    /// then say which side to update. The connection ends after it.
    Version {
        version: u32,
    },
    Welcome(Welcome),
    /// Parts whole, as they were at change `change`: they take the place of
    /// what the frontend held of them.
    State {
        change: u64,
        parts: Vec<Holds>,
    },
    /// Change number `change`, of a part the frontend follows. The numbers
    /// go up, skipping changes of the parts it doesn't.
    Changed {
        change: u64,
        to: Box<Change>,
    },
    /// The answer to `Ask` or `Picture`.
    Reply {
        request: RequestId,
        reply: Reply,
    },
    /// The answer to `Run` or `Answer`, or to a refused `Follow`.
    Outcome {
        request: RequestId,
        outcome: Outcome,
    },
    /// A question this frontend's own action didn't raise.
    Question {
        question: Question,
    },
    /// A question to take down: answered elsewhere, or too old.
    QuestionGone {
        question: QuestionId,
    },
    /// Text for the clipboard.
    Clipboard {
        text: String,
    },
    /// Files to show, by their paths, to a frontend on the same computer.
    Show {
        files: Vec<String>,
    },
}

/// What a connection may see and do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// This run of the server, for `Last`.
    pub run: String,
    pub parts: Vec<PartKind>,
    /// The mission control views it is sent.
    pub views: Vec<ViewId>,
    /// The actions it may run, by name.
    pub actions: Vec<String>,
    /// Of the options in the views' and items' menus, the ones it may run, by
    /// their action's name.
    pub options: Vec<String>,
    /// Whether only the panes running Claude are there for it.
    pub claude_panes_only: bool,
    /// Whether it may start a Claude only in the places the server lists.
    pub listed_places_only: bool,
}

/// One change to a part of the state. A thing takes the place of the one with
/// its id, or is new.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Change {
    /// A part whole, for one that changed too much to say in pieces.
    Whole {
        part: Holds,
    },
    Groups {
        groups: Vec<Group>,
    },
    Tab {
        tab: Tab,
    },
    TabGone {
        tab: TabId,
    },
    Pane {
        pane: Pane,
    },
    PaneGone {
        pane: PaneId,
    },
    Prompt {
        prompt: Prompt,
    },
    PromptGone {
        prompt: PromptId,
    },
    Grid {
        grid: GridChange,
    },
    /// Messages added to a conversation's end.
    Said {
        pane: PaneId,
        messages: Vec<Said>,
    },
    Pr {
        pr: Pr,
    },
    PrGone {
        pr: PrId,
    },
    Ticket {
        ticket: Ticket,
    },
    TicketGone {
        ticket: TicketId,
    },
    Note {
        note: Note,
    },
    NoteGone {
        note: NoteId,
    },
    View {
        view: View,
    },
    ViewGone {
        view: ViewId,
    },
    Notification {
        notification: Notification,
    },
    NotificationGone {
        notification: NotificationId,
    },
    Setting {
        setting: Setting,
    },
    Actions {
        actions: Vec<Action>,
    },
    Job {
        job: Job,
    },
    JobGone {
        job: JobId,
    },
}

/// What was asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    History {
        pane: PaneId,
        /// How many rows of history there are.
        total: u32,
        rows: Vec<Row>,
    },
    Earlier {
        pane: PaneId,
        messages: Vec<Said>,
        /// Where these start, to ask for the ones before from
        /// (`Wanted::Earlier`), there though no message is.
        from: u64,
        /// Whether there are messages before these.
        earlier: bool,
    },
    Pr {
        pr: Box<WholePr>,
    },
    Ticket {
        ticket: Box<WholeTicket>,
    },
    Note {
        note: WholeNote,
    },
    Picture {
        picture: PictureId,
        /// The file's media type (`image/png`, `application/pdf`).
        media: String,
        /// The file, in base64.
        data: String,
    },
    CheckLog {
        log: CheckLog,
    },
    Process {
        process: ProcessDetail,
    },
    LastScreen {
        lines: Vec<String>,
    },
    SlackThread {
        thread: SlackThread,
    },
    Notice {
        notice: WholeNotice,
    },
    Offers {
        offers: Vec<Offer>,
    },
    /// A picture sent, kept under this id.
    Kept {
        picture: PictureId,
    },
    Refused {
        why: String,
    },
}

//! What can be done: the actions, what each acts on and needs, whether one is
//! allowed on a thing now, and what comes of running it.
//!
//! An action acts on a thing named by its exact id, never on "the selected
//! one". The server says which there are, and a frontend draws the picker for
//! what one needs in its own way.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ItemId, JobId, Millis, NoteId, NotificationId, PaneId, PrId, PromptId, QuestionId, TabId,
    TicketId, ViewId,
};

/// The names of the actions a frontend has a control of its own for, beside
/// the ones it lists as the server gives them.
pub mod names {
    /// Answer the prompt it acts on: `choice` (an option's number, several
    /// where the prompt takes several), `words` typed, `submit`, or
    /// `cancel`, which does what Esc does there. Words for a prompt that
    /// takes none decline it, then go to its Claude as a message.
    pub const ANSWER: &str = "answer";
    /// Go to another step of a prompt of several questions: `step`, which is
    /// `back`, `forward` or a step's name.
    pub const STEP: &str = "step";
    /// Send the pane's Claude a message: `words` and `pictures`.
    pub const MESSAGE: &str = "message";
    /// Decline what the pane's Claude asks, which could not be read, then send
    /// it `words`. Refused once a prompt that can be read shows, whose id
    /// `ANSWER` takes; a `MESSAGE` never declines anything.
    pub const DECLINE_AND_SAY: &str = "decline-and-say";
    /// Stop the pane's Claude's turn.
    pub const STOP: &str = "stop";
    pub const MARK_SEEN: &str = "mark-seen";
    /// Set the tab's reminder: `when`, whose choices each say the time they
    /// mean now, or a time typed, and `words` on what for.
    pub const REMIND: &str = "remind";
    pub const CLEAR_REMINDER: &str = "clear-reminder";
    pub const FLAG: &str = "flag";
    pub const UNFLAG: &str = "unflag";
    pub const CLOSE_TAB: &str = "close-tab";
    pub const END_PANE: &str = "end-pane";
    /// Open a tab running Claude: `place`, one of its choices or, where the
    /// connection may, any directory, and `words` to start it with.
    pub const NEW_CLAUDE: &str = "new-claude";
    /// Close every merged tab and remove their worktrees, asked first.
    pub const CLOSE_MERGED_TABS: &str = "close-merged-tabs";
    /// Read a PR or a ticket again now.
    pub const READ_AGAIN: &str = "read-again";
    /// Pause or resume autopilot.
    pub const PAUSE_AUTOPILOT: &str = "pause-autopilot";
    pub const RESUME_AUTOPILOT: &str = "resume-autopilot";
    /// Change a setting: `value`.
    pub const SET: &str = "set";
    /// Run a command of the app in the pane: `command`, one the pane's state
    /// lists (`Pane::commands`).
    pub const RUN_IN_APP: &str = "run-in-app";
    /// Send a pane's page to `address`, or to a search for the words typed.
    pub const GO_TO_PAGE: &str = "go-to-page";
    /// Clear how Switchboard's restart failed, once it has been read. Offered
    /// only while one has.
    pub const CLEAR_FAILED_RESTART: &str = "clear-failed-restart";
    /// Pair a phone, `device`. Answered with `Started`; the code the phone
    /// shows is asked for on the frontend used last on the computer, never on
    /// the phone.
    pub const PAIR_PHONE: &str = "pair-phone";
}

/// An action the connection may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// What `Run` names it by.
    pub name: String,
    pub words: String,
    /// More on it, for where there is room.
    pub detail: String,
    /// What it is about, matched when searching for it.
    pub tags: Vec<String>,
    pub on: Kind,
    pub needs: Vec<Need>,
}

/// The kinds of thing an action acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Nothing in particular.
    Nothing,
    Tab,
    Pane,
    Prompt,
    Pr,
    Ticket,
    Note,
    View,
    Item,
    Notification,
    Setting,
    Job,
}

/// A thing, by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Target {
    Nothing,
    Tab { tab: TabId },
    Pane { pane: PaneId },
    Prompt { prompt: PromptId },
    Pr { pr: PrId },
    Ticket { ticket: TicketId },
    Note { note: NoteId },
    View { view: ViewId },
    Item { view: ViewId, item: ItemId },
    Notification { notification: NotificationId },
    Setting { setting: String },
    Job { job: JobId },
}

/// Something an action needs beside the thing it acts on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    /// What `Run::given` names it by.
    pub name: String,
    pub words: String,
    pub takes: Takes,
    /// Whether the action runs without it.
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Takes {
    /// One of the choices the server gives.
    Choice,
    /// Any number of them.
    Choices,
    /// One of them, or words typed.
    ChoiceOrWords,
    Words,
    Pictures,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What is sent back for it.
    pub value: String,
    pub words: String,
    pub detail: String,
    /// The heading it goes under.
    pub group: Option<String>,
}

/// An action as it stands for one thing now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub action: String,
    /// Its words for this thing.
    pub words: String,
    pub allowed: bool,
    /// Why it isn't.
    pub why_not: Option<String>,
    /// Whether it asks a question before it does anything.
    pub asks: bool,
    /// The choices for each need that has any, by the need's name.
    pub choices: BTreeMap<String, Vec<Choice>>,
}

/// What came of an action, or of the answer to its question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    Done(Done),
    Refused {
        why: String,
    },
    /// Nothing is done until the question is answered.
    Asks {
        question: Question,
    },
    /// It goes on as a job, which carries what comes of it.
    Started {
        job: JobId,
    },
}

/// What a finished action leaves for the frontend to do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub say: Option<String>,
    pub copy: Option<String>,
    pub go: Option<Go>,
    /// The address of a link to open.
    pub open: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Go {
    Tab { tab: TabId },
    Pane { pane: PaneId },
}

/// A question of the server's: before an action is done, or raised by another
/// frontend's action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: QuestionId,
    pub words: String,
    /// What a yes acts on, a line each.
    pub list: Vec<String>,
    pub about: Target,
    pub takes: Asked,
    /// The value of the choice that is a yes, none for one that isn't yes or
    /// no.
    pub yes: Option<String>,
    /// Whether that yes ends something: a program, a tab.
    pub ends: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Asked {
    Choices { choices: Vec<Choice> },
    Words,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Choice {
        value: String,
    },
    Words {
        text: String,
    },
    /// Closed with no answer, which is never a yes.
    Closed,
}

/// Something under way: a build, a landing, autopilot, a phone pairing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    /// The action that started it, none for one the server started itself.
    pub action: Option<String>,
    pub about: Target,
    pub words: String,
    /// The step it is at.
    pub step: String,
    pub progress: Option<Progress>,
    pub started: Millis,
    /// What came of it, once it has ended.
    pub end: Option<End>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u32,
    pub of: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum End {
    Done(Done),
    Failed { why: String },
}

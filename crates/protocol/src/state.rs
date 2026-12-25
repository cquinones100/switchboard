//! The parts of the server's state, each one a frontend can follow alone, so
//! a phone is never sent every pane's screen.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::action::{Action, Choice, Job, Offer, Progress};
use crate::grid::Grid;
use crate::whole::{PrAbout, TicketAbout};
use crate::{
    ItemId, Millis, NoteId, NotificationId, PaneId, PictureId, PrId, PromptId, TabId, TicketId,
    ViewId,
};

/// A part to follow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Tabs,
    Panes,
    Prompts,
    /// One pane's screen.
    Grid {
        pane: PaneId,
    },
    /// The conversation of the Claude in one pane.
    Conversation {
        pane: PaneId,
    },
    Prs,
    Tickets,
    Notes,
    Views,
    Notifications,
    Settings,
    Actions,
    Jobs,
    /// Switchboard's own restart on the latest main.
    Restart,
}

/// The parts by kind, for what a connection may see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Tabs,
    Panes,
    Prompts,
    Grid,
    Conversation,
    Prs,
    Tickets,
    Notes,
    Views,
    Notifications,
    Settings,
    Actions,
    Jobs,
    Restart,
}

/// A part whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Holds {
    Tabs {
        /// In the order they are listed.
        groups: Vec<Group>,
        tabs: Vec<Tab>,
    },
    Panes {
        panes: Vec<Pane>,
    },
    Prompts {
        prompts: Vec<Prompt>,
    },
    Grid {
        grid: Grid,
    },
    Conversation {
        conversation: Conversation,
    },
    /// Yours, and any a tab follows.
    Prs {
        prs: Vec<Pr>,
    },
    Tickets {
        tickets: Vec<Ticket>,
    },
    Notes {
        notes: Vec<Note>,
    },
    Views {
        views: Vec<View>,
    },
    Notifications {
        notifications: Vec<Notification>,
    },
    Settings {
        settings: Vec<Setting>,
    },
    Actions {
        actions: Vec<Action>,
    },
    Jobs {
        jobs: Vec<Job>,
    },
    Restart {
        /// The one going, how the last failed until that is cleared
        /// (`names::CLEAR_FAILED_RESTART`), or the one just made.
        restart: Option<Restart>,
    },
}

// ── Tabs ────────────────────────────────────────────────────────────────────

/// A group tabs are filed under ("Needs you", "Working"), by the server, so
/// every frontend files a tab the same way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// What it stands for (`needs`, `review`), which a frontend picks its
    /// look by.
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub number: u32,
    pub name: String,
    pub session: String,
    pub repository: Option<String>,
    /// Its group's key, and its place in it from 0.
    pub group: String,
    pub place: u32,
    /// What its Claude is doing, and since when.
    pub claude: ClaudeState,
    pub since: Option<Millis>,
    pub badge: Badge,
    /// What it waits on.
    pub waits_on: Option<String>,
    /// The tool call it is on.
    pub doing: Option<Doing>,
    /// What it is doing, in a few words.
    pub says: String,
    pub last_turn: Option<Turn>,
    /// Whether you have looked at it since its Claude finished or began to
    /// wait.
    pub seen: bool,
    pub flagged: bool,
    pub reminder: Option<Reminder>,
    pub directory: Option<String>,
    pub branch: Option<String>,
    pub pr: Option<PrId>,
    pub ticket: Option<TicketId>,
    /// None too where the connection may not see it.
    pub note: Option<NoteId>,
    pub panes: Vec<PaneId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaudeState {
    /// Waiting on you.
    Waiting,
    /// Finished, and not yet seen.
    Done,
    Working,
    /// Its turn has ended with tasks of its own still running.
    Background,
    /// Doing nothing, or not running.
    Idle,
}

/// The one thing a tab's badge stands for: its Claude's state, or what
/// matters more (a reminder due, its PR merged).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    Waiting,
    Done,
    Working,
    Background,
    /// In a review loop.
    Review,
    /// Watching its checks.
    Ci,
    /// Watching its merge queue.
    Queue,
    /// Waiting for its deploy, or testing it.
    Deploy,
    /// Looping, between two runs.
    Scheduled,
    /// Only watching something.
    Monitor,
    Idle,
    /// Its PR is in the merge queue.
    Queued,
    Merged,
    /// Landing, or in line to.
    Landing,
    /// Its PR has a failing check.
    Failing,
    Flagged,
    /// A reminder to come.
    Later,
    /// A reminder come due.
    Reminder,
    /// Its command waits for its turn to run.
    Slot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    pub tool: String,
    /// Its command, path or pattern, on one line.
    pub argument: String,
    pub since: Millis,
}

/// What you last said to a Claude, and what it has said back, nothing yet
/// as its turn starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub prompt: String,
    pub reply: Option<String>,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub at: Millis,
    pub note: String,
    pub due: bool,
}

// ── Panes ───────────────────────────────────────────────────────────────────

/// A pane. Every one of a tab is listed, whichever a frontend shows: taking
/// one off the screen is the frontend's affair, ending it an action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub id: PaneId,
    pub tab: TabId,
    pub program: String,
    pub directory: Option<String>,
    pub runs_claude: bool,
    /// What other Claudes reach its Claude by.
    pub address: Option<String>,
    pub prompt: Option<PromptId>,
    /// Whether its Claude works on a turn that `names::STOP` would end now.
    pub can_stop: bool,
    /// Whether it waits on something no prompt could be read of, which only
    /// its screen shows.
    pub asks_unread: bool,
    /// The address of the web page it shows.
    pub page: Option<String>,
    /// What its Claude showed in this conversation, oldest first.
    pub shown: Vec<Shown>,
    /// What the app in it offers now, for `names::RUN_IN_APP`.
    pub commands: Vec<Choice>,
}

/// Pictures a Claude showed together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub at: Millis,
    pub pictures: Vec<Picture>,
    /// Whether they are a before and an after.
    pub before_after: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub id: PictureId,
    pub title: String,
}

// ── Prompts ─────────────────────────────────────────────────────────────────

/// What a Claude asks in its pane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub id: PromptId,
    pub pane: PaneId,
    /// Whether it is a dialog from before the session starts (trust this
    /// folder?).
    pub before_session: bool,
    pub question: String,
    pub options: Vec<PromptOption>,
    /// Where Claude's own cursor is.
    pub on: Option<PromptPlace>,
    /// Whether several options can be ticked.
    pub several: bool,
    /// Whether part of it is seen only in its pane: a preview beside the
    /// option Claude's cursor is on, or the start of a question longer than
    /// was read, which `question` then leaves out.
    pub more_in_pane: bool,
    /// The option that takes words typed.
    pub words: Option<u32>,
    /// Each question of a prompt of several, its last step sending the
    /// answers; empty for a prompt of one.
    pub steps: Vec<Step>,
    /// Which of `steps` is showing, from 0.
    pub showing: Option<u32>,
    /// The answers given, where Claude shows them to be looked over.
    pub answers: Vec<Given>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptOption {
    pub number: u32,
    pub words: String,
    pub detail: String,
    /// Whether it is ticked, for one that can be.
    pub ticked: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PromptPlace {
    Option { number: u32 },
    Submit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub name: String,
    pub answered: bool,
    /// Whether it is the step that sends the answers.
    pub submits: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    pub question: String,
    pub answer: Option<String>,
    /// Which of the steps it answers, from 0.
    pub step: Option<u32>,
}

// ── A conversation ──────────────────────────────────────────────────────────

/// A Claude's conversation, its latest turns: the ones before are asked for
/// (`Wanted::Earlier`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub pane: PaneId,
    /// Which conversation it is: a new one in the pane has nothing of the
    /// last.
    pub id: String,
    /// The file it is in, for a frontend on the same computer.
    pub file: Option<String>,
    pub messages: Vec<Said>,
    /// Where these start, to ask for the ones before from
    /// (`Wanted::Earlier`), there though no message is.
    pub from: u64,
    /// Whether there are messages before these.
    pub earlier: bool,
    /// Whether the pictures the Claude shows are among them
    /// (`Who::Showed`), which a setting takes away from a phone. As it
    /// changes, the conversation comes whole, and the messages held from
    /// before it are asked for again.
    pub shows_pictures: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    /// Its place in the conversation: later ones are higher, not one apart.
    pub place: u64,
    pub who: Who,
    pub text: String,
    pub pictures: Vec<Picture>,
    pub at: Option<Millis>,
    /// Whether it came while Claude worked, joining the turn under way.
    pub queued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Who {
    You,
    /// Another tab's Claude, its tab none once closed.
    Tab {
        tab: Option<TabId>,
        name: String,
    },
    Claude,
    /// A tool Claude used.
    Tool,
    /// What stopped a turn.
    Error,
    /// Pictures Claude showed.
    Showed,
    /// A background task's end, which started a turn.
    Task,
    /// A subagent's report, which started a turn, with no words.
    Report,
}

// ── PRs, tickets and notes ──────────────────────────────────────────────────

/// When something from outside was last read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    /// When what is given was read, none when it isn't known.
    pub at: Option<Millis>,
    /// Whether it is being read again.
    pub reading: bool,
    /// Why the last read failed, or why none is made.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub id: PrId,
    pub title: String,
    pub url: String,
    /// What asks for you in it, else where it stands, in a few words.
    pub line: String,
    /// None until it has been read.
    pub state: Option<PrState>,
    pub in_merge_queue: bool,
    pub review: Option<Review>,
    pub checks: CheckCounts,
    pub read: Read,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Draft,
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    Needed,
    Approved,
    ChangesAsked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckCounts {
    pub passed: u32,
    pub failed: u32,
    pub running: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholePr {
    pub pr: Pr,
    /// Each by name, as far as they are known.
    pub checks: Vec<Check>,
    /// Its description, in Markdown.
    pub text: Option<String>,
    /// None until it has been read whole, and for a phone.
    pub about: Option<PrAbout>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub state: CheckState,
    /// Whether it has to pass before the PR can merge, none when that isn't
    /// known.
    pub required: Option<bool>,
    /// How long it ran, in milliseconds, once it has ended.
    pub took: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Failed,
    Running,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: TicketId,
    pub title: String,
    pub url: Option<String>,
    /// Its state in its own service's words ("In Review").
    pub line: String,
    /// None until it has been read.
    pub state: Option<TicketState>,
    pub read: Read,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketState {
    Open,
    Working,
    Done,
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeTicket {
    pub ticket: Ticket,
    /// Its text, in Markdown, none until it has been read.
    pub text: Option<String>,
    /// None until it has been read, for a project, and for a phone.
    pub about: Option<TicketAbout>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub title: String,
    pub line: String,
    pub state: NoteState,
    pub read: Read,
}

/// Where a note's checklist stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteState {
    NoChecklist,
    /// Items are left.
    Open,
    /// Every item is ticked.
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeNote {
    pub note: Note,
    /// Its Markdown, checklists as they are written.
    pub text: String,
}

// ── Mission control's other views ───────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: ViewId,
    /// What the views are listed under, those of one heading together.
    pub heading: String,
    pub title: String,
    pub line: String,
    /// How many of its items need you; of the notifications, how many are
    /// unread.
    pub needs_you: u32,
    /// The state that matters most among its items; of the notifications,
    /// among the unread.
    pub state: ItemState,
    pub groups: Vec<ItemGroup>,
    /// What can be done to the view.
    pub offers: Vec<Offer>,
    pub standing: Standing,
    /// When what it lists was last looked up, for the CI and the PRs view
    /// while its last look answered. The phone isn't sent it.
    pub read_at: Option<Millis>,
    /// What a view that is more than its items holds.
    pub holds: Option<ViewHolds>,
}

/// Whether a view has what it shows, with the words for it when it hasn't.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Standing {
    Loading,
    Loaded,
    Empty {
        words: String,
    },
    NeedsSetup {
        words: String,
    },
    /// Its last look failed. Its items are the ones from before; `empty`
    /// is its words for having had none, null when it has any or never
    /// loaded.
    Failed {
        words: String,
        empty: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemGroup {
    /// Empty for items under no heading.
    pub title: String,
    /// What the group is listed under with others, as Settings' categories
    /// are ("Mission control", "Your files").
    pub heading: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub title: String,
    pub detail: String,
    /// When it happened or is due.
    pub time: Option<Millis>,
    pub state: ItemState,
    /// The tab it leads to (a reminder's), which the `tabs` part may lack:
    /// the phone's has only those running Claude.
    pub tab: Option<TabId>,
    /// The PR or the ticket it is about, which `Wanted` asks for whole.
    pub pr: Option<PrId>,
    pub ticket: Option<TicketId>,
    /// Words a filter finds it by beside its title and detail.
    pub search_text: String,
    /// What a long group is split by, as its sub-heading says it (a Slack
    /// channel, a repository, a routine): the items of one stand together.
    /// None in a group that isn't split.
    pub part: Option<String>,
    /// What became of a notification, while their history is kept.
    pub notice: Option<Notice>,
    /// The run of CI it is.
    pub run: Option<CiRun>,
    /// The routine it is, in the Routines view.
    pub routine: Option<Routine>,
    /// What a notification of the Inbox tells of its ticket.
    pub news: Option<News>,
    /// The option it is, in the Settings view.
    pub option: Option<SettingOption>,
    /// What the tab it is uses of the computer, in the Resources view.
    pub resources: Option<TabResources>,
    /// The command it is, at a slot of the queue for heavy work or waiting
    /// for one, in the Resources view: its group is the kind of slot.
    pub slot: Option<SlotUse>,
    /// How autopilot's work on it goes, for one of its items.
    pub work: Option<Work>,
    /// The key it is, in the Keys view.
    pub key: Option<BoundKey>,
    /// Where one of the PRs view's stands on its board.
    pub board: Option<BoardPr>,
    /// What a row of the Reopen view brings back.
    pub reopens: Option<Reopens>,
    /// What can be done to it. None for one past the first of a long list
    /// (the notifications), whose offers are asked for (`Wanted::Offers`).
    pub offers: Vec<Offer>,
}

/// A key and what it is bound to, which its item's title says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundKey {
    /// As a terminal's view writes it: "M-j", "M-b d", "M-1 to M-9", "J K".
    /// The palette's for a command with none of its own.
    pub keys: String,
    /// More on what it does, empty with no more to say.
    pub about: String,
    pub tags: Vec<String>,
    /// What of Switchboard it belongs to: a command's first tag ("tabs"), or
    /// the app whose own key it is ("Sidebar").
    pub part: String,
    pub section: KeySection,
    /// The letters and digits it is pressed as with Alt, in capitals.
    pub letters: Vec<char>,
    /// Whether `keys.json` binds it.
    pub yours: bool,
    /// How often it was pressed this week, none while that isn't counted.
    pub pressed: Option<u32>,
    /// What alone takes it, as a sentence says it ("the sidebar"): it can't
    /// be pressed from here.
    pub only: Option<String>,
}

/// Which keys of the Keys view a group holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySection {
    Workspace,
    /// An app's own, which work only in it.
    Apps,
    /// Commands with no key, which the palette runs.
    Palette,
}

/// One of your PRs on the PRs view's board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardPr {
    pub column: PrColumn,
    /// Those asked to review it who are still to.
    pub asked: Vec<String>,
    pub approved_by: Vec<String>,
    /// Where it is in its merge queue, in words, while it is in one ("train
    /// 1a2b", "GitHub's, 3rd").
    pub landing: Option<String>,
    pub merged_by: Option<MergedBy>,
}

/// The PRs view's columns, in order; `Merged` holds those of this week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrColumn {
    Draft,
    InReview,
    ChangesAsked,
    Approved,
    Landing,
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedBy {
    pub name: String,
    /// Whether that is you.
    pub you: bool,
}

/// What someone did on a ticket that you haven't read of yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    /// Who did it.
    pub by: String,
    pub did: Did,
    /// The start of what they wrote, for a comment.
    pub said: Option<String>,
    /// That comment, by its id in the ticket read whole: a `Comment`'s, or
    /// a `CommentReply`'s.
    pub comment: Option<String>,
    /// The newest commit on a default branch that names the ticket.
    pub landed: Option<LandedCommit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Did {
    Assigned,
    Commented,
    Mentioned,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandedCommit {
    /// Its short hash.
    pub hash: String,
    pub subject: String,
    pub at: Millis,
    /// The files it touches.
    pub files: Vec<String>,
}

/// What a tab's processes use, all of those under its panes together. CPU is
/// in percent of one core, and memory in bytes resident, so what two processes
/// share counts in both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabResources {
    pub tab: TabId,
    pub cpu: f64,
    pub memory: u64,
    /// Whether it uses so much that it needs you.
    pub cpu_heavy: bool,
    pub memory_heavy: bool,
    /// The heaviest first.
    pub processes: Vec<Process>,
    pub history: UsageHistory,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    /// What it was started as, on one line, cut where it is long.
    pub command: String,
    pub cpu: f64,
    pub memory: u64,
    pub cpu_heavy: bool,
    pub memory_heavy: bool,
}

/// The last two minutes, a reading every three seconds while someone looks,
/// the oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageHistory {
    pub cpu: Vec<f64>,
    pub memory: Vec<u64>,
}

/// More of one process of the Resources view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessDetail {
    pub pid: u32,
    pub started: Option<Millis>,
    pub directory: Option<String>,
    pub parent: Option<ParentProcess>,
    pub history: UsageHistory,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentProcess {
    pub pid: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotUse {
    pub tab: TabId,
    pub command: String,
    /// Its place among those waiting, from 1; none for one holding a slot.
    pub place: Option<u32>,
    pub since: Millis,
}

/// The checks of a PR, or of a merge queue's train.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiRun {
    /// `owner/repo`.
    pub repository: String,
    pub branch: String,
    /// The numbers of the PRs it tests, several for a train.
    pub prs: Vec<u64>,
    /// None for a train, whose item's detail says where it is.
    pub checks: Option<CheckCounts>,
    /// How long its checks have run, in seconds, once none does.
    pub took: Option<u64>,
    /// While any runs, since when they have, the time between a run and
    /// the next left out.
    pub since: Option<Millis>,
    /// Where it is in a merge queue, in words.
    pub landing: Option<String>,
    pub failed: Vec<FailedCheck>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedCheck {
    /// What tells it from the run's others, which `Wanted::CheckLog` asks
    /// for its log by.
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    /// Its GitHub Actions job, none for a check of anything else's.
    pub job: Option<String>,
    /// In seconds.
    pub took: Option<u64>,
    /// The line of its log that says why, once that has been read.
    pub why: Option<String>,
}

/// The step of a failed check's log that failed, or the end of a log with
/// no steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckLog {
    pub item: ItemId,
    pub check: String,
    /// What the step runs, empty for a log with no steps.
    pub step: String,
    /// Its first line's number in the whole log.
    pub first: u32,
    pub lines: Vec<String>,
    /// Which of the lines says why, from 0.
    pub why_at: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub sidebar: InSidebar,
    /// What it led to ("you went to tab 5").
    pub led_to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// The item's words, without the issue they start with.
    pub title: String,
    /// The open tab working it.
    pub tab: Option<TabId>,
    /// Its place in line, from 1, before a tab has it.
    pub place: Option<u32>,
    /// An issue's, 1 the highest.
    pub priority: Option<u8>,
    /// Where it is, in words ("reviewing", "opens next").
    pub says: String,
    /// The stages it has been through, once a tab has it.
    pub progress: Option<Progress>,
    /// Whether a stage of it, or its last start, failed.
    pub failed: bool,
    /// When its tab opened, and when it landed.
    pub started: Option<Millis>,
    pub ended: Option<Millis>,
    /// The way its repository lands, in words, while it is landing.
    pub lands_by: Option<String>,
    /// The open items it waits on.
    pub after: Vec<Blocker>,
    /// The web page of its issue or ticket, while the browser view is on.
    pub page: Option<String>,
    /// Its plan note.
    pub plan: Option<NoteId>,
    /// Differs once the plan's text does, to read it again by.
    pub plan_edition: Option<String>,
    /// Why there is no plan to show, in words, for one with none.
    pub no_plan: Option<String>,
}

/// An open item another one waits on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocker {
    pub title: String,
    /// The tab working it.
    pub tab: Option<TabId>,
    pub plan: Option<NoteId>,
}

/// A closed tab, a past Claude session or a worktree no tab has open, whose
/// item's time is when it closed or was last used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reopens {
    pub kind: Reopened,
    /// Where it worked, your home as `~`; empty for the line over the merged
    /// worktrees.
    pub directory: String,
    /// The branch it was on, where that is known.
    pub branch: Option<String>,
    /// The last prompt its Claude was given.
    pub prompt: Option<String>,
    /// What became of its work ("tests failed"), or where a worktree's
    /// stands ("PR 41 · approved").
    pub outcome: Option<String>,
    pub opened: Option<Millis>,
    /// How many prompts its Claude had, where they were counted.
    pub turns: Option<u32>,
    /// What reopening it brings back ("a tab in ~/web, …"); empty for the
    /// line over the merged worktrees.
    pub brings_back: String,
    /// Whether its last screen was kept, which `Wanted::LastScreen` asks for.
    pub has_screen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reopened {
    Tab,
    Session,
    Worktree,
    /// One whose PR merged, after the line over all of them.
    MergedWorktree,
    /// The line over them, which acts on them all.
    MergedWorktrees,
}

/// Whether the sidebar still shows a notification, or why not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InSidebar {
    Shown,
    Dismissed,
    Read,
    /// Gone from its source's list by itself.
    Older,
}

/// An option as the Settings view lists it: one of Switchboard's settings, a
/// setting in a file of your own, or how a repository lands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingOption {
    pub control: SettingControl,
    /// Its value in words ("75%", "not set").
    pub value: String,
    /// Whether that differs from its default, which only Switchboard's own
    /// settings have.
    pub changed: bool,
    /// The file of your own it is in, none for one of Switchboard's settings.
    pub file: Option<String>,
}

/// How an option is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingControl {
    Switch {
        on: bool,
    },
    /// Chosen from a list.
    Menu,
    /// Typed in.
    Field,
    /// Its whole file is opened in an editor.
    File,
}

/// A prompt of yours run on a schedule. When it runs next is its item's time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    /// When it runs, in words.
    pub schedule: String,
    /// Whether it runs again and again, rather than once.
    pub repeats: bool,
    pub paused: bool,
    /// The run it is in now, or about to start.
    pub going: Option<RoutineGoing>,
    /// The directory it runs in, from your home.
    pub directory: String,
    pub prompt: String,
    /// The tools a run may use.
    pub tools: Vec<String>,
    /// Its latest runs, the newest first.
    pub runs: Vec<RoutineRun>,
    /// This week's runs, a list a day from Monday to Sunday.
    pub week: Vec<Vec<RoutineRuns>>,
    /// What Claude replied in the last run that wasn't skipped, cut short when
    /// long; none when it gave no reply.
    pub output: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineGoing {
    /// Due, and about to start.
    Waiting,
    Running,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoutineRun {
    /// When it ran, or was due when it didn't.
    pub at: Millis,
    pub outcome: RoutineOutcome,
    /// The reply's first line, or why it failed or didn't run.
    pub words: String,
    pub seconds: u32,
    /// In dollars.
    pub spent: f64,
}

/// A day's runs that went one way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineRuns {
    pub outcome: RoutineOutcome,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineOutcome {
    Ran,
    /// Missed while the computer slept, and run on waking.
    Late,
    /// Missed, or its last run was still going.
    Skipped,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    NeedsYou,
    Working,
    Landing,
    Passed,
    Failed,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ViewHolds {
    Usage(Usage),
    /// Its run, none while autopilot is off.
    Autopilot {
        run: Option<AutopilotRun>,
    },
    /// Where each of its items stands on its way to landing, in their order:
    /// a repository landing two ways at once is two of them.
    Landing {
        repositories: Vec<LandingRepository>,
    },
    /// What the tabs and the queue for heavy work share.
    Resources {
        /// None until it has been read.
        computer: Option<Computer>,
        /// None with the queue off.
        slots: Vec<Slots>,
    },
    /// How often each letter and digit was pressed with Alt this week, none
    /// while that isn't counted.
    Keys {
        week: Option<BTreeMap<char, u32>>,
    },
    Calendar(Calendar),
}

/// The whole computer, and Switchboard's own server in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// In percent of all its cores, as in its history.
    pub cpu: Option<f64>,
    pub cores: u32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub history: UsageHistory,
    /// In percent of one core.
    pub own_cpu: f64,
    pub own_memory: u64,
}

/// One kind of slot for heavy work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slots {
    /// "Builds", the group its commands are under.
    pub name: String,
    pub cap: u32,
    pub held: u32,
}

/// What lands in a repository one way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandingRepository {
    pub name: String,
    /// What it lands by ("Switchboard's merge queue").
    pub way: String,
    /// What stops it, and how its default branch's full tests went.
    pub note: Option<String>,
    pub trains: Vec<Train>,
}

/// PRs that land together, and any others that stand alike: those waiting
/// for a train, the ones in GitHub's queue, one that has merged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Train {
    /// "Train 3", "Waiting".
    pub name: String,
    pub state: ItemState,
    /// How its CI stands, none for one with none or not looked at yet.
    pub checks: Option<CheckCounts>,
    /// When its CI started, or it merged.
    pub since: Option<Millis>,
    /// The train it is built on top of, which merges before it.
    pub on: Option<String>,
    /// In the order they merge.
    pub items: Vec<LandingItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandingItem {
    pub item: ItemId,
    /// Its tab's name or its PR's title, with no number.
    pub title: String,
    /// The PR's number, none for failed full tests.
    pub number: Option<u32>,
    /// Its place in the queue, from 1.
    pub place: Option<u32>,
    pub tab: Option<TabId>,
    /// Who opened it, where it is known.
    pub author: Option<String>,
    /// What it waits on, in a few words ("PR 219, ahead of it").
    pub waits_on: String,
    /// Where it stands in a word or two ("Testing next"), and in full.
    pub stands: String,
    pub says: String,
    /// From its review to its worktree cleaned up.
    pub steps: Vec<LandingStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandingStep {
    pub name: String,
    pub state: StepState,
    /// How it went or goes ("2 clean rounds"), empty with nothing to say.
    pub line: String,
    /// When it was done, where it is known.
    pub at: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Done,
    /// The one it is at.
    Now,
    /// At it, and waiting on you.
    NeedsYou,
    Failed,
    ToCome,
}

/// The days Calendar has to show, which a frontend moves between by itself:
/// the view's own items are today's. Dates are `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub today: String,
    /// In order, today among them.
    pub days: Vec<CalendarDay>,
    /// Why no other day can be shown, in words.
    pub beyond: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarDay {
    pub date: String,
    /// Those of the whole day first, then by when they start.
    pub events: Vec<Event>,
    /// The next working day, one of the days too; none past those read.
    pub next: Option<NextDay>,
    /// What is wrong with it as it was last read, in words.
    pub wrong: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextDay {
    pub date: String,
    /// Whether a weekend with nothing on it is before it.
    pub passes_weekend: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The item of the view it is, whose menu acts on it, on another day too.
    pub item: ItemId,
    pub title: String,
    /// The item's, which a filter finds it by too.
    pub detail: String,
    pub all_day: bool,
    /// None for one of the whole day.
    pub starts: Option<Millis>,
    pub ends: Option<Millis>,
    /// When it started before it was moved today.
    pub moved_from: Option<Millis>,
    pub you: EventReply,
    /// Whether its invitation can be answered from here.
    pub can_answer: bool,
    pub call: Option<Call>,
    /// Its page in the calendar.
    pub link: Option<String>,
    /// By name, unless it is you.
    pub organizer: Option<String>,
    pub attendees: Vec<Attendee>,
    pub agenda: String,
    /// The tickets, PRs and note items it concerns.
    pub work: Vec<EventWork>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventReply {
    Going,
    Maybe,
    NotGoing,
    NotAnswered,
    /// Your own event, which asks for no reply.
    Yours,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub link: String,
    /// Where it is held ("Google Meet").
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attendee {
    pub name: String,
    pub reply: EventReply,
    pub organizes: bool,
    pub is_you: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventWork {
    /// The ticket's or the PR's, none for a note's item.
    pub id: Option<String>,
    /// Empty while it isn't known.
    pub title: String,
    /// Where it stands, in words.
    pub stands: String,
    pub state: ItemState,
}

/// Money is in dollars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub limits: Vec<Limit>,
    pub spent_today: f64,
    pub spent_this_week: f64,
    /// Today's tabs by what they spent, the most first.
    pub tabs: Vec<Spender>,
    /// What went when, which the phone isn't sent.
    pub charts: Option<UsageCharts>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageCharts {
    /// Today, a step a quarter hour.
    pub today: UsageSpan,
    /// The last seven days, a step a day.
    pub week: UsageSpan,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageSpan {
    pub spent: f64,
    /// When each step starts.
    pub steps: Vec<Millis>,
    /// Those that spent in it, the most first.
    pub tabs: Vec<TabUse>,
    /// Those that spent in it, the most first, then the open ones that
    /// didn't. A tab's steps are its sessions'.
    pub sessions: Vec<SessionUse>,
    /// None while requests aren't counted.
    pub requests: Option<Requests>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabUse {
    /// Its row's in a terminal's view.
    pub id: ItemId,
    /// None once it has closed.
    pub tab: Option<TabId>,
    /// The tab's number, kept once it has closed, where it is known.
    pub number: Option<u32>,
    pub name: String,
    pub spent: f64,
    /// When it first spent in the span, and its dollars an hour since.
    pub since: Option<Millis>,
    pub rate: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionUse {
    pub id: ItemId,
    /// The last prompt you gave it, or its tab's name where that isn't known.
    pub title: String,
    /// The `TabUse` it ran in, which tab that is while it is open, and its
    /// name.
    pub ran_in: ItemId,
    pub tab: Option<TabId>,
    pub tab_name: String,
    pub spent: f64,
    pub since: Option<Millis>,
    pub rate: Option<f64>,
    /// The prompts you gave it over its whole life, where that is known.
    pub turns: Option<u32>,
    /// What it spent with each model, the most first.
    pub models: Vec<ModelUse>,
    /// How full an open one's context is, in percent.
    pub context: Option<f64>,
    /// The steps it spent in, in order.
    pub steps: Vec<StepSpent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelUse {
    pub name: String,
    pub spent: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepSpent {
    /// Its place in the span's steps.
    pub step: u32,
    pub spent: f64,
}

/// The requests made to services outside the computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requests {
    /// When each step of theirs starts: an hour of today, or a day.
    pub steps: Vec<Millis>,
    /// The busiest first.
    pub services: Vec<ServiceUse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceUse {
    pub id: ItemId,
    pub name: String,
    pub count: u32,
    /// How it was reached, the most first.
    pub protocols: Vec<Counted>,
    /// What made the requests, the most first.
    pub sources: Vec<Counted>,
    /// How many in each step.
    pub steps: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub name: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub key: String,
    pub name: String,
    /// How much of it is used, in percent.
    pub used: f64,
    pub resets_at: Option<Millis>,
    /// How much will be used when it resets, going on as now, in percent.
    pub pace: Option<f64>,
    pub state: LimitState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    Fine,
    /// Nearly used up, or going to be before it resets.
    Near,
    Reached,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spender {
    /// None once it has closed.
    pub tab: Option<TabId>,
    /// The tab's number, kept once it has closed, where it is known.
    pub number: Option<u32>,
    pub name: String,
    pub spent: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutopilotRun {
    /// The title of the note it works through.
    pub note: String,
    pub paused: bool,
    /// Since when, as far as it is known.
    pub paused_at: Option<Millis>,
    /// Whether it holds off while you are away.
    pub away: bool,
    /// Why it starts nothing but the fix while the default branch's full
    /// tests fail, in words; none when nothing holds it.
    pub held: Option<String>,
    /// What it last said.
    pub said: String,
    /// How many tabs it keeps open at once.
    pub tabs_at_once: u32,
    /// Today's spending, and its limit, none without one.
    pub spent: f64,
    pub spend_limit: Option<f64>,
    /// The week's limit, while it is reached.
    pub weekly: Option<WeeklyLimit>,
    /// When it should be done, in words.
    pub done_by: String,
    pub landed_today: u32,
    pub tabs: Vec<AutopilotTab>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeeklyLimit {
    /// Both in percent.
    pub limit: f64,
    pub used: f64,
    pub resets_at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutopilotTab {
    pub tab: TabId,
    /// The view's group its item is in.
    pub group: String,
    pub started: Option<Millis>,
}

// ── Notifications and settings ──────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: NotificationId,
    pub title: String,
    pub text: String,
    pub at: Millis,
    /// The tab it is about.
    pub tab: Option<TabId>,
    pub asks: Option<NotificationAsk>,
    pub read: bool,
}

/// What a waiting Claude can be told from a notification: one of the answers
/// or words typed (`names::ANSWER` on the prompt) or, with no prompt that
/// could be read, words alone (`names::DECLINE_AND_SAY` on the pane).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationAsk {
    pub pane: PaneId,
    pub prompt: Option<PromptId>,
    pub answers: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub name: String,
    pub category: String,
    pub words: String,
    pub detail: String,
    pub kind: SettingKind,
    /// Those of `OneOf`, and those offered for `Words`.
    pub choices: Vec<Choice>,
    pub value: SettingValue,
    pub scope: SettingScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    OnOff,
    OneOf,
    /// One of the choices, or words typed.
    Words,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    On(bool),
    Is(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingScope {
    /// Kept with your files, on every computer that has them.
    Everywhere,
    ThisComputer,
}

// ── Switchboard's restart ───────────────────────────────────────────────────

/// Switchboard's restart on the latest main, which builds it first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    /// When it began, or the new build took over.
    pub started: Millis,
    /// What is built, once known: "main at 1a2b3c4".
    pub head: Option<String>,
    pub state: RestartState,
    /// Every step there is, in order; none once it is done.
    pub steps: Vec<RestartStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RestartState {
    Going {
        stage: RestartStage,
        /// The crates built, of how many the last build counted, while it
        /// builds; none the first time.
        built: Option<Progress>,
    },
    Done {
        commit: String,
    },
    Failed {
        /// Whether cargo failed, rather than what comes before it.
        cargo: bool,
        why: String,
        /// Cargo's own lines on its errors.
        lines: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartStage {
    /// The clone is brought up to date.
    Update,
    Build,
    Install,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartStep {
    pub stage: RestartStage,
    pub state: RestartStepState,
    /// "3 commits, 2s", "212 of ~415".
    pub detail: String,
    /// Since when it is going.
    pub since: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartStepState {
    ToCome,
    Going,
    Done,
    Failed,
}

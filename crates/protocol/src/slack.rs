//! What the Slack view shows: its rows, and the thread of one.

use serde::{Deserialize, Serialize};

use crate::{ItemId, Millis, PictureId, TabId};

/// A row of the Slack view: a thread, or a message or reminder in none. When
/// it last moved is its item's time, and `Wanted::SlackThread` asks for its
/// messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackRow {
    /// The rows of one section stand together, the oldest first.
    pub section: SlackSection,
    /// The conversation it is in, as Slack names it, which a section of
    /// mentions or threads doesn't say.
    pub place: String,
    /// Who started it, and what they wrote first.
    pub by: SlackPerson,
    pub text: String,
    /// When it started, for one that did before what the view lists.
    pub started: Option<Millis>,
    /// Everyone in it.
    pub people: Vec<SlackPerson>,
    pub replies: u32,
    /// How many of its messages are new to you.
    pub new: u32,
    /// You wrote it.
    pub mine: bool,
    /// You wrote after it.
    pub answered: bool,
    /// The reaction to your message that brought it.
    pub reaction: Option<SlackReaction>,
    /// Why it couldn't be marked read in Slack.
    pub mark_failed: Option<String>,
    /// When its thread, or a picture in it, was last read or failed to be:
    /// once this changes there is more to ask for.
    pub thread_at: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackSection {
    pub id: String,
    pub kind: SlackSectionKind,
    /// A channel's has no `#`.
    pub title: String,
    /// Whose direct messages they are.
    pub person: Option<SlackPerson>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackSectionKind {
    Mentions,
    Threads,
    Reminders,
    Direct,
    Channel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackPerson {
    pub name: String,
    /// Their photo, once it has been read.
    pub photo: Option<PictureId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackReaction {
    pub by: String,
    /// The emoji, or its code (`:shipit:`) for one of the workspace's own.
    pub emoji: String,
}

/// A row of the Slack view's thread, with what its messages name of your
/// work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackThread {
    pub item: ItemId,
    /// The conversation it is in, as Slack names it (`#web-app`).
    pub place: String,
    pub replies: u32,
    /// The oldest first: those the row stands for until the thread is read.
    pub messages: Vec<SlackMessage>,
    /// Whether the rest of it is still to be read.
    pub reading: bool,
    /// Whether these are the thread's own, as last read, rather than those
    /// its row stands for.
    pub kept: bool,
    /// Why it couldn't be read.
    pub failed: Option<String>,
    /// The tickets and issues its messages name.
    pub tickets: Vec<SlackTicket>,
    /// Today's events its messages name, but for those that are over.
    pub events: Vec<SlackEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackMessage {
    pub by: SlackPerson,
    pub at: Millis,
    pub text: String,
    /// A reply that is new to you.
    pub new: bool,
    pub reactions: Vec<SlackReactions>,
    pub files: Vec<SlackFile>,
}

/// Those of one emoji.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackReactions {
    /// As `SlackReaction::emoji`.
    pub emoji: String,
    pub count: u32,
    /// You are one of them.
    pub mine: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackFile {
    /// What `play-media` is given as its `file` to show this one.
    pub id: String,
    pub name: String,
    pub is_video: bool,
    /// It has been read, so it can be shown.
    pub kept: bool,
    /// The picture, or a video's first frame, once it has been read. None
    /// for a file of any other kind.
    pub picture: Option<PictureId>,
    /// Why it couldn't be read.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackTicket {
    /// `ABC-123`, or `#12` for an issue.
    pub name: String,
    /// Empty when it isn't known, as its state is.
    pub title: String,
    pub state: String,
    /// The tab on it.
    pub tab: Option<TabId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackEvent {
    pub title: String,
    /// None for one that lasts all day.
    pub starts: Option<Millis>,
    pub ends: Option<Millis>,
}

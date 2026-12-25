//! What a PR, a ticket and a notification hold once they are read whole,
//! beside what their lists say of them: the conversation, the people and what
//! each is tied to.

use serde::{Deserialize, Serialize};

use crate::action::Offer;
use crate::slack::{SlackThread, SlackTicket};
use crate::state::{CheckCounts, PrState, TicketState};
use crate::{ItemId, Millis};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrAbout {
    pub by: Person,
    pub opened: Option<Millis>,
    /// The branch it goes into, and its own.
    pub base: String,
    pub head: String,
    pub commits: u32,
    pub added: u32,
    pub removed: u32,
    /// None once it is merged or closed.
    pub merge: Option<Merge>,
    /// Every check's, of which `WholePr::checks` names the first hundred.
    pub checks: CheckCounts,
    /// In the order they were written.
    pub comments: Vec<Comment>,
    /// The review threads still open, each as its first comment with the
    /// last reply to it.
    pub threads: Vec<Comment>,
    /// How many more are open than `threads` has.
    pub threads_left: u32,
    pub reviewers: Vec<Reviewer>,
    /// The first of the files it changes, and how many it changes in all.
    pub files: Vec<ChangedFile>,
    pub files_in_all: u32,
}

/// Whoever wrote something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// None for an account since deleted.
    pub name: Option<String>,
    pub is_bot: bool,
}

/// Whether a PR can merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub state: MergeState,
    /// That in a few words ("Behind main"), and in a sentence.
    pub line: String,
    pub said: String,
    /// What goes for and against it ("no conflicts").
    pub reasons: Vec<String>,
    pub checks_fail: bool,
    pub conflicts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeState {
    Ready,
    /// Its branch has to be brought up to date first.
    Behind,
    Blocked,
    /// A draft, or not worked out yet.
    Waiting,
    Queued,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// Its own, the same each time it is read.
    pub id: String,
    pub by: Person,
    /// Whether whoever opened the PR or the ticket wrote it.
    pub by_author: bool,
    pub at: Option<Millis>,
    /// In Markdown.
    pub text: String,
    pub url: Option<String>,
    /// The code it is about, for a review's.
    pub place: Option<CodePlace>,
    pub replies: Vec<CommentReply>,
    /// How many it has, of which `replies` may have only the last.
    pub replies_in_all: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodePlace {
    pub path: String,
    pub line: Option<u32>,
    /// That line, as the diff has it.
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentReply {
    /// Its own, none for one of a PR's.
    pub id: Option<String>,
    pub by: Person,
    pub at: Option<Millis>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewer {
    pub name: String,
    pub said: Reviewed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reviewed {
    Requested,
    /// Asked for another look since their last review.
    RequestedAgain,
    Approved,
    ChangesAsked,
    Commented,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

/// What a ticket's service has none of is empty or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketAbout {
    pub by: Person,
    pub opened: Option<Millis>,
    pub assignees: Vec<String>,
    pub priority: Option<String>,
    pub estimate: Option<String>,
    pub labels: Vec<String>,
    pub project: Option<String>,
    pub cycle: Option<String>,
    pub milestone: Option<String>,
    pub parent: Option<OtherTicket>,
    pub sub_issues: Vec<OtherTicket>,
    pub related: Vec<RelatedTicket>,
    pub prs: Vec<LinkedPr>,
    pub links: Vec<Link>,
    /// In the order they were written.
    pub comments: Vec<Comment>,
}

/// A ticket another one names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherTicket {
    /// As its service writes it ("ABC-121").
    pub name: String,
    pub title: String,
    pub url: Option<String>,
    /// Its state in its service's own words, empty when it isn't known.
    pub line: String,
    pub state: Option<TicketState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTicket {
    pub how: Relation,
    pub ticket: OtherTicket,
}

/// What a ticket is to one related to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Blocks,
    Duplicates,
    Related,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPr {
    pub number: u32,
    pub title: String,
    pub url: String,
    pub state: Option<PrState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub title: String,
    pub url: String,
}

/// A notification whole, as the view it came from shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeNotice {
    pub item: ItemId,
    /// Where it happened (a Slack channel), else its title.
    pub place: String,
    /// The title of the view that lists what it is about, none for one no
    /// view lists.
    pub view: Option<String>,
    /// Its own words, empty for one with a thread.
    pub text: String,
    /// Why a Slack message is among yours, in words, empty for any other.
    pub why: String,
    /// A Slack message's.
    pub thread: Option<SlackThread>,
    /// Whether more of its thread is being read, so there is more to ask for.
    pub reading: bool,
    /// The tickets it names, but for those its thread has.
    pub tickets: Vec<SlackTicket>,
    /// What can be done to it now.
    pub offers: Vec<Offer>,
}

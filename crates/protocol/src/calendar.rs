//! What the Calendar view holds.

use serde::{Deserialize, Serialize};

use crate::state::ItemState;
use crate::{ItemId, Millis};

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

//! What the Slack view says of a row and its thread, apart from how it is
//! drawn: which of the thread's messages are new, how many replies it has,
//! and the tickets and events its messages name. The terminal's board
//! (`slack_board`) draws it in cells, and the core protocol's frontends are
//! sent it (`mux::frontends::slack`), so both say the same.

use jiff::tz::TimeZone;
use serde_json::Value;

use super::slack_board::{
    counts, get, is_old, is_reply, members, people_of, root_of, said_of, secs_of, section_key,
};
use super::views::View;
use crate::day::slack_thread::{Said, Thread};
use crate::items::{Item, ViewData};
use crate::sidebar::model::TabModel;
use crate::tickets::Ticket;

/// How far you have read, when a row's thread is what is asked about.
pub struct Seen {
    /// In milliseconds: when you last looked at the view, or at this thread
    /// when the view's other sections were left unseen.
    upto: i64,
    /// The messages seen on their own (acted on from their menu), as
    /// `<channel>:<ts>`, which aren't new whatever their time.
    alone: Vec<String>,
}

impl Seen {
    pub fn of(data: &ViewData, item: &Item) -> Seen {
        let at = |v: Option<&Value>| v.and_then(Value::as_i64).unwrap_or(0);
        let thread = get(item, "thread").replace('~', "~0").replace('/', "~1");
        let looked = at(data.head.get("seen"));
        let alone = data.head.get("seen_alone").and_then(Value::as_array);
        Seen {
            upto: looked.max(at(data.head.pointer(&format!("/read_threads/{thread}")))),
            alone: alone
                .into_iter()
                .flatten()
                .filter_map(|k| k.as_str().map(str::to_string))
                .collect(),
        }
    }
}

/// A row's thread as told.
pub struct Told {
    /// As read, with every message the row stands for after it (all of them
    /// until it is read, newer replies a look saved since), oldest first, so
    /// none of them is out of sight; and whether each is a reply that is new.
    pub messages: Vec<(Said, bool)>,
    /// How many replies it has: Slack's count when it knows more than are
    /// kept, with those a look saved since, as the row counts them.
    pub replies: usize,
}

impl Told {
    pub fn of(item: &Item, thread: Option<&Thread>, seen: &Seen) -> Told {
        let at = |m: &Said| m.ts.parse::<f64>().unwrap_or(0.0);
        let all = members(item);
        let mut listed: Vec<Said> = thread.map(|t| t.messages.clone()).unwrap_or_default();
        let read_to = listed.iter().map(at).fold(f64::MIN, f64::max);
        let mut saved_since = 0;
        for m in all.iter().rev() {
            let said = said_of(m);
            if at(&said) > read_to {
                listed.push(said);
                saved_since += 1;
            }
        }
        listed.sort_by(|a, b| at(a).total_cmp(&at(b)));
        let first_is_root = thread.is_some() || !all.last().is_some_and(is_reply);
        // Seen on its own in any section: the look's, then this row's.
        let channel = item.data.pointer("/message/channel");
        let channel = format!("{}:", channel.and_then(Value::as_str).unwrap_or(""));
        let alone = seen.alone.iter().filter_map(|k| k.strip_prefix(&channel));
        let mut alone: Vec<&str> = alone.collect();
        alone.extend(all.iter().filter(|m| is_old(m)).map(|m| get(m, "ts")));
        let is_new =
            |m: &Said| (at(m) * 1000.0) as i64 > seen.upto && !alone.contains(&m.ts.as_str());
        let replies = listed.len() - usize::from(first_is_root);
        let replies = thread.map_or(replies, |t| replies.max(t.replies as usize + saved_since));
        let marked = listed.into_iter().enumerate();
        Told {
            messages: marked
                .map(|(n, m)| {
                    let new = (n > 0 || !first_is_root) && is_new(&m);
                    (m, new)
                })
                .collect(),
            replies,
        }
    }
}

/// How many replies a row's thread has: Slack's count when the thread was
/// read, with the replies a look saved since; until it is read, the replies
/// the row stands for.
pub fn replies_of(item: &Item) -> usize {
    let all = members(item);
    // By the message's own time: a reaction to a reply already read is no
    // reply saved since.
    let saved_after = |from: f64| {
        all.iter()
            .filter(|m| is_reply(m) && secs_of(m) > from)
            .count()
    };
    let read_to = item.data.get("read_to").and_then(Value::as_f64);
    match item.data.get("replies").and_then(Value::as_u64) {
        Some(n) => n as usize + read_to.map_or(0, saved_after),
        None => saved_after(f64::MIN),
    }
}

/// A row as told in a list.
pub struct Row {
    /// Who started its thread and what they wrote first.
    pub root: Said,
    /// Whether that was before the look brought anything of it.
    pub is_older: bool,
    /// Everyone in it, `(user, name)`.
    pub people: Vec<(String, String)>,
    pub replies: usize,
    pub new: usize,
    /// Whether it stands for more than its one message.
    pub is_thread: bool,
    /// You wrote after it, but in a direct message, which lists what you
    /// wrote itself.
    pub is_answered: bool,
}

impl Row {
    /// `by_thread` as `slack_board::in_order` was given it: with it off no
    /// row stands for a thread.
    pub fn of(item: &Item, by_thread: bool) -> Row {
        let (root, is_older) = if by_thread {
            root_of(item)
        } else {
            (said_of(item), false)
        };
        let answered = item.data.get("answered").and_then(Value::as_bool);
        let (listed, new) = counts(item);
        let replies = replies_of(item);
        Row {
            root,
            is_older,
            people: people_of(item),
            replies,
            new,
            is_thread: replies > 0 || listed > 1,
            is_answered: get(item, "kind") != "dm" && answered == Some(true),
        }
    }
}

/// What tells a row's section from the others.
pub fn section_id(item: &Item) -> String {
    let (kind, conversation) = section_key(item);
    format!("{kind:?}:{conversation}").to_lowercase()
}

/// The rows of `view` in the section `item` is in.
pub fn section_of(view: &View, item: &Item) -> View {
    let key = section_key(item);
    let mut section = view.clone();
    section.data.items.retain(|i| section_key(i) == key);
    section
}

/// A ticket or an issue some messages name.
pub struct NamedTicket<'a> {
    /// "ABC-123", or an issue's short name.
    pub name: String,
    /// Empty when it isn't known, as its state is.
    pub title: String,
    pub state: String,
    pub tab: Option<&'a TabModel>,
}

pub struct NamedEvent {
    pub title: String,
    /// In milliseconds; none for one that lasts all day.
    pub starts: Option<i64>,
    pub ends: Option<i64>,
}

pub struct Work<'a> {
    pub tickets: Vec<NamedTicket<'a>>,
    /// Today's that aren't over.
    pub events: Vec<NamedEvent>,
}

/// The tickets the messages name, each with its title and state from the
/// Tickets board and the tab on it, then each GitHub issue they link or name
/// (`owner/repo#12`) with the tab on it and the title its tab shows; and
/// today's events they name.
pub fn work_of<'a>(
    messages: &[&Said],
    views: &[View],
    tabs: &'a [TabModel],
    tz: &TimeZone,
    now_ms: i64,
) -> Work<'a> {
    let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
    let text = texts.join("\n");
    let mut ids = crate::tickets::linear::ids_in(&text);
    for id in messages.iter().flat_map(|m| m.refs.iter()) {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    let items = |of| {
        let its = views.iter().filter(move |v| v.id == of);
        its.flat_map(|v| v.data.items.iter())
    };
    let mut tickets = Vec::new();
    for id in ids {
        let ticket = items(crate::mission::board_view::TICKETS)
            .find(|i| i.id.eq_ignore_ascii_case(&id) && i.data.get("ticket").is_some());
        let of = |key: &str| ticket.map_or("", |i| get(i, key)).to_string();
        let linear = Ticket::Linear(id.clone());
        let tab = tabs.iter().find(|t| {
            t.ticket.as_ref() == Some(&linear)
                || crate::tickets::linear::id_in_name(&t.ticket_name).as_deref()
                    == Some(id.as_str())
        });
        tickets.push(NamedTicket {
            title: of("title"),
            state: of("state"),
            name: id,
            tab,
        });
    }
    for issue in crate::tickets::github::issues_in(&text) {
        let tab = tabs.iter().find(|t| t.ticket.as_ref() == Some(&issue));
        let name = issue.short();
        // The title its tab's label gives, `#12: <title>`.
        let title = tab.and_then(|t| t.name.strip_prefix(&format!("{name}: ")));
        tickets.push(NamedTicket {
            title: title.unwrap_or("").to_string(),
            state: String::new(),
            name,
            tab,
        });
    }
    let lower = text.to_lowercase();
    let now = jiff::Timestamp::from_millisecond(now_ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let events = items(crate::day::calendar_view::ID)
        .filter_map(|i| {
            serde_json::from_value::<crate::day::calendar::CalEvent>(i.data.clone()).ok()
        })
        .filter(|e| e.title.chars().count() >= 4 && lower.contains(&e.title.to_lowercase()))
        .filter_map(|e| {
            let starts = if e.all_day { None } else { Some(e.starts(tz)?) };
            let ends = e.ends(tz).filter(|_| starts.is_some());
            let is_over = ends.is_some_and(|end| end <= now);
            let starts = starts.map(|at| at.as_millisecond());
            (!is_over).then_some(NamedEvent {
                title: e.title,
                starts,
                ends: ends.map(|at| at.as_millisecond()),
            })
        });
    Work {
        tickets,
        events: events.collect(),
    }
}

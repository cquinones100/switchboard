//! Mission control's Slack view: what is new for you on Slack in the last
//! day, newest first, as the server's own look (`slack_look`, the
//! slack_background setting) or the /slack-updates skill in the Slack
//! routine's tab last saved it (`slack.json` in the state directory): direct
//! messages and mentions marked as needing you, then replies in your threads
//! and the channels you chose. What `switchboard notify` posted in your
//! Slack app's DM is never in it.
//!
//! Slack's connector can't say what you have read, so the view remembers
//! what you have seen in it: leaving the view marks everything the look on
//! screen had brought as seen (`slack-seen`, the look's time). Seen messages
//! go below the new ones, faded, so what is new since you last looked is on
//! top. It can say what you wrote, though: a message before your own later
//! one in the same DM, or in the same thread, has been read (`replied`),
//! and what you wrote in a DM or group DM is listed among the other
//! person's messages (`Message::mine`), never new.
//! One message acted on from its menu is seen on its own
//! (`slack-seen-items.json`), and one dismissed is gone until something
//! newer comes in its thread (`slack-dismissed.json`), both kept two days.
//!
//! With a Slack sign-in of your own (`slack_user`), the view also lists
//! your reminders that are due, as items of kind "reminder" under the
//! messages' own order (new ones needing you), and says on a message's row
//! when marking it read in Slack failed; without one, while either is on,
//! it says once how to sign in (`head.note`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::items::{Item, State, Target, ViewData};
use crate::ui::when::{Said, ago};
use crate::util;

/// Past the Slack routine's 15 minutes between looks, with time for a look.
pub const STALE_MS: i64 = 20 * 60_000;
const DISMISS_KEEP_MS: i64 = 2 * 24 * 60 * 60_000;
/// Messages over a day old are let go.
pub const KEEP_MS: i64 = 24 * 60 * 60_000;
// The first look goes back only this far: a day's worth is mostly read.
const FIRST_MS: i64 = 60 * 60_000;
// Each look starts this long before the last one was saved: a message sent
// while that look was searching, or one Slack's search had yet to index, is
// found the next time. Messages already saved aren't saved twice.
const OVERLAP_MS: i64 = 10 * 60_000;
const MAX_ITEMS: usize = 300;
const KINDS: [&str; 4] = ["mention", "dm", "thread", "channel"];

pub fn file(state: &Path) -> PathBuf {
    state.join("slack.json")
}

fn seen_file(state: &Path) -> PathBuf {
    state.join("slack-seen")
}

fn seen_items_file(state: &Path) -> PathBuf {
    state.join("slack-seen-items.json")
}

fn dismissed_file(state: &Path) -> PathBuf {
    state.join("slack-dismissed.json")
}

/// One message, as saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// "dm", "mention", "thread" or "channel".
    pub kind: String,
    pub channel: String,
    #[serde(default)]
    pub r#where: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub text: String,
    pub ts: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The links its text had behind words, which `text` shows only as
    /// the words (`slack_look::linked`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// The names of the files it shares, each shown on a line of its own
    /// after its text (`shown`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Someone reacting to this message of yours (`slack_live`), which
    /// makes it an item of its own: `user` and `from` are you, `ts` the
    /// message's, and it came when the reaction did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<Reaction>,
    /// One you wrote yourself in a DM or group DM, outside any thread:
    /// listed in its conversation as yours, never new and in no count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mine: bool,
}

/// A reaction to a message of yours: the emoji's name, who added it, and
/// when (Slack's `event_ts`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub name: String,
    pub user: String,
    #[serde(default)]
    pub from: String,
    pub at: String,
}

impl Message {
    /// Its text, then a `📎 <name>` line for each file it shares.
    pub fn shown(&self) -> String {
        let files = self.files.iter().map(|f| format!("📎 {f}"));
        std::iter::once(self.text.clone())
            .filter(|t| !t.is_empty())
            .chain(files)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// When it came: a reaction's time, else the message's.
    fn ts(&self) -> f64 {
        self.reaction
            .as_ref()
            .map_or(self.ts.as_str(), |r| r.at.as_str())
            .parse()
            .unwrap_or(0.0)
    }

    // Its thread: its channel and the thread's ts, or its own ts when it
    // starts or is in none, so a reply to it lands in the same one.
    pub fn thread_key(&self) -> String {
        format!(
            "{}:{}",
            self.channel,
            self.thread
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&self.ts)
        )
    }

    /// What its dismissal is kept by: its thread, but one of yours in a DM,
    /// or a reaction to any of yours, by itself, so dismissing either
    /// leaves the other and the thread's replies.
    fn dismissed_key(&self) -> String {
        match (self.mine, &self.reaction) {
            (true, _) => format!("{}:{}:mine", self.channel, self.ts),
            (false, Some(_)) => format!("{}:{}:reaction", self.channel, self.ts),
            (false, None) => self.thread_key(),
        }
    }
}

/// What a look saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// When, in milliseconds.
    pub checked: i64,
    pub items: Vec<Message>,
    /// The newest ts you wrote in each conversation and thread.
    pub replied: Map<String, Value>,
    pub(crate) has_replied: bool,
}

/// `slack.json`, or `None` before anything is saved.
pub fn read(state: &Path) -> Option<Saved> {
    let v = util::read_json(file(state))?;
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|i| serde_json::from_value(i.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    Some(Saved {
        checked: v.get("checked").and_then(Value::as_f64).unwrap_or(0.0) as i64,
        items,
        has_replied: v.get("replied").is_some_and(Value::is_object),
        replied: v
            .get("replied")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
    })
}

fn seen_through(state: &Path) -> i64 {
    util::read_text(seen_file(state))
        .and_then(|t| t.trim().parse::<f64>().ok())
        .unwrap_or(0.0) as i64
}

/// Leaving the view: what its look brought is seen, and each message taken
/// as it was posted since (`add`), newer than the look, by itself, so one
/// the look hasn't brought yet stays new.
pub fn mark_seen(state: &Path) {
    let Some(data) = read(state) else {
        return;
    };
    let live: Vec<&Message> = data
        .items
        .iter()
        .filter(|m| (m.ts() * 1000.0) as i64 > data.checked)
        .collect();
    if !live.is_empty() {
        let now = util::now_ms();
        let mut kept: Map<String, Value> = util::read_json_object(seen_items_file(state))
            .into_iter()
            .filter(|(_, at)| now - at.as_f64().unwrap_or(0.0) as i64 <= DISMISS_KEEP_MS)
            .collect();
        for m in live {
            kept.insert(format!("{}:{}", m.channel, m.ts), json!(now));
        }
        let _ = util::write_atomic(
            seen_items_file(state),
            util::json_compact(&Value::Object(kept)),
        );
    }
    if data.checked == 0 || data.checked <= seen_through(state) {
        return;
    }
    let _ = util::write_atomic(seen_file(state), data.checked.to_string());
}

/// One message acted on (anything picked from its menu): seen, though the
/// rest of the look isn't.
pub fn mark_item_seen(state: &Path, channel: &str, ts: &str, now: i64) {
    if channel.is_empty() || ts.is_empty() {
        return;
    }
    let mut kept: Map<String, Value> = util::read_json_object(seen_items_file(state))
        .into_iter()
        .filter(|(_, at)| now - at.as_f64().unwrap_or(0.0) as i64 <= DISMISS_KEEP_MS)
        .collect();
    // Never back: a thread read through a later look stays read through it.
    let key = format!("{channel}:{ts}");
    let was = kept.get(&key).and_then(Value::as_i64).unwrap_or(0);
    kept.insert(key, now.max(was).into());
    let _ = util::write_atomic(
        seen_items_file(state),
        util::json_compact(&Value::Object(kept)),
    );
}

/// A thread whose messages the Slack board showed while leaving the rest
/// of the look unseen: its replies up to `at` (the look's time) are read, kept beside the
/// messages seen on their own (`slack-seen-items.json`, as
/// `thread:<thread key>`).
pub fn mark_thread_read(state: &Path, thread: &str, at: i64) {
    mark_item_seen(state, "thread", thread, at);
}

/// A message to dismiss, from an item's `data.message`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ref {
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    pub ts: String,
    /// When a reaction item came (its reaction's time), which dismissing
    /// it puts away up to, since it is listed by that time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// One of yours (`Message::mine`), put away on its own, so dismissing
    /// a reaction to it leaves it in its conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mine: bool,
}

/// Dismisses messages until their threads get something newer. A DM left
/// with none of the other person's takes what you had written there with it,
/// saved by now or later. What you write after is new, as theirs is: it is
/// listed once the other person writes again.
pub fn dismiss(state: &Path, messages: &[Ref], now: i64) {
    let mut all = util::read_json_object(dismissed_file(state));
    for m in messages {
        let key = Message {
            channel: m.channel.clone(),
            thread: m.thread.clone(),
            ts: m.ts.clone(),
            mine: m.mine,
            reaction: m.at.as_ref().map(|_| Reaction::default()),
            ..Message::default()
        }
        .dismissed_key();
        let ts: f64 = m.at.as_ref().unwrap_or(&m.ts).parse().unwrap_or(0.0);
        let was = all.get(&key).and_then(Value::as_f64).unwrap_or(0.0);
        all.insert(key, was.max(ts).into());
    }
    let mut dms = read(state).map(|s| s.items).unwrap_or_default();
    dms.retain(|m| m.kind == "dm" && messages.iter().any(|r| r.channel == m.channel));
    let left: HashSet<&str> = (dms.iter())
        .filter(|m| !m.mine && !is_dismissed(&all, m))
        .map(|m| m.channel.as_str())
        .collect();
    for m in dms.iter().filter(|m| !left.contains(m.channel.as_str())) {
        // By when, so one of yours a later look saves is gone too.
        all.insert(dm_cleared_key(&m.channel), (now as f64 / 1000.0).into());
    }
    let cutoff = (now - DISMISS_KEEP_MS) as f64 / 1000.0;
    all.retain(|_, ts| ts.as_f64().unwrap_or(0.0) >= cutoff);
    let _ = util::write_atomic(
        dismissed_file(state),
        util::json_compact(&Value::Object(all)),
    );
}

/// What a DM is kept by once dismissed with none of the other person's
/// messages left in it: when, up to which yours there are dismissed.
fn dm_cleared_key(channel: &str) -> String {
    format!("{channel}:cleared")
}

/// Whether a message was dismissed, with nothing newer in its thread.
fn is_dismissed(gone: &Map<String, Value>, m: &Message) -> bool {
    let through = |key: &str| gone.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    m.ts() <= through(&m.dismissed_key())
        || (m.mine && m.ts() <= through(&dm_cleared_key(&m.channel)))
}

const fn mark(kind: &str) -> &'static str {
    match kind.as_bytes() {
        b"dm" => "DM",
        b"mention" => "@",
        b"thread" => "↳",
        b"channel" => "#",
        _ => "",
    }
}

/// What the view shows with nothing to list: when it last looked, so an
/// empty view reads as current rather than broken.
pub fn empty_words(checked: i64, now_ms: i64) -> String {
    let when = ago(Some(checked.div_euclid(1000)), now_ms / 1000, Said::Ago);
    format!("Nothing new on Slack. Last checked {when}.")
}

/// What the view knows besides the saved look.
pub struct Look<'a> {
    pub state: &'a Path,
    /// The slack_background setting: the server looks itself.
    pub background: bool,
    /// Whether a tab already keeps it (the Slack tab with Claude, or a tab
    /// looping /slack-updates).
    pub looping: bool,
    /// Why the connector is down, when it is.
    pub down: Option<String>,
    pub now: i64,
    /// The threads kept (`slack_thread`), for each message's reply count,
    /// as the server last read them off its task.
    pub threads: &'a std::collections::BTreeMap<String, super::slack_thread::Thread>,
    /// What only your own Slack sign-in gives (`slack_user`).
    pub yours: Yours<'a>,
}

/// What the view shows from your own Slack sign-in.
#[derive(Clone, Copy, Default)]
pub struct Yours<'a> {
    /// The reminders due, as last read, while Settings' `slack_reminders`
    /// is on and there is a sign-in.
    pub reminders: Option<&'a super::slack_user::Reminders>,
    /// Where "Open it in Slack" takes a reminder.
    pub later: Option<&'a str>,
    /// What to say under the view's header: how to sign in, with none.
    pub note: Option<&'a str>,
    /// The messages that couldn't be marked read in Slack, `<channel>:<ts>`,
    /// each with why.
    pub mark_failed: Option<&'a std::collections::HashMap<String, String>>,
}

/// The reminders due as the view's items: new until seen in the view,
/// then faded, the dismissed ones left out.
fn reminder_items(yours: &Yours) -> Vec<(bool, i64, Item)> {
    let Some(kept) = yours.reminders else {
        return Vec::new();
    };
    kept.reminders
        .iter()
        .filter(|r| !kept.dismissed.contains(&r.id))
        .map(|r| {
            let old = kept.seen.contains(&r.id);
            let time = r.time * 1000;
            let mut item = Item::new(
                format!("reminder:{}", r.id),
                // Its words never change with the time, so its notification
                // is one notification however long it stays due.
                format!("◷ Reminder · due{}", if old { " · seen" } else { "" }),
            )
            .detail(r.text.split_whitespace().collect::<Vec<_>>().join(" "))
            .state(if old { State::Idle } else { State::Attention })
            .time(time)
            .data(json!({
                "kind": "reminder",
                "old": old,
                "reminder": r.id,
                "from": "Reminder",
                "where": "Reminders",
                "ts": format!("{}.000000", r.time),
            }));
            item.lines = r.text.split('\n').map(str::to_string).collect();
            if let Some(later) = yours.later {
                item = item.target(Target::Url(later.to_string()));
            }
            (old, time, item)
        })
        .collect()
}

/// The view's head: what it says under its header.
fn head_note(head: &mut Value, yours: &Yours) {
    if let Some(note) = yours.note {
        if !head.is_object() {
            *head = json!({});
        }
        head["note"] = json!(note);
    }
}

/// The Slack view: always there, saying, before anything is saved, that a
/// look is coming. Each item's `lines` are the message as written (for
/// drawing as Slack does), its `detail` the same on one line, its `data`
/// `{ kind, old, message: { channel, thread, ts }, user, from, where, ts,
/// thread, mine, answered, replies, root, latest, people, read_to }` (`thread` its thread's key,
/// `mine` one you wrote in a DM, always `old` and never `answered`,
/// `answered` when you wrote after it there, and once its thread is read
/// (`slack_thread`): `replies` its reply count, `root` its first message's
/// `{ user, from, text, ts }`, `latest` its newest message's the same,
/// `people` everyone in it, `{ user, from }`
/// in the order they first wrote, and `read_to` its newest message's ts); seen ones below the
/// new, faded (`State::Idle`), with "· seen" after the title. With nothing to
/// list, `at` says when it last looked (`empty_words`).
pub fn slack_view(look: &Look) -> ViewData {
    let reminders = reminder_items(&look.yours);
    let saved = read(look.state);
    // Reminders alone, before any look at the messages is saved, are
    // listed as of when they were read.
    let Some(data) = saved.clone().or_else(|| {
        (!reminders.is_empty()).then(|| Saved {
            checked: look.yours.reminders.map_or(0, |r| r.checked),
            ..Saved::default()
        })
    }) else {
        let note = if look.background {
            look.down
                .clone()
                .unwrap_or_else(|| "Nothing saved yet: mission control is looking.".into())
        } else if look.looping {
            "Nothing saved yet: the Slack tab is looking.".into()
        } else {
            "Nothing saved yet: resume the Slack routine in mission control's Routines view, which looks every 15 minutes, or turn on Settings' \"Slack without a tab\"."
                .into()
        };
        let mut head = Value::Null;
        head_note(&mut head, &look.yours);
        // Your reminders' look failing is said here too, with what to do.
        let note = match look.yours.reminders.and_then(|r| r.error.as_ref()) {
            Some(why) => format!("{note} Couldn't read your Slack reminders: {why}"),
            None => note,
        };
        return ViewData {
            error: Some(note),
            head,
            ..ViewData::default()
        };
    };
    let seen = seen_through(look.state);
    let acted = util::read_json_object(seen_items_file(look.state));
    let gone = util::read_json_object(dismissed_file(look.state));
    let threads = look.threads;
    let replied_after = |k: &str, ts: f64| {
        data.replied
            .get(k)
            .map(|v| util::js_string(v).parse::<f64>().unwrap_or(0.0) > ts)
            .unwrap_or(false)
    };
    // Each thread's newest message saved as an item, which can be newer
    // than the thread as last read (one that came through `slack_live`).
    let mut newest_saved: HashMap<String, &Message> = HashMap::new();
    for m in data.items.iter().filter(|m| m.reaction.is_none()) {
        let newer = newest_saved
            .get(&m.thread_key())
            .is_none_or(|had| m.ts() > had.ts());
        if newer {
            newest_saved.insert(m.thread_key(), m);
        }
    }
    // A read thread's latest message: the newest of its last read and the
    // items saved since, its text followed by its files' names as the
    // view shows them.
    let latest = |key: &str| {
        let read = threads.get(key)?.messages.last()?;
        let read_ts = read.ts.parse::<f64>().unwrap_or(0.0);
        Some(match newest_saved.get(key).filter(|m| m.ts() > read_ts) {
            Some(m) => json!({ "user": m.user, "from": m.from, "text": m.shown(), "ts": m.ts }),
            None => {
                let files = read.files.iter().map(|f| format!("📎 {}", f.name));
                let text = std::iter::once(read.text.clone())
                    .filter(|t| !t.is_empty())
                    .chain(files)
                    .collect::<Vec<_>>()
                    .join("\n");
                json!({ "user": read.user, "from": read.from, "text": text, "ts": read.ts })
            }
        })
    };
    let listed: Vec<&Message> = (data.items.iter())
        .filter(|m| !is_dismissed(&gone, m))
        .collect();
    // Yours are there for what the other person wrote: a DM with none of
    // it left there (dismissed, let go, or under Mentions) isn't listed.
    let theirs: HashSet<&str> = (listed.iter())
        .filter(|m| !m.mine && m.kind == "dm")
        .map(|m| m.channel.as_str())
        .collect();
    let mut items: Vec<(bool, i64, Item)> = listed
        .into_iter()
        .filter(|m| !m.mine || theirs.contains(m.channel.as_str()))
        .map(|m| {
            let answered = if m.mine {
                false
            } else if m.kind == "dm" {
                replied_after(&m.channel, m.ts())
            } else {
                replied_after(
                    &format!("{}:{}", m.channel, m.thread.as_deref().unwrap_or(&m.ts)),
                    m.ts(),
                )
            };
            let time = (m.ts() * 1000.0) as i64;
            // A reaction acted on before it came leaves it new.
            let acted_on = acted.get(&format!("{}:{}", m.channel, m.ts)).is_some_and(|at| {
                m.reaction.is_none() || at.as_f64().is_some_and(|at| at as i64 >= time)
            });
            let old = m.mine || time <= seen || answered || acted_on;
            let from = if m.mine {
                "You"
            } else if m.from.is_empty() { "Someone" } else { &m.from };
            let place = if m.r#where.is_empty() { "Slack" } else { &m.r#where };
            // A reaction names who added it and the emoji, drawn as the
            // view draws a message's.
            let who = match &m.reaction {
                Some(r) => {
                    let code = format!(":{}:", r.name);
                    format!(
                        "{} reacted {} to your message",
                        if r.from.is_empty() { "Someone" } else { &r.from },
                        if super::slack_emoji::on() {
                            super::slack_emoji::with_standard(&code)
                        } else {
                            code
                        }
                    )
                }
                None => from.to_string(),
            };
            let mut item = Item::new(
                // Apart from a reaction to it, whose ID is its message's.
                format!("{}:{}{}", m.channel, m.ts, if m.mine { ":mine" } else { "" }),
                format!(
                    "{} {who} · {place}{}",
                    mark(&m.kind),
                    if old { " · seen" } else { "" }
                ),
            )
            .detail(m.shown().split_whitespace().collect::<Vec<_>>().join(" "))
            .state(if old {
                State::Idle
            } else if m.kind == "dm" || m.kind == "mention" {
                State::Attention
            } else {
                State::Active
            })
            .time(time)
            .data(json!({
                "kind": m.kind,
                "old": old,
                "message": Ref {
                    channel: m.channel.clone(),
                    thread: m.thread.clone(),
                    ts: m.ts.clone(),
                    at: m.reaction.as_ref().map(|r| r.at.clone()),
                    mine: m.mine,
                },
                "user": m.user,
                "from": if m.mine { from } else { &m.from },
                "where": m.r#where,
                "ts": m.ts,
                "thread": m.thread_key(),
                "mine": m.mine,
                "answered": answered,
                "links": m.links,
                "reaction": m.reaction,
                "replies": threads.get(&m.thread_key()).map(|t| t.replies),
                "root": threads.get(&m.thread_key()).and_then(|t| t.messages.first()).map(|r| json!({
                    "user": r.user, "from": r.from, "text": r.text, "ts": r.ts, "links": r.links,
                })),
                "latest": latest(&m.thread_key()),
                "people": threads.get(&m.thread_key()).map(|t| people(&t.messages)),
                // How far it was read, so the board counts replies saved since.
                "read_to": threads.get(&m.thread_key()).map(|t| {
                    t.messages.iter().filter_map(|s| s.ts.parse::<f64>().ok()).fold(0.0, f64::max)
                }),
                // The Slack board heads a thread's row with its first
                // message, so `/` finds the row by it too.
                "search": threads
                    .get(&m.thread_key())
                    .and_then(|t| t.messages.first())
                    .map(|r| format!("{} {}", r.from, r.text.split_whitespace().collect::<Vec<_>>().join(" ")))
                    .unwrap_or_default(),
            }));
            item.lines = m.shown().split('\n').map(str::to_string).collect();
            if let Some(link) = &m.link {
                item = item.target(Target::Url(link.clone()));
            }
            // Said on its row, after the one more try.
            if let Some(why) = look
                .yours
                .mark_failed
                .and_then(|failed| failed.get(&format!("{}:{}", m.channel, m.ts)))
            {
                item.data["mark_failed"] = json!(why);
                item.more = vec![format!("Couldn't mark it read in Slack: {why}")];
            }
            (old, time, item)
        })
        .collect();
    items.extend(reminders);
    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let catching = if look.background {
        "mission control looks again while you're here"
    } else if look.looping {
        "the Slack routine looks every 15 minutes"
    } else {
        "resume the Slack routine in the Routines view to catch up"
    };
    // Its connector down says so first: nothing else will fix it.
    let error = look.down.clone().filter(|_| look.background).or_else(|| {
        stale(saved.as_ref(), look.now).then(|| {
            format!(
                "Out of date, last looked {}: {catching}.",
                ago(
                    Some(data.checked.div_euclid(1000)),
                    look.now / 1000,
                    Said::Ago
                )
            )
        })
    });
    // Your reminders' look failing says so when nothing else is wrong.
    let error = error.or_else(|| {
        let why = look.yours.reminders?.error.as_ref()?;
        Some(format!("Couldn't read your Slack reminders: {why}"))
    });
    let mut head = json!({
            "seen": seen,
            // The messages seen on their own, `<channel>:<ts>`, for the
            // thread beside the list.
            "seen_alone": acted.keys().filter(|k| !k.starts_with("thread:")).collect::<Vec<_>>(),
            "read_threads": acted
                .iter()
                .filter_map(|(k, at)| Some((k.strip_prefix("thread:")?.to_string(), at.clone())))
                .collect::<Map<String, Value>>(),
    });
    head_note(&mut head, &look.yours);
    ViewData {
        items: items.into_iter().map(|(_, _, i)| i).collect(),
        error,
        at: Some(data.checked),
        // Since when replies are new, for the thread beside the list, and
        // the threads read since on their own.
        head,
        ..ViewData::default()
    }
}

/// Who is in a thread, in the order they first wrote, each once.
fn people(messages: &[super::slack_thread::Said]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for m in messages {
        let who = json!({ "user": m.user, "from": m.from });
        if !out.contains(&who) {
            out.push(who);
        }
    }
    out
}

/// Saved more than `STALE_MS` ago.
pub fn stale(data: Option<&Saved>, now: i64) -> bool {
    data.is_some_and(|d| now - d.checked > STALE_MS)
}

/// Whether a tab keeps the Slack view: the Slack tab with Claude in it, or
/// one looping /slack-updates (or /switchboard:slack-updates).
pub fn keeps_slack(name: &str, runs_claude: bool, loop_prompt: Option<&str>) -> bool {
    (name == "Slack" && runs_claude)
        || loop_prompt.is_some_and(|p| crate::setup::plugin::runs(p, "slack-updates"))
}

// ── Saving a look (the skill's scripts/save.js) ─────────────────────────────

/// Where to look back to: `OVERLAP_MS` before the last look, or an hour ago
/// the first time; and where to look for your own messages from: the same,
/// or a day back while none have been kept yet. Both in milliseconds.
pub fn since(state: &Path, now: i64) -> (i64, i64) {
    let saved = read(state);
    let since = match saved.as_ref().map(|s| s.checked).filter(|c| *c != 0) {
        Some(c) => c - OVERLAP_MS,
        None => now - FIRST_MS,
    };
    let mine = if saved.is_some_and(|s| s.has_replied) {
        since
    } else {
        now - KEEP_MS
    };
    (since, mine)
}

fn text(value: Option<&Value>, max: usize) -> String {
    let s = match value {
        Some(Value::Null) | None => String::new(),
        Some(v) => util::js_string(v),
    };
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

// A message keeps its lines, for the views to draw as Slack does (bullets,
// quotes, code blocks), with no more than one blank line together.
fn body(value: Option<&Value>, max: usize) -> String {
    let s = match value {
        Some(Value::Null) | None => String::new(),
        Some(v) => util::js_string(v),
    };
    let cleaned: Vec<String> = s
        .split('\n')
        .map(|line| {
            line.trim_end_matches([' ', '\t'])
                .chars()
                .filter(|c| !matches!(*c as u32, 0..=8 | 0x0b..=0x1f | 0x7f))
                .collect()
        })
        .collect();
    static BLANKS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\n{3,}").unwrap());
    BLANKS
        .replace_all(&cleaned.join("\n"), "\n\n")
        .trim()
        .chars()
        .take(max)
        .collect()
}

/// A Slack conversation's ID: capitals and digits (`C0123`, `D9`).
pub(crate) fn is_channel(c: &str) -> bool {
    !c.is_empty()
        && c.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub(crate) fn is_ts(text: &str) -> bool {
    let mut parts = text.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && parts
            .next()
            .is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn https(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("https://") && u.len() > 8 && !u.chars().any(char::is_whitespace))
        .map(str::to_string)
}

/// One reply of yours, `ts`, in `channel` (in `thread`, else on its own):
/// the newest you wrote there, in the conversation and in its thread.
fn note_replied(replied: &mut Map<String, Value>, channel: &str, thread: Option<&str>, ts: &str) {
    let thread = thread.unwrap_or(ts);
    let at: f64 = ts.parse().unwrap_or(0.0);
    for k in [channel.to_string(), format!("{channel}:{thread}")] {
        let was = replied
            .get(&k)
            .map(|v| util::js_string(v).parse::<f64>().unwrap_or(f64::NAN));
        if !was.is_some_and(|w| w >= at) {
            replied.insert(k, json!(ts));
        }
    }
}

/// A reply sent from the Slack view (`Reply::sent`): what came before it
/// in its conversation and thread is read, and one in a DM is listed there,
/// as a reply the look finds is, at once rather than at the next look. The
/// rest of `slack.json` stays as it is.
pub fn mark_replied(state: &Path, sent: &Message, now: i64) {
    if sent.channel.is_empty() || !is_ts(&sent.ts) {
        return;
    }
    let _saving = saving();
    let Some(mut all) = util::read_json(file(state)).filter(Value::is_object) else {
        return;
    };
    let mut replied = all
        .get("replied")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let thread = sent.thread.as_deref().filter(|t| is_ts(t));
    note_replied(&mut replied, &sent.channel, thread, &sent.ts);
    all["replied"] = Value::Object(replied);
    let _ = util::write_atomic(file(state), util::json_compact(&all));
    if sent.mine {
        let _ = add(state, &json!({ "items": [sent] }), now);
    }
}

/// Held while `slack.json` and `slack-look.json` are read and written
/// again, since the look and the live messages (`slack_live`) each add to
/// them from a task of their own.
pub fn saving() -> std::sync::MutexGuard<'static, ()> {
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SAVING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Adds what a look found (`{ items, replied }`, as /slack-updates writes
/// it) to `slack.json` and marks the look: the Slack app's DM left out,
/// anything over a day old let go, at most `MAX_ITEMS` of other
/// people's and as many of yours kept, newest first.
/// Gives what to tell the skill.
pub fn save(state: &Path, found: &Value, now: i64) -> std::io::Result<String> {
    save_as(state, found, now, true)
}

/// Adds messages taken as they were posted (`slack_live`) as `save`
/// does, without marking a look, so the next look still reads from where
/// the last one did.
pub fn add(state: &Path, found: &Value, now: i64) -> std::io::Result<String> {
    save_as(state, found, now, false)
}

fn save_as(state: &Path, found: &Value, now: i64, looked: bool) -> std::io::Result<String> {
    let saved = read(state).unwrap_or_default();
    let checked = if looked { now } else { saved.checked };
    // What `switchboard notify` posted in your Slack app's DM.
    let app_dm = crate::integrations::slack::kept_dm(state);
    let empty = Vec::new();
    let items: Vec<Message> = found
        .get("items")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .filter(|i| {
            i.get("kind")
                .and_then(Value::as_str)
                .is_some_and(|k| KINDS.contains(&k))
                && is_ts(&i.get("ts").map(util::js_string).unwrap_or_default())
        })
        .filter(|i| {
            app_dm.is_none() || i.get("channel").and_then(Value::as_str) != app_dm.as_deref()
        })
        .map(|i| Message {
            kind: i["kind"].as_str().unwrap_or("").to_string(),
            channel: text(i.get("channel"), 40),
            r#where: text(i.get("where"), 80),
            user: text(i.get("user"), 40),
            from: text(i.get("from"), 80),
            text: {
                // As the skill saved it, its standard emoji drawn as the
                // look's own messages are (`slack_look::plain`).
                let text = body(i.get("text"), 2000);
                if super::slack_emoji::on() {
                    super::slack_emoji::with_standard(&text)
                } else {
                    text
                }
            },
            ts: util::js_string(&i["ts"]),
            thread: i.get("thread").map(util::js_string).filter(|t| is_ts(t)),
            link: https(i.get("link")),
            // The look's, else those the skill's text has behind words.
            links: {
                let kept: Vec<String> = i
                    .get("links")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .take(50)
                    .map(|l| l.chars().take(2000).collect())
                    .collect();
                if kept.is_empty() {
                    super::slack_look::linked(&body(i.get("text"), 2000))
                } else {
                    kept
                }
            },
            files: i
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|f| text(Some(f), 200))
                .filter(|f| !f.is_empty())
                .take(20)
                .collect(),
            reaction: i
                .get("reaction")
                .and_then(|r| serde_json::from_value::<Reaction>(r.clone()).ok())
                .filter(|r| is_ts(&r.at) && is_channel(&r.user) && !r.name.is_empty())
                .map(|r| Reaction {
                    name: r.name.chars().take(100).collect(),
                    user: r.user,
                    from: r.from.chars().take(80).collect(),
                    at: r.at,
                }),
            mine: i["kind"] == "dm" && i.get("mine") == Some(&Value::Bool(true)),
        })
        .collect();
    let new = items.iter().filter(|m| !m.mine).count();
    let mut replied = saved.replied.clone();
    let channel_ok = is_channel;
    for r in found
        .get("replied")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
    {
        let channel = r.get("channel").map(util::js_string).unwrap_or_default();
        let ts = r.get("ts").map(util::js_string).unwrap_or_default();
        if !channel_ok(&channel) || !is_ts(&ts) {
            continue;
        }
        let thread = r.get("thread").map(util::js_string).filter(|t| is_ts(t));
        note_replied(&mut replied, &channel, thread.as_deref(), &ts);
    }
    replied.retain(|_, v| {
        let ts = util::js_string(v).parse::<f64>().unwrap_or(0.0);
        now - ((ts * 1000.0) as i64) < KEEP_MS
    });
    let mut merged: indexmap::IndexMap<String, Message> = indexmap::IndexMap::new();
    for mut m in saved.items.into_iter().chain(items) {
        // A reaction is an item beside the message it is on, which a DM
        // lists in its own place.
        let reaction = if m.reaction.is_some() {
            ":reaction"
        } else {
            ""
        };
        let key = format!("{}:{}{reaction}", m.channel, m.ts);
        // The connector's look reads no files, so its copy keeps those a
        // read through your token saved.
        if m.files.is_empty()
            && let Some(had) = merged.get_mut(&key)
        {
            m.files = std::mem::take(&mut had.files);
        }
        merged.insert(key, m);
    }
    let mut kept: Vec<Message> = merged
        .into_values()
        .filter(|m| now - ((m.ts() * 1000.0) as i64) < KEEP_MS)
        .collect();
    kept.sort_by(|a, b| b.ts().total_cmp(&a.ts()));
    // Yours take no other person's place, and are as many at most.
    let (mut theirs, mut yours) = (0, 0);
    kept.retain(|m| {
        let n = if m.mine { &mut yours } else { &mut theirs };
        *n += 1;
        *n <= MAX_ITEMS
    });
    let total = kept.len();
    let mut out = json!({ "checked": checked, "items": kept, "replied": replied });
    // Before a look has kept your replies, `since` reads them a day back;
    // a message taken as posted mustn't cut that short.
    if !looked && !saved.has_replied {
        out.as_object_mut().map(|o| o.remove("replied"));
    }
    util::write_atomic(file(state), util::json_compact(&out))?;
    Ok(format!("Saved {new} new, {total} in the last day."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sb-slack-{name}-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        let state = root.join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join(crate::integrations::slack::DM_FILE),
            r#"{"dm":"DAPP"}"#,
        )
        .unwrap();
        state
    }

    fn titles(state: &Path, now: i64) -> Vec<String> {
        slack_view(&Look {
            state,
            background: true,
            looping: false,
            down: None,
            threads: &Default::default(),
            now,
            yours: Yours::default(),
        })
        .items
        .into_iter()
        .map(|i| i.title)
        .collect()
    }

    #[test]
    fn a_read_threads_latest_message_is_the_newest_of_its_read_and_the_items_saved_since() {
        use super::super::slack_thread::{Said as Read, SlackFile, Thread};
        let state = dirs("latest");
        let now = util::now_ms();
        let secs = now as f64 / 1000.0;
        let ts = |ago: f64| format!("{:.6}", secs - ago);
        let said = |from: &str, text: &str, at: &str| Read {
            from: from.into(),
            text: text.into(),
            ts: at.into(),
            ..Read::default()
        };
        let root = ts(600.0);
        let mut threads = std::collections::BTreeMap::new();
        threads.insert(
            format!("C3:{root}"),
            Thread {
                messages: vec![
                    said("Ana", "can you look?", &root),
                    said("Carl", "on it", &ts(300.0)),
                ],
                replies: 1,
                read: now,
            },
        );
        let latest = |state: &Path, threads: &std::collections::BTreeMap<String, Thread>| {
            slack_view(&Look {
                state,
                background: true,
                looping: false,
                down: None,
                threads,
                now,
                yours: Yours::default(),
            })
            .items[0]
                .data["latest"]
                .clone()
        };
        save(
            &state,
            &json!({ "items": [
                { "kind": "thread", "channel": "C3", "thread": root, "where": "#dev", "user": "U3", "from": "Ben", "text": "fixed on main", "ts": ts(10.0) },
            ] }),
            now,
        )
        .unwrap();
        // Ben's reply came after the thread was last read.
        assert_eq!(latest(&state, &threads)["from"], "Ben");
        assert_eq!(latest(&state, &threads)["text"], "fixed on main");
        // Read since, the thread ends on a reply that is only a picture.
        let mut shot = said("Dee", "", &ts(5.0));
        shot.files = vec![SlackFile {
            id: "F1".into(),
            name: "shot.png".into(),
            ..SlackFile::default()
        }];
        threads
            .get_mut(&format!("C3:{root}"))
            .unwrap()
            .messages
            .push(shot);
        assert_eq!(latest(&state, &threads)["from"], "Dee");
        assert_eq!(latest(&state, &threads)["text"], "📎 shot.png");
        // A thread not read saves none.
        assert_eq!(latest(&state, &Default::default()), Value::Null);
    }

    // test/tmux-sidebar.test.js's "the Slack view lists what /slack-updates
    // saved, newest first, and says when
    // it is out of date".
    #[test]
    fn the_view_lists_what_was_saved_newest_first_and_says_when_it_is_out_of_date() {
        let state = dirs("view");
        let now = util::now_ms();
        let secs = now as f64 / 1000.0;
        let empty = slack_view(&Look {
            state: &state,
            background: true,
            looping: false,
            down: None,
            threads: &Default::default(),
            now,
            yours: Yours::default(),
        });
        assert_eq!(
            empty.error.as_deref(),
            Some("Nothing saved yet: mission control is looking.")
        );
        let (first, _) = since(&state, now);
        assert_eq!(first, now - 3_600_000, "an hour back the first time");
        let ts = |ago: f64| format!("{:.6}", secs - ago);
        let items = json!([
            { "kind": "mention", "channel": "C1", "where": "#general", "user": "U1", "from": "Ada", "text": "can you look\nat this", "ts": ts(60.0), "link": "https://x.slack.com/archives/C1/p1" },
            { "kind": "thread", "channel": "C3", "where": "#dev", "user": "U3", "from": "Lin", "text": "replied", "ts": ts(10.0), "link": "javascript:alert(1)" },
            { "kind": "dm", "channel": "D4", "where": "Old", "user": "U4", "from": "Old", "text": "stale", "ts": ts(2.0 * 86400.0) },
            { "kind": "dm", "channel": "DAPP", "where": "Switchboard", "user": "UBOT", "from": "Switchboard", "text": "deploy done", "ts": ts(5.0) },
        ]);
        save(&state, &json!({ "items": items }), now).unwrap();
        save(&state, &json!({ "items": [items[0]] }), now).unwrap();
        assert_eq!(
            since(&state, now).0,
            now - 600_000,
            "the next look starts ten minutes before this one"
        );
        let view = slack_view(&Look {
            state: &state,
            background: true,
            looping: false,
            down: None,
            threads: &Default::default(),
            now,
            yours: Yours::default(),
        });
        let got: Vec<(&str, Option<&Target>)> = view
            .items
            .iter()
            .map(|i| (i.title.as_str(), Some(&i.target)))
            .collect();
        assert_eq!(got[0].0, "↳ Lin · #dev");
        assert_eq!(got[1].0, "@ Ada · #general");
        assert_eq!(
            view.items.len(),
            2,
            "newest first, once each, nothing over a day old, not the Slack app's DM"
        );
        assert_eq!(view.items[0].target, Target::None, "only https links");
        assert_eq!(
            view.items[1].target,
            Target::Url("https://x.slack.com/archives/C1/p1".into())
        );
        assert_eq!(view.items[1].detail, "can you look at this");
        assert_eq!(view.items[1].lines, ["can you look", "at this"]);
        assert_eq!(view.error, None);

        // Leaving the view marks what its look brought as seen: below
        // anything new, faded.
        mark_seen(&state);
        let later = now + 1000;
        save(&state, &json!({ "items": [{ "kind": "dm", "channel": "D9", "where": "Bo", "user": "U9", "from": "Bo", "text": "new one", "ts": format!("{:.6}", later as f64 / 1000.0) }] }), later).unwrap();
        assert_eq!(
            titles(&state, later),
            [
                "DM Bo · Bo",
                "↳ Lin · #dev · seen",
                "@ Ada · #general · seen"
            ]
        );

        // Dismissed until its thread gets something newer.
        dismiss(
            &state,
            &[
                Ref {
                    channel: "C1".into(),
                    thread: None,
                    ts: items[0]["ts"].as_str().unwrap().into(),
                    at: None,
                    mine: false,
                },
                Ref {
                    channel: "C3".into(),
                    thread: None,
                    ts: items[1]["ts"].as_str().unwrap().into(),
                    at: None,
                    mine: false,
                },
            ],
            later,
        );
        assert_eq!(titles(&state, later), ["DM Bo · Bo"]);
        let reply_at = later + 1000;
        save(&state, &json!({ "items": [{ "kind": "mention", "channel": "C1", "where": "#general", "user": "U5", "from": "Cy", "text": "a reply", "ts": format!("{:.6}", reply_at as f64 / 1000.0), "thread": items[0]["ts"] }] }), reply_at).unwrap();
        assert_eq!(
            titles(&state, reply_at),
            ["@ Cy · #general", "DM Bo · Bo"],
            "a reply in its thread comes back, the dismissed message itself doesn't"
        );

        // Something you wrote later in the same DM, or thread, means you
        // read it in Slack.
        let wrote = format!("{:.6}", (reply_at + 1000) as f64 / 1000.0);
        save(&state, &json!({ "items": [], "replied": [{ "channel": "D9", "ts": wrote }, { "channel": "C1", "ts": wrote, "thread": items[0]["ts"] }] }), reply_at).unwrap();
        let mut read = titles(&state, reply_at);
        read.sort();
        assert_eq!(
            read,
            ["@ Cy · #general · seen", "DM Bo · Bo · seen"],
            "both read in Slack"
        );

        let old = slack_view(&Look {
            state: &state,
            background: true,
            looping: false,
            down: None,
            threads: &Default::default(),
            now: reply_at + 3_600_000,
            yours: Yours::default(),
        });
        assert_eq!(
            old.error.as_deref(),
            Some("Out of date, last looked 1h ago: mission control looks again while you're here.")
        );
        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }

    #[test]
    fn your_reminders_due_are_listed_new_until_seen_and_a_failed_mark_is_said() {
        use crate::day::slack_user::{Reminder, Reminders};
        let state = dirs("yours");
        let now = 1_800_000_000_000;
        let kept = Reminders {
            checked: now - 30_000,
            reminders: vec![
                Reminder {
                    id: "Rm1".into(),
                    text: "water\nthe plants".into(),
                    time: now / 1000 - 600,
                },
                Reminder {
                    id: "Rm2".into(),
                    text: "seen already".into(),
                    time: now / 1000 - 7200,
                },
                Reminder {
                    id: "Rm3".into(),
                    text: "dismissed".into(),
                    time: now / 1000 - 60,
                },
            ],
            seen: vec!["Rm2".into()],
            dismissed: vec!["Rm3".into()],
            error: None,
        };
        let failed: std::collections::HashMap<String, String> =
            [("C1:1799999900.000100".to_string(), "no network".to_string())].into();
        let view = |yours: Yours| {
            slack_view(&Look {
                state: &state,
                background: true,
                looping: false,
                down: None,
                threads: &Default::default(),
                now,
                yours,
            })
        };
        // With no sign-in, the view says how to sign in, and lists nothing.
        let none = view(Yours {
            note: Some(crate::day::slack_user::NO_SIGN_IN),
            ..Yours::default()
        });
        assert_eq!(none.head["note"], crate::day::slack_user::NO_SIGN_IN);
        assert!(none.items.is_empty());
        // A look at your reminders that failed says so, before anything
        // is saved.
        let failing = Reminders {
            error: Some("no network".into()),
            ..Reminders::default()
        };
        let said = view(Yours {
            reminders: Some(&failing),
            ..Yours::default()
        });
        assert_eq!(
            said.error.as_deref(),
            Some(
                "Nothing saved yet: mission control is looking. Couldn't read your Slack reminders: no network"
            )
        );
        // Reminders alone are listed before any look at the messages.
        let yours = Yours {
            reminders: Some(&kept),
            later: Some("https://app.slack.com/client/T1/later"),
            note: None,
            mark_failed: Some(&failed),
        };
        let alone = view(yours);
        assert_eq!(alone.at, Some(now - 30_000));
        assert_eq!(alone.error, None);
        assert_eq!(
            alone
                .items
                .iter()
                .map(|i| i.title.as_str())
                .collect::<Vec<_>>(),
            ["◷ Reminder · due", "◷ Reminder · due · seen"]
        );
        let first = &alone.items[0];
        assert_eq!(first.id, "reminder:Rm1");
        assert_eq!(first.state, State::Attention);
        assert_eq!(first.detail, "water the plants");
        assert_eq!(first.lines, ["water", "the plants"]);
        assert_eq!(first.data["old"], false);
        assert_eq!(
            first.target,
            Target::Url("https://app.slack.com/client/T1/later".into())
        );
        // Among the messages, and a message that couldn't be marked read
        // says so.
        save(
            &state,
            &json!({ "items": [{ "kind": "dm", "channel": "C1", "where": "Bo", "user": "U9", "from": "Bo", "text": "hi", "ts": "1799999900.000100" }] }),
            now,
        )
        .unwrap();
        let both = view(yours);
        assert_eq!(both.items.len(), 3);
        let message = both
            .items
            .iter()
            .find(|i| i.id == "C1:1799999900.000100")
            .unwrap();
        assert_eq!(message.data["mark_failed"], "no network");
        assert_eq!(message.more, ["Couldn't mark it read in Slack: no network"]);
        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }

    #[test]
    fn what_you_wrote_in_a_dm_is_listed_as_yours_and_never_new() {
        let state = dirs("mine");
        let now = 1_800_000_000_000;
        let said = |user: &str, text: &str, ts: &str| {
            json!({ "kind": "dm", "channel": "D1", "where": "Amanda", "user": user, "from": user,
                    "text": text, "ts": ts })
        };
        let mut yours = said("U1", "on it", "1799999800.000100");
        yours["mine"] = json!(true);
        let found = json!({
            "items": [said("UA", "one", "1799999600.000100"), said("UA", "two", "1799999700.000100"),
                      yours, said("UA", "three", "1799999900.000100")],
            "replied": [{ "channel": "D1", "ts": "1799999800.000100" }],
        });
        assert_eq!(
            save(&state, &found, now).unwrap(),
            "Saved 3 new, 4 in the last day."
        );
        let threads = Default::default();
        let listed = || {
            let mut items = slack_view(&Look {
                state: &state,
                background: true,
                looping: false,
                down: None,
                threads: &threads,
                now,
                yours: Yours::default(),
            })
            .items;
            items.sort_by_key(|i| i.data["ts"].as_str().map(str::to_string));
            items
                .iter()
                .map(|i| {
                    let flag = |k: &str| i.data[k] == true;
                    (
                        i.detail.clone(),
                        i.data["from"].as_str().unwrap().to_string(),
                        (flag("mine"), flag("old"), flag("answered")),
                    )
                })
                .collect::<Vec<_>>()
        };
        let row = |text: &str, from: &str, flags| (text.to_string(), from.to_string(), flags);
        assert_eq!(
            listed(),
            [
                row("one", "UA", (false, true, true)),
                row("two", "UA", (false, true, true)),
                row("on it", "You", (true, true, false)),
                row("three", "UA", (false, false, false)),
            ]
        );

        // One sent from the view is there at once, the rest before it read.
        let sent = Message {
            kind: "dm".into(),
            channel: "D1".into(),
            text: "done".into(),
            ts: "1799999950.000100".into(),
            mine: true,
            ..Message::default()
        };
        mark_replied(&state, &sent, now);
        assert_eq!(listed()[3].2, (false, true, true));
        assert_eq!(listed()[4], row("done", "You", (true, true, false)));

        // A reaction to it is an item beside it, a look finding it again or not.
        let mut reacted = serde_json::to_value(&sent).unwrap();
        reacted.as_object_mut().unwrap().remove("mine");
        reacted["reaction"] =
            json!({ "name": "tada", "user": "UA", "from": "Amanda", "at": "1799999960.000100" });
        add(&state, &json!({ "items": [reacted] }), now).unwrap();
        add(&state, &json!({ "items": [&sent] }), now).unwrap();
        let kept = read(&state).unwrap().items;
        let done = |m: &&Message| m.text == "done";
        let mine: Vec<bool> = kept.iter().filter(done).map(|m| m.mine).collect();
        assert_eq!(mine, [false, true], "the reaction and the message");
        assert_eq!(listed().len(), 6);

        let refs = |texts: &[&str]| -> Vec<Ref> {
            let of = |m: &&Message| !m.mine && texts.contains(&m.text.as_str());
            kept.iter()
                .filter(of)
                .map(|m| Ref {
                    channel: m.channel.clone(),
                    ts: m.ts.clone(),
                    at: m.reaction.as_ref().map(|r| r.at.clone()),
                    ..Ref::default()
                })
                .collect()
        };
        let mut reply = said("UA", "thread reply", "1799999955.000100");
        reply["thread"] = json!("1799999950.000100");
        add(&state, &json!({ "items": [reply] }), now).unwrap();
        dismiss(&state, &refs(&["done"]), now);
        let reply = row("thread reply", "UA", (false, false, false));
        assert_eq!(listed()[5], reply, "nor the replies under it");
        let replied = Ref {
            channel: "D1".into(),
            thread: Some("1799999950.000100".into()),
            ts: "1799999955.000100".into(),
            ..Ref::default()
        };
        dismiss(&state, &[replied], now);
        assert_eq!(listed().len(), 5);
        assert_eq!(
            listed()[4],
            row("done", "You", (true, true, false)),
            "the reaction dismissed leaves the message it was on"
        );
        dismiss(&state, &refs(&["one", "two", "three"]), now);
        assert_eq!(listed(), [], "a DM is never listed with only your side");
        let again = said("UA", "back", "1799999965.000100");
        add(&state, &json!({ "items": [again] }), now).unwrap();
        assert_eq!(
            listed(),
            [row("back", "UA", (false, false, false))],
            "yours went with what they answered"
        );
        let back = Ref {
            channel: "D1".into(),
            ts: "1799999965.000100".into(),
            ..Ref::default()
        };
        dismiss(&state, &[back], now);
        let late = Message {
            ts: "1799999970.000100".into(),
            ..sent
        };
        add(&state, &json!({ "items": [late] }), now).unwrap();
        assert_eq!(
            listed(),
            [],
            "nor for one of yours saved after the dismissal"
        );
        let mut later = said("UA", "later", "1799999975.000100");
        add(&state, &json!({ "items": [&later] }), now).unwrap();
        assert_eq!(
            listed(),
            [row("later", "UA", (false, false, false))],
            "nor beside what they write next"
        );
        let after = Message {
            text: "after".into(),
            ts: "1800000001.000100".into(),
            mine: true,
            kind: "dm".into(),
            channel: "D1".into(),
            ..Message::default()
        };
        add(&state, &json!({ "items": [after] }), now).unwrap();
        assert_eq!(
            listed()[1],
            row("after", "You", (true, true, false)),
            "what you write after the dismissal is new conversation"
        );
        later["kind"] = json!("mention");
        add(&state, &json!({ "items": [later] }), now).unwrap();
        let mut mention = said("UA", "@you", "1799999980.000100");
        mention["kind"] = json!("mention");
        add(&state, &json!({ "items": [mention] }), now).unwrap();
        assert_eq!(listed().len(), 2, "nor for their messages under Mentions");

        // However many you write, the other people's stay.
        let many: Vec<Value> = (0..MAX_ITEMS + 5)
            .map(|n| {
                let mut yours = said("U1", "more", &format!("1799999990.{n:06}"));
                yours["mine"] = json!(true);
                yours
            })
            .collect();
        add(&state, &json!({ "items": many }), now).unwrap();
        let kept = read(&state).unwrap().items;
        assert_eq!(kept.iter().filter(|m| m.mine).count(), MAX_ITEMS);
        assert!(kept.iter().any(|m| m.text == "one"));
    }

    #[test]
    fn a_look_that_reads_no_files_keeps_those_saved() {
        let state = dirs("files");
        let now = 1_800_000_000_000;
        let dm = |files: Value| {
            json!({ "items": [{ "kind": "dm", "channel": "D9", "where": "Bo", "user": "U9",
                "from": "Bo", "text": "", "ts": "1799999900.000100", "files": files }] })
        };
        save(&state, &dm(json!(["report.pdf"])), now).unwrap();
        save(&state, &dm(json!([])), now).unwrap();
        assert_eq!(read(&state).unwrap().items[0].files, ["report.pdf"]);
        save(&state, &dm(json!(["q3.csv"])), now).unwrap();
        assert_eq!(
            read(&state).unwrap().items[0].files,
            ["q3.csv"],
            "a read that has files gives its own"
        );
    }

    #[test]
    fn an_empty_view_says_when_slack_was_last_checked() {
        let now = 1_800_000_000_000;
        assert_eq!(
            empty_words(now - 10_000, now),
            "Nothing new on Slack. Last checked just now."
        );
        assert_eq!(
            empty_words(now - 4 * 60_000, now),
            "Nothing new on Slack. Last checked 4m ago."
        );
    }

    #[test]
    fn a_message_keeps_its_lines_but_no_more_than_one_blank_together() {
        assert_eq!(body(Some(&json!("a  \n\n\n\nb\u{7}\n")), 100), "a\n\nb");
    }
}

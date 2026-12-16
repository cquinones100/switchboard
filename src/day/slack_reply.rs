//! Replying from the Slack view (UX 2.0 boards 107 to 110), with Settings'
//! `slack_reply` on: a message's menu offers the replies that apply, each
//! naming where it goes (a message in a channel: its thread, or the
//! channel; a direct message: the DM), and the reply box takes what you
//! type. Nothing is written for you: the text goes as typed.
//!
//! With a Slack sign-in of your own stored (`switchboard setup slack-user`,
//! `slack_user`), Send asks first, naming who can read it, and a yes sends
//! it with `chat.postMessage` through that token (`slack_api::post`), as
//! you, with no "Sent using Claude" line; your Slack app's bot token never
//! sends one. When the token can't be read or Slack refuses it (a scope
//! missing, the token revoked), it leaves through the
//! connector as below, the box saying once why the token wasn't used; a
//! post that never got Slack's answer may have been sent, so it isn't sent
//! again another way.
//!
//! Without one, how it leaves is Settings' `slack_send_as`, for every message
//! Switchboard sends as you, through `deliver` alone. As a draft, the
//! default: Send makes a draft in that conversation with the connector's
//! `slack_send_message_draft`, which you send from Slack, since a message
//! the connector sends carries a "Sent using Claude" line Slack adds and a
//! draft you send carries none; nothing is asked first, as nothing is
//! sent. Slack keeps one draft a conversation, so one already there fails
//! (`attached_draft_exists`). Sent at once: Send asks first, naming who
//! can read it, and only a yes sends it, with `slack_send_message`.
//!
//! Either goes through Claude's Slack connector (`crate::connector`, a
//! headless Haiku allowed that one tool, the answer the tool's own
//! result), to the conversation the item names and, for a thread, its
//! first message's ts; a reply never names any other conversation. The
//! request audit counts it as the connector counts every call. Once sent
//! at once, what came before it in that conversation and thread is read
//! (`slack::mark_replied`), as a reply the look finds is; a draft marks
//! nothing until the look finds it sent.
//!
//! A person picked from the reply box's list of people (@, board 225) is
//! typed as `@<display name>` and kept beside the text as a `Mention`, so
//! it leaves as Slack's mention of them, `<@<member ID>>`, whichever way
//! the reply leaves (`slack_text`): a name typed by hand stays text.
//! New, with no tmux-version file behind it.

use crate::settings::Key;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use super::Connector;
use super::slack_user::{self, Client};
use crate::items::Item;

/// The connector's tool that sends.
pub const TOOL: &str = "mcp__claude_ai_Slack__slack_send_message";

/// The connector's tool that makes a draft for you to send from Slack.
pub const DRAFT_TOOL: &str = "mcp__claude_ai_Slack__slack_send_message_draft";

/// How a message Switchboard sends as you leaves (Settings'
/// `slack_send_as`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A draft in Slack, which you send there.
    Draft,
    /// Sent at once, after a yes.
    Now,
}

impl Way {
    /// The setting's value as a way: a draft unless it says at once.
    pub fn of(value: Option<&Value>) -> Way {
        match value.and_then(Value::as_str) {
            Some("now") => Way::Now,
            _ => Way::Draft,
        }
    }

    /// The way Settings has now.
    pub fn now() -> Way {
        Way::of(crate::settings::cached(Key::SLACK_SEND_AS).as_ref())
    }
}

/// What `deliver` did.
#[derive(Clone, Debug, PartialEq)]
pub enum Delivered {
    /// Sent, with the ts Slack gave it when its result said.
    Sent(Option<String>),
    /// A draft in Slack, with the link to where it is when the result
    /// gave one.
    Drafted(Option<String>),
}

/// What `deliver` did, and why your own token wasn't used when it was
/// stored and the reply left through the connector instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub result: Result<Delivered, Undelivered>,
    pub token_refused: Option<String>,
}

/// Your own Slack token, when a sign-in is stored (`Some(Err)` saying why
/// it couldn't be read). Asks the Keychain, so never on the server's task.
pub async fn token(state: &std::path::Path) -> Option<Result<Client, String>> {
    sends_as_you(state).then_some(())?;
    Some(super::slack_user::stored().await)
}

/// The workspace's people for the reply box's @ (board 225): those kept
/// within the day, else read with your own token (`slack_api::people`).
/// Asks the Keychain when they must be read, so never on the server's task.
pub async fn people(
    state: &std::path::Path,
    team: &str,
) -> Result<Vec<super::slack_api::Person>, String> {
    let file = super::slack_api::people_file();
    let now = crate::util::now_ms();
    if let Some(kept) = super::slack_api::people_kept(&file, team, now) {
        return Ok(kept);
    }
    match token(state).await {
        Some(Ok(client)) => super::slack_api::people(&client, &file, team, now).await,
        Some(Err(why)) => Err(why),
        None => Err("no Slack sign-in of your own".into()),
    }
}

/// Whether a reply is sent through your own token: a sign-in is stored,
/// and the build can reach Slack itself (else it goes through the
/// connector, as without one). Reads a small file, so fine on the
/// server's task.
pub fn sends_as_you(state: &std::path::Path) -> bool {
    cfg!(feature = "net") && slack_user::signed_in(state).is_some()
}

/// What the box says when your own token was stored but the reply went
/// through the connector instead.
pub fn token_unused(why: &str) -> String {
    format!("Your Slack sign-in wasn't used ({why}), so Claude's connector was tried instead.")
}

/// Why `deliver` delivered nothing, in words for you.
#[derive(Clone, Debug, PartialEq)]
pub struct Undelivered {
    pub why: String,
    /// Slack already has an unsent draft in the conversation.
    pub draft_there: bool,
}

/// A person picked from the reply box's list, typed as `@<name>` and sent
/// as `<@<id>>`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mention {
    /// Their display name, as typed after the @.
    pub name: String,
    /// Their member ID.
    pub id: String,
}

/// Where each of `mentions` stands in `text` whole, as `@<name>` at the
/// start or after a blank and before the end or anything but a letter or
/// digit, by its byte range and the mention's place in `mentions`; the
/// longest name first where two start alike.
pub fn mention_spans(text: &str, mentions: &[Mention]) -> Vec<(std::ops::Range<usize>, usize)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find('@').map(|i| from + i) {
        from = at + 1;
        let starts_word = text[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        if !starts_word {
            continue;
        }
        let whole = mentions
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                !m.name.is_empty()
                    && text[from..].starts_with(m.name.as_str())
                    && !text[from + m.name.len()..]
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric)
            })
            .max_by_key(|(_, m)| m.name.len());
        if let Some((i, m)) = whole {
            let end = from + m.name.len();
            found.push((at..end, i));
            from = end;
        }
    }
    found
}

/// `text` as Slack takes it: each of `mentions` standing in it whole as
/// `<@<id>>`, and, with `escape` (a post through the Web API, which reads
/// &, < and > as its markup), the rest escaped so it reads as typed.
pub fn slack_text(text: &str, mentions: &[Mention], escape: bool) -> String {
    let typed = |part: &str| {
        if escape {
            part.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        } else {
            part.to_string()
        }
    };
    let mut out = String::new();
    let mut last = 0;
    for (range, i) in mention_spans(text, mentions) {
        out.push_str(&typed(&text[last..range.start]));
        out.push_str(&format!("<@{}>", mentions[i].id));
        last = range.end;
    }
    out.push_str(&typed(&text[last..]));
    out
}

/// Where a reply goes, and the message it answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub channel: String,
    /// The thread's first message's ts, for a reply in the thread; `None`
    /// for one in the conversation itself.
    pub thread: Option<String>,
    /// The conversation as the view names it: `#web-app`, or the DM's
    /// people.
    pub place: String,
    pub dm: bool,
    /// Who started the thread.
    pub starter: String,
    /// Who wrote `text`.
    pub author: String,
    /// The message it answers: for a reply in a thread, the thread's
    /// latest, once read; otherwise its first, once read, else the message
    /// itself.
    pub text: String,
    /// The thread's replies, once read.
    pub replies: Option<u64>,
    /// The thread the item is in (`<channel>:<ts>`), read through the reply
    /// in the pane once it is sent, wherever the reply goes.
    pub shown: Option<String>,
    /// The message's own link in Slack, which leads to its conversation.
    pub link: Option<String>,
}

impl Reply {
    /// Its option in the message's menu, naming where it goes.
    pub fn label(&self) -> String {
        match (&self.thread, self.dm) {
            (_, true) => format!("Reply to {}", self.place),
            (Some(_), false) => format!("Reply in {}'s thread", self.starter),
            (None, false) => format!("Reply in {}", self.place),
        }
    }

    /// The reply box's title.
    pub fn title(&self) -> String {
        match (&self.thread, self.dm) {
            (Some(_), false) => format!("Reply in {}'s thread · {}", self.starter, self.place),
            _ => self.label(),
        }
    }

    /// The box's first line: where it goes, word for word.
    pub fn to_line(&self) -> String {
        match (&self.thread, self.dm) {
            (_, true) => format!("To {}, in your direct messages", self.place),
            (Some(_), false) => {
                let mut line = format!("To {}, in the thread {} started", self.place, self.starter);
                if let Some(n) = self.replies {
                    line.push_str(&format!(" · {n} repl{}", if n == 1 { "y" } else { "ies" }));
                }
                line
            }
            (None, false) => format!("To {}, in the channel itself", self.place),
        }
    }

    /// The question Send asks.
    pub fn question(&self) -> String {
        match (&self.thread, self.dm) {
            (Some(_), false) => format!(
                "Send this reply to {}, in {}'s thread?",
                self.place, self.starter
            ),
            _ => format!("Send this reply to {}?", self.place),
        }
    }

    /// Who can read it, under the question.
    pub fn readers(&self) -> String {
        if self.dm {
            format!("{} can read it; it can't be unsent from here.", self.place)
        } else {
            format!(
                "Everyone in {} can read it; it can't be unsent from here.",
                self.place
            )
        }
    }

    /// Where a draft of it is, said once it is made.
    pub fn drafted(&self) -> String {
        let place = match (&self.thread, self.dm) {
            (_, true) => format!("your DM with {}", self.place),
            (Some(_), false) => format!("{}, in {}'s thread", self.place, self.starter),
            (None, false) => self.place.clone(),
        };
        format!("Your reply is a draft in {place}. Send it from Slack.")
    }

    /// The link to where its draft is: the conversation's (`channel_link`,
    /// from the draft's result) for a DM or a channel, and for a thread the
    /// thread's first message there, opened as the thread.
    pub fn draft_link(&self, channel_link: &str) -> String {
        static ARCHIVE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(https://[^/?#]+/archives/)([A-Z0-9]+)/?$").expect("a valid pattern")
        });
        match (&self.thread, ARCHIVE.captures(channel_link)) {
            (Some(ts), Some(c)) => format!(
                "{}{}/p{}?thread_ts={ts}&cid={}",
                &c[1],
                &c[2],
                ts.replace('.', ""),
                &c[2]
            ),
            _ => channel_link.to_string(),
        }
    }

    /// The message `text` became once sent at `ts` (empty when Slack didn't
    /// say) by you, `me`, as a look would save it: listed in its DM
    /// (`mine`), and elsewhere only what was answered.
    pub fn sent(&self, me: &str, ts: Option<&str>, text: &str) -> super::slack::Message {
        let ts = ts.unwrap_or_default();
        let workspace = self
            .link
            .as_deref()
            .and_then(|l| l.split_once("/archives/"));
        super::slack::Message {
            kind: if self.dm { "dm" } else { "thread" }.into(),
            channel: self.channel.clone(),
            r#where: self.place.clone(),
            user: me.to_string(),
            from: "You".into(),
            text: text.to_string(),
            ts: ts.to_string(),
            thread: self.thread.clone(),
            link: workspace.and_then(|(url, _)| {
                super::slack_api::permalink(url, &self.channel, ts, self.thread.as_deref())
            }),
            mine: self.dm && self.thread.is_none(),
            ..Default::default()
        }
    }

    /// The connector's input: the item's conversation and thread, and the
    /// text as typed.
    pub fn input(&self, text: &str) -> Value {
        let mut input = json!({ "channel_id": self.channel, "message": text });
        if let Some(t) = &self.thread {
            input["thread_ts"] = json!(t);
        }
        input
    }
}

/// The replies a Slack item's menu offers: a direct message's DM; a
/// message in a channel's thread (its own, or the one it is in), then the
/// channel. None for an item that names no conversation, or for a DM
/// with more than one person.
pub fn replies_of(item: &Item) -> Vec<Reply> {
    let d = &item.data;
    let get = |p: &str| {
        d.pointer(p)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    // Only a conversation ID and a ts as Slack writes them, whatever a
    // look saved, so nothing else reaches the connector's input.
    let (Some(channel), Some(ts)) = (
        get("/message/channel").filter(|c| super::slack::is_channel(c)),
        get("/message/ts").filter(|t| super::slack::is_ts(t)),
    ) else {
        return Vec::new();
    };
    let dm = get("/kind").as_deref() == Some("dm");
    // A direct message only to one person (a `D` conversation): the look
    // counts a group DM, and a private channel's `G` ID, as a DM too, and
    // saves no name that says who reads one, so none of those is offered.
    if dm && !channel.starts_with('D') {
        return Vec::new();
    }
    let from = get("/from").unwrap_or_else(|| "Someone".into());
    let place = get("/where").unwrap_or_else(|| {
        if dm {
            from.clone()
        } else {
            "the channel".into()
        }
    });
    // The thread's first message, once read, else the message itself.
    let (starter, text) = match (get("/root/from"), get("/root/text")) {
        (Some(f), Some(t)) => (f, t),
        _ => (from.clone(), item.lines.join("\n")),
    };
    // A reply in the thread answers it as it now stands: its latest
    // message, once read.
    let latest = match get("/latest/ts") {
        Some(_) => (
            get("/latest/from").unwrap_or_else(|| "Someone".into()),
            get("/latest/text").unwrap_or_default(),
        ),
        None => (starter.clone(), text.clone()),
    };
    let reply = |thread: Option<String>, (author, text): (String, String)| Reply {
        channel: channel.clone(),
        thread,
        place: place.clone(),
        dm,
        starter: starter.clone(),
        author,
        text,
        replies: d.get("replies").and_then(Value::as_u64),
        shown: get("/thread"),
        link: match &item.target {
            crate::items::Target::Url(url) => Some(url.clone()),
            _ => None,
        },
    };
    if dm {
        return vec![reply(None, (starter.clone(), text.clone()))];
    }
    let root = get("/message/thread")
        .filter(|t| super::slack::is_ts(t))
        .unwrap_or(ts);
    vec![
        reply(Some(root), latest),
        reply(None, (starter.clone(), text.clone())),
    ]
}

/// The ts Slack gave the message sent, from the tool's result: the
/// `p<digits>` of its link, else a ts that isn't named as its thread's
/// (`thread_ts`, which a reply's link and result carry too).
pub fn sent_ts(result: &str) -> Option<String> {
    static TS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(\d{9,11}\.\d{6})\b").expect("a valid pattern"));
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"/p(\d{9,11})(\d{6})\b").expect("a valid pattern"));
    if let Some(c) = LINK.captures(result) {
        return Some(format!("{}.{}", &c[1], &c[2]));
    }
    TS.find_iter(result)
        .find(|m| {
            !result[..m.start()]
                .trim_end_matches(['"', '\'', ':', '=', ' '])
                .ends_with("thread_ts")
        })
        .map(|m| m.as_str().to_string())
}

/// Sends `text` as `reply` says; gives the ts Slack gave it, when its
/// result says (`None` when it doesn't: a time of the clock's would be
/// taken for one of Slack's, which the look's reading of threads goes
/// by), or what to tell you: that it wasn't sent, when the
/// connector wasn't connected, else that it may have been (a run that
/// failed or timed out after Slack had posted it), so look before sending
/// it again.
pub async fn send(
    connector: &impl Connector,
    reply: &Reply,
    text: &str,
) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Err("Couldn't send it: there is nothing to send.".into());
    }
    match connector
        .call(TOOL, reply.input(text), Some(Duration::from_secs(120)))
        .await
    {
        Ok(result) => Ok(sent_ts(&result)),
        Err(e) if e.not_connected => Err(format!("Couldn't send it: {}", e.message)),
        Err(e) => Err(format!(
            "Look in Slack before sending it again: it may not have been sent ({}).",
            e.message
        )),
    }
}

/// A field of a draft's result, read the one way whichever form the
/// result takes: a JSON object's member, or `name: value` (or `name=value`)
/// in words or in an object inside it. `None` when the result has no such field or it holds nothing
/// (null, an empty string).
fn field(result: &str, name: &str) -> Option<String> {
    let member = match serde_json::from_str::<Value>(result) {
        Ok(Value::Object(members)) => members.get(name).cloned(),
        _ => None,
    };
    let value = match member {
        Some(Value::Null) => return None,
        Some(Value::String(text)) => text,
        Some(other) => other.to_string(),
        // In words, or inside what the object holds.
        None => {
            let named = Regex::new(&format!(
                r#"(?i)(?:^|[^A-Za-z0-9_]){}["']?\s*[:=]\s*["']?([^\s"',}}\]]*)"#,
                regex::escape(name)
            ))
            .ok()?;
            // Without its backslashes, so JSON kept as a string inside the
            // result (its quotes escaped) reads as the JSON it is.
            named.captures(&result.replace('\\', ""))?[1].to_string()
        }
    };
    let nothing = ["", "null", "none", "undefined"];
    (!nothing.contains(&value.to_ascii_lowercase().as_str())).then_some(value)
}

/// The conversation's link in a draft's result (`channel_link`), when it
/// is one of Slack's: the result is the connector's words, so no other
/// address in it is ever opened.
pub fn channel_link(result: &str) -> Option<String> {
    let link = field(result, "channel_link")?;
    // A browser reads `\` as `/` and what is before an `@` as a sign-in, so
    // a link with either could name another host than the one checked.
    if link.contains(['\\', '@']) || link.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let host = crate::links::host_of(&link)?;
    (link.starts_with("https://") && (host == "slack.com" || host.ends_with(".slack.com")))
        .then_some(link)
}

/// Why Slack made no draft, from what the tool said, in plain words.
fn no_draft(said: &str, reply: &Reply) -> Option<Undelivered> {
    let why = if said.contains("attached_draft_exists") {
        "Slack already has an unsent draft in this conversation: send or delete it there, then try again.".to_string()
    } else if said.contains("not_in_channel") {
        format!(
            "You aren't in {}, so Slack can't keep a draft there.",
            reply.place
        )
    } else if said.contains("channel_not_found") {
        format!("Slack couldn't find {}.", reply.place)
    } else if said.contains("failed_to_create_draft") {
        "Slack couldn't make the draft. Try again.".to_string()
    } else {
        return None;
    };
    Some(Undelivered {
        why,
        draft_there: said.contains("attached_draft_exists"),
    })
}

/// Whether a draft's result says Slack refused: one of the errors with
/// words of their own, or a result whose `ok` is false or whose `error`
/// names anything, as JSON or in words, whatever else it carries.
fn refused(result: &str) -> bool {
    const KNOWN: [&str; 4] = [
        "attached_draft_exists",
        "not_in_channel",
        "channel_not_found",
        "failed_to_create_draft",
    ];
    KNOWN.iter().any(|code| result.contains(code))
        || field(result, "ok").is_some_and(|ok| ok.eq_ignore_ascii_case("false"))
        || field(result, "error").is_some_and(|e| !e.eq_ignore_ascii_case("false"))
}

/// Whether a draft's result names the draft made: a `draft_id` that holds
/// an ID, as JSON or in words.
fn has_draft_id(result: &str) -> bool {
    field(result, "draft_id").is_some_and(|id| !id.eq_ignore_ascii_case("false"))
}

/// Makes a draft of `text` where `reply` says, for you to send from
/// Slack; gives the link to where it is, when the result has one.
async fn draft(
    connector: &impl Connector,
    reply: &Reply,
    text: &str,
) -> Result<Option<String>, Undelivered> {
    let plain = |why: String| Undelivered {
        why,
        draft_there: false,
    };
    if text.trim().is_empty() {
        return Err(plain(
            "Couldn't make the draft: there is nothing to send.".into(),
        ));
    }
    match connector
        .call(
            DRAFT_TOOL,
            reply.input(text),
            Some(Duration::from_secs(120)),
        )
        .await
    {
        // Made only when the result says so, with the draft's ID or the
        // conversation's link: a result that names an error, one of the
        // four known or any other, made none, and the text is kept.
        Ok(result) => {
            let link = channel_link(&result);
            if !refused(&result) && (has_draft_id(&result) || link.is_some()) {
                return Ok(link.map(|l| reply.draft_link(&l)));
            }
            Err(no_draft(&result, reply).unwrap_or_else(|| {
                let said = result.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                plain(format!(
                    "Slack didn't say the draft was made ({}): look in Slack before trying again.",
                    crate::ui::draw::cut(said.trim(), 120)
                ))
            }))
        }
        Err(e) if e.not_connected => Err(plain(format!("Couldn't make the draft: {}", e.message))),
        Err(e) => Err(no_draft(&e.message, reply).unwrap_or_else(|| {
            plain(format!(
                "The draft may not have been made ({}): look in Slack before trying again.",
                e.message
            ))
        })),
    }
}

/// The one way a message Switchboard sends as you leaves: through your own
/// token when one is stored (`token`, asked about first), else, or when it
/// can't be used, as a draft in Slack or sent at once through the
/// connector, as `way` (Settings' `slack_send_as`) says.
pub async fn deliver(
    connector: &impl Connector,
    token: Option<Result<Client, String>>,
    reply: &Reply,
    text: &str,
    way: Way,
) -> Delivery {
    deliver_with(connector, token, reply, text, &[], way).await
}

/// `deliver`, each of `mentions` standing in `text` whole sent as Slack's
/// mention of them (`slack_text`), whichever way it leaves.
pub async fn deliver_with(
    connector: &impl Connector,
    token: Option<Result<Client, String>>,
    reply: &Reply,
    text: &str,
    mentions: &[Mention],
    way: Way,
) -> Delivery {
    let token_refused = match token {
        None => None,
        Some(Err(why)) => Some(why),
        Some(Ok(client)) => match super::slack_api::post(&client, reply, text, mentions).await {
            Ok(ts) => {
                return Delivery {
                    result: Ok(Delivered::Sent(ts)),
                    token_refused: None,
                };
            }
            Err(super::slack_api::Unposted::Refused(why)) => Some(why),
            Err(super::slack_api::Unposted::Unknown(why)) => {
                return Delivery {
                    result: Err(Undelivered {
                        why,
                        draft_there: false,
                    }),
                    token_refused: None,
                };
            }
        },
    };
    let text = slack_text(text, mentions, false);
    Delivery {
        result: through_connector(connector, reply, &text, way).await,
        token_refused,
    }
}

/// `deliver` through the connector, as `way` says.
async fn through_connector(
    connector: &impl Connector,
    reply: &Reply,
    text: &str,
    way: Way,
) -> Result<Delivered, Undelivered> {
    match way {
        Way::Draft => draft(connector, reply, text).await.map(Delivered::Drafted),
        Way::Now => send(connector, reply, text)
            .await
            .map(Delivered::Sent)
            .map_err(|why| Undelivered {
                why,
                draft_there: false,
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `deliver` with no token of your own stored.
    async fn through(
        connector: &impl Connector,
        reply: &Reply,
        text: &str,
        way: Way,
    ) -> Result<Delivered, Undelivered> {
        let delivery = deliver(connector, None, reply, text, way).await;
        assert_eq!(delivery.token_refused, None);
        delivery.result
    }

    fn item(kind: &str, thread: Option<&str>, root: bool) -> Item {
        let mut data = json!({
            "kind": kind,
            "message": { "channel": if kind == "dm" { "D1" } else { "C1" }, "ts": "1700000100.000200" },
            "from": "Ben",
            "where": if kind == "dm" { "Ben" } else { "#web-app" },
            "replies": 3,
        });
        if let Some(t) = thread {
            data["message"]["thread"] = json!(t);
        }
        if root {
            data["root"] =
                json!({ "from": "Ana", "text": "can you look?", "ts": "1700000000.000100" });
        }
        let mut item = Item::new("C1:1700000100.000200", "x").data(data);
        item.lines = vec!["I see it too".into()];
        item
    }

    #[test]
    fn a_reply_sent_to_a_dm_is_one_of_yours_there() {
        let mut dm = item("dm", None, false);
        dm.target = crate::items::Target::Url("https://x.slack.com/archives/D1/p1".into());
        let sent = replies_of(&dm)[0].sent("U1", Some("1700000200.000300"), "on it");
        assert!(sent.mine);
        assert_eq!(
            (
                sent.kind.as_str(),
                sent.channel.as_str(),
                sent.r#where.as_str()
            ),
            ("dm", "D1", "Ben")
        );
        assert_eq!((sent.user.as_str(), sent.text.as_str()), ("U1", "on it"));
        assert_eq!(
            sent.link.as_deref(),
            Some("https://x.slack.com/archives/D1/p1700000200000300")
        );
        assert_eq!(replies_of(&dm)[0].sent("U1", None, "on it").ts, "");
    }

    #[test]
    fn a_channel_message_offers_its_thread_then_the_channel_and_a_dm_its_dm() {
        let replies = replies_of(&item("mention", Some("1700000000.000100"), true));
        let labels: Vec<String> = replies.iter().map(Reply::label).collect();
        assert_eq!(labels, ["Reply in Ana's thread", "Reply in #web-app"]);
        assert_eq!(replies[0].thread.as_deref(), Some("1700000000.000100"));
        assert_eq!(replies[0].title(), "Reply in Ana's thread · #web-app");
        assert_eq!(
            replies[0].to_line(),
            "To #web-app, in the thread Ana started · 3 replies"
        );
        assert_eq!(
            replies[0].question(),
            "Send this reply to #web-app, in Ana's thread?"
        );
        assert_eq!(replies[0].text, "can you look?");
        assert_eq!(replies[1].thread, None);
        assert_eq!(
            replies[1].input("hi"),
            json!({ "channel_id": "C1", "message": "hi" })
        );

        // A message in no thread starts its own.
        let own = replies_of(&item("channel", None, false));
        assert_eq!(own[0].thread.as_deref(), Some("1700000100.000200"));
        assert_eq!(own[0].label(), "Reply in Ben's thread");
        assert_eq!(own[0].text, "I see it too");

        let dm = replies_of(&item("dm", None, false));
        assert_eq!(dm.len(), 1);
        assert_eq!(dm[0].text, "I see it too");
        assert_eq!(dm[0].label(), "Reply to Ben");
        assert_eq!(dm[0].question(), "Send this reply to Ben?");
        assert!(dm[0].readers().starts_with("Ben can read it"));
        assert_eq!(dm[0].thread, None);

        // A group DM, or a private channel the look took for one: nobody
        // named reads it alone, so no reply is offered.
        let mut group = item("dm", None, false);
        group.data["message"]["channel"] = json!("G1");
        assert!(replies_of(&group).is_empty());
    }

    #[test]
    fn a_reply_in_the_thread_quotes_its_latest_message_and_the_channel_its_first() {
        let mut read = item("mention", Some("1700000000.000100"), true);
        read.data["latest"] =
            json!({ "from": "Ben", "text": "fixed on main", "ts": "1700000200.000300" });
        let replies = replies_of(&read);
        assert_eq!(
            (replies[0].author.as_str(), replies[0].text.as_str()),
            ("Ben", "fixed on main")
        );
        // Who started it still names the thread.
        assert_eq!(replies[0].label(), "Reply in Ana's thread");
        assert_eq!(replies[0].title(), "Reply in Ana's thread · #web-app");
        assert_eq!(
            replies[0].to_line(),
            "To #web-app, in the thread Ana started · 3 replies"
        );
        assert_eq!(
            (replies[1].author.as_str(), replies[1].text.as_str()),
            ("Ana", "can you look?")
        );

        // A latest message with no words still names who wrote it.
        read.data["latest"] = json!({ "from": "Dee", "text": "", "ts": "1700000300.000400" });
        let pictured = replies_of(&read);
        assert_eq!(
            (pictured[0].author.as_str(), pictured[0].text.as_str()),
            ("Dee", "")
        );

        // Saved before the latest message was, or a thread with no replies
        // (its latest is its first): the first message is quoted.
        let before = replies_of(&item("mention", Some("1700000000.000100"), true));
        assert_eq!(
            (before[0].author.as_str(), before[0].text.as_str()),
            ("Ana", "can you look?")
        );
    }

    #[test]
    fn the_sent_ts_is_read_from_a_ts_or_a_link() {
        assert_eq!(
            sent_ts("Message sent: https://x.slack.com/archives/C1/p1700000300000400").as_deref(),
            Some("1700000300.000400")
        );
        assert_eq!(
            sent_ts(r#"{"ok":true,"ts":"1700000300.000400"}"#).as_deref(),
            Some("1700000300.000400")
        );
        // A reply's link and result name its thread too.
        assert_eq!(
            sent_ts(
                "https://x.slack.com/archives/C1/p1700000300000400?thread_ts=1700000000.000100"
            )
            .as_deref(),
            Some("1700000300.000400")
        );
        assert_eq!(
            sent_ts(r#"{"thread_ts":"1700000000.000100","ts":"1700000300.000400"}"#).as_deref(),
            Some("1700000300.000400")
        );
        assert_eq!(sent_ts("sent"), None);
    }

    /// A connector answering `0`, and writing down the tool it was asked.
    struct Answering(
        Result<String, String>,
        std::sync::Mutex<Vec<(String, Value)>>,
    );

    impl Answering {
        fn new(answer: Result<&str, &str>) -> Answering {
            Answering(
                answer.map(str::to_string).map_err(str::to_string),
                Default::default(),
            )
        }
    }

    impl Connector for Answering {
        fn call(
            &self,
            tool: &str,
            input: Value,
            _timeout: Option<Duration>,
        ) -> impl std::future::Future<Output = Result<String, crate::connector::ConnectorError>> + Send
        {
            self.1.lock().unwrap().push((tool.to_string(), input));
            let answer = self
                .0
                .clone()
                .map_err(|message| crate::connector::ConnectorError {
                    message,
                    not_connected: false,
                });
            async move { answer }
        }
    }

    #[test]
    fn a_draft_is_made_with_the_draft_tool_alone_and_its_link_is_the_threads() {
        let replies = replies_of(&item("mention", Some("1700000000.000100"), true));
        let slack = Answering::new(Ok(
            r#"{"channel_link":"https://acme.slack.com/archives/C1","draft_id":"Dr1"}"#,
        ));
        let made = crate::util::block_on(through(&slack, &replies[0], "On it", Way::Draft));
        assert_eq!(
            made,
            Ok(Delivered::Drafted(Some(
                "https://acme.slack.com/archives/C1/p1700000000000100?thread_ts=1700000000.000100&cid=C1"
                    .into()
            )))
        );
        let asked = slack.1.lock().unwrap().clone();
        assert_eq!(asked.len(), 1, "nothing is sent");
        assert_eq!(asked[0].0, DRAFT_TOOL);
        assert_eq!(
            asked[0].1,
            json!({ "channel_id": "C1", "message": "On it", "thread_ts": "1700000000.000100" })
        );
        assert_eq!(
            replies[0].drafted(),
            "Your reply is a draft in #web-app, in Ana's thread. Send it from Slack."
        );
        // The channel itself, and a DM: the conversation's own link.
        assert_eq!(
            replies[1].draft_link("https://acme.slack.com/archives/C1"),
            "https://acme.slack.com/archives/C1"
        );
        let dm = replies_of(&item("dm", None, false)).remove(0);
        assert_eq!(
            dm.drafted(),
            "Your reply is a draft in your DM with Ben. Send it from Slack."
        );
        // Sent at once goes through the send tool, as before.
        let slack = Answering::new(Ok("ts 1700000300.000400"));
        let sent = crate::util::block_on(through(&slack, &dm, "hi", Way::Now));
        assert_eq!(sent, Ok(Delivered::Sent(Some("1700000300.000400".into()))));
        assert_eq!(slack.1.lock().unwrap()[0].0, TOOL);
    }

    #[test]
    fn only_a_link_of_slacks_is_taken_from_a_drafts_result() {
        assert_eq!(
            channel_link("channel_link: https://acme.slack.com/archives/D1\ndraft_id: Dr1")
                .as_deref(),
            Some("https://acme.slack.com/archives/D1")
        );
        assert_eq!(
            channel_link(r#"{"channel_link":"https://slack.com.example.org/archives/C1"}"#),
            None
        );
        assert_eq!(
            channel_link(r#"{"channel_link":"http://acme.slack.com/archives/C1"}"#),
            None
        );
        assert_eq!(channel_link("draft made"), None);
        // A host a browser would read otherwise than the check does.
        assert_eq!(
            channel_link(r#"{"channel_link":"https://evil.example\\@acme.slack.com/archives/C1"}"#),
            None
        );
        // The same with an at sign alone, put together here so the test
        // holds nothing that reads as an address.
        let signed_in = format!(
            r#"{{"channel_link":"https://evil.example{}acme.slack.com/archives/C1"}}"#,
            '@'
        );
        assert_eq!(channel_link(&signed_in), None);
    }

    #[test]
    fn a_draft_slack_refused_says_why_in_plain_words() {
        let r = replies_of(&item("mention", None, false)).remove(0);
        let why = |said: &str| {
            crate::util::block_on(through(&Answering::new(Err(said)), &r, "hi", Way::Draft))
                .unwrap_err()
        };
        let there = why("Error: attached_draft_exists");
        assert!(there.draft_there);
        assert_eq!(
            there.why,
            "Slack already has an unsent draft in this conversation: send or delete it there, then try again."
        );
        assert_eq!(
            why("not_in_channel").why,
            "You aren't in #web-app, so Slack can't keep a draft there."
        );
        assert_eq!(
            why("channel_not_found").why,
            "Slack couldn't find #web-app."
        );
        assert_eq!(
            why("failed_to_create_draft").why,
            "Slack couldn't make the draft. Try again."
        );
        let unsure = why("timed out");
        assert!(!unsure.draft_there);
        assert!(unsure.why.contains("look in Slack before trying again"));
        // A result that names the error, with no draft made.
        let said = Answering::new(Ok(r#"{"ok":false,"error":"attached_draft_exists"}"#));
        assert!(
            crate::util::block_on(through(&said, &r, "hi", Way::Draft))
                .unwrap_err()
                .draft_there
        );
        // A refusal it has no words for, or a result that says nothing of a
        // draft, is no draft either, so the text is kept.
        let other = Answering::new(Ok(r#"{"ok":false,"error":"missing_scope"}"#));
        let none = crate::util::block_on(through(&other, &r, "hi", Way::Draft)).unwrap_err();
        assert!(none.why.contains("missing_scope"), "{}", none.why);
        assert!(none.why.starts_with("Slack didn't say the draft was made"));
        // A refusal that carries a draft's field or the conversation's link
        // all the same is still a refusal.
        for said in [
            r#"{"ok":false,"error":"failed_to_create_draft","draft_id":null}"#,
            r#"{"ok":false,"error":"missing_scope","draft_id":"Dr1"}"#,
            r#"{"error":"attached_draft_exists","channel_link":"https://acme.slack.com/archives/C1"}"#,
            r#"{"draft_id":null}"#,
            r#"{"draft_id":""}"#,
            "draft_id: null",
            "ok: false\nerror: missing_scope\nchannel_link: https://acme.slack.com/archives/C1",
            "Error=missing_scope draft_id=Dr1",
            r#"{"result":{"ok":false,"error":"missing_scope","draft_id":"Dr1"}}"#,
            r#"{"result":"{\"ok\":false,\"error\":\"missing_scope\"}","channel_link":"https://acme.slack.com/archives/C1"}"#,
        ] {
            let slack = Answering::new(Ok(said));
            assert!(
                crate::util::block_on(through(&slack, &r, "hi", Way::Draft)).is_err(),
                "{said}"
            );
        }
        // A draft's ID alone, as JSON or in words, is a draft made.
        for said in [
            r#"{"draft_id":"Dr1"}"#,
            "Draft created. draft_id: Dr1",
            r#"{"result":{"ok":true,"draft_id":"Dr1"}}"#,
        ] {
            let slack = Answering::new(Ok(said));
            assert_eq!(
                crate::util::block_on(through(&slack, &r, "hi", Way::Draft)),
                Ok(Delivered::Drafted(None)),
                "{said}"
            );
        }
        assert_eq!(Way::of(Some(&json!("now"))), Way::Now);
        assert_eq!(Way::of(Some(&json!("draft"))), Way::Draft);
        assert_eq!(Way::of(None), Way::Draft);
    }

    /// A connector failing as `not_connected` says.
    struct Failing(bool);

    impl Connector for Failing {
        fn call(
            &self,
            _tool: &str,
            _input: Value,
            _timeout: Option<Duration>,
        ) -> impl std::future::Future<Output = Result<String, crate::connector::ConnectorError>> + Send
        {
            let err = crate::connector::ConnectorError {
                message: "it failed".into(),
                not_connected: self.0,
            };
            async move { Err(err) }
        }
    }

    #[test]
    fn a_failure_says_whether_it_may_have_gone_all_the_same() {
        let r = replies_of(&item("dm", None, false)).remove(0);
        let down = crate::util::block_on(send(&Failing(true), &r, "hi")).unwrap_err();
        assert!(down.starts_with("Couldn't send it"), "{down}");
        let unsure = crate::util::block_on(send(&Failing(false), &r, "hi")).unwrap_err();
        assert!(
            unsure.contains("Look in Slack before sending it again"),
            "{unsure}"
        );
    }

    #[cfg(feature = "net")]
    #[test]
    fn with_your_token_a_reply_is_posted_as_you_and_a_refusal_goes_through_the_connector() {
        use crate::fake_http::{Fake, Reply as Answer, Service};
        let posted = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let refusal = std::sync::Arc::new(std::sync::Mutex::new(None::<Value>));
        let fake = {
            let (posted, refusal) = (posted.clone(), refusal.clone());
            Fake::start(
                Service::Slack {
                    token: "xoxp-test".into(),
                },
                move |request| {
                    if request.path() == "/api/elsewhere" {
                        posted.lock().unwrap().push(json!("followed"));
                        return Some(Answer::json(200, json!({ "ok": true })));
                    }
                    if request.path() != "/api/chat.postMessage" {
                        return None;
                    }
                    if request.text().contains("redirect") {
                        let mut moved = Answer::json(307, json!({}));
                        moved
                            .headers
                            .push(("Location".into(), "/api/elsewhere".into()));
                        return Some(moved);
                    }
                    if request.text().contains("gateway") {
                        return Some(Answer::bytes(502, "text/html", "<html>Bad gateway</html>"));
                    }
                    posted.lock().unwrap().push(request.json());
                    let body = refusal.lock().unwrap().clone().unwrap_or_else(
                        || json!({ "ok": true, "channel": "C1", "ts": "1700000500.000600" }),
                    );
                    Some(Answer::json(200, body))
                },
            )
        };
        let client = || {
            Some(Ok(Client::new(
                format!("{}/api/", fake.url),
                "xoxp-test".into(),
            )))
        };
        let replies = replies_of(&item("mention", Some("1700000000.000100"), true));
        let draft = r#"{"channel_link":"https://acme.slack.com/archives/C1","draft_id":"Dr1"}"#;

        // Posted to the thread as typed, the connector not asked, whatever
        // the setting says.
        let slack = Answering::new(Ok(draft));
        let sent =
            crate::util::block_on(deliver(&slack, client(), &replies[0], "On it", Way::Draft));
        assert_eq!(
            sent,
            Delivery {
                result: Ok(Delivered::Sent(Some("1700000500.000600".into()))),
                token_refused: None,
            }
        );
        assert!(
            slack.1.lock().unwrap().is_empty(),
            "the connector isn't asked"
        );
        assert_eq!(
            posted.lock().unwrap().clone(),
            [json!({ "channel": "C1", "text": "On it", "thread_ts": "1700000000.000100" })]
        );

        // Slack refusing the token: the setting's draft through the
        // connector, saying why.
        for (refused, says) in [
            (
                json!({ "ok": false, "error": "missing_scope", "needed": "chat:write" }),
                "lacks the chat:write scope",
            ),
            (
                json!({ "ok": false, "error": "not_allowed_token_type" }),
                "chat.postMessage: not_allowed_token_type",
            ),
        ] {
            *refusal.lock().unwrap() = Some(refused);
            let slack = Answering::new(Ok(draft));
            let fell =
                crate::util::block_on(deliver(&slack, client(), &replies[1], "On it", Way::Draft));
            assert!(matches!(fell.result, Ok(Delivered::Drafted(_))), "{fell:?}");
            let why = fell.token_refused.unwrap();
            assert!(why.contains(says), "{why}");
            assert!(token_unused(&why).starts_with("Your Slack sign-in wasn't used ("));
            let asked = slack.1.lock().unwrap().clone();
            assert_eq!(asked.len(), 1);
            assert_eq!(
                (asked[0].0.as_str(), &asked[0].1),
                (
                    DRAFT_TOOL,
                    &json!({ "channel_id": "C1", "message": "On it" })
                )
            );
        }

        // A token that couldn't be read: the same, with nothing posted.
        let before = posted.lock().unwrap().len();
        let slack = Answering::new(Ok(
            "Message sent: https://x.slack.com/archives/C1/p1700000300000400",
        ));
        let fell = crate::util::block_on(deliver(
            &slack,
            Some(Err("your Slack sign-in isn't stored any more".into())),
            &replies[1],
            "On it",
            Way::Now,
        ));
        assert_eq!(
            fell.result,
            Ok(Delivered::Sent(Some("1700000300.000400".into())))
        );
        assert!(fell.token_refused.is_some());
        assert_eq!(posted.lock().unwrap().len(), before);
        assert_eq!(slack.1.lock().unwrap()[0].0, TOOL);

        // An error after which Slack may have posted it: nothing else tried.
        *refusal.lock().unwrap() = Some(json!({ "ok": false }));
        let slack = Answering::new(Ok(draft));
        let unsure =
            crate::util::block_on(deliver(&slack, client(), &replies[1], "On it", Way::Now));
        assert_eq!(unsure.token_refused, None);
        assert!(unsure.result.unwrap_err().why.contains("Look in Slack"));
        assert!(slack.1.lock().unwrap().is_empty());
        let before = posted.lock().unwrap().len();

        // A bot token in the user token's place: never posted with.
        let bot = Some(Ok(Client::new(
            format!("{}/api/", fake.url),
            "xoxb-bot".into(),
        )));
        let slack = Answering::new(Ok(draft));
        let fell = crate::util::block_on(deliver(&slack, bot, &replies[1], "On it", Way::Draft));
        assert!(fell.token_refused.unwrap().contains("isn't a user token"));
        assert!(matches!(fell.result, Ok(Delivered::Drafted(_))));
        assert_eq!(posted.lock().unwrap().len(), before);

        // An answer that isn't Slack's (a gateway's page): it may have gone,
        // so nothing else is tried.
        let slack = Answering::new(Ok(draft));
        let unsure =
            crate::util::block_on(deliver(&slack, client(), &replies[1], "gateway", Way::Now));
        assert_eq!(unsure.token_refused, None);
        assert!(unsure.result.unwrap_err().why.contains("Look in Slack"));
        assert!(slack.1.lock().unwrap().is_empty());

        // A redirect: not followed, and nothing else tried.
        let before = posted.lock().unwrap().len();
        let slack = Answering::new(Ok(draft));
        let moved =
            crate::util::block_on(deliver(&slack, client(), &replies[1], "redirect", Way::Now));
        assert!(moved.result.unwrap_err().why.contains("Look in Slack"));
        assert_eq!(
            posted.lock().unwrap().len(),
            before,
            "the redirect isn't followed"
        );
        assert!(slack.1.lock().unwrap().is_empty());

        // No answer from Slack: it may have gone, so nothing else is tried.
        let gone = || {
            Some(Ok(Client::new(
                "http://127.0.0.1:9/api/".into(),
                "xoxp-test".into(),
            )))
        };
        let slack = Answering::new(Ok(draft));
        let unsure =
            crate::util::block_on(deliver(&slack, gone(), &replies[1], "On it", Way::Draft));
        assert_eq!(unsure.token_refused, None);
        let why = unsure.result.unwrap_err().why;
        assert!(
            why.contains("Look in Slack before sending it again"),
            "{why}"
        );
        assert!(slack.1.lock().unwrap().is_empty());
    }
    fn ada() -> Mention {
        Mention {
            name: "Ada".into(),
            id: "U1".into(),
        }
    }

    #[test]
    fn a_mention_stands_whole_and_leaves_as_slacks_mention_of_them() {
        let both = [
            ada(),
            Mention {
                name: "Ada L".into(),
                id: "U9".into(),
            },
        ];
        assert_eq!(
            slack_text("@Ada, @Ada L and @Adam <3 & me@Ada", &both, false),
            "<@U1>, <@U9> and @Adam <3 & me@Ada",
            "the longest name first; a longer word or one inside a word is text"
        );
        assert_eq!(
            slack_text("@Ada <3 & more", &[ada()], true),
            "<@U1> &lt;3 &amp; more",
            "the rest escaped for the Web API, the mention not"
        );
        assert_eq!(
            slack_text("@Ada", &[], false),
            "@Ada",
            "a name typed by hand"
        );
        assert_eq!(
            mention_spans("hi @Ada\n@Ada", &[ada()]),
            [(3..7, 0), (8..12, 0)]
        );
    }

    #[cfg(feature = "net")]
    #[test]
    fn a_reply_with_a_mention_sends_slacks_mention_each_way_it_leaves() {
        use crate::fake_http::{Fake, Reply as Answer, Service};
        let posted = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let fake = {
            let posted = posted.clone();
            Fake::start(
                Service::Slack {
                    token: "xoxp-test".into(),
                },
                move |request| {
                    posted.lock().unwrap().push(request.json());
                    Some(Answer::json(
                        200,
                        json!({ "ok": true, "channel": "C1", "ts": "1700000500.000600" }),
                    ))
                },
            )
        };
        let client = Some(Ok(Client::new(
            format!("{}/api/", fake.url),
            "xoxp-test".into(),
        )));
        let replies = replies_of(&item("dm", None, false));
        let typed = "@Ada can you look? <3";
        let mentions = [ada()];

        // Through your own token.
        let slack = Answering::new(Err("not asked"));
        let sent = crate::util::block_on(deliver_with(
            &slack,
            client,
            &replies[0],
            typed,
            &mentions,
            Way::Draft,
        ));
        assert!(matches!(sent.result, Ok(Delivered::Sent(_))), "{sent:?}");
        assert_eq!(
            posted.lock().unwrap()[0]["text"],
            json!("<@U1> can you look? &lt;3")
        );

        // As a draft, and sent at once, through the connector.
        let draft = r#"{"channel_link":"https://acme.slack.com/archives/D1","draft_id":"Dr1"}"#;
        for (way, tool) in [(Way::Draft, DRAFT_TOOL), (Way::Now, TOOL)] {
            let slack = Answering::new(Ok(draft));
            crate::util::block_on(deliver_with(
                &slack,
                None,
                &replies[0],
                typed,
                &mentions,
                way,
            ));
            let asked = slack.1.lock().unwrap().clone();
            assert_eq!(asked[0].0, tool);
            assert_eq!(asked[0].1["message"], json!("<@U1> can you look? <3"));
        }
    }
}

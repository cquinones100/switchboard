//! The Slack view's reads through your own token rather than Claude's
//! connector: the look's search, a thread, a thread's files and the search
//! view's Slack results, each a request to Slack's Web API instead of a
//! headless Haiku call. New with the Rust version, with no tmux-version file
//! behind it.
//!
//! It uses the sign-in `switchboard setup slack-user` stores
//! (`slack_user`), read only in the tasks that send it, never on the
//! server's task, and only while Settings' `slack_token_reads` is on
//! (`client`). Each read gives back what the connector's reader gives
//! (`slack_look::Found`, `slack_thread::Thread`, a file's bytes), so the
//! view doesn't know which way it was read. A read that fails (the token
//! gone or refused, a scope missing, the rate limit spent, Slack out of
//! reach) is read through the connector instead, and why is kept in
//! `slack-token.json` in the state directory (`failed`), which the view says
//! under its header until a read through the token works again (`worked`):
//! a file's part apart, since a picture needs the `files:read` scope the
//! rest doesn't.
//!
//! A reply from the view is sent through the same token with
//! `chat.postMessage` (`post`), whatever `slack_token_reads` says, since
//! that setting is about reads.
//!
//! People's names come from `users.info`, kept for the server's life, as
//! the connector answers with them. The reply box's list of people for @
//! (board 225) comes from `users.list`, read through the same token whatever
//! `slack_token_reads` says, as a reply's post is, and kept a day in
//! `slack-people.json` in the cache (`people`).

use crate::settings::Key;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::slack_look::{Found, plain};
use super::slack_thread::{Reacted, Said, SlackFile, Thread};
use super::slack_user::{self, Client, api, api_answer};
use crate::net::{self, Audit};
use crate::{settings, util};

/// How many results a page of the look's search holds (Slack's most).
pub const SEARCH_PAGE: u32 = 100;
/// How many messages a page of a thread holds, and how many pages are read.
const THREAD_PAGE: u32 = 200;
const THREAD_PAGES: usize = 25;
/// How long the token read from the Keychain is used before it is read
/// again, so one stored anew is taken up.
const TOKEN_KEPT: Duration = Duration::from_secs(15 * 60);
/// How long a file may take to arrive.
const FILE_TIMEOUT: Duration = Duration::from_secs(60);

/// The token's client, while Settings' `slack_token_reads` is on and there
/// is a sign-in: `None` reads through the connector as before, `Some(Err)`
/// says why the stored token couldn't be read. Asks the Keychain, so never
/// on the server's task.
///
/// The token is read once a sign-in and kept `TOKEN_KEPT` while
/// `slack-user.json` is unchanged, so a look a minute doesn't start a
/// process each time to ask the Keychain.
pub async fn client(state: &Path) -> Option<Result<Client, String>> {
    type Kept = (Option<std::time::SystemTime>, std::time::Instant, Client);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    if !settings::is_on(Key::SLACK_TOKEN_READS) || slack_user::signed_in(state).is_none() {
        return None;
    }
    let stamp = std::fs::metadata(slack_user::sign_in_file(state))
        .and_then(|m| m.modified())
        .ok();
    if let Some((at, read, client)) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && *at == stamp
        && read.elapsed() < TOKEN_KEPT
    {
        return Some(Ok(client.clone()));
    }
    let client = slack_user::stored().await;
    if let Ok(c) = &client {
        *KEPT.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((stamp, std::time::Instant::now(), c.clone()));
    }
    Some(client)
}

/// `client`'s answer as a client to read with: a token that couldn't be
/// read is said (`failed`) and read through the connector instead.
pub fn usable(state: &Path, token: Option<Result<Client, String>>) -> Option<Client> {
    match token? {
        Ok(client) => {
            worked(state, Part::Token);
            Some(client)
        }
        Err(why) => {
            failed(state, Part::Token, &why);
            None
        }
    }
}

/// Lets go of what was said of threads no longer kept (`threads`, by
/// key) and of files no kept thread holds (`files`, by ID), which nothing
/// will read again to clear it, so the file stays as small as the view.
pub fn forget_gone(
    state: &Path,
    threads: &std::collections::HashSet<String>,
    files: &std::collections::HashSet<String>,
) {
    change_note(state, |kept| {
        for (part, keys) in [(Part::Threads, threads), (Part::Files, files)] {
            let now_empty = kept
                .get_mut(part.key())
                .and_then(Value::as_object_mut)
                .map(|each| {
                    each.retain(|k, _| keys.contains(k));
                    each.is_empty()
                });
            if now_empty == Some(true) {
                kept.remove(part.key());
            }
        }
    });
}

/// Which read failed: the messages (the look, a thread, the search) or a
/// file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The stored token, read from the Keychain.
    Token,
    /// The server's look, apart from the rest, since whether it works says
    /// whether the connector is still needed in the background.
    Look,
    Threads,
    Search,
    Files,
    /// Whether the sign-in can read reactions (`reactions:read`), which
    /// the live feed's `reaction_added` needs (`reactions_readable`).
    Reactions,
}

impl Part {
    fn key(self) -> &'static str {
        match self {
            Part::Token => "token",
            Part::Look => "look",
            Part::Threads => "threads",
            Part::Search => "search",
            Part::Files => "files",
            Part::Reactions => "reactions",
        }
    }
}

fn note_file(state: &Path) -> PathBuf {
    state.join("slack-token.json")
}

/// Keeps why a read through the token failed, so the view says it.
pub fn failed(state: &Path, part: Part, why: &str) {
    change_note(state, |kept| {
        kept.insert(part.key().into(), json!(why));
    });
}

/// A thread (by its key) or a file (by its ID) couldn't be read through
/// the token: kept apart from the others of its part, so one that reads
/// can't clear it.
pub fn one_failed(state: &Path, part: Part, key: &str, why: &str) {
    change_note(state, |kept| {
        let each = kept.entry(part.key()).or_insert_with(|| json!({}));
        if !each.is_object() {
            *each = json!({});
        }
        each[key] = json!(why);
    });
}

/// Whether a failure is Slack saying the token lacks a scope, in the words
/// `slack_user::api` says it, which a file's name can't hold.
pub fn needs_scope(why: &str) -> bool {
    why.starts_with("your Slack sign-in lacks the ")
}

/// Whether what was said of one thread or file is a scope it lacks.
pub fn one_needs_scope(state: &Path, part: Part, key: &str) -> bool {
    util::read_json_object(note_file(state))
        .get(part.key())
        .and_then(|each| each.get(key))
        .and_then(Value::as_str)
        .is_some_and(needs_scope)
}

/// Whether a thread's last token read hit Slack's rate limit.
pub fn one_says_rate_limit(state: &Path, key: &str) -> bool {
    util::read_json_object(note_file(state))
        .get(Part::Threads.key())
        .and_then(|each| each.get(key))
        .and_then(Value::as_str)
        .is_some_and(|why| why.starts_with(slack_user::RATE_LIMIT))
}

/// A thread (by its key) or a file (by its ID) was read through the token.
pub fn one_worked(state: &Path, part: Part, key: &str) {
    change_note(state, |kept| {
        let now_empty = kept
            .get_mut(part.key())
            .and_then(Value::as_object_mut)
            .map(|each| {
                each.remove(key);
                each.is_empty()
            });
        if now_empty != Some(false) {
            kept.remove(part.key());
        }
    });
}

/// A read through the token worked: what was said of its part goes.
pub fn worked(state: &Path, part: Part) {
    change_note(state, |kept| {
        kept.remove(part.key());
        if part == Part::Look {
            kept.remove(LOOK_UNTIL);
        }
    });
}

/// Where the time Slack asked the look to wait until is kept.
const LOOK_UNTIL: &str = "look_until";

/// The look's read was refused for Slack's rate limit, which asked it to
/// wait until `until`, kept from when Slack answered.
pub fn look_waits_until(state: &Path, until: i64) {
    change_note(state, |kept| {
        kept.insert(LOOK_UNTIL.into(), json!(until));
    });
}

fn change_note(state: &Path, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let file = note_file(state);
    let mut kept = util::read_json_object(&file);
    let before = kept.clone();
    change(&mut kept);
    if kept == before {
        return;
    }
    if kept.is_empty() {
        let _ = std::fs::remove_file(&file);
    } else if std::fs::create_dir_all(state).is_ok() {
        let _ = util::write_atomic(&file, util::json_compact(&Value::Object(kept)));
    }
}

/// Whether the look reads through the token now: it hasn't failed since
/// it last worked.
pub fn look_works(state: &Path) -> bool {
    let kept = util::read_json_object(note_file(state));
    !kept.contains_key(Part::Look.key()) && !kept.contains_key(Part::Token.key())
}

/// When Slack asked the look to wait until, while its last read through
/// the token was refused for Slack's rate limit; `None` otherwise. A small
/// file, read off the server's task as the look ends.
pub fn look_slowed(state: &Path) -> Option<i64> {
    let kept = util::read_json_object(note_file(state));
    let refused = kept
        .get(Part::Look.key())
        .and_then(Value::as_str)
        .is_some_and(|why| why.starts_with(slack_user::RATE_LIMIT));
    kept.get(LOOK_UNTIL)
        .and_then(Value::as_i64)
        .filter(|_| refused)
}

/// What the view says under its header while a read through the token
/// fails, from a small file; `None` while none does.
/// `threads` is whether threads and pictures are read at all (Settings'
/// `slack_threads`), `look` whether the server looks itself
/// (`slack_background`) and `search` whether search everything asks Slack
/// (`search_slack`): off, nothing is said of theirs.
pub fn note(state: &Path, threads: bool, look: bool, search: bool) -> Option<String> {
    note_of(state, threads, look, search, false)
}

/// `note`, leaving out the look's own rate limit, which the view says as
/// Slack asking the look to slow down, so another read's reason still shows.
pub fn note_while_slowed(state: &Path, threads: bool, look: bool, search: bool) -> Option<String> {
    note_of(state, threads, look, search, true)
}

fn note_of(state: &Path, threads: bool, look: bool, search: bool, slowed: bool) -> Option<String> {
    let kept = util::read_json_object(note_file(state));
    let said = |k: &str| match kept.get(k) {
        Some(Value::String(why))
            if slowed && k == Part::Look.key() && why.starts_with(slack_user::RATE_LIMIT) =>
        {
            None
        }
        Some(Value::String(why)) => Some(why.clone()),
        // Each thread's or file's: a missing scope first, as what it needs
        // is said in a word, else any one of them.
        Some(Value::Object(by_key)) => {
            let all: Vec<&str> = by_key.values().filter_map(Value::as_str).collect();
            all.iter()
                .find(|why| needs_scope(why))
                .or(all.first())
                .map(|why| why.to_string())
        }
        _ => None,
    };
    let mut out = Vec::new();
    // A missing scope first, as what it needs is said in a word.
    let reads: Vec<String> = ["token", "look", "threads", "search"]
        .iter()
        .filter(|k| threads || **k != "threads")
        .filter(|k| look || **k != "look")
        .filter(|k| search || **k != "search")
        .filter_map(|k| said(k))
        .collect();
    if let Some(why) = reads.iter().find(|why| needs_scope(why)).or(reads.first()) {
        out.push(format!("Slack read through the connector: {why}"));
    }
    if let Some(why) = said("files").filter(|_| threads) {
        out.push(if needs_scope(&why) && why.contains("files:read") {
            format!(
                "Add files:read to your Slack app for pictures, then run {}",
                slack_user::SETUP
            )
        } else {
            format!("Pictures through the connector: {why}")
        });
    }
    // Only a scope missing is said of reactions: what else fails there is
    // the live feed's, which says so itself.
    let reactions_wanted =
        settings::is_on(Key::SLACK_REACTIONS) && settings::is_on(Key::SLACK_LIVE);
    if let Some(why) = said(Part::Reactions.key()).filter(|_| reactions_wanted)
        && needs_scope(&why)
    {
        out.push(format!(
            "Add reactions:read to your Slack app for reaction notifications, then run {}",
            slack_user::SETUP
        ));
    }
    // What needs a scope first, whichever read it was, so the one line
    // drawn says what to add.
    out.sort_by_key(|said| {
        !(said.contains("your Slack sign-in lacks the ") || said.starts_with("Add "))
    });
    (!out.is_empty()).then(|| out.join(" · "))
}

/// Your first name, display name and full name, as `users.info` gives
/// them for `user`, your sign-in, for the look's mentions by name
/// (`slack_look::names_mention`). The outer error is a call that never got
/// Slack's answer, the inner one Slack refusing it (`api_answer`).
pub async fn own_names(
    client: &Client,
    user: &str,
    source: &str,
) -> Result<Result<Vec<String>, String>, String> {
    let said = match api_answer(
        client,
        true,
        "users.info",
        &json!({ "user": user }),
        source,
        false,
    )
    .await?
    {
        Ok(said) => said,
        Err(refused) => return Ok(Err(refused)),
    };
    Ok(Ok([
        "/user/profile/first_name",
        "/user/profile/display_name",
        "/user/real_name",
    ]
    .iter()
    .filter_map(|p| said.pointer(p).and_then(Value::as_str))
    .map(|name| name.trim().to_string())
    .filter(|name| !name.is_empty())
    .collect()))
}

/// What a person is called, and their handle, by member ID, as
/// `users.info` said, for the server's life. Slack refusing the token or a
/// scope (`users:read`), or out of reach, fails the read, so it goes
/// through the connector and says why; a person Slack doesn't know is
/// named by their ID.
pub(super) async fn person(
    client: &Client,
    user: &str,
    source: &str,
) -> Result<(String, String), String> {
    static KNOWN: LazyLock<Mutex<HashMap<String, (String, String)>>> =
        LazyLock::new(Mutex::default);
    let key = format!("{}:{user}", client.base);
    if let Some(known) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(known.clone());
    }
    if !super::slack::is_channel(user) {
        return Ok((user.to_string(), String::new()));
    }
    let said = match api(client, true, "users.info", &json!({ "user": user }), source).await {
        Ok(said) => said,
        // Slack saying it has no such person to show, not kept, so the next
        // read asks again.
        Err(why)
            if why == "users.info: user_not_found" || why == "users.info: user_not_visible" =>
        {
            return Ok((user.to_string(), String::new()));
        }
        Err(why) => return Err(why),
    };
    let text = |p: &str| {
        said.pointer(p)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let handle = text("/user/name").unwrap_or_default();
    let name = text("/user/profile/display_name")
        .or_else(|| text("/user/real_name"))
        .or_else(|| (!handle.is_empty()).then(|| handle.clone()))
        .unwrap_or_else(|| user.to_string());
    let known = (name, handle);
    KNOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, known.clone());
    Ok(known)
}

/// A message's text with each bare mention (`<@U1>`, as the Web API writes
/// one) given its person's name (`<@U1|ada>`, as the connector writes one),
/// so it reads as a name and still says whom it mentions.
async fn labeled(client: &Client, text: &str, source: &str) -> Result<String, String> {
    static BARE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"<@([UW][A-Z0-9]+)>").unwrap());
    let mut out = String::new();
    let mut last = 0;
    for c in BARE.captures_iter(text) {
        let whole = c.get(0).expect("a match");
        let name = person(client, &c[1], source).await?.0;
        out.push_str(&text[last..whole.start()]);
        out.push_str(&format!("<@{}|{}>", &c[1], name.replace(['>', '|'], "")));
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// A group DM's people but you, by handle, from its name
/// (`mpdm-ada--bo--cy-1`: the handles of everyone in it).
fn group_people(name: &str, my_handle: &str) -> Vec<(String, String)> {
    let handles = name
        .strip_prefix("mpdm-")
        .and_then(|n| n.rsplit_once('-'))
        .map_or(name, |(n, _)| n);
    handles
        .split("--")
        .filter(|h| !h.is_empty() && *h != my_handle)
        .map(|h| (h.to_string(), String::new()))
        .collect()
}

/// A channel's name (a group DM's `mpdm-…` one, a DM's the other person's
/// member ID, as a search names it), as `conversations.info` said, for the server's life; one Slack doesn't show is named by its ID.
pub(super) async fn conversation(
    client: &Client,
    channel: &str,
    source: &str,
) -> Result<String, String> {
    static KNOWN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
    let key = format!("{}:{channel}", client.base);
    if let Some(known) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(known.clone());
    }
    let said = match api(
        client,
        true,
        "conversations.info",
        &json!({ "channel": channel }),
        source,
    )
    .await
    {
        Ok(said) => said,
        Err(why) if why == "conversations.info: channel_not_found" => {
            return Ok(channel.to_string());
        }
        Err(why) => return Err(why),
    };
    let name = said
        .pointer("/channel/name")
        .or_else(|| said.pointer("/channel/user"))
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or(channel)
        .to_string();
    KNOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, name.clone());
    Ok(name)
}

/// A message's link in the workspace at `url` (`https://<name>.slack.com/`),
/// as Slack writes a permalink: a reply's names its thread.
pub(super) fn permalink(
    url: &str,
    channel: &str,
    ts: &str,
    thread: Option<&str>,
) -> Option<String> {
    if !url.starts_with("https://") {
        return None;
    }
    let base = url.trim_end_matches('/');
    let mut link = format!("{base}/archives/{channel}/p{}", ts.replace('.', ""));
    if let Some(t) = thread.filter(|t| *t != ts) {
        link.push_str(&format!("?thread_ts={t}&cid={channel}"));
    }
    Some(link)
}

/// A `message` event taken over Socket Mode (`slack_live`), as a search
/// result reads (`found_of`), for `who`, the sign-in it came for: `None`
/// for one the view has no use for (an edit, a deletion, a channel joined).
pub async fn found_of_event(
    client: &Client,
    event: &Value,
    who: &slack_user::SignIn,
    source: &str,
) -> Result<Option<Found>, String> {
    let text = |k: &str| event.get(k).and_then(Value::as_str).unwrap_or("");
    let posted = matches!(
        text("subtype"),
        "" | "thread_broadcast" | "file_share" | "bot_message" | "me_message"
    );
    let (channel, ts, user) = (text("channel"), text("ts"), text("user"));
    if text("type") != "message"
        || !posted
        || !super::slack::is_channel(channel)
        || !super::slack::is_ts(ts)
        || !super::slack::is_channel(&who.user)
    {
        return Ok(None);
    }
    let thread = Some(text("thread_ts"))
        .filter(|t| super::slack::is_ts(t))
        .map(str::to_string);
    // Yours: but in a DM, outside its threads, which lists it, the look keeps
    // only where it was, so no names are asked for. Named as a channel is,
    // so a private channel's `G` ID isn't taken for a group DM's.
    let listed =
        matches!(text("channel_type"), "im" | "mpim") && thread.as_deref().is_none_or(|t| t == ts);
    if user == who.user && !listed {
        return Ok(Some(Found {
            channel: channel.to_string(),
            r#where: format!("#{channel}"),
            user: user.to_string(),
            ts: ts.to_string(),
            thread,
            ..Found::default()
        }));
    }
    let bot = !text("bot_id").is_empty() || text("subtype") == "bot_message";
    let from = if user.is_empty() {
        text("username").to_string()
    } else {
        person(client, user, source).await?.0
    };
    let (r#where, participants) = match text("channel_type") {
        "im" if user.is_empty() => ("DM".to_string(), Vec::new()),
        // Your own names the other person only through the conversation.
        "im" if user == who.user => {
            let other = match conversation(client, channel, source).await {
                Ok(id) if id != channel => {
                    let name = person(client, &id, source).await?.0;
                    vec![(name, id)]
                }
                Ok(_) => Vec::new(),
                // Without im:read it is still taken, its DM's name left to
                // the next look.
                Err(why) if needs_scope(&why) => Vec::new(),
                Err(why) => return Err(why),
            };
            ("DM".to_string(), other)
        }
        "im" => ("DM".to_string(), vec![(from.clone(), user.to_string())]),
        "mpim" => {
            let name = match conversation(client, channel, source).await {
                Err(why) if user == who.user && needs_scope(&why) => String::new(),
                said => said?,
            };
            let my_handle = person(client, &who.user, source).await?.1;
            ("Group DM".to_string(), group_people(&name, &my_handle))
        }
        _ => (
            format!("#{}", conversation(client, channel, source).await?),
            Vec::new(),
        ),
    };
    Ok(Some(Found {
        channel: channel.to_string(),
        r#where,
        user: user.to_string(),
        from,
        bot,
        participants,
        ts: ts.to_string(),
        link: permalink(&who.url, channel, ts, thread.as_deref()),
        thread,
        text: labeled(client, text("text").trim(), source).await?,
        files: file_names(event),
        ..Found::default()
    }))
}

/// The names of the files a message shares (its `files`), a file with no
/// name going by its title.
fn file_names(m: &Value) -> Vec<String> {
    m.get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| {
            ["name", "title"]
                .iter()
                .filter_map(|k| f.get(k).and_then(Value::as_str))
                .map(str::trim)
                .find(|n| !n.is_empty())
                .map(str::to_string)
        })
        .collect()
}

/// A `reaction_added` event taken over Socket Mode (`slack_live`), as an
/// item for the Slack view (`slack::add`): someone else's reaction to a
/// message of yours, the message read (`conversations.history`, else
/// `conversations.replies` for a reply in a thread) for its words, place
/// and thread. `None` for any other reaction: to someone else's message,
/// your own, or on a file.
pub async fn reaction_of_event(
    client: &Client,
    event: &Value,
    who: &slack_user::SignIn,
    source: &str,
) -> Result<Option<Value>, String> {
    let text = |p: &str| event.pointer(p).and_then(Value::as_str).unwrap_or("");
    let (channel, ts) = (text("/item/channel"), text("/item/ts"));
    let (user, name, at) = (text("/user"), text("/reaction"), text("/event_ts"));
    if text("/type") != "reaction_added"
        || text("/item/type") != "message"
        || text("/item_user") != who.user
        || user == who.user
        || !super::slack::is_channel(&who.user)
        || !super::slack::is_channel(user)
        || !super::slack::is_channel(channel)
        || !super::slack::is_ts(ts)
        || !super::slack::is_ts(at)
        || name.is_empty()
    {
        return Ok(None);
    }
    let Some(message) = reacted_to(client, channel, ts, source).await? else {
        return Ok(None);
    };
    let said = |k: &str| message.get(k).and_then(Value::as_str).unwrap_or("");
    // Slack's word for whose it is: a message edited or shared since may
    // say so.
    if !said("user").is_empty() && said("user") != who.user {
        return Ok(None);
    }
    let thread = Some(said("thread_ts"))
        .filter(|t| super::slack::is_ts(t))
        .map(str::to_string);
    let from = person(client, user, source).await?.0;
    // A DM's ID starts with D; a group DM is named `mpdm-…`.
    let (kind, place) = if channel.starts_with('D') {
        ("dm", from.clone())
    } else {
        let named = conversation(client, channel, source).await?;
        if named.starts_with("mpdm-") {
            let my_handle = person(client, &who.user, source).await?.1;
            let people: Vec<String> = group_people(&named, &my_handle)
                .into_iter()
                .map(|(h, _)| h)
                .collect();
            ("dm", people.join(", "))
        } else if thread.as_deref().is_some_and(|t| t != ts) {
            ("thread", format!("#{named}"))
        } else {
            ("channel", format!("#{named}"))
        }
    };
    let raw = labeled(client, said("text").trim(), source).await?;
    let mut item = json!({
        "kind": kind,
        "channel": channel,
        "where": place,
        "user": who.user,
        "from": "You",
        "text": plain(&raw),
        "ts": ts,
        // Its thread, or the message itself, so the thread beside the list
        // reads the message the reaction is on.
        "thread": thread.as_deref().unwrap_or(ts),
        "reaction": { "name": name, "user": user, "from": from, "at": at },
    });
    if let Some(link) = permalink(&who.url, channel, ts, thread.as_deref()) {
        item["link"] = json!(link);
    }
    let links = super::slack_look::linked(&raw);
    if !links.is_empty() {
        item["links"] = json!(links);
    }
    Ok(Some(item))
}

/// The one message at `ts` in `channel`: from the conversation's history,
/// else, a reply in a thread being in none, from its thread. `None` when
/// Slack has no such message to show.
async fn reacted_to(
    client: &Client,
    channel: &str,
    ts: &str,
    source: &str,
) -> Result<Option<Value>, String> {
    let at = |said: &Value| {
        said.get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|m| m.get("ts").and_then(Value::as_str) == Some(ts))
            .cloned()
    };
    let gone = |why: &str, method: &str| {
        why == format!("{method}: channel_not_found")
            || why == format!("{method}: thread_not_found")
            || why == format!("{method}: message_not_found")
    };
    let params =
        json!({ "channel": channel, "latest": ts, "oldest": ts, "inclusive": true, "limit": 1 });
    match api(client, true, "conversations.history", &params, source).await {
        Ok(said) => {
            if let Some(m) = at(&said) {
                return Ok(Some(m));
            }
        }
        Err(why) if gone(&why, "conversations.history") => return Ok(None),
        Err(why) => return Err(why),
    }
    // Given a reply, Slack answers with its thread's first message ahead
    // of it, so the reply is asked for by its time too, the two together.
    let params = json!({
        "channel": channel, "ts": ts, "latest": ts, "oldest": ts, "inclusive": true, "limit": 2,
    });
    match api(client, true, "conversations.replies", &params, source).await {
        Ok(said) => Ok(at(&said)),
        Err(why) if gone(&why, "conversations.replies") => Ok(None),
        Err(why) => Err(why),
    }
}

/// Whether the sign-in can read reactions, asked once a live connection is
/// up (`reactions.list`, one item): kept as the `Reactions` part's, so the
/// view says to add `reactions:read` while it lacks it.
pub async fn reactions_readable(state: &Path, client: &Client, source: &str) {
    let params = json!({ "limit": 1 });
    match api(client, true, "reactions.list", &params, source).await {
        Ok(_) => worked(state, Part::Reactions),
        Err(why) if needs_scope(&why) => failed(state, Part::Reactions, &why),
        // Anything else says nothing of the scope.
        Err(_) => {}
    }
}

/// A message's thread, from its permalink's `thread_ts`.
fn thread_of(link: &str) -> Option<String> {
    let query = link.split_once('?')?.1;
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == "thread_ts" && super::slack::is_ts(v)).then(|| v.to_string())
    })
}

/// How a search reads: `count` results a page, at most `pages` pages,
/// back to when (`back_to`, seconds), and whether with the messages around
/// each (`context`).
#[derive(Clone, Copy, Debug)]
pub struct How {
    pub count: u32,
    pub pages: usize,
    pub back_to: Option<f64>,
    pub context: bool,
}

/// Slack's search (`search.messages`) for `query`, newest first, up to
/// `pages` pages of `count`, each result as the connector's reader gives it: where it
/// is (`#channel`, `DM` or `Group DM`, with a DM's people), who wrote it,
/// its thread and permalink, and, with `context`, the messages Slack gives
/// around it. `me`
/// is left out of a group DM's people. With `back_to` (seconds), the
/// pages are read until one reaches a message older than it, the window
/// a look needs, and the pages running out first fails the read, since what
/// is left would be missed.
pub async fn search(
    client: &Client,
    query: &str,
    me: &str,
    how: How,
    source: &str,
) -> Result<Vec<Found>, String> {
    let How {
        count,
        pages,
        back_to,
        context,
    } = how;
    let my_handle = if me.is_empty() {
        String::new()
    } else {
        person(client, me, source).await?.1
    };
    let mut out = Vec::new();
    for page in 1..=pages.max(1) {
        let said = api(
            client,
            true,
            "search.messages",
            &json!({
                "query": query, "sort": "timestamp", "sort_dir": "desc",
                "count": count, "page": page,
            }),
            source,
        )
        .await?;
        let matches = said
            .pointer("/messages/matches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut reached = false;
        for m in &matches {
            let at = m
                .get("ts")
                .and_then(Value::as_str)
                .and_then(|t| t.parse::<f64>().ok());
            // Newest first: what is older than the window isn't wanted, so
            // nothing more is asked about it.
            if back_to.zip(at).is_some_and(|(back, at)| at < back) {
                reached = true;
                continue;
            }
            if let Some(found) = found_of(client, m, &my_handle, context, source).await? {
                out.push(found);
            }
        }
        let last = said
            .pointer("/messages/paging/pages")
            .and_then(Value::as_u64)
            .unwrap_or(1);
        if matches.is_empty() || page as u64 >= last || reached {
            return Ok(out);
        }
    }
    if back_to.is_some() {
        return Err(format!(
            "over {} messages since the last look, more than a look reads",
            pages * count as usize
        ));
    }
    Ok(out)
}

async fn found_of(
    client: &Client,
    m: &Value,
    my_handle: &str,
    context: bool,
    source: &str,
) -> Result<Option<Found>, String> {
    let text = |p: &str| m.pointer(p).and_then(Value::as_str).unwrap_or("");
    let flag = |p: &str| m.pointer(p) == Some(&Value::Bool(true));
    let channel = text("/channel/id");
    let ts = text("/ts");
    if !super::slack::is_channel(channel) || !super::slack::is_ts(ts) {
        return Ok(None);
    }
    let name = text("/channel/name");
    let user = text("/user");
    let bot = !text("/bot_id").is_empty() || text("/subtype") == "bot_message";
    let from = if user.is_empty() {
        text("/username").to_string()
    } else {
        person(client, user, source).await?.0
    };
    let (r#where, participants) = if flag("/channel/is_im") {
        // A DM's name is the other person's member ID.
        let other = person(client, name, source).await?.0;
        ("DM".to_string(), vec![(other, name.to_string())])
    } else if flag("/channel/is_mpim") {
        ("Group DM".to_string(), group_people(name, my_handle))
    } else {
        (format!("#{name}"), Vec::new())
    };
    let link = Some(text("/permalink").to_string()).filter(|l| l.starts_with("https://"));
    let around = |keys: &'static [&'static str]| async move {
        let mut lines = Vec::new();
        for k in keys {
            if let Some(t) = m.pointer(&format!("/{k}/text")).and_then(Value::as_str) {
                let t = labeled(client, t, source).await?;
                lines.extend(t.lines().map(str::to_string));
            }
        }
        Ok::<_, String>(lines)
    };
    // Only search everything's preview shows them; the look leaves them.
    let (before, after) = if context {
        (
            around(&["previous_2", "previous"]).await?,
            around(&["next", "next_2"]).await?,
        )
    } else {
        Default::default()
    };
    Ok(Some(Found {
        channel: channel.to_string(),
        r#where,
        user: user.to_string(),
        from,
        bot,
        participants,
        ts: ts.to_string(),
        thread: link.as_deref().and_then(thread_of),
        link,
        text: labeled(client, text("/text").trim(), source).await?,
        before,
        after,
        files: file_names(m),
    }))
}

/// A thread whole (`conversations.replies`), as `slack_thread` keeps one,
/// each message's reactions with those `me` added marked.
pub async fn thread(
    client: &Client,
    channel: &str,
    ts: &str,
    me: &str,
    now: i64,
    source: &str,
) -> Result<Thread, String> {
    if !super::slack::is_channel(channel) || !super::slack::is_ts(ts) {
        return Err("that isn't a thread Slack listed".into());
    }
    let mut messages: Vec<Said> = Vec::new();
    let mut replies = 0;
    let mut cursor = String::new();
    for _ in 0..THREAD_PAGES {
        let mut params = json!({ "channel": channel, "ts": ts, "limit": THREAD_PAGE });
        if !cursor.is_empty() {
            params["cursor"] = json!(cursor);
        }
        let said = api(client, true, "conversations.replies", &params, source).await?;
        for m in said
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
            let at = text("ts");
            if !super::slack::is_ts(at) || messages.iter().any(|had| had.ts == at) {
                continue;
            }
            if at == ts {
                replies = m.get("reply_count").and_then(Value::as_u64).unwrap_or(0) as u32;
            }
            let user = text("user");
            let from = if user.is_empty() {
                m.pointer("/bot_profile/name")
                    .and_then(Value::as_str)
                    .unwrap_or(text("username"))
                    .to_string()
            } else {
                person(client, user, source).await?.0
            };
            let raw = labeled(client, text("text"), source).await?;
            let raw = raw.as_str();
            let mut files: Vec<SlackFile> = m
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    let get = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
                    Some(SlackFile {
                        id: get("id")?,
                        name: get("name").unwrap_or_default(),
                        mimetype: get("mimetype").unwrap_or_default(),
                        url: String::new(),
                    })
                })
                .collect();
            for f in linked_pictures(m) {
                if !files.iter().any(|had| had.id == f.id) {
                    files.push(f);
                }
            }
            messages.push(Said {
                user: user.to_string(),
                from,
                text: plain(raw.trim()),
                ts: at.to_string(),
                files,
                refs: crate::tickets::linear::ids_in(raw),
                links: super::slack_look::linked(raw),
                reactions: reactions_of(m, me),
            });
        }
        cursor = said
            .pointer("/response_metadata/next_cursor")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // A cursor always goes on; with none, Slack saying there is more
        // is a thread cut short.
        let more = !cursor.is_empty() || said.get("has_more") == Some(&Value::Bool(true));
        if more && cursor.is_empty() {
            return Err("Slack said the thread goes on but not where".into());
        }
        if !more {
            cursor.clear();
            break;
        }
    }
    // Pages left past the last read: read whole through the connector.
    if !cursor.is_empty() {
        return Err(format!("the thread is longer than {THREAD_PAGES} pages"));
    }
    if messages.is_empty() {
        return Err("no messages in the thread".into());
    }
    messages.sort_by(|a, b| {
        let at = |s: &Said| s.ts.parse::<f64>().unwrap_or(0.0);
        at(a).total_cmp(&at(b))
    });
    if replies == 0 {
        replies = messages.len().saturating_sub(1) as u32;
    }
    Ok(Thread {
        messages,
        replies,
        read: now,
    })
}

/// The pictures a message's links unfurl, as `slack_thread::linked` takes
/// them: each attachment's `image_url` (a Giphy GIF's among them), and the
/// image blocks of the message and its attachments.
fn linked_pictures(message: &Value) -> Vec<SlackFile> {
    let attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let image_blocks = |holder: &Value| -> Vec<(String, String)> {
        holder
            .get("blocks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
            .filter_map(|b| {
                let url = b.get("image_url").and_then(Value::as_str)?;
                let title = b
                    .pointer("/title/text")
                    .or_else(|| b.get("alt_text"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                Some((url.to_string(), title.to_string()))
            })
            .collect()
    };
    let mut found = image_blocks(message);
    for a in attachments {
        let title = ["title", "fallback"]
            .iter()
            .find_map(|k| a.get(*k).and_then(Value::as_str).filter(|t| !t.is_empty()))
            .unwrap_or("");
        if let Some(url) = a.get("image_url").and_then(Value::as_str) {
            found.push((url.to_string(), title.to_string()));
        }
        found.extend(image_blocks(a));
    }
    found
        .iter()
        .filter_map(|(url, title)| super::slack_thread::linked(url, title))
        .collect()
}

/// A message's `reactions` as Slack lists them, those `me` is among
/// marked; one with no count or name left out.
fn reactions_of(message: &Value, me: &str) -> Vec<Reacted> {
    message
        .get("reactions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let name = r.get("name").and_then(Value::as_str)?;
            let count = r.get("count").and_then(Value::as_u64)?;
            let mine = !me.is_empty()
                && r.get("users")
                    .and_then(Value::as_array)
                    .is_some_and(|users| users.iter().any(|u| u.as_str() == Some(me)));
            (!name.is_empty() && count > 0).then(|| Reacted {
                name: name.to_string(),
                count: count.min(u64::from(u32::MAX)) as u32,
                mine,
            })
        })
        .collect()
}

/// `chat.postMessage`'s errors that say Slack refused the message, so it
/// wasn't posted (its documented errors but the ones that may follow a
/// post); any other answer (`internal_error`, which may follow a
/// post, or a gateway's) may have been.
const REFUSED: [&str; 42] = [
    "action_prohibited",
    "posting_to_general_channel_denied",
    "invalid_arguments",
    "too_many_attachments",
    "not_allowed_token_type",
    "channel_not_found",
    "not_in_channel",
    "is_archived",
    "msg_too_long",
    "no_text",
    "restricted_action",
    "restricted_action_read_only_channel",
    "restricted_action_thread_only_channel",
    "restricted_action_non_threadable_channel",
    "cannot_reply_to_message",
    "ekm_access_denied",
    "team_access_not_granted",
    "access_denied",
    "no_permission",
    "invalid_blocks",
    "invalid_blocks_format",
    "invalid_metadata_format",
    "invalid_metadata_schema",
    "metadata_too_large",
    "slack_connect_file_link_sharing_blocked",
    "duplicate_channel_not_found",
    "duplicate_message_not_found",
    "messages_tab_disabled",
    "as_user_not_supported",
    "invalid_arg_name",
    "invalid_array_arg",
    "invalid_charset",
    "invalid_form_data",
    "invalid_post_type",
    "missing_post_type",
    "method_deprecated",
    "deprecated_endpoint",
    "two_factor_setup_required",
    "enterprise_is_restricted",
    "org_login_required",
    "user_is_bot",
    "team_added_to_org",
];

/// Whether `api`'s words for a call's failure say Slack refused it: a scope
/// missing, the sign-in refused, or one of `REFUSED`. A 429 isn't among
/// them, since one from something in front of Slack can follow a post.
fn refused(why: &str) -> bool {
    why.starts_with("your Slack sign-in lacks the ")
        || why.starts_with("Slack refused your sign-in (")
        || why
            .strip_prefix("chat.postMessage: ")
            .is_some_and(|code| REFUSED.contains(&code))
}

/// Why `post` sent nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Unposted {
    /// Slack refused it (a scope missing, the token revoked), so it wasn't sent, and can go another way.
    Refused(String),
    /// No answer from Slack, so it may have been sent: said, never sent
    /// again another way.
    Unknown(String),
}

/// Posts `text` as you where `reply` says (`chat.postMessage`, its
/// conversation and, for a thread, its first message's ts), each of
/// `mentions` standing in it whole as Slack's mention of them, and gives
/// the ts Slack gave it. Needs the `chat:write` scope.
pub async fn post(
    client: &Client,
    reply: &super::slack_reply::Reply,
    text: &str,
    mentions: &[super::slack_reply::Mention],
) -> Result<Option<String>, Unposted> {
    if text.trim().is_empty() {
        return Err(Unposted::Unknown(
            "Couldn't send it: there is nothing to send.".into(),
        ));
    }
    // Only a user token posts as you; a bot token set by hand in its place
    // would post as the bot.
    if !client.token.starts_with("xoxp-") {
        return Err(Unposted::Refused(format!(
            "the token isn't a user token, which starts with xoxp-: run {} again",
            slack_user::SETUP
        )));
    }
    // Your words reach Slack's address alone: an override of it (the
    // tests' and the demo's stand-ins) only on this computer.
    if !posts_to_slack(&client.base) {
        return Err(Unposted::Refused(format!(
            "{} isn't Slack's address",
            client.base
        )));
    }
    // As typed: Slack reads &, < and > as its markup unless escaped; a
    // mention is that markup.
    let text = super::slack_reply::slack_text(text, mentions, true);
    let mut params = json!({ "channel": reply.channel, "text": text });
    if let Some(thread) = &reply.thread {
        params["thread_ts"] = json!(thread);
    }
    match api_answer(
        client,
        false,
        "chat.postMessage",
        &params,
        "slack: reply",
        true,
    )
    .await
    {
        Ok(Ok(said)) => Ok(said
            .get("ts")
            .and_then(Value::as_str)
            .filter(|ts| super::slack::is_ts(ts))
            .map(str::to_string)),
        Ok(Err(why)) if refused(&why) => Err(Unposted::Refused(why)),
        Ok(Err(why)) | Err(why) => Err(Unposted::Unknown(format!(
            "Look in Slack before sending it again: it may not have been sent ({why})."
        ))),
    }
}

/// Whether a file's address is one of Slack's over HTTPS (or, in a test,
/// on the Web API's own origin), so the token is sent nowhere else.
/// It is read as the HTTPS client reads it, so a backslash or a `@` can't
/// make it name one host here and another there.
fn slacks(url: &str, base: &str) -> bool {
    let (Ok(url), Ok(base)) = (url::Url::parse(url), url::Url::parse(base)) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    (url.scheme() == "https" && slack_host(host)) || url.origin() == base.origin()
}

/// Whether the Web API's address is Slack's over HTTPS, or a stand-in on
/// this computer.
fn posts_to_slack(base: &str) -> bool {
    let Ok(url) = url::Url::parse(base) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(host)) => {
            (url.scheme() == "https" && slack_host(host)) || host == "localhost"
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn slack_host(host: &str) -> bool {
    host == "slack.com" || host.ends_with(".slack.com")
}

/// A file's bytes (`files.info`, then its private download address), at
/// most `largest` of them. Needs the `files:read` scope.
pub async fn file(
    client: &Client,
    f: &SlackFile,
    largest: usize,
    source: &str,
) -> Result<Vec<u8>, String> {
    let said = api(client, true, "files.info", &json!({ "file": f.id }), source).await?;
    let url = ["/file/url_private_download", "/file/url_private"]
        .iter()
        .find_map(|p| said.pointer(p).and_then(Value::as_str))
        .ok_or_else(|| format!("Slack gave no address for {}", f.name))?;
    if !slacks(url, &client.base) {
        return Err(format!("{} isn't kept on Slack", f.name));
    }
    let bearer = format!("Bearer {}", client.token);
    let got = net::get_file_following(
        url,
        &[("Authorization", bearer.as_str())],
        FILE_TIMEOUT,
        Audit {
            service: "Slack",
            protocol: "REST",
            source,
        },
        slack_host,
        largest,
    )
    .await
    .map_err(|e| e.to_string())?;
    if got.status != 200 {
        return Err(format!("Slack answered {} for {}", got.status, f.name));
    }
    Ok(got.bytes)
}

/// One of the workspace's people, as the reply box lists them for @ (board
/// 225).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Person {
    /// Their member ID.
    pub id: String,
    /// Their display name, else their real name, else their handle: what
    /// the box inserts after the @.
    pub name: String,
    /// Their real name.
    pub real: String,
    /// Their handle.
    pub handle: String,
}

/// How long the people read are kept before `users.list` is asked again.
pub const PEOPLE_KEPT_MS: i64 = 24 * 60 * 60 * 1000;
/// How many people a page of `users.list` holds, and how many pages are
/// read at most.
const PEOPLE_PAGE: u32 = 200;
const PEOPLE_PAGES: usize = 100;

/// Where the people read are kept, a day: `slack-people.json` in the cache.
pub fn people_file() -> PathBuf {
    crate::paths::cache_dir().join("slack-people.json")
}

/// The people kept in `file` for `team`, while they were read less than a
/// day before `now`.
pub fn people_kept(file: &Path, team: &str, now: i64) -> Option<Vec<Person>> {
    let kept = util::read_json(file)?;
    let at = kept.get("at").and_then(Value::as_i64)?;
    let fresh = (at..at + PEOPLE_KEPT_MS).contains(&now);
    if !fresh || kept.get("team").and_then(Value::as_str) != Some(team) {
        return None;
    }
    serde_json::from_value(kept.get("people")?.clone()).ok()
}

/// The workspace's people, deactivated people and bots left out, by name:
/// those kept in `file` for `team` while they are fresh (`people_kept`),
/// else read page by page with `users.list` (the `users:read` scope) and
/// kept there.
pub async fn people(
    client: &Client,
    file: &Path,
    team: &str,
    now: i64,
) -> Result<Vec<Person>, String> {
    if let Some(kept) = people_kept(file, team, now) {
        return Ok(kept);
    }
    // users.list allows about 20 pages a minute: a large workspace's read
    // waits out Slack's Retry-After rather than failing partway.
    let mut client = client.clone();
    client.waits_out = 5;
    let client = &client;
    let mut people: Vec<Person> = Vec::new();
    let mut cursor = String::new();
    for _ in 0..PEOPLE_PAGES {
        let mut params = json!({ "limit": PEOPLE_PAGE });
        if !cursor.is_empty() {
            params["cursor"] = json!(cursor);
        }
        let said = api(client, true, "users.list", &params, "Slack view: people").await?;
        for m in said
            .get("members")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let yes = |k: &str| m.get(k).and_then(Value::as_bool) == Some(true);
            let text = |p: &str| {
                m.pointer(p)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string()
            };
            let id = text("/id");
            if id.is_empty()
                || id == "USLACKBOT"
                || yes("deleted")
                || yes("is_bot")
                || yes("is_app_user")
            {
                continue;
            }
            let handle = text("/name");
            let real = Some(text("/profile/real_name"))
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| text("/real_name"));
            let name = [text("/profile/display_name"), real.clone(), handle.clone()]
                .into_iter()
                .find(|n| !n.is_empty())
                .unwrap_or_else(|| id.clone());
            if !people.iter().any(|p| p.id == id) {
                people.push(Person {
                    id,
                    name,
                    real,
                    handle,
                });
            }
        }
        cursor = text_at(&said, "/response_metadata/next_cursor");
        if cursor.is_empty() {
            break;
        }
    }
    people.sort_by_key(|p| p.name.to_lowercase());
    let kept = json!({ "team": team, "at": now, "people": people });
    let _ = util::write_atomic(file, util::json_compact(&kept));
    Ok(people)
}

/// The string at `pointer` in `value`, or nothing.
fn text_at(value: &Value, pointer: &str) -> String {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_messages_unfurled_pictures_are_read_from_giphy_and_slack_alone() {
        let m = json!({
            "attachments": [
                { "title": "party", "image_url": "https://media1.giphy.com/media/a/giphy.gif" },
                { "title": "site", "image_url": "https://example.org/a.png" },
                { "blocks": [{ "type": "image", "alt_text": "chart",
                               "image_url": "https://a.slack-edge.com/c.png" }] }
            ],
            "blocks": [{ "type": "image", "image_url": "https://i.giphy.com/b.webp" }]
        });
        let got: Vec<(String, String)> = linked_pictures(&m)
            .into_iter()
            .map(|f| (f.name, f.url))
            .collect();
        assert_eq!(
            got,
            [
                ("b.webp".into(), "https://i.giphy.com/b.webp".into()),
                (
                    "party".into(),
                    "https://media1.giphy.com/media/a/giphy.gif".into()
                ),
                ("chart".into(), "https://a.slack-edge.com/c.png".into()),
            ]
        );
    }

    #[test]
    fn a_reply_posts_only_to_slack_or_a_stand_in_here() {
        assert!(posts_to_slack("https://slack.com/api/"));
        assert!(posts_to_slack("http://127.0.0.1:4100/api/"));
        assert!(posts_to_slack("http://localhost:4100/"));
        assert!(!posts_to_slack("http://slack.com/api/"));
        assert!(!posts_to_slack("https://slack.com.example.org/api/"));
        assert!(!posts_to_slack("https://example.org/api/"));
    }

    #[test]
    fn while_slowed_the_looks_rate_limit_leaves_room_for_another_reason() {
        let state = std::env::temp_dir().join(format!(
            "sb-slack-api-slowed-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        failed(&state, Part::Look, slack_user::RATE_LIMIT);
        look_waits_until(&state, 5_000);
        assert_eq!(look_slowed(&state), Some(5_000));
        assert_eq!(note_while_slowed(&state, true, true, true), None);
        one_failed(
            &state,
            Part::Threads,
            "C1:1.0",
            "Slack refused your sign-in",
        );
        assert_eq!(
            note_while_slowed(&state, true, true, true).as_deref(),
            Some("Slack read through the connector: Slack refused your sign-in")
        );
        worked(&state, Part::Look);
        assert_eq!(
            look_slowed(&state),
            None,
            "a look that read lets the wait go"
        );
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn what_failed_is_said_until_a_read_works_again() {
        let state = std::env::temp_dir().join(format!(
            "sb-slack-api-note-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        assert_eq!(note(&state, true, true, true), None);
        one_failed(
            &state,
            Part::Threads,
            "C1:1.0",
            "Slack refused your sign-in",
        );
        one_failed(&state, Part::Threads, "C2:1.0", "no groups:history");
        one_failed(
            &state,
            Part::Files,
            "F1",
            "your Slack sign-in lacks the files:read scope: add it",
        );
        let said = note(&state, true, true, true).unwrap();
        assert!(said.contains("Slack refused your sign-in"), "{said}");
        assert!(
            said.starts_with("Add files:read to your Slack app for pictures"),
            "{said}"
        );
        one_worked(&state, Part::Threads, "C1:1.0");
        assert!(
            note(&state, true, true, true)
                .unwrap()
                .contains("groups:history"),
            "another thread's stays"
        );
        one_worked(&state, Part::Threads, "C2:1.0");
        assert!(!note(&state, true, true, true).unwrap().contains("refused"));
        one_worked(&state, Part::Files, "F1");
        assert_eq!(note(&state, true, true, true), None);
        assert!(!note_file(&state).exists());
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn the_token_goes_only_to_slack() {
        assert!(!slacks(
            "https://evil.example\\.slack.com/a.png",
            "https://slack.com/api/"
        ));
        assert!(!slacks(
            "https://files.slack.com@evil.example/a.png",
            "https://slack.com/api/"
        ));
        assert!(slacks(
            "https://files.slack.com/files-pri/T1-F1/a.png",
            "https://slack.com/api/"
        ));
        assert!(!slacks(
            "https://files.slack.com.evil.example/a.png",
            "https://slack.com/api/"
        ));
        assert!(!slacks(
            "http://files.slack.com/a.png",
            "https://slack.com/api/"
        ));
        assert!(slacks(
            "http://127.0.0.1:9/files/F1",
            "http://127.0.0.1:9/api/"
        ));
        assert!(!slacks(
            "http://127.0.0.1:8/files/F1",
            "http://127.0.0.1:9/api/"
        ));
    }

    #[cfg(feature = "net")]
    #[test]
    fn the_search_a_thread_and_a_file_are_read_through_the_token() {
        use crate::fake_http::{Fake, Reply, Service};
        let fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let method = request.path().trim_start_matches("/api/");
                let q = request.target.clone();
                let body = match method {
                    "users.info" if q.contains("user=U0ME") => {
                        json!({ "ok": true, "user": { "name": "me", "real_name": "Me" } })
                    }
                    "users.info" if q.contains("user=UDEE") => {
                        json!({ "ok": true, "user": { "name": "dee", "real_name": "Dee Dee", "profile": { "display_name": "Dee" } } })
                    }
                    "search.messages" => json!({ "ok": true, "messages": {
                        "paging": { "pages": 1 },
                        "matches": [
                            { "channel": { "id": "DDEE", "is_im": true, "name": "UDEE" },
                              "user": "UDEE", "ts": "1793282136.000100", "text": "did you see <@U0ME>?",
                              "permalink": "https://x.slack.com/archives/DDEE/p1793282136000100?thread_ts=1793282000.000100&cid=DDEE" },
                            { "channel": { "id": "GMP", "is_mpim": true, "name": "mpdm-me--dee--bo-1" },
                              "user": "UDEE", "ts": "1793282137.000100", "text": "all of us",
                              "permalink": "https://x.slack.com/archives/GMP/p1793282137000100" },
                            { "channel": { "id": "CGEN", "name": "general" },
                              "username": "deploybot", "bot_id": "B1", "ts": "1793282138.000100", "text": "deployed",
                              "permalink": "https://x.slack.com/archives/CGEN/p1793282138000100" },
                            { "channel": { "id": "C;rm", "name": "forged" }, "ts": "1.0", "text": "left out" },
                        ] } }),
                    "conversations.replies" => json!({ "ok": true, "has_more": false, "messages": [
                        { "user": "UDEE", "ts": "1793282000.000100", "reply_count": 1,
                          "text": "see <https://linear.app/x/issue/ABC-7/a|the bug>",
                          "files": [{ "id": "F1", "name": "shot.png", "mimetype": "image/png" }] },
                        { "bot_profile": { "name": "Relay" }, "ts": "1793282136.000100", "text": "on it",
                          "reactions": [
                              { "name": "+1", "count": 2, "users": ["UDEE", "U0ME"] },
                              { "name": "eyes", "count": 1, "users": ["UDEE"] },
                              { "name": "", "count": 1 },
                          ] },
                    ] }),
                    "files.info" if q.contains("file=F1") => json!({ "ok": true, "file": {
                        "url_private_download": format!("http://{}/api/files/F1", request.header("host").unwrap_or("")) } }),
                    "files.info" => {
                        json!({ "ok": false, "error": "missing_scope", "needed": "files:read" })
                    }
                    "files/F1" => {
                        assert_eq!(request.header("authorization"), Some("Bearer xoxp-test"));
                        return Some(Reply::bytes(
                            200,
                            "image/png",
                            b"\x89PNG\r\n\x1a\nbytes".to_vec(),
                        ));
                    }
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        util::block_on(async {
            let found = search(
                &client,
                "after:2026-11-01",
                "U0ME",
                How {
                    count: 100,
                    pages: 3,
                    back_to: None,
                    context: true,
                },
                "test",
            )
            .await
            .unwrap();
            assert_eq!(found.len(), 3, "{found:?}");
            assert_eq!(
                (found[0].r#where.as_str(), found[0].from.as_str()),
                ("DM", "Dee")
            );
            assert_eq!(
                found[0].participants,
                [("Dee".to_string(), "UDEE".to_string())]
            );
            assert_eq!(found[0].thread.as_deref(), Some("1793282000.000100"));
            assert_eq!(
                found[0].text, "did you see <@U0ME|Me>?",
                "a bare mention named"
            );
            assert_eq!(found[1].r#where, "Group DM");
            assert_eq!(
                found[1]
                    .participants
                    .iter()
                    .map(|p| p.0.as_str())
                    .collect::<Vec<_>>(),
                ["dee", "bo"],
                "your own handle left out"
            );
            assert_eq!(
                (
                    found[2].r#where.as_str(),
                    found[2].from.as_str(),
                    found[2].bot
                ),
                ("#general", "deploybot", true)
            );
            let t = thread(&client, "DDEE", "1793282000.000100", "U0ME", 7, "test")
                .await
                .unwrap();
            assert_eq!((t.replies, t.read, t.messages.len()), (1, 7, 2));
            assert!(t.messages[0].reactions.is_empty());
            let reacted = |name: &str, count: u32, mine: bool| Reacted {
                name: name.into(),
                count,
                mine,
            };
            assert_eq!(
                t.messages[1].reactions,
                [reacted("+1", 2, true), reacted("eyes", 1, false)],
                "each with its count, yours marked, a nameless one left out"
            );
            assert_eq!(t.messages[0].text, "see the bug");
            assert_eq!(t.messages[0].refs, ["ABC-7"]);
            assert_eq!(t.messages[1].from, "Relay");
            let f = &t.messages[0].files[0];
            assert_eq!(
                file(&client, f, 1024, "test").await.unwrap(),
                b"\x89PNG\r\n\x1a\nbytes"
            );
            let other = SlackFile {
                id: "F2".into(),
                name: "b.png".into(),
                mimetype: "image/png".into(),
                url: String::new(),
            };
            let why = file(&client, &other, 1024, "test").await.unwrap_err();
            assert!(why.contains("files:read"), "{why}");
        });
        // Each name asked once, however often it comes.
        let asked = fake
            .seen()
            .iter()
            .filter(|r| r.path() == "/api/users.info")
            .count();
        assert_eq!(asked, 2);
    }

    #[cfg(feature = "net")]
    #[test]
    fn a_message_that_only_shares_a_file_shows_its_file() {
        use crate::fake_http::{Fake, Reply, Service};
        let fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let body = match request.path().trim_start_matches("/api/") {
                    "users.info" => {
                        json!({ "ok": true, "user": { "name": "dee", "real_name": "Dee" } })
                    }
                    "search.messages" => json!({ "ok": true, "messages": {
                        "paging": { "pages": 1 },
                        "matches": [
                            { "channel": { "id": "DDEE", "is_im": true, "name": "UDEE" },
                              "user": "UDEE", "ts": "1793282136.000100", "text": "",
                              "files": [{ "id": "F1", "name": "report.pdf" }],
                              "permalink": "https://x.slack.com/archives/DDEE/p1793282136000100" },
                            { "channel": { "id": "DDEE", "is_im": true, "name": "UDEE" },
                              "user": "UDEE", "ts": "1793282137.000100", "text": "the numbers",
                              "files": [{ "id": "F2", "name": "q3.csv" }],
                              "permalink": "https://x.slack.com/archives/DDEE/p1793282137000100" },
                        ] } }),
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        let who = slack_user::SignIn {
            url: "https://x.slack.com/".into(),
            user: "U0ME".into(),
            ..Default::default()
        };
        let event = json!({
            "type": "message", "subtype": "file_share", "channel": "DDEE",
            "channel_type": "im", "user": "UDEE", "ts": "1793282138.000100", "text": "",
            "files": [{ "id": "F3", "name": "shot.png" }],
        });
        let found = util::block_on(async {
            let mut found = search(
                &client,
                "x",
                "U0ME",
                How {
                    count: 10,
                    pages: 1,
                    back_to: None,
                    context: false,
                },
                "test",
            )
            .await
            .unwrap();
            found.extend(found_of_event(&client, &event, &who, "test").await.unwrap());
            found
        });
        assert_eq!(found[0].files, ["report.pdf"]);
        assert_eq!(found[2].files, ["shot.png"], "a file_share event's");
        // Saved as a look saves them, then listed by the view.
        let (items, _) =
            super::super::slack_look::sort_look(&found, "U0ME", &mut Vec::new(), &[], &[]);
        let state = std::env::temp_dir().join(format!(
            "sb-slack-files-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        std::fs::create_dir_all(&state).unwrap();
        let now = 1_793_282_200_000;
        super::super::slack::save(&state, &json!({ "items": items }), now).unwrap();
        let view = super::super::slack::slack_view(&super::super::slack::Look {
            state: &state,
            background: true,
            looping: false,
            down: None,
            threads: &Default::default(),
            now,
            yours: Default::default(),
        });
        let lines: Vec<Vec<String>> = view.items.iter().map(|i| i.lines.clone()).collect();
        assert_eq!(
            lines,
            [
                vec!["📎 shot.png".to_string()],
                vec!["the numbers".to_string(), "📎 q3.csv".to_string()],
                vec!["📎 report.pdf".to_string()],
            ]
        );
        let _ = std::fs::remove_dir_all(&state);
    }

    #[cfg(feature = "net")]
    #[test]
    fn someone_elses_reaction_to_your_message_is_read_with_the_message() {
        use crate::fake_http::{Fake, Reply, Service};
        let fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let method = request.path().trim_start_matches("/api/");
                let q = request.target.clone();
                let body = match method {
                    "users.info" => {
                        json!({ "ok": true, "user": { "name": "dee", "real_name": "Dee" } })
                    }
                    "conversations.info" => {
                        json!({ "ok": true, "channel": { "name": "dev" } })
                    }
                    // A reply in a thread isn't in the conversation's history.
                    "conversations.history" if q.contains("latest=1793282100.000100") => {
                        json!({ "ok": true, "messages": [
                            { "user": "U0ME", "ts": "1793282100.000100", "text": "lunch?\nor later" }
                        ] })
                    }
                    "conversations.history" => json!({ "ok": true, "messages": [] }),
                    "conversations.replies" => json!({ "ok": true, "messages": [
                        { "user": "U0ME", "ts": "1793282200.000100", "thread_ts": "1793282000.000100", "text": "shipped" }
                    ] }),
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        let who = slack_user::SignIn {
            team: "T1".into(),
            url: "https://x.slack.com/".into(),
            user: "U0ME".into(),
            live: true,
        };
        let event = |by: &str, whose: &str, channel: &str, ts: &str| {
            json!({ "type": "reaction_added", "user": by, "reaction": "tada", "item_user": whose,
                    "item": { "type": "message", "channel": channel, "ts": ts },
                    "event_ts": "1793282300.000100" })
        };
        util::block_on(async {
            let read = |e: Value| {
                let client = &client;
                let who = &who;
                async move { reaction_of_event(client, &e, who, "test").await.unwrap() }
            };
            let dm = read(event("UDEE", "U0ME", "DDEE", "1793282100.000100"))
                .await
                .expect("your DM's reaction");
            assert_eq!(
                (
                    dm["kind"].as_str(),
                    dm["where"].as_str(),
                    dm["text"].as_str()
                ),
                (Some("dm"), Some("Dee"), Some("lunch?\nor later"))
            );
            assert_eq!(dm["thread"], "1793282100.000100", "the message itself");
            assert_eq!(
                dm["reaction"],
                json!({ "name": "tada", "user": "UDEE", "from": "Dee", "at": "1793282300.000100" })
            );
            assert_eq!(
                dm["link"],
                "https://x.slack.com/archives/DDEE/p1793282100000100"
            );
            let reply = read(event("UDEE", "U0ME", "CDEV", "1793282200.000100"))
                .await
                .expect("a reply of yours, read from its thread");
            assert_eq!(
                (reply["kind"].as_str(), reply["where"].as_str()),
                (Some("thread"), Some("#dev"))
            );
            assert_eq!(reply["thread"], "1793282000.000100");
            assert_eq!(
                read(event("UDEE", "UBO", "DDEE", "1793282100.000100")).await,
                None,
                "a reaction to someone else's message"
            );
            assert_eq!(
                read(event("U0ME", "U0ME", "DDEE", "1793282100.000100")).await,
                None,
                "your own reaction"
            );
        });
    }

    #[cfg(feature = "net")]
    #[test]
    fn your_own_dm_taken_live_names_the_other_person() {
        use crate::fake_http::{Fake, Reply, Service};
        let fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let body = match request.path().trim_start_matches("/api/") {
                    "users.info" if request.target.contains("user=UDEE") => {
                        json!({ "ok": true, "user": { "name": "dee", "real_name": "Dee" } })
                    }
                    "users.info" => {
                        json!({ "ok": true, "user": { "name": "me", "real_name": "Me" } })
                    }
                    "conversations.info" if request.target.contains("DDEE") => {
                        json!({ "ok": true, "channel": { "id": "DDEE", "is_im": true, "user": "UDEE" } })
                    }
                    "conversations.info" => {
                        json!({ "ok": false, "error": "missing_scope", "needed": "im:read" })
                    }
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        let who = slack_user::SignIn {
            team: "T1".into(),
            url: "https://x.slack.com/".into(),
            user: "U0ME".into(),
            live: true,
        };
        let taken = |channel: &str, kind: &str| {
            let event = json!({ "type": "message", "channel": channel, "channel_type": kind,
                "user": "U0ME", "ts": "1793282100.000100", "text": "on it" });
            util::block_on(found_of_event(&client, &event, &who, "test"))
                .unwrap()
                .expect("taken")
        };
        let dm = taken("DDEE", "im");
        assert_eq!(dm.text, "on it");
        assert_eq!(
            dm.participants,
            [("Dee".to_string(), "UDEE".to_string())],
            "the other person"
        );
        let unnamed = taken("DBO", "im");
        assert_eq!(unnamed.participants, [], "taken without im:read too");
        let group = taken("GBO", "mpim");
        assert_eq!(
            (group.participants.len(), group.text.as_str()),
            (0, "on it")
        );
        let private = taken("GOLD", "group");
        assert_eq!(
            (private.r#where.as_str(), private.text.as_str()),
            ("#GOLD", ""),
            "no DM, so only where it was"
        );
    }

    #[cfg(feature = "net")]
    #[test]
    fn a_name_slack_refuses_or_a_look_past_its_pages_fails_the_read() {
        use crate::fake_http::{Fake, Reply, Service};
        let fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let body = match request.path().trim_start_matches("/api/") {
                    "users.info" if request.target.contains("user=UGONE") => {
                        json!({ "ok": false, "error": "user_not_found" })
                    }
                    "users.info" => {
                        json!({ "ok": false, "error": "missing_scope", "needed": "users:read" })
                    }
                    "search.messages" => json!({ "ok": true, "messages": {
                        "paging": { "pages": 9 },
                        "matches": [{ "channel": { "id": "C1", "name": "dev" }, "user": "UGONE",
                                      "ts": "1.0", "text": "hi" }] } }),
                    _ => return None,
                };
                Some(Reply::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        util::block_on(async {
            let why = search(
                &client,
                "x",
                "UME",
                How {
                    count: 10,
                    pages: 2,
                    back_to: None,
                    context: false,
                },
                "test",
            )
            .await
            .unwrap_err();
            assert!(why.contains("users:read"), "{why}");
            let found = search(
                &client,
                "x",
                "",
                How {
                    count: 10,
                    pages: 2,
                    back_to: None,
                    context: false,
                },
                "test",
            )
            .await
            .unwrap();
            assert_eq!(found[0].from, "UGONE", "someone Slack doesn't know, by ID");
            let why = search(
                &client,
                "x",
                "",
                How {
                    count: 10,
                    pages: 2,
                    back_to: Some(0.5),
                    context: false,
                },
                "test",
            )
            .await
            .unwrap_err();
            assert!(why.contains("over 20 messages"), "{why}");
            let found = search(
                &client,
                "x",
                "",
                How {
                    count: 10,
                    pages: 2,
                    back_to: Some(2.0),
                    context: false,
                },
                "test",
            )
            .await
            .unwrap();
            assert!(
                found.is_empty(),
                "a page reaching the window's start ends it, what is older left out"
            );
        });
        let searches = fake
            .seen()
            .iter()
            .filter(|r| r.path() == "/api/search.messages")
            .count();
        assert_eq!(
            searches,
            2 + 2 + 1,
            "a refused name fails before any search"
        );
    }
}

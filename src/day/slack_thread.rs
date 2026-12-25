//! The Slack view's threads and their pictures, new with UX 2.0's board 21:
//! the chosen message's whole thread beside the list, with its pictures and
//! videos' first frames. Slack's search answers with each message alone, no
//! reply count and no files, so both come from reading the thread
//! (`slack_read_thread`), which names each message's files: the server's
//! look reads the threads its messages are in whose newest message is newer
//! than what it keeps (`wanted`, at most `PER_LOOK` a look), through your
//! own token (`slack_api`) while there is one, the connector otherwise, the
//! /slack-updates skill passes the threads it reads to its save, and
//! choosing a message whose thread isn't kept reads it at once.
//!
//! What was read is kept in `slack-threads.json` in the state directory,
//! by the thread's key (`slack::Message::thread_key`), only for threads of
//! messages still in `slack.json`. A picture or a video of the chosen
//! thread is read through `slack_read_file` once and kept in
//! `~/.cache/switchboard/slack-files/<file id>` for `FILES_KEEP`, a video's
//! first frame beside it (`platform::video_frame`), and drawn from there,
//! shrunk to `SHOWN` pixels at most. Nothing is read on the drawing path:
//! the server reads them in tasks of its own (src/day/serve.rs) and keeps
//! the decoded pictures for mission control.
//!
//! A picture a message's link unfurls (a Giphy GIF, an attachment's image
//! on Slack's own hosts) is a file too, with its address (`linked`): read
//! over HTTPS from those hosts alone (`linked_host`), never with your
//! Slack token, and kept under a hash of its address. A GIF is decoded into
//! its frames (`gif_frames`), which the server steps through by their
//! delays (`frame_at`).
//!
//! Turned off with Settings' `slack_threads`, which reads none of it.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use image::RgbaImage;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::slack_api::{self, Part};
use super::slack_user::Client;
use super::{Connector, slack};
use crate::mission::diagrams::Ready;
use crate::{paths, util};

/// The most threads a look reads.
pub const PER_LOOK: usize = 8;
/// How old a chosen thread may be before choosing it reads it again.
pub const STALE_MS: i64 = 5 * 60_000;
/// The largest file kept, as the read-file tool reads at most.
const LARGEST_FILE: usize = 10 * 1024 * 1024;
/// How many pages of a thread are read at most, each of `PAGE` messages
/// (the tool's most), so any thread is read whole.
const THREAD_PAGES: usize = 5;
const PAGE: u32 = 1000;
/// How long a file read is kept.
const FILES_KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The widest or tallest a picture is held for drawing, in pixels.
const SHOWN: u32 = 512;
const SLACK: &str = "mcp__claude_ai_Slack__";

/// A file attached to a message, as the thread names it, or a picture a
/// link of it unfurls (a Giphy GIF, an image on Slack's own hosts), which
/// has its address in `url` and an ID made from it (`linked`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackFile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mimetype: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// The kinds of file the board keeps and draws, by the type the thread
/// names: the extension it is kept under, whether it is a video, and how
/// its first bytes start. A file is kept only when its bytes are that kind
/// (`sniffs_as`), and only ever shown with Quick Look, never opened, since
/// a message's text can claim any name and type for a file.
const KINDS: &[(&str, &str, bool)] = &[
    ("image/png", "png", false),
    ("image/jpeg", "jpg", false),
    ("image/gif", "gif", false),
    ("image/webp", "webp", false),
    ("video/mp4", "mp4", true),
    ("video/quicktime", "mov", true),
];

impl SlackFile {
    fn kind(&self) -> Option<&'static (&'static str, &'static str, bool)> {
        KINDS
            .iter()
            .find(|(t, _, _)| self.mimetype.eq_ignore_ascii_case(t))
    }

    pub fn is_video(&self) -> bool {
        self.kind().is_some_and(|k| k.2)
    }

    /// A picture or a video of a kind the board keeps, which it draws.
    pub fn drawn(&self) -> bool {
        self.kind().is_some()
    }
}

/// Whether a picture a link unfurls may be read from `host`: Giphy's
/// (`giphy.com`, `media*.giphy.com`, `i.giphy.com`) and Slack's own
/// image hosts, none of which is sent your Slack token.
pub fn linked_host(host: &str) -> bool {
    let giphy = host == "giphy.com"
        || host == "i.giphy.com"
        || host
            .strip_suffix(".giphy.com")
            .and_then(|sub| sub.strip_prefix("media"))
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    let under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    giphy || under("slack-edge.com") || under("slack-imgs.com")
}

/// The picture at `url`, a link's attachment or unfurl titled `title`, as
/// a file to read: only over HTTPS from `linked_host`, and of a kind
/// `KINDS` holds by its path's extension (a still picture or a GIF); its
/// ID a hash of the address, letters and digits alone.
pub fn linked(url: &str, title: &str) -> Option<SlackFile> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || !parsed.host_str().is_some_and(linked_host) {
        return None;
    }
    let last = parsed.path_segments()?.next_back()?.to_string();
    let ext = last.rsplit_once('.')?.1.to_ascii_lowercase();
    let ext = if ext == "jpeg" {
        "jpg".to_string()
    } else {
        ext
    };
    let (mimetype, _, video) = KINDS.iter().find(|(_, e, _)| *e == ext)?;
    if *video {
        return None;
    }
    use sha2::Digest;
    let hash: String = sha2::Sha256::digest(url.as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let title = title.trim();
    Some(SlackFile {
        id: format!("L{hash}"),
        name: if title.is_empty() {
            last
        } else {
            title.to_string()
        },
        mimetype: mimetype.to_string(),
        url: url.to_string(),
    })
}

/// Whether `bytes` start as a file of the extension `ext` does.
fn sniffs_as(bytes: &[u8], ext: &str) -> bool {
    let at = |from: usize, magic: &[u8]| bytes.get(from..from + magic.len()) == Some(magic);
    match ext {
        "png" => at(0, b"\x89PNG\r\n\x1a\n"),
        "jpg" => at(0, b"\xff\xd8\xff"),
        "gif" => at(0, b"GIF87a") || at(0, b"GIF89a"),
        "webp" => at(0, b"RIFF") && at(8, b"WEBP"),
        "mp4" | "mov" => [&b"ftyp"[..], b"moov", b"mdat", b"wide", b"free"]
            .iter()
            .any(|m| at(4, m)),
        _ => false,
    }
}

/// One message of a thread.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub text: String,
    pub ts: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SlackFile>,
    /// The ticket IDs it names, its links' included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
    /// The links it had behind words (`slack_look::linked`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Its reactions, in Slack's order: only through your own token.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reacted>,
}

/// One emoji reacted to a message with: its name, how many reacted with
/// it, and whether you are one of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reacted {
    pub name: String,
    pub count: u32,
    #[serde(default)]
    pub mine: bool,
}

/// A thread as read: its first message and the replies, oldest first, how
/// many replies Slack counts, and when it was read (milliseconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    pub messages: Vec<Said>,
    #[serde(default)]
    pub replies: u32,
    #[serde(default)]
    pub read: i64,
}

impl Thread {
    fn newest(&self) -> f64 {
        self.messages
            .iter()
            .filter_map(|m| m.ts.parse::<f64>().ok())
            .fold(0.0, f64::max)
    }

    /// Its pictures and videos, in order.
    pub fn files(&self) -> impl Iterator<Item = &SlackFile> {
        self.messages
            .iter()
            .flat_map(|m| m.files.iter())
            .filter(|f| f.drawn())
    }
}

pub fn file(state: &Path) -> PathBuf {
    state.join("slack-threads.json")
}

/// The threads kept, by their key.
pub fn read(state: &Path) -> BTreeMap<String, Thread> {
    util::read_json_object(file(state))
        .into_iter()
        .filter_map(|(k, v)| Some((k, serde_json::from_value(v).ok()?)))
        .collect()
}

/// Keeps the threads read, by their key, with those kept before, letting go
/// of any whose messages have left `slack.json`; with none read, only lets
/// go, writing nothing where nothing was kept.
pub fn save(state: &Path, read_now: BTreeMap<String, Thread>) -> std::io::Result<()> {
    // The server's two readers (the look's and the chosen thread's) save
    // one at a time, so neither writes over what the other just kept.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let keys: HashSet<String> = slack::read(state)
        .map(|s| s.items.iter().map(slack::Message::thread_key).collect())
        .unwrap_or_default();
    let mut all = read(state);
    all.extend(read_now);
    all.retain(|k, _| keys.contains(k));
    let files: HashSet<String> = all
        .values()
        .flat_map(|t| t.messages.iter().flat_map(|m| m.files.iter()))
        .map(|f| f.id.clone())
        .collect();
    slack_api::forget_gone(state, &keys, &files);
    if all.is_empty() && !file(state).exists() {
        return Ok(());
    }
    util::write_atomic(file(state), util::json_compact(&all))
}

/// The threads a look should read: those its saved messages are replies
/// in, or kept ones you have written in, whose newest message is newer
/// than the thread kept, newest first, at most `most`. A message in no
/// thread is read when it is chosen, and a chosen thread read over
/// `STALE_MS` ago again then, for replies no look saves.
pub fn wanted(
    saved: &slack::Saved,
    kept: &BTreeMap<String, Thread>,
    most: usize,
) -> Vec<(String, String)> {
    let mut newest: BTreeMap<String, (f64, String, String)> = BTreeMap::new();
    // A thread kept from before a reaction in it came, which it lacks.
    let mut reacted_since: Vec<String> = Vec::new();
    for m in &saved.items {
        let Some(thread) = m.thread.as_deref().filter(|t| !t.is_empty()) else {
            continue;
        };
        if let Some(r) = &m.reaction {
            let at = r.at.parse::<f64>().unwrap_or(0.0);
            if kept
                .get(&m.thread_key())
                .is_some_and(|t| (t.read as f64) / 1000.0 < at)
            {
                reacted_since.push(m.thread_key());
            }
        }
        let ts: f64 = m.ts.parse().unwrap_or(0.0);
        let at =
            newest
                .entry(m.thread_key())
                .or_insert((0.0, m.channel.clone(), thread.to_string()));
        at.0 = at.0.max(ts);
    }
    // A kept thread you have written in since, which the saved messages
    // leave out.
    for (k, v) in &saved.replied {
        let Some((channel, thread)) = k.split_once(':') else {
            continue;
        };
        if !kept.contains_key(k) {
            continue;
        }
        let ts: f64 = util::js_string(v).parse().unwrap_or(0.0);
        let at = newest
            .entry(k.clone())
            .or_insert((0.0, channel.to_string(), thread.to_string()));
        at.0 = at.0.max(ts);
    }
    let mut out: Vec<(f64, String, String)> = newest
        .into_iter()
        .filter(|(k, (ts, _, _))| {
            reacted_since.contains(k) || kept.get(k).is_none_or(|t| t.newest() < *ts)
        })
        .map(|(_, v)| v)
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().take(most).map(|(_, c, t)| (c, t)).collect()
}

static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(=== THREAD PARENT MESSAGE ===|--- Reply \d+ of \d+ ---)[ \t]*\r?$").unwrap()
});
static REPLIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^=== THREAD REPLIES \((\d+) total\) ===").unwrap());
static FROM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)(?: <[^>]*>)? \((U\w+|B\w+|W\w+)\)\s*$").unwrap());
static FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(.+?) \(ID: (F\w+), ([^,()]+), [^)]*\)(?:, |$)").unwrap());

/// A thread from `slack_read_thread`'s text:
///
/// ```text
/// === THREAD PARENT MESSAGE ===
/// From: Ada <ada@example.com> (U1)
/// Time: 2026-11-10 13:30:12 EST
/// Message TS: 1794335412.484889
/// the message's text
/// Files: shot.png (ID: F1, image/png, 48.2 KB), clip.mov (ID: F2, video/quicktime, 2 MB)
///
/// === THREAD REPLIES (3 total) ===
///
/// --- Reply 1 of 3 ---
/// From: …
/// ```
///
/// `None` when it holds no message.
pub fn thread_from(text: &str, now: i64) -> Option<Thread> {
    let heads: Vec<(usize, usize)> = BLOCK
        .find_iter(text)
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut messages = Vec::new();
    for (i, (_, from)) in heads.iter().enumerate() {
        let to = heads.get(i + 1).map_or(text.len(), |h| h.0);
        let block = &text[*from..to];
        let block = match REPLIES.find(block) {
            Some(m) => &block[..m.start()],
            None => block,
        };
        let mut said = Said::default();
        let mut body = Vec::new();
        let mut in_body = false;
        // The title of the attachment whose quoted lines are being read.
        let mut attachment: Option<String> = None;
        for line in block.lines() {
            if !in_body {
                if let Some(v) = line.strip_prefix("From: ") {
                    if let Some(c) = FROM.captures(v.trim()) {
                        said.from = c[1].trim().to_string();
                        said.user = c[2].to_string();
                    } else {
                        said.from = v.trim().to_string();
                    }
                } else if let Some(v) = line.strip_prefix("Message TS: ") {
                    said.ts = v.trim().to_string();
                    in_body = true;
                }
                continue;
            }
            // The connector's list of the message's files; a line of the
            // message's own that only starts the same way stays its text.
            let listed: Vec<SlackFile> = line
                .strip_prefix("Files: ")
                .map(|list| {
                    FILE.captures_iter(list.trim())
                        .map(|c| SlackFile {
                            name: c[1].trim().to_string(),
                            id: c[2].to_string(),
                            mimetype: c[3].trim().to_string(),
                            url: String::new(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            if listed.is_empty() {
                body.push(line);
            } else {
                said.files.extend(listed);
            }
            // An attachment's quoted lines: its title, then its addresses,
            // whose pictures are read; the lines stay its text.
            match line.strip_prefix("> ") {
                Some(quoted) if let Some(title) = quoted.strip_prefix("Attachment:") => {
                    attachment = Some(title.trim().to_string());
                }
                Some(quoted) if let Some(title) = &attachment => {
                    let url = quoted.trim().trim_start_matches('<').trim_end_matches('>');
                    let url = url.split('|').next().unwrap_or(url);
                    if let Some(f) = linked(url, title)
                        && !said.files.iter().any(|had| had.id == f.id)
                    {
                        said.files.push(f);
                    }
                }
                Some(_) => {}
                None => attachment = None,
            }
        }
        let raw = body.join("\n");
        // The tickets it names, a link's included, before a link becomes its
        // words.
        said.refs = crate::tickets::linear::ids_in(&raw);
        said.links = super::slack_look::linked(&raw);
        said.text = super::slack_look::plain(raw.trim());
        if said.ts.parse::<f64>().is_ok() {
            messages.push(said);
        }
    }
    if messages.is_empty() {
        return None;
    }
    let replies = REPLIES
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(messages.len().saturating_sub(1) as u32);
    Some(Thread {
        messages,
        replies,
        read: now,
    })
}

/// Reads one thread through the connector.
pub async fn read_thread(
    call: &impl Connector,
    channel: &str,
    ts: &str,
    now: i64,
) -> anyhow::Result<Thread> {
    let mut whole: Option<Thread> = None;
    let mut cursor: Option<String> = None;
    // Its pages, as the search's are followed, up to `THREAD_PAGES`.
    for _ in 0..THREAD_PAGES {
        let mut input = json!({
            "channel_id": channel, "message_ts": ts, "response_format": "detailed",
            "limit": PAGE,
        });
        if let Some(c) = &cursor {
            input["cursor"] = json!(c);
        }
        let answer = call
            .call(&format!("{SLACK}slack_read_thread"), input, None)
            .await?;
        let (text, next) = super::slack_look::page_of(&answer);
        let text = if text.is_empty() { answer } else { text };
        if let Some(page) = thread_from(&text, now) {
            match whole.as_mut() {
                None => whole = Some(page),
                Some(t) => {
                    for m in page.messages {
                        if !t.messages.iter().any(|had| had.ts == m.ts) {
                            t.messages.push(m);
                        }
                    }
                    t.replies = t.replies.max(page.replies);
                }
            }
        }
        match next {
            Some(n) if Some(&n) != cursor.as_ref() => cursor = Some(n),
            _ => break,
        }
    }
    whole.ok_or_else(|| anyhow::anyhow!("no messages in the thread"))
}

/// Reads one thread through your own token (`slack_api`) when there is
/// one, else, or when that fails, through the connector, saying why, by
/// the thread's key, until that thread reads through the token.
async fn read_either(
    state: &Path,
    call: &impl Connector,
    token: Option<&Client>,
    (channel, ts): (&str, &str),
    now: i64,
) -> anyhow::Result<Thread> {
    let key = format!("{channel}:{ts}");
    if let Some(client) = token {
        let me = super::slack_user::signed_in(state)
            .map(|who| who.user)
            .unwrap_or_default();
        match slack_api::thread(client, channel, ts, &me, now, "Slack view: a thread").await {
            Ok(thread) => {
                slack_api::one_worked(state, Part::Threads, &key);
                return Ok(thread);
            }
            Err(why) => slack_api::one_failed(state, Part::Threads, &key, &why),
        }
    }
    read_thread(call, channel, ts, now).await
}

/// Reads each of `threads` (channel, thread ts) and keeps those read, one
/// that fails leaving the others to be read and kept; fails only when what
/// was read couldn't be kept. `token` is `slack_api::client`'s answer.
pub async fn read_threads(
    state: &Path,
    call: &impl Connector,
    token: Option<Result<Client, String>>,
    threads: &[(String, String)],
    now: i64,
) -> anyhow::Result<Read> {
    let mut token = slack_api::usable(state, token);
    let mut got = BTreeMap::new();
    let mut failed = Vec::new();
    for (channel, ts) in threads {
        let key = format!("{channel}:{ts}");
        let read = read_either(state, call, token.as_ref(), (channel, ts), now).await;
        // Once Slack's rate limit is spent, the rest of the batch goes
        // through the connector rather than asking again.
        if token.is_some() && slack_api::one_says_rate_limit(state, &key) {
            token = None;
        }
        match read {
            Ok(thread) => {
                got.insert(key, thread);
            }
            Err(e) => failed.push((key, e.to_string())),
        }
    }
    let read = got.len();
    let mut let_go = got.clone();
    save(state, got)?;
    let kept = self::read(state);
    let_go.retain(|key, _| !kept.contains_key(key));
    Ok(Read {
        read,
        failed,
        let_go,
    })
}

/// What reading threads did: how many were read, why each that couldn't be
/// read couldn't, by its key, and those read that aren't kept, their
/// messages no longer in `slack.json`.
#[derive(Debug, Default)]
pub struct Read {
    pub read: usize,
    pub failed: Vec<(String, String)>,
    pub let_go: BTreeMap<String, Thread>,
}

/// After a look: reads the threads it found something new in
/// (`wanted`, at most `PER_LOOK`) and keeps them, letting go of those
/// whose messages have gone. Run in a task of its own, so a slow thread
/// never holds up the next search.
/// `waiting` the keys of threads that failed lately, left for later.
pub async fn read_wanted(
    state: &Path,
    call: &impl Connector,
    token: Option<Result<Client, String>>,
    waiting: &HashSet<String>,
    now: i64,
) -> anyhow::Result<Read> {
    let Some(saved) = slack::read(state) else {
        return Ok(Read::default());
    };
    let wanted: Vec<(String, String)> = wanted(&saved, &read(state), usize::MAX)
        .into_iter()
        .filter(|(c, t)| !waiting.contains(&format!("{c}:{t}")))
        .take(PER_LOOK)
        .collect();
    read_threads(state, call, token, &wanted, now).await
}

/// What /slack-updates passes its save: `[{ channel, thread, text }]`,
/// each `text` the read-thread tool's answer as it came.
pub fn save_found(state: &Path, threads: &[Value], now: i64) -> std::io::Result<usize> {
    let got: BTreeMap<String, Thread> = threads
        .iter()
        .filter_map(|t| {
            let channel = t.get("channel")?.as_str()?;
            let ts = t.get("thread").map(util::js_string)?;
            let answer = t.get("text")?.as_str()?;
            // The answer as it came: the text, or JSON holding it.
            let (unwrapped, more) = super::slack_look::page_of(answer);
            // A thread with pages still to read is left for the server to
            // read whole once it is chosen.
            if more.is_some() {
                return None;
            }
            let text = if unwrapped.is_empty() {
                answer
            } else {
                unwrapped.as_str()
            };
            let ok = !channel.is_empty()
                && channel.bytes().all(|b| b.is_ascii_alphanumeric())
                && ts.parse::<f64>().is_ok();
            ok.then(|| Some((format!("{channel}:{ts}"), thread_from(text, now)?)))
                .flatten()
        })
        .collect();
    let n = got.len();
    save(state, got)?;
    Ok(n)
}

// ── The files ───────────────────────────────────────────────────────────────

fn files_dir() -> PathBuf {
    paths::cache_dir().join("slack-files")
}

/// A Slack file's ID as a file's name, letters and digits alone, with the
/// extension of its kind (by which Quick Look knows a video); `None` for a
/// kind the board doesn't keep.
fn named(f: &SlackFile) -> Option<String> {
    let id = &f.id;
    if id.is_empty() || id.len() > 40 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{id}.{}", f.kind()?.1))
}

fn fresh(path: &Path, now: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|at| now.duration_since(at).unwrap_or_default() < FILES_KEEP)
}

/// Where a file is kept once read, while it is fresh.
pub fn kept(f: &SlackFile) -> Option<PathBuf> {
    let path = files_dir().join(named(f)?);
    fresh(&path, SystemTime::now()).then_some(path)
}

/// Where a video's first frame is kept.
fn frame_file(f: &SlackFile) -> Option<PathBuf> {
    Some(files_dir().join(format!("{}.frame.png", named(f)?)))
}

/// Where what a file is drawn as is kept, once it is: itself, or a video's
/// first frame.
pub fn picture_file(f: &SlackFile) -> Option<PathBuf> {
    let path = kept(f)?;
    if f.is_video() {
        frame_file(f)
    } else {
        Some(path)
    }
}

/// The file's bytes from `slack_read_file`'s answer: an image comes as a
/// `data:` URI (`connector::call` turns an image block into one), other
/// files as base64 in the text, the longest such run.
pub fn bytes_from(answer: &str) -> Option<Vec<u8>> {
    static DATA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"data:[\w/+.-]+;base64,([A-Za-z0-9+/=]+)").unwrap());
    static RUN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/]{200,}={0,2}").unwrap());
    if let Some(c) = DATA.captures(answer) {
        return util::unbase64(c[1].as_bytes());
    }
    let text = serde_json::from_str::<Value>(answer)
        .ok()
        .and_then(|v| {
            ["content", "data", "base64"]
                .iter()
                .find_map(|k| v.get(*k).and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_else(|| answer.to_string());
    let longest = RUN.find_iter(&text).max_by_key(|m| m.len())?;
    util::unbase64(longest.as_str().as_bytes())
}

/// Reads a file through your own token (`slack_api`, with `files:read`)
/// when there is one, else, or when that fails, through the connector, and
/// keeps it, a video's first frame beside it; the files kept past
/// `FILES_KEEP` are let go first. `token` is `slack_api::client`'s answer.
pub async fn fetch(
    state: &Path,
    call: &impl Connector,
    token: Option<Result<Client, String>>,
    f: &SlackFile,
) -> anyhow::Result<PathBuf> {
    let Some(name) = named(f) else {
        anyhow::bail!("not a file ID: {}", f.id);
    };
    prune(SystemTime::now());
    if !f.url.is_empty() {
        let bytes = fetch_linked(f).await?;
        return keep(f, &name, bytes);
    }
    let mut bytes = None;
    if let Some(client) = slack_api::usable(state, token) {
        match slack_api::file(&client, f, LARGEST_FILE, "Slack view: a file").await {
            // Only bytes of the kind it says count, so a sign-in page in
            // their place is read through the connector instead.
            Ok(got) if sniffs_as(&got, f.kind().map_or("", |k| k.1)) => {
                slack_api::one_worked(state, Part::Files, &f.id);
                bytes = Some(got);
            }
            Ok(_) => slack_api::one_failed(
                state,
                Part::Files,
                &f.id,
                &format!("Slack didn't give {} as the file it is", f.name),
            ),
            Err(why) => slack_api::one_failed(state, Part::Files, &f.id, &why),
        }
    }
    let by_connector = bytes.is_none();
    let bytes = match bytes {
        Some(bytes) => bytes,
        None => fetch_by_connector(call, f).await?,
    };
    let kept = keep(f, &name, bytes)?;
    // The picture is there either way: only a scope to add is still worth
    // saying.
    if by_connector && !slack_api::one_needs_scope(state, Part::Files, &f.id) {
        slack_api::one_worked(state, Part::Files, &f.id);
    }
    Ok(kept)
}

/// A picture a link unfurls, read from its own host, never with your
/// Slack token, following redirects only to `linked_host`s.
async fn fetch_linked(f: &SlackFile) -> anyhow::Result<Vec<u8>> {
    let host = url::Url::parse(&f.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .filter(|h| linked_host(h));
    let Some(host) = host.filter(|_| f.url.starts_with("https://")) else {
        anyhow::bail!("{} isn't on Giphy or Slack", f.name);
    };
    let service = if host.ends_with("giphy.com") {
        "Giphy"
    } else {
        "Slack"
    };
    let got = crate::net::get_file_following(
        &f.url,
        &[],
        Duration::from_secs(60),
        crate::net::Audit {
            service,
            protocol: "HTTPS",
            source: "Slack view: a linked picture",
        },
        linked_host,
        LARGEST_FILE,
    )
    .await?;
    if got.status != 200 {
        anyhow::bail!("{service} answered {} for {}", got.status, f.name);
    }
    Ok(got.bytes)
}

/// A file's bytes through the connector.
async fn fetch_by_connector(call: &impl Connector, f: &SlackFile) -> anyhow::Result<Vec<u8>> {
    let answer = call
        .call(
            &format!("{SLACK}slack_read_file"),
            json!({ "file_id": f.id }),
            None,
        )
        .await?;
    // Base64 is a third longer than what it holds.
    if answer.len() > LARGEST_FILE / 3 * 4 + 4096 {
        anyhow::bail!("{} is over 10 MB", f.name);
    }
    bytes_from(&answer).ok_or_else(|| anyhow::anyhow!("no data for {}", f.name))
}

/// Keeps a file read, when its bytes are what it says, a video's first
/// frame beside it.
fn keep(f: &SlackFile, name: &str, bytes: Vec<u8>) -> anyhow::Result<PathBuf> {
    if bytes.len() > LARGEST_FILE {
        anyhow::bail!("{} is over 10 MB", f.name);
    }
    let ext = f.kind().map_or("", |k| k.1);
    if !sniffs_as(&bytes, ext) {
        anyhow::bail!("{} isn't the {} it says it is", f.name, f.mimetype);
    }
    let path = files_dir().join(name);
    std::fs::create_dir_all(files_dir())?;
    util::write_atomic(&path, bytes)?;
    if f.is_video()
        && let Some(frame) = frame_file(f)
    {
        let _ = crate::platform::video_frame(&path, &frame, SHOWN);
    }
    Ok(path)
}

fn prune(now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(files_dir()) else {
        return;
    };
    for e in entries.flatten() {
        if !fresh(&e.path(), now) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A kept picture, or a kept video's first frame, decoded and shrunk to
/// `SHOWN` pixels at most, as frames to step through: a GIF's each with
/// how long it shows (`gif_frames`), a still picture's one; `None`
/// while it isn't kept or can't be drawn. Run off the server's task, which
/// it spares hashing the frames too (`held`).
pub fn load(f: &SlackFile) -> Option<Animation> {
    let path = picture_file(f)?;
    if f.kind().is_some_and(|k| k.1 == "gif")
        && let Some(frames) = std::fs::read(&path).ok().and_then(|b| gif_frames(&b))
        && frames.len() > 1
    {
        return Some(held(frames));
    }
    let img = crate::ui::picture::decode(&path).ok()?;
    Some(held(vec![Frame {
        image: shrunk(img),
        ms: 0,
    }]))
}

/// One frame of a picture as held for drawing, and how long it shows in
/// milliseconds (0 for a still picture's one).
#[derive(Debug)]
pub struct Frame {
    pub image: RgbaImage,
    pub ms: u32,
}

fn shrunk(img: RgbaImage) -> RgbaImage {
    if img.width() > SHOWN || img.height() > SHOWN {
        image::DynamicImage::ImageRgba8(img)
            .thumbnail(SHOWN, SHOWN)
            .to_rgba8()
    } else {
        img
    }
}

/// The most a GIF's frames hold once decoded and shrunk, in bytes: past
/// it, every second frame (then every third, ...) is kept, each showing
/// for the time of those it stands for.
const FRAMES_HELD: usize = 24 * 1024 * 1024;
/// The shortest a frame shows, as browsers show a GIF whose frames ask for
/// less (or none).
const SHORTEST_FRAME_MS: u32 = 20;
/// The most frames a GIF is read for, and the largest canvas, in pixels,
/// one is decoded on.
const LONGEST_GIF: usize = 2000;
const LARGEST_CANVAS: u64 = 4096 * 4096;
const UNTIMED_FRAME_MS: u32 = 100;

/// A GIF's frames, decoded once and shrunk to `SHOWN`, each with how long
/// it shows; `None` when it can't be decoded.
pub fn gif_frames(bytes: &[u8]) -> Option<Vec<Frame>> {
    use image::AnimationDecoder;
    use image::ImageDecoder;
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    // Each frame is drawn on the whole canvas before it is shrunk.
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > LARGEST_CANVAS {
        return None;
    }
    let mut frames: Vec<Frame> = Vec::new();
    let mut held = 0;
    // Every `every`th frame is kept, the others' time added to the one
    // kept before them; doubled, the frames kept so far halved, whenever
    // they pass `FRAMES_HELD`, so no more is ever held.
    let mut every = 1;
    for (n, frame) in decoder.into_frames().enumerate() {
        // A GIF of thousands of frames is cut short rather than held whole.
        if n >= LONGEST_GIF {
            break;
        }
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).unwrap_or(0);
        let ms = if ms <= 10 {
            UNTIMED_FRAME_MS
        } else {
            ms.max(SHORTEST_FRAME_MS)
        };
        if n % every != 0
            && let Some(last) = frames.last_mut()
        {
            last.ms += ms;
            continue;
        }
        let image = shrunk(frame.into_buffer());
        held += image.as_raw().len();
        frames.push(Frame { image, ms });
        if held > FRAMES_HELD {
            frames = frames
                .chunks_mut(2)
                .map(|pair| Frame {
                    ms: pair.iter().map(|f| f.ms).sum(),
                    image: std::mem::take(&mut pair[0].image),
                })
                .collect();
            held = frames.iter().map(|f| f.image.as_raw().len()).sum();
            every *= 2;
        }
    }
    (!frames.is_empty()).then_some(frames)
}

/// A picture's frames as held for drawing, each with how long it shows.
pub type Animation = Vec<(Ready, u32)>;

/// Frames as the server holds them, each keyed once by its pixels.
pub fn held(frames: Vec<Frame>) -> Animation {
    frames
        .into_iter()
        .map(|f| {
            let content = crate::ui::images::picture_key(&f.image);
            let image = std::sync::Arc::new(f.image);
            (Ready { image, content }, f.ms)
        })
        .collect()
}

/// Each animated picture of `shown` stepped to the frame the clock shows
/// at `now`: whether any changed, and how long until the soonest next.
pub fn step(
    shown: &mut std::collections::HashMap<String, Ready>,
    animations: &std::collections::HashMap<String, Animation>,
    now: i64,
) -> (bool, Option<u32>) {
    let (mut stepped, mut next) = (false, None::<u32>);
    for (id, picture) in shown.iter_mut() {
        let Some(frames) = animations.get(id) else {
            continue;
        };
        let ms: Vec<u32> = frames.iter().map(|f| f.1).collect();
        let (i, wait) = frame_at(&ms, now);
        next = Some(next.map_or(wait, |n| n.min(wait)));
        if frames[i].0.content != picture.content {
            *picture = frames[i].0.clone();
            stepped = true;
        }
    }
    (stepped, next)
}

/// Which of frames showing for `ms` each is shown at `now` (milliseconds,
/// by the clock, so every client shows the same), and how long until the
/// next.
pub fn frame_at(ms: &[u32], now: i64) -> (usize, u32) {
    let whole: i64 = ms.iter().map(|m| i64::from(*m)).sum();
    if whole <= 0 {
        return (0, 0);
    }
    let mut at = now.rem_euclid(whole);
    for (i, m) in ms.iter().enumerate() {
        let m = i64::from(*m);
        if at < m {
            return (i, (m - at) as u32);
        }
        at -= m;
    }
    (0, ms[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREAD: &str = "=== THREAD PARENT MESSAGE ===\nFrom: Ada <ada@example.com> (U1)\nTime: 2026-11-10 13:30:12 EST\nMessage TS: 1794335412.484889\ncan <@U2|bo> look at <https://linear.app/x/issue/ABC-7/a|the bug>?\nFiles: please see below\nFiles: shot, final.png (ID: F1, image/png, 48.2 KB), clip.mov (ID: F2, video/quicktime, 2.0 MB)\n\n=== THREAD REPLIES (2 total) ===\n\n--- Reply 1 of 2 ---\nFrom: Bo (U2)\nTime: 2026-11-10 13:40:00 EST\nMessage TS: 1794336000.000100\non it\n\n--- Reply 2 of 2 ---\nFrom: Slack relay <bot@example.com> (U9)\nTime: 2026-11-10 13:41:00 EST\nMessage TS: 1794336060.000100\n\nFiles: a.pdf (ID: F3, application/pdf, 1 KB)\n";

    #[test]
    fn a_thread_is_read_with_its_files_and_reply_count() {
        let t = thread_from(THREAD, 7).unwrap();
        assert_eq!(t.replies, 2);
        assert_eq!(t.read, 7);
        assert_eq!(t.messages.len(), 3);
        let first = &t.messages[0];
        assert_eq!((first.user.as_str(), first.from.as_str()), ("U1", "Ada"));
        assert_eq!(
            first.text,
            "can @bo look at the bug?\nFiles: please see below"
        );
        assert_eq!(first.refs, ["ABC-7"], "a link's ticket kept");
        assert_eq!(
            first.files,
            [
                SlackFile {
                    id: "F1".into(),
                    name: "shot, final.png".into(),
                    mimetype: "image/png".into(),
                    url: String::new()
                },
                SlackFile {
                    id: "F2".into(),
                    name: "clip.mov".into(),
                    mimetype: "video/quicktime".into(),
                    url: String::new()
                }
            ]
        );
        assert_eq!(t.messages[2].from, "Slack relay");
        assert_eq!(t.messages[2].text, "");
        assert_eq!(
            t.files().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["F1", "F2"],
            "a PDF isn't drawn"
        );
        assert!(thread_from("nothing here", 0).is_none());
    }

    #[test]
    fn an_attachments_picture_is_read_from_the_connectors_lines() {
        let text = "=== THREAD PARENT MESSAGE ===\nFrom: Ada (U1)\nTime: x\nMessage TS: 1794335412.484889\n/giphy party\n> Attachment: party parrot\n> https://media2.giphy.com/media/abc/giphy.gif?cid=1\n> Attachment: elsewhere\n> https://example.org/a.gif\nafter\n";
        let t = thread_from(text, 0).unwrap();
        let files = &t.messages[0].files;
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].name, "party parrot");
        assert_eq!(files[0].mimetype, "image/gif");
        assert_eq!(
            files[0].url,
            "https://media2.giphy.com/media/abc/giphy.gif?cid=1"
        );
        assert!(
            t.messages[0].text.contains("party parrot"),
            "the lines stay"
        );
        assert_eq!(t.files().count(), 1);
    }

    #[test]
    fn only_giphy_and_slacks_image_hosts_over_https_are_read() {
        for host in [
            "giphy.com",
            "i.giphy.com",
            "media.giphy.com",
            "media4.giphy.com",
            "a.slack-edge.com",
            "slack-imgs.com",
        ] {
            assert!(linked_host(host), "{host}");
        }
        for host in [
            "evilgiphy.com",
            "giphy.com.example.org",
            "mediax.giphy.com",
            "slack.com",
            "files.slack.com",
            "example.org",
        ] {
            assert!(!linked_host(host), "{host}");
        }
        assert!(linked("http://media.giphy.com/a.gif", "").is_none());
        assert!(linked("https://example.org/a.gif", "").is_none());
        assert!(linked("https://media.giphy.com/a", "").is_none(), "no kind");
        assert!(linked("https://a.slack-edge.com/v.mp4", "").is_none());
        let f = linked("https://a.slack-edge.com/x/pic.JPEG", "").unwrap();
        assert_eq!(
            (f.name.as_str(), f.mimetype.as_str()),
            ("pic.JPEG", "image/jpeg")
        );
    }

    #[test]
    fn a_linked_pictures_name_is_a_hash_of_its_address_in_letters_and_digits() {
        let f = linked("https://media.giphy.com/media/a/giphy.gif?x=<../..>", "t").unwrap();
        let name = named(&f).unwrap();
        let (stem, ext) = name.split_once('.').unwrap();
        assert_eq!(ext, "gif");
        assert!(stem.bytes().all(|b| b.is_ascii_alphanumeric()), "{name}");
        let again = linked("https://media.giphy.com/media/a/giphy.gif?x=<../..>", "u").unwrap();
        assert_eq!(f.id, again.id, "the address alone names it");
        let other = linked("https://media.giphy.com/media/b/giphy.gif", "t").unwrap();
        assert_ne!(f.id, other.id);
    }

    #[test]
    fn a_gifs_frames_decode_and_step_by_their_delays() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame as GifFrame, Rgba};
        let mut bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut bytes);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for (shade, ms) in [(0u8, 50u32), (255, 200), (128, 0)] {
                let img = RgbaImage::from_pixel(4, 4, Rgba([shade, shade, shade, 255]));
                let delay = Delay::from_numer_denom_ms(ms, 1);
                enc.encode_frame(GifFrame::from_parts(img, 0, 0, delay))
                    .unwrap();
            }
        }
        let frames = gif_frames(&bytes).unwrap();
        let ms: Vec<u32> = frames.iter().map(|f| f.ms).collect();
        assert_eq!(
            ms,
            [50, 200, UNTIMED_FRAME_MS],
            "no delay shows as browsers do"
        );
        assert_eq!(frames[1].image.get_pixel(0, 0)[0], 255);
        assert_eq!(frame_at(&ms, 0), (0, 50));
        assert_eq!(frame_at(&ms, 49), (0, 1));
        assert_eq!(frame_at(&ms, 50), (1, 200));
        assert_eq!(frame_at(&ms, 300), (2, 50));
        assert_eq!(frame_at(&ms, 350), (0, 50), "it loops");
        assert_eq!(frame_at(&[0], 1234), (0, 0), "a still picture stays");
    }

    #[test]
    fn only_pictures_and_videos_whose_bytes_say_so_are_kept() {
        let file = |mimetype: &str| SlackFile {
            id: "F1".into(),
            name: "x.terminal".into(),
            mimetype: mimetype.into(),
            url: String::new(),
        };
        assert_eq!(
            named(&file("video/mp4")).as_deref(),
            Some("F1.mp4"),
            "the name's extension is never used"
        );
        assert_eq!(named(&file("application/x-terminal")), None);
        assert!(!file("video/x-anything").drawn());
        assert!(sniffs_as(b"\x89PNG\r\n\x1a\nrest", "png"));
        assert!(sniffs_as(b"\0\0\0\x18ftypmp42", "mp4"));
        assert!(
            !sniffs_as(b"<?xml version=\"1.0\"?><plist>", "mp4"),
            "a plist claiming to be a video"
        );
    }

    /// Answers the read-thread tool with two pages.
    struct Pages;

    impl Connector for Pages {
        fn call(
            &self,
            _tool: &str,
            input: Value,
            _timeout: Option<std::time::Duration>,
        ) -> impl std::future::Future<Output = Result<String, crate::connector::ConnectorError>> + Send
        {
            let answer = if input.get("cursor").is_none() {
                json!({ "messages": "=== THREAD PARENT MESSAGE ===\nFrom: Ada (U1)\nMessage TS: 1.0\nfirst\n\n=== THREAD REPLIES (2 total) ===\n\n--- Reply 1 of 2 ---\nFrom: Bo (U2)\nMessage TS: 2.0\nsecond\n", "pagination_info": "use cursor `next=`" })
            } else {
                json!({ "messages": "--- Reply 2 of 2 ---\nFrom: Cy (U3)\nMessage TS: 3.0\nthird\n" })
            };
            std::future::ready(Ok(answer.to_string()))
        }
    }

    #[test]
    fn a_thread_is_read_page_by_page() {
        let t = util::block_on(read_thread(&Pages, "C1", "1.0", 0)).unwrap();
        let texts: Vec<&str> = t.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["first", "second", "third"]);
        assert_eq!(t.replies, 2);
    }

    #[test]
    fn a_thread_of_no_message_still_saved_is_handed_back() {
        let state = std::env::temp_dir().join(format!(
            "sb-slack-let-go-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        std::fs::create_dir_all(&state).unwrap();
        let asked = [("C1".to_string(), "1.0".to_string())];
        let read_now = util::block_on(read_threads(&state, &Pages, None, &asked, 7)).unwrap();
        assert!(read(&state).is_empty());
        assert_eq!(read_now.let_go["C1:1.0"].messages.len(), 3);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn a_files_bytes_come_from_a_data_uri_or_the_longest_base64() {
        let png = util::base64(b"\x89PNG not really");
        assert_eq!(
            bytes_from(&format!("File ID: F1\ndata:image/png;base64,{png}\n")).unwrap(),
            b"\x89PNG not really"
        );
        let long = vec![7u8; 300];
        let answer = json!({ "content": format!("short AAAA then {}", util::base64(&long)) });
        assert_eq!(bytes_from(&answer.to_string()).unwrap(), long);
        assert!(bytes_from("no data").is_none());
    }

    #[test]
    fn the_skills_threads_are_kept_only_for_messages_still_saved() {
        let state = std::env::temp_dir().join(format!(
            "sb-slack-threads-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        std::fs::create_dir_all(&state).unwrap();
        let now = util::now_ms();
        let ts = format!("{:.6}", now as f64 / 1000.0 - 60.0);
        std::fs::write(
            slack::file(&state),
            json!({ "checked": now, "items": [{ "kind": "thread", "channel": "C1", "ts": ts, "thread": "1794335412.484889" }] }).to_string(),
        )
        .unwrap();
        let found = [
            json!({ "channel": "C1", "thread": "1794335412.484889", "text": THREAD }),
            json!({ "channel": "C9", "thread": "1.0", "text": json!({ "messages": THREAD }).to_string() }),
            json!({ "channel": "C1;rm", "thread": "1.0", "text": THREAD }),
        ];
        assert_eq!(
            save_found(&state, &found, now).unwrap(),
            2,
            "a bad channel ID is left out"
        );
        let kept = read(&state);
        assert_eq!(
            kept.keys().collect::<Vec<_>>(),
            ["C1:1794335412.484889"],
            "a thread of no saved message isn't kept"
        );
        assert_eq!(kept["C1:1794335412.484889"].replies, 2);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn a_look_reads_the_threads_with_something_newer_than_what_is_kept() {
        let m = |channel: &str, ts: &str, thread: Option<&str>| slack::Message {
            kind: "thread".into(),
            channel: channel.into(),
            ts: ts.into(),
            thread: thread.map(str::to_string),
            ..Default::default()
        };
        let saved = slack::Saved {
            items: vec![
                m("C1", "10.0", Some("5.0")),
                m("C1", "12.0", Some("5.0")),
                m("C2", "11.0", Some("3.0")),
                m("C3", "13.0", None),
                m("C4", "9.0", Some("1.0")),
            ],
            replied: [
                ("C5:2.0".to_string(), json!("14.0")),
                ("C6:2.0".to_string(), json!("15.0")),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let mut kept = BTreeMap::new();
        kept.insert(
            "C5:2.0".to_string(),
            Thread {
                messages: vec![Said {
                    ts: "2.0".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        kept.insert(
            "C2:3.0".to_string(),
            Thread {
                messages: vec![Said {
                    ts: "11.0".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        assert_eq!(
            wanted(&saved, &kept, 8),
            [
                ("C5".to_string(), "2.0".to_string()),
                ("C1".to_string(), "5.0".to_string()),
                ("C4".to_string(), "1.0".to_string())
            ],
            "newest first, a kept thread you wrote in since too; the kept one, the message in no thread and a thread not kept you wrote in left out"
        );
        assert_eq!(wanted(&saved, &kept, 1).len(), 1);
        // A reaction in a kept thread read before it came reads it again,
        // though its message is no newer than the thread.
        let reacted = |at: &str| slack::Saved {
            items: vec![slack::Message {
                reaction: Some(slack::Reaction {
                    name: "tada".into(),
                    user: "UDEE".into(),
                    from: "Dee".into(),
                    at: at.into(),
                }),
                ..m("C2", "11.0", Some("3.0"))
            }],
            ..Default::default()
        };
        kept.get_mut("C2:3.0").unwrap().read = 20_000;
        assert_eq!(
            wanted(&reacted("21.0"), &kept, 8),
            [("C2".to_string(), "3.0".to_string())]
        );
        assert!(wanted(&reacted("19.0"), &kept, 8).is_empty(), "read since");
    }
}

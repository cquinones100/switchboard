//! The server's side of the day: what the sidebar daemon's timers did for
//! it (lib/sidebar/daemon.js's `feed`, `slackLook`, `standup` and the
//! notifications), run from the server's tick. Its `todo`, `meetings` and
//! `keepUp` (the Calendar and Slack tabs) are starter routines now
//! (src/routines/starters.rs).
//! Each lookup starts in a background task, at most one of a kind at a
//! time, and answers with its `Event::Part`; the views and notifications are
//! worked out on the tick from what was last answered and from small files,
//! and kept here for mission control and the sidebar to read.
//!
//! The calendar feed and the Slack look pause while you're away, but for
//! their first look after starting (`Server::away`), and both run on your
//! return; the standup carries on.
//!
//! The connectors down are asked about again here too, as soon as `/mcp`
//! writes Claude Code's config, and every minute while the Slack view shows
//! Slack missing (`connector::Watch`), so a reconnect shows in seconds.
//!
//! With a Slack sign-in of your own (`slack_user`), your reminders are
//! read every `slack_user::REMINDERS_MS` while you're here and when you go
//! to the Slack view, and a message whose thread you open there is marked
//! read in Slack (Settings' `slack_mark_read`), each in a task of its own,
//! where the token is read.

use crate::settings::Key;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use jiff::Zoned;
use serde_json::Value;

mod told;

use super::calendar::{self, CalEvent, Feed, Fetched, Rsvp, SavedDay};
use super::{
    Claude, ClaudeAsk, Dirs, changes, log, new_notes, slack, slack_api, slack_live, slack_look,
    slack_thread, slack_user, standup,
};
use crate::connector::Connection;
use crate::items::{Item, ViewData};
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Event};
use crate::mux::upgrade::Handover;
use crate::sidebar::serve::Notices;
use crate::{connector, settings, util};

/// What the background tasks answer with.
#[derive(Debug)]
pub enum DayEvent {
    Feed(Fetched),
    /// A look's line for the log, and, when Slack refused the look for its
    /// rate limit, when Slack asked it to wait until.
    SlackLooked(Result<String, String>, Option<i64>),
    /// The threads a look found something new in, read.
    SlackThreadsRead(Result<slack_thread::Read, String>),
    /// The chosen Slack message's thread read, by its key, given when it
    /// isn't kept.
    SlackThread(String, Result<Option<slack_thread::Thread>, String>),
    /// A Slack file read and kept, by its ID.
    SlackFile(String, Result<(), String>),
    /// `slack-threads.json` read, as it was at its modified time.
    SlackThreads(
        Option<std::time::SystemTime>,
        BTreeMap<String, slack_thread::Thread>,
    ),
    /// A kept Slack picture decoded, by its file's ID: its frames, a GIF's
    /// several.
    SlackPicture(String, Option<slack_thread::Animation>),
    /// Time for a GIF shown beside the Slack list to step to its next frame.
    SlackFrame,
    /// What the connection for Slack messages as they're posted said.
    SlackLive(slack_live::Live),
    /// Your Slack reminders read, with a line for the log.
    SlackReminders(Result<String, String>),
    /// A message marked read in Slack, or why it couldn't be: whether the
    /// mark moved, since Slack may have had it read already.
    SlackMarked {
        channel: String,
        ts: String,
        result: Result<bool, String>,
    },
    /// A connector down asked about again at `at`, with what Claude Code
    /// said of it; `client` the one that asked by hand, else the watch did.
    Connector {
        service: String,
        at: i64,
        connection: Connection,
        client: Option<ClientId>,
    },
    /// A note's writing ended: what to log, and whether it should be tried
    /// again later.
    Noted {
        job: Job,
        log: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Standup,
}

/// What the server keeps of your day.
#[derive(Default)]
pub struct Day {
    /// The Calendar view, as last worked out.
    pub calendar: ViewData,
    /// The Slack view, as last worked out.
    pub slack: ViewData,
    pub(crate) feed: Feed,
    saved: calendar::Saved,
    started: Option<i64>,
    away: bool,
    feed_asked: Option<i64>,
    feed_busy: bool,
    slack_asked: Option<i64>,
    slack_busy: bool,
    /// Slack's asking the look to slow down.
    slack_pace: slack_look::Pace,
    /// The connection taking Slack messages as they're posted, while
    /// `slack_live::wanted`; whether it is up, and why it last went down.
    slack_live: Option<tokio::task::JoinHandle<()>>,
    /// The sign-in file's modified time as the connection started, so a
    /// token stored anew starts it again.
    slack_live_signed: Option<std::time::SystemTime>,
    slack_live_up: bool,
    /// A look the connection asked for (connected again, or a message it
    /// couldn't read), kept until one starts.
    slack_catch_up: bool,
    slack_live_down: Option<String>,
    minute: Option<i64>,
    standup_tried: i64,
    busy: Vec<Job>,
    calendar_kept: bool,
    slack_kept: bool,
    /// The Slack threads kept (`slack-threads.json`), as last read.
    slack_threads: BTreeMap<String, slack_thread::Thread>,
    /// Those read for a notification whose message the Slack view no longer
    /// lists, which the file doesn't keep.
    slack_threads_let_go: HashMap<String, slack_thread::Thread>,
    slack_threads_at: Option<std::time::SystemTime>,
    slack_threads_loading: bool,
    /// The threads and files asked for once the Slack view's message is
    /// chosen, and when, so one that fails, or was just read, waits
    /// `SLACK_RETRY_MS`; one of each at a time.
    slack_reading: HashMap<String, i64>,
    slack_fetching: HashMap<String, i64>,
    slack_thread_busy: bool,
    /// The threads a look found something new in being read, and whether
    /// they were asked for again meanwhile.
    slack_wanted_busy: bool,
    slack_wanted_again: bool,
    /// The file being read, one at a time, by its ID.
    slack_file_busy: Option<String>,
    /// The pictures decoded for drawing, by file ID, the oldest let go
    /// past `SLACK_PICTURES`; and those being decoded.
    slack_pictures: HashMap<String, crate::mission::diagrams::Ready>,
    slack_picture_order: VecDeque<String>,
    slack_decoding: HashSet<String>,
    /// A GIF's frames decoded for drawing, each with how long it shows, by
    /// file ID, held and let go with its `slack_pictures` entry; and
    /// whether its next frame is timed.
    slack_animations: HashMap<String, slack_thread::Animation>,
    slack_frame_pending: bool,
    /// When each held picture was last asked for by a client's Slack view
    /// or stepped on one, by file ID.
    slack_asked_at: HashMap<String, i64>,
    /// The GIFs held as their first frame for lack of room, when each was
    /// last decoded and how many bytes its frames hold, tried again every
    /// `SLACK_ASKED_MS` while shown, once there could be room.
    slack_stilled: HashMap<String, (i64, usize)>,
    /// Kept files that couldn't be drawn (a video with no first frame, a
    /// damaged picture), and when, so each is tried again only after
    /// `SLACK_RETRY_MS`.
    slack_undrawable: HashMap<String, i64>,
    /// Why each thread that failed to read did, until it is read.
    slack_thread_failed: HashMap<String, (i64, String)>,
    /// The files that failed to read, until one is read.
    slack_file_failed: HashMap<String, String>,
    /// When the last read of each file, and of each thread by its key, ended.
    slack_arrived: HashMap<String, i64>,
    /// When your Slack reminders were last asked for, and whether they
    /// are being read.
    reminders_asked: Option<i64>,
    reminders_busy: bool,
    /// How far each conversation was last marked read in Slack from here
    /// (or is being), by its ts, and when: the same message opened again
    /// within `SLACK_MARK_AGAIN_MS` asks Slack nothing, and after it asks
    /// again, since you may have marked it unread there since.
    slack_marked: HashMap<String, (f64, i64)>,
    /// The messages that couldn't be marked read, `<channel>:<ts>`, each
    /// with why, until one in its conversation is.
    slack_mark_failed: HashMap<String, String>,
    /// The message whose thread the Slack board shows, `(channel, ts)`,
    /// since when, and whether it has been marked read for it.
    slack_pane: Option<((String, String), i64, bool)>,
    /// When to ask about the connectors down again, whether the watch's
    /// asking is under way, and when a view showing each service missing
    /// was last in front.
    connectors: connector::Watch,
    connectors_busy: usize,
    connector_shown: HashMap<String, i64>,
}

/// A Slack file `p` can show: its ID, its name, where it is kept, and
/// whether it is a video.
pub type Playable = (String, String, std::path::PathBuf, bool);

/// What the Slack board draws beyond its items for its chosen message
/// (`Day::slack_extras`).
#[derive(Default)]
pub struct SlackExtras {
    /// Whether its thread or a file of it is being read, or is about to be.
    pub reading: bool,
    /// Its thread, once read.
    pub thread: Option<slack_thread::Thread>,
    /// Its thread's pictures decoded, by file ID.
    pub pictures: HashMap<String, crate::mission::diagrams::Ready>,
    /// Why its thread couldn't be read, when it couldn't.
    pub failed: Option<String>,
    /// Its thread's files that couldn't be read, by ID.
    pub unread: HashMap<String, String>,
    /// Its thread's files kept on this computer, by ID, which `p` shows.
    pub kept: HashSet<String>,
}

/// A Slack message's thread (`Day::slack_thread_of`).
#[derive(Default)]
struct ThreadRead {
    thread: Option<slack_thread::Thread>,
    /// Why it couldn't be read, when it couldn't.
    failed: Option<String>,
    reading: bool,
}

/// How long a thread just read may take to be taken in from its file.
const SLACK_TAKEN_MS: i64 = 10_000;
/// How long a thread the file doesn't keep is held after it was read.
const SLACK_HELD_MS: i64 = 60 * 60_000;

/// How long a thread or file that failed to read waits before it is asked
/// for again, and how many decoded pictures are held.
const SLACK_RETRY_MS: i64 = 2 * 60_000;
const SLACK_PICTURES: usize = 32;
/// How many bytes a GIF's frames hold.
fn frames_bytes(frames: &slack_thread::Animation) -> usize {
    frames.iter().map(|(r, _)| r.image.as_raw().len()).sum()
}

/// The most the GIFs' decoded frames held hold together, in bytes.
const SLACK_FRAMES_HELD: usize = 96 * 1024 * 1024;
/// How long since a Slack view last asked for a picture before its GIF's
/// frames may be let go for another's.
const SLACK_ASKED_MS: i64 = 30_000;

const FEED_FIRST_MS: i64 = 3_000;
const SLACK_FIRST_MS: i64 = 11_000;
const MINUTE_MS: i64 = 60_000;
// Going to the Slack view asks for a look when the last is older than this.
const SLACK_NOW_MS: i64 = 60_000;
/// How long a message's thread shows on the Slack board before it counts
/// as opened, and is marked read in Slack.
const SLACK_PANE_READ_MS: i64 = 2_000;
const REMINDERS_FIRST_MS: i64 = 13_000;
/// How long a mark made from here stands before the same message opened
/// again asks Slack how far you have read once more.
const SLACK_MARK_AGAIN_MS: i64 = 60_000;
/// How long a view showing a connector missing counts as in front after
/// mission control last made it ready.
const SHOWN_FOR_MS: i64 = 10_000;

// How often the look runs: Settings' `slack_look_every`, never under a
// minute while it reads through the connector rather than your token, as it
// does while the token's look fails. Two small files say whether it does.
// While messages come as they're posted (`live`), only every
// `slack_live::CATCH_UP_MS`, as a catch-up.
fn slack_look_every(dirs: &Dirs, live: bool) -> i64 {
    let by_token = settings::is_on(Key::SLACK_TOKEN_READS)
        && slack_user::signed_in(&dirs.state).is_some()
        && slack_api::look_works(&dirs.state);
    let every = slack_look::look_every(settings::cached(Key::SLACK_LOOK_EVERY).as_ref(), by_token);
    if live {
        every.max(slack_live::CATCH_UP_MS)
    } else {
        every
    }
}

fn due(last: Option<i64>, every: i64, started: i64, first: i64, now: i64) -> bool {
    match last {
        Some(at) => now - at >= every,
        None => now - started >= first,
    }
}

impl Part for Day {
    fn name(&self) -> &'static str {
        "your day"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<DayEvent>() {
            self.event(ctx, *event);
        }
    }

    fn hand_over(&self, handover: &mut Handover) {
        handover.invitations = self.feed.answered.clone();
    }

    fn take_up(&mut self, _: &mut dyn Ctx, handover: &Handover) {
        self.feed.answered = handover.invitations.clone();
    }
}

impl Day {
    /// Today's events, from the feed or /today, for the parts that want them
    /// (the next meeting, the notifications).
    pub fn today(&mut self, dirs: &Dirs, now: &Zoned) -> Option<SavedDay> {
        let saved = self.saved.read(&dirs.state).cloned();
        calendar::read_day(&self.feed, saved.as_ref(), &util::ymd(now))
    }

    /// The day's part of the tick: start what is due, then work out the
    /// views and notifications again.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let now = util::local_now();
        let ms = now.timestamp().as_millisecond();
        let dirs = Dirs::here();
        self.slack_threads_let_go
            .retain(|_, t| ms - t.read < SLACK_HELD_MS);
        let started = *self.started.get_or_insert(ms);
        let away = ctx.away();
        if self.away && !away {
            log(&dirs.state, "back: catching up");
            self.feed_asked = None;
            self.slack_asked = None;
            self.started = Some(ms - SLACK_FIRST_MS);
        }
        self.away = away;
        let started = self.started.unwrap_or(started);
        // The first look after starting goes out with no one there too, as
        // the daemon's first timeouts weren't held while you were away.
        if (!away || self.feed_asked.is_none())
            && !self.feed_busy
            && due(
                self.feed_asked,
                calendar::FEED_POLL_MS,
                started,
                FEED_FIRST_MS,
                ms,
            )
        {
            self.read_feed(ctx);
        }
        if (!away || self.slack_asked.is_none())
            && settings::is_on(Key::SLACK_BACKGROUND)
            && settings::is_on(Key::VIEW_SLACK)
            && due(
                self.slack_asked,
                self.slack_pace
                    .every(slack_look_every(&dirs, self.slack_live_up)),
                started,
                SLACK_FIRST_MS,
                ms,
            )
        {
            self.look_at_slack(ctx);
        }
        self.slack_live_tick(ctx, &dirs);
        // A catch-up the connection asked for, once a look can start, and
        // never sooner than the schedule's time after the last, however many
        // messages it couldn't read.
        if self.slack_catch_up
            && !away
            && settings::is_on(Key::SLACK_BACKGROUND)
            && settings::is_on(Key::VIEW_SLACK)
            && self
                .slack_asked
                .is_none_or(|at| ms - at >= slack_look_every(&dirs, false))
        {
            self.look_at_slack(ctx);
        }
        if !away
            && due(
                self.reminders_asked,
                slack_user::REMINDERS_MS,
                started,
                REMINDERS_FIRST_MS,
                ms,
            )
        {
            self.read_reminders(ctx);
        }
        // A thread shown on the Slack board long enough is opened.
        if let Some((message, since, marked)) = &mut self.slack_pane
            && !*marked
            && ms - *since >= SLACK_PANE_READ_MS
        {
            *marked = true;
            let (channel, ts) = message.clone();
            self.slack_mark_read(ctx, &channel, &ts);
        }
        self.connectors_tick(ctx, ms);
        if due(self.minute, MINUTE_MS, started, 9_000, ms) {
            self.minute = Some(ms);
            settings::turn_on_found();
            self.minute(ctx, &dirs, &now);
        }
        self.views(ctx, &dirs, &now);
    }

    /// The day's events.
    fn event(&mut self, ctx: &mut dyn Ctx, event: DayEvent) {
        let dirs = Dirs::here();
        match event {
            DayEvent::Feed(fetched) => {
                self.feed_busy = false;
                // Your calendar read here is the Calendar used here.
                if matches!(fetched, calendar::Fetched::Day(..)) {
                    settings::turn_on_where_it_works(Key::VIEW_CALENDAR);
                }
                if let Fetched::Failed(why) = &fetched {
                    log(&dirs.state, why);
                }
                self.feed.take(fetched, util::now_ms());
            }
            DayEvent::SlackLooked(result, slowed) => {
                self.slack_busy = false;
                if let Some(until) = slowed {
                    self.slack_pace.slow_down(until);
                }
                let looked = result.is_ok();
                match result {
                    Ok(line) => log(&dirs.state, &line),
                    Err(e) => log(&dirs.state, &format!("slack: {e}")),
                }
                if looked {
                    self.read_wanted_threads(ctx);
                }
            }
            // Said by a connection already ended, once it no longer counts.
            DayEvent::SlackLive(slack_live::Live::Up | slack_live::Live::Down(_))
                if self.slack_live.is_none() => {}
            DayEvent::SlackLive(live) => match live {
                // Connected; the looks slow down only once a message for you
                // has come through it, so an app that delivers none of yours
                // leaves them on their schedule.
                slack_live::Live::Up => {
                    log(&dirs.state, "slack: taking messages as they're posted");
                    self.slack_live_down = None;
                    // What was posted while it was down, once a look can
                    // start while you're here.
                    self.slack_catch_up = true;
                }
                slack_live::Live::Down(why) => {
                    log(&dirs.state, &format!("slack: live messages down: {why}"));
                    self.slack_live_up = false;
                    self.slack_live_down = Some(why);
                }
                slack_live::Live::Wait(until) => self.slack_pace.hold_until(until),
                slack_live::Live::Took(Ok(0)) => self.slack_live_up = true,
                slack_live::Live::Took(Ok(n)) => {
                    self.slack_live_up = true;
                    log(&dirs.state, &format!("slack: {n} taken as posted"));
                    self.read_wanted_threads(ctx);
                }
                slack_live::Live::Took(Err(e)) => {
                    log(&dirs.state, &format!("slack: a message as posted: {e}"));
                    // The message is lost to the connection: a look finds it.
                    self.slack_catch_up = true;
                }
            },
            DayEvent::SlackThreadsRead(result) => {
                self.slack_wanted_busy = false;
                match result {
                    Ok(read) => {
                        if read.read > 0 {
                            log(&dirs.state, &format!("slack: {} threads read", read.read));
                        }
                        // Said in the pane of the thread that failed.
                        let at = util::now_ms();
                        for (key, why) in read.failed {
                            log(&dirs.state, &format!("slack: thread {key}: {why}"));
                            // Choosing it waits as a look does.
                            self.slack_reading.insert(key.clone(), at);
                            self.slack_arrived.insert(key.clone(), at);
                            self.slack_thread_failed.insert(key, (at, why));
                        }
                    }
                    Err(e) => log(&dirs.state, &format!("slack: threads not kept ({e})")),
                }
                if std::mem::take(&mut self.slack_wanted_again) {
                    self.read_wanted_threads(ctx);
                }
            }
            DayEvent::SlackThread(key, result) => {
                self.slack_thread_busy = false;
                self.slack_arrived.insert(key.clone(), util::now_ms());
                match result {
                    Ok(let_go) => {
                        // Marked asked as it ends, however long the read
                        // took, so a draw before the file it wrote is taken
                        // in (`slack_threads_changed`) doesn't read it
                        // again.
                        self.slack_reading.insert(key.clone(), util::now_ms());
                        self.slack_thread_failed.remove(&key);
                        if let Some(thread) = let_go {
                            self.slack_threads_let_go.insert(key, thread);
                        }
                    }
                    Err(e) => {
                        log(&dirs.state, &format!("slack: thread {key}: {e}"));
                        // Its wait starts as it fails.
                        self.slack_reading.insert(key.clone(), util::now_ms());
                        self.slack_thread_failed.insert(key, (util::now_ms(), e));
                    }
                }
            }
            DayEvent::SlackFile(id, result) => {
                self.slack_file_busy = None;
                self.slack_arrived.insert(id.clone(), util::now_ms());
                match result {
                    Ok(()) => {
                        self.slack_fetching.remove(&id);
                        self.slack_file_failed.remove(&id);
                    }
                    Err(e) => {
                        log(&dirs.state, &format!("slack: file {id}: {e}"));
                        // Its wait starts as it fails, so the files after it
                        // get their turn first.
                        self.slack_fetching.insert(id.clone(), util::now_ms());
                        self.slack_file_failed.insert(id, e);
                    }
                }
            }
            DayEvent::SlackThreads(at, threads) => {
                self.slack_threads_loading = false;
                self.slack_threads_at = at;
                // A thread read since it last failed has recovered.
                self.slack_thread_failed
                    .retain(|key, (at, _)| threads.get(key).is_none_or(|t| t.read < *at));
                // A thread taken in fresh needs no wait to keep it from being
                // read again; one that failed keeps its wait, and so does one
                // whose snapshot is still from before its read. A wait that
                // has run out holds nothing back, so it goes too.
                let now = util::now_ms();
                self.slack_reading.retain(|key, at| {
                    let fresh = threads
                        .get(key)
                        .is_some_and(|t| now - t.read < slack_thread::STALE_MS);
                    now - *at < SLACK_RETRY_MS
                        && (!fresh || self.slack_thread_failed.contains_key(key))
                });
                for (key, thread) in &threads {
                    if self.slack_threads.get(key) != Some(thread) {
                        self.slack_arrived.insert(key.clone(), now);
                    }
                }
                self.slack_threads = threads;
            }
            DayEvent::SlackPicture(id, frames) => {
                self.slack_decoding.remove(&id);
                let frames = frames.unwrap_or_default();
                match frames.first() {
                    None => {
                        self.slack_undrawable.insert(id.clone(), util::now_ms());
                    }
                    Some((first, _)) => {
                        self.slack_pictures.insert(id.clone(), first.clone());
                        self.slack_picture_order.retain(|o| *o != id);
                        self.slack_picture_order.push_back(id.clone());
                        self.slack_asked_at.insert(id.clone(), util::now_ms());
                    }
                }
                if frames.len() > 1 {
                    self.slack_hold_frames(id, frames);
                }
                while self.slack_picture_order.len() > SLACK_PICTURES {
                    if let Some(old) = self.slack_picture_order.pop_front() {
                        self.slack_pictures.remove(&old);
                        self.slack_animations.remove(&old);
                        self.slack_asked_at.remove(&old);
                        self.slack_stilled.remove(&old);
                    }
                }
            }
            // Stepping a GIF works out no view again.
            DayEvent::SlackFrame => return self.slack_frame(ctx),
            DayEvent::SlackReminders(result) => {
                self.reminders_busy = false;
                match result {
                    Ok(line) => log(&dirs.state, &line),
                    Err(e) => log(&dirs.state, &format!("slack: reminders: {e}")),
                }
            }
            DayEvent::SlackMarked {
                channel,
                ts,
                result,
            } => match result {
                Ok(moved) => {
                    if moved {
                        log(&dirs.state, &format!("slack: marked {channel} read"));
                    }
                    // Slack has it read up to `ts`: a failure past it stands.
                    let read_to = ts.parse::<f64>().unwrap_or(0.0);
                    self.slack_mark_failed.retain(|key, _| {
                        key.strip_prefix(&format!("{channel}:"))
                            .is_none_or(|t| t.parse::<f64>().unwrap_or(0.0) > read_to)
                    });
                }
                Err(why) => {
                    log(&dirs.state, &format!("slack: marking {channel}: {why}"));
                    // Opening it again tries again.
                    self.slack_marked.remove(&channel);
                    self.slack_mark_failed
                        .insert(format!("{channel}:{ts}"), why);
                }
            },
            DayEvent::Connector {
                service,
                at,
                connection,
                client,
            } => {
                if client.is_none() {
                    self.connectors_busy = self.connectors_busy.saturating_sub(1);
                }
                connector::took(&service, at, connection);
                log(&dirs.state, &format!("connector: {service} {connection:?}"));
                match connection {
                    Connection::Connected => {
                        let words = format!("{service} is connected again.");
                        match client {
                            Some(c) => ctx.mission_note(c, words),
                            None => ctx.say(None, &words),
                        }
                        if service == "Slack" {
                            // The threads that failed for it are read
                            // again, rather than after their wait.
                            self.slack_thread_failed.clear();
                            self.slack_reading.clear();
                            // While messages come as they're posted, the
                            // catch-up keeps its own time.
                            if settings::is_on(Key::SLACK_BACKGROUND)
                                && !ctx.away()
                                && !self.slack_live_up
                            {
                                self.look_at_slack(ctx);
                            }
                        }
                    }
                    Connection::NotConnected => {
                        if let Some(c) = client {
                            ctx.mission_note(
                                c,
                                format!("{service} still isn't connected: run /mcp in Claude."),
                            );
                        }
                    }
                    Connection::Unknown => {
                        if let Some(c) = client {
                            ctx.mission_note(
                                c,
                                format!("Claude Code didn't say whether {service} is connected."),
                            );
                        }
                    }
                }
            }
            DayEvent::Noted { job, log: lines } => {
                self.busy.retain(|j| *j != job);
                for line in lines {
                    log(&dirs.state, &line);
                }
            }
        }
        self.views(ctx, &dirs, &util::local_now());
    }

    // ── What mission control calls ──────────────────────────────────────────

    /// Going to the Calendar view reads the feed again, at most a minute
    /// apart.
    pub fn calendar_opened(&mut self, ctx: &mut dyn Ctx) {
        let ms = util::now_ms();
        if self.feed_asked.is_none_or(|at| ms - at > MINUTE_MS) {
            self.read_feed(ctx);
        }
    }

    /// The Calendar view looked at whole (a key pressed with it in front,
    /// nothing over it): today as it is now is seen, so its changes leave
    /// the notifications.
    pub fn calendar_looked_at(&mut self, ctx: &mut dyn Ctx) {
        // Read there, every change the day had.
        let shown: Vec<String> = ctx
            .part::<Notices>()
            .list
            .get("calendar")
            .map(|items| items.iter().map(|i| i.id.clone()).collect())
            .unwrap_or_default();
        for id in shown {
            ctx.notice_history_mark(
                "calendar",
                &id,
                crate::sidebar::history::Sidebar::Read,
                false,
            );
        }
        let dirs = Dirs::here();
        let now = util::local_now();
        if let Some(day) = self.today(&dirs, &now) {
            changes::calendar_seen(&dirs.state, &day, now.time_zone());
        }
        self.views(ctx, &dirs, &now);
    }

    /// An invitation answered from mission control: the event has the answer at
    /// once, none for one that failed, and the feed is read again.
    pub fn invitation_answered(&mut self, ctx: &mut dyn Ctx, given: Option<(&CalEvent, Rsvp)>) {
        if let Some((event, answer)) = given {
            self.feed.answered(event, answer, util::now_ms());
        }
        self.read_feed(ctx);
        self.views(ctx, &Dirs::here(), &util::local_now());
    }

    /// Going to the Slack view asks for a look now, when the last is over a
    /// minute old: the server's own look, or, with slack_background off, the
    /// Slack routine run now (or its tab, open, asked to look between runs).
    pub fn slack_opened(&mut self, ctx: &mut dyn Ctx) {
        let dirs = Dirs::here();
        let ms = util::now_ms();
        if self
            .reminders_asked
            .is_none_or(|at| ms - at >= SLACK_NOW_MS)
        {
            self.read_reminders(ctx);
        }
        // While messages come as they're posted, going to the view looks no
        // more often than the catch-up does.
        let fresh = if self.slack_live_up {
            slack_live::CATCH_UP_MS
        } else {
            SLACK_NOW_MS
        };
        if slack::read(&dirs.state).is_some_and(|d| ms - d.checked < fresh)
            || self.slack_asked.is_some_and(|at| ms - at < fresh)
        {
            return;
        }
        if settings::is_on(Key::SLACK_BACKGROUND) {
            self.look_at_slack(ctx);
            return;
        }
        // The Slack routine, which keeps its own pause and setting; else a
        // tab named Slack that is no routine's (one the server opened looping
        // /slack-updates before the starters, beside which the starter was
        // made paused) is asked as before.
        #[cfg(feature = "routines")]
        if ctx.with(|p: &mut crate::routines::Routines, ctx| {
            p.run_starter(ctx, crate::routines::starters::Kind::Slack)
        }) == Some(true)
        {
            self.slack_asked = Some(ms);
            log(&dirs.state, "slack: ran the Slack routine");
            return;
        }
        if !self.slack_kept {
            return;
        }
        // The Slack tab's Claude, idle between its ticks (or with only its
        // loop's background work going): asked to look now, the command
        // typed and then Enter on its own, a moment later, as send-keys -l
        // and send-keys Enter did, so Enter never reaches Claude Code before
        // it has taken the command in.
        use crate::sidebar::model::TabState;
        let pane = ctx
            .sidebar_all_tabs()
            .into_iter()
            .filter(|t| ctx.tab_own_name(t.id).unwrap_or(&t.name) == "Slack")
            .filter(|t| {
                ctx.tab(t.id)
                    .is_none_or(|tab| !tab.opts.contains_key(crate::tabs::ROUTINE_MARK))
            })
            .filter(|t| t.claude.is_some())
            .filter(|t| matches!(t.state, TabState::Idle | TabState::Background))
            .find_map(|t| t.claude_pane);
        let Some(pane) = pane else {
            return;
        };
        self.slack_asked = Some(ms);
        let enter = crate::mux::input::Key::new(
            crate::mux::input::KeyCode::Enter,
            crate::mux::input::Mods::NONE,
        );
        use crate::agent::screen::Press;
        ctx.type_into_claude(
            pane,
            vec![
                Press::Text("/slack-updates".into()),
                Press::Settle,
                Press::Key(enter),
            ],
        );
        log(&dirs.state, "slack: asked the Slack tab to look now");
    }

    /// Leaving the Slack view: what its look brought is seen, or with
    /// `only`, those messages alone (the board showed no others).
    pub fn slack_left(&mut self, ctx: &mut dyn Ctx, only: Option<Vec<Item>>) {
        self.slack_pane = None;
        let reminders_of = |items: &[Item]| -> Vec<String> {
            items
                .iter()
                .filter_map(|i| i.data.get("reminder")?.as_str().map(str::to_string))
                .collect()
        };
        let seen = reminders_of(only.as_deref().unwrap_or(&self.slack.items));
        if !seen.is_empty() {
            let ids: Vec<&str> = seen.iter().map(String::as_str).collect();
            slack_user::mark_seen(&Dirs::here().state, &ids);
        }
        if let Some(items) = only {
            let dirs = Dirs::here();
            let now = util::now_ms();
            // Its threads read as far as the look that showed them, as
            // leaving the whole look would have them.
            let checked = slack::read(&dirs.state).map_or(now, |d| d.checked);
            for item in &items {
                let (_, id) = crate::mission::choices::notice_of(item);
                ctx.notice_history_mark(
                    "slack",
                    &id,
                    crate::sidebar::history::Sidebar::Read,
                    false,
                );
                if let Some(m) = item.data.get("message") {
                    let get = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
                    slack::mark_item_seen(&dirs.state, get("channel"), get("ts"), now);
                }
                if let Some(thread) = item.data.get("thread").and_then(Value::as_str) {
                    slack::mark_thread_read(&dirs.state, thread, checked);
                }
            }
            self.views(ctx, &dirs, &util::local_now());
            return;
        }
        // Read there, as the history says before their list lets them go.
        let shown: Vec<String> = ctx
            .part::<Notices>()
            .list
            .get("slack")
            .map(|items| items.iter().map(|i| i.id.clone()).collect())
            .unwrap_or_default();
        for id in shown {
            ctx.notice_history_mark("slack", &id, crate::sidebar::history::Sidebar::Read, false);
        }
        let dirs = Dirs::here();
        slack::mark_seen(&dirs.state);
        self.views(ctx, &dirs, &util::local_now());
    }

    /// A Slack message acted on from its menu (an item of the Slack view or
    /// of the "slack" notifications): seen, on its own.
    pub fn slack_item_acted(&mut self, ctx: &mut dyn Ctx, item: &Item) {
        let dirs = Dirs::here();
        // A thread's row on the Slack board, every message it stands for.
        for item in crate::mission::slack_board::members(item) {
            let (_, id) = crate::mission::choices::notice_of(&item);
            ctx.notice_history_mark("slack", &id, crate::sidebar::history::Sidebar::Read, false);
            if let Some(m) = item.data.get("message") {
                let get = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
                slack::mark_item_seen(&dirs.state, get("channel"), get("ts"), util::now_ms());
            }
            if let Some(id) = item.data.get("reminder").and_then(Value::as_str) {
                slack_user::mark_seen(&dirs.state, &[id]);
            }
        }
        self.views(ctx, &dirs, &util::local_now());
    }

    /// A message whose thread was opened in the Slack view (Enter on it, or
    /// its thread shown a moment on the board): marked read in Slack up to
    /// it, off the task, while Settings' `slack_mark_read` is on and there
    /// is a sign-in. One marked that far from here within the last minute
    /// is left alone.
    pub fn slack_mark_read(&mut self, ctx: &mut dyn Ctx, channel: &str, ts: &str) {
        let Ok(at) = ts.parse::<f64>() else {
            return;
        };
        let now = util::now_ms();
        if !settings::is_on(Key::SLACK_MARK_READ)
            || channel.is_empty()
            || tokio::runtime::Handle::try_current().is_err()
            || self
                .slack_marked
                .get(channel)
                .is_some_and(|(to, when)| *to >= at && now - *when < SLACK_MARK_AGAIN_MS)
            || slack_user::signed_in(&Dirs::here().state).is_none()
        {
            return;
        }
        self.slack_marked.insert(channel.to_string(), (at, now));
        let (channel, ts, tx) = (channel.to_string(), ts.to_string(), ctx.queue());
        tokio::spawn(async move {
            let result = slack_user::mark_read(&channel, &ts).await;
            let _ = tx.send(Event::to::<Day>(DayEvent::SlackMarked {
                channel,
                ts,
                result,
            }));
        });
    }

    /// The Slack view's item opened with Enter: its message marked read in
    /// Slack, as `slack_mark_read` says. A thread's row is its newest
    /// message.
    pub fn slack_item_opened(&mut self, ctx: &mut dyn Ctx, item: &Item) {
        if let Some(m) = item.data.get("message") {
            let get = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            self.slack_mark_read(ctx, &get("channel"), &get("ts"));
        }
    }

    /// The message whose thread the Slack board shows beside its list (or
    /// in its place), or `None` while it shows none: once it has shown for
    /// `SLACK_PANE_READ_MS`, the tick marks it read in Slack.
    pub fn slack_pane_shows(&mut self, item: Option<&Item>) {
        let message = item.and_then(|i| {
            let m = i.data.get("message")?;
            let get = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
            Some((get("channel")?, get("ts")?))
        });
        match (message, &self.slack_pane) {
            (Some(m), Some((shown, _, _))) if m == *shown => {}
            (Some(m), _) => self.slack_pane = Some((m, util::now_ms(), false)),
            (None, _) => self.slack_pane = None,
        }
    }

    /// Your reminder `id` marked complete in Slack: off the view at once.
    pub fn slack_reminder_done(&mut self, ctx: &mut dyn Ctx, id: &str) {
        let dirs = Dirs::here();
        slack_user::drop_reminder(&dirs.state, id);
        ctx.notice_history_mark(
            "slack",
            &format!("reminder:{id}"),
            crate::sidebar::history::Sidebar::Read,
            true,
        );
        self.views(ctx, &dirs, &util::local_now());
    }

    /// A reply sent from the Slack view: what came before it in its
    /// conversation and thread is read at once, and the look made again
    /// (without a tab, while it is on) so the reply shows in the thread.
    /// With no ts from Slack (`sent`'s empty), the look records the reply
    /// once it finds it, and the pane is read through now, after it.
    /// `shown`, the thread the item was in, is read through it in the pane
    /// too, a DM's included, whose reply goes in no thread.
    pub fn slack_replied(&mut self, ctx: &mut dyn Ctx, sent: &slack::Message, shown: Option<&str>) {
        let dirs = Dirs::here();
        slack::mark_replied(&dirs.state, sent, util::now_ms());
        // The thread pane's replies through the one sent, which it reads by
        // the thread's own watermark.
        let at = (sent.ts.parse::<f64>())
            .map_or_else(|_| util::now_ms(), |t| (t * 1000.0).ceil() as i64);
        let sent_in = (sent.thread.as_ref()).map(|t| format!("{}:{t}", sent.channel));
        for key in sent_in.iter().map(String::as_str).chain(shown) {
            slack::mark_thread_read(&dirs.state, key, at);
        }
        self.views(ctx, &dirs, &util::local_now());
        // While messages come as they're posted, the reply comes that way
        // too, and reads its thread again.
        if settings::is_on(Key::SLACK_BACKGROUND) && !self.slack_live_up {
            self.look_at_slack(ctx);
        }
    }

    /// Dismisses Slack messages (items of the Slack view) until their
    /// threads get something newer: one, or every one shown, each
    /// conversation marked read in Slack up to its newest one, as
    /// `slack_mark_read` says, even just after opening marked it (that
    /// mark may yet fail, with the row gone).
    pub fn slack_dismiss(&mut self, ctx: &mut dyn Ctx, items: &[Item]) {
        for (channel, ts) in super::slack_view::newest_by_channel(items) {
            self.slack_marked.remove(&channel);
            self.slack_mark_read(ctx, &channel, &ts);
        }
        let dirs = Dirs::here();
        let refs: Vec<slack::Ref> = items
            .iter()
            .filter_map(|i| serde_json::from_value(i.data.get("message")?.clone()).ok())
            .collect();
        slack::dismiss(&dirs.state, &refs, util::now_ms());
        for id in items
            .iter()
            .filter_map(|i| i.data.get("reminder")?.as_str())
        {
            slack_user::dismiss(&dirs.state, id);
        }
        self.views(ctx, &dirs, &util::local_now());
        // Dismissed in the history too, however seeing them on the way
        // and their list changing left them there.
        for item in items {
            let (_, id) = crate::mission::choices::notice_of(item);
            ctx.notice_history_mark(
                "slack",
                &id,
                crate::sidebar::history::Sidebar::Dismissed,
                true,
            );
        }
    }

    /// Dismisses a notification this part gave, by its source ("meeting",
    /// "slack", "calendar", "new-notes"): the next meeting until another,
    /// a Slack message until its thread gets more, the calendar's changes by
    /// taking the day as seen, a new note until another is written.
    pub fn dismiss(&mut self, ctx: &mut dyn Ctx, source: &str, item: &Item) {
        let dirs = Dirs::here();
        let now = util::local_now();
        match source {
            "meeting" => {
                if let Some(e) = item
                    .data
                    .get("event")
                    .and_then(|e| serde_json::from_value::<CalEvent>(e.clone()).ok())
                {
                    calendar::dismiss_meeting(&dirs.state, &e, now.time_zone());
                }
            }
            "slack" => {
                if let Some(r) = item
                    .data
                    .get("message")
                    .and_then(|m| serde_json::from_value::<slack::Ref>(m.clone()).ok())
                {
                    slack::dismiss(&dirs.state, &[r], util::now_ms());
                }
                if let Some(id) = item.data.get("reminder").and_then(Value::as_str) {
                    slack_user::dismiss(&dirs.state, id);
                }
            }
            "calendar" => {
                // The whole day's changes go with it.
                ctx.notices_dismissed("calendar", None);
                if let Some(day) = self.today(&dirs, &now) {
                    changes::calendar_seen(&dirs.state, &day, now.time_zone());
                }
            }
            "new-notes" => {
                if let Some(path) = item.data.get("path").and_then(Value::as_str) {
                    new_notes::dismiss_note(&dirs.state, path);
                }
            }
            _ => {}
        }
        self.views(ctx, &dirs, &now);
    }

    /// A new note's notification acted on: the note opened in Notes, and its
    /// notification let go, as daemon.js's `openNote` did.
    pub fn new_note_open(&mut self, ctx: &mut dyn Ctx, client: ClientId, rel: &str) {
        // Read, from the sidebar or a menu alike.
        ctx.notice_history_mark(
            "new-notes",
            &format!("note:{rel}"),
            crate::sidebar::history::Sidebar::Read,
            false,
        );
        ctx.open_note(client, rel);
        let dirs = Dirs::here();
        new_notes::dismiss_note(&dirs.state, rel);
        self.views(ctx, &dirs, &util::local_now());
    }

    // ── The lookups ─────────────────────────────────────────────────────────

    fn read_feed(&mut self, ctx: &mut dyn Ctx) {
        if self.feed_busy || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        self.feed_busy = true;
        self.feed_asked = Some(util::now_ms());
        let tx = ctx.queue();
        tokio::spawn(async move {
            let fetched = calendar::fetch_feed().await;
            let _ = tx.send(Event::to::<Day>(DayEvent::Feed(fetched)));
        });
    }

    /// Reads `slack-threads.json` again off the task once it has changed
    /// (the look, a thread read when chosen, or /slack-updates' save wrote
    /// it), which only a look at its modified time tells on the task.
    fn slack_threads_changed(&mut self, ctx: &mut dyn Ctx, dirs: &Dirs) {
        let file = slack_thread::file(&dirs.state);
        let at = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if at == self.slack_threads_at
            || self.slack_threads_loading
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        self.slack_threads_loading = true;
        let (state, tx) = (dirs.state.clone(), ctx.queue());
        tokio::task::spawn_blocking(move || {
            let threads = slack_thread::read(&state);
            let _ = tx.send(Event::to::<Day>(DayEvent::SlackThreads(at, threads)));
        });
    }

    /// A Slack message's thread as kept, read now when it isn't or is out of
    /// date, why it couldn't be, and whether it is still being read.
    fn slack_thread_of(&mut self, ctx: &mut dyn Ctx, item: &Item) -> ThreadRead {
        if !settings::is_on(Key::SLACK_THREADS) {
            return Default::default();
        }
        let key = item.data["thread"].as_str().unwrap_or("").to_string();
        let kept = self.slack_threads.get(&key);
        let thread = kept.or_else(|| self.slack_threads_let_go.get(&key));
        let thread = thread.cloned();
        let failed = self.slack_thread_failed.get(&key);
        let failed = failed.map(|(_, why)| why.clone());
        let now = util::now_ms();
        let due = |asked: Option<&i64>| asked.is_none_or(|at| now - at >= SLACK_RETRY_MS);
        // Reading pauses while you're away, as the looks do; what is kept
        // still draws.
        let running = tokio::runtime::Handle::try_current().is_ok() && !ctx.away();
        let is_old = |t: &slack_thread::Thread| now - t.read >= slack_thread::STALE_MS;
        let stale = thread.as_ref().is_none_or(is_old) && !key.is_empty() && running;
        let asked = self.slack_reading.get(&key);
        // Read, and its file not taken in yet.
        let just_read = asked.is_some_and(|at| now - at < SLACK_TAKEN_MS) && failed.is_none();
        // One thread is read at a time: this one, or the one before it.
        let reading = stale && (due(asked) || just_read || self.slack_thread_busy);
        if stale
            && !self.slack_thread_busy
            && due(asked)
            && let Some((channel, ts)) = key.split_once(':')
        {
            self.slack_thread_busy = true;
            self.slack_reading.insert(key.clone(), now);
            let (channel, ts, tx) = (channel.to_string(), ts.to_string(), ctx.queue());
            tokio::spawn(async move {
                let state = Dirs::here().state;
                let token = slack_api::client(&state).await;
                let result =
                    match slack_thread::read_threads(&state, &Claude, token, &[(channel, ts)], now)
                        .await
                    {
                        Ok(mut read) => match read.failed.pop() {
                            Some((_, why)) => Err(why),
                            None => Ok(read.let_go.remove(&key)),
                        },
                        Err(e) => Err(e.to_string()),
                    };
                let _ = tx.send(Event::to::<Day>(DayEvent::SlackThread(key, result)));
            });
        }
        ThreadRead {
            thread,
            failed,
            reading,
        }
    }

    /// What the Slack board draws beyond its items for the chosen message
    /// (`item`): its thread, once read (`slack_thread_of`), the pictures of
    /// it decoded, and why its thread couldn't be read, when it couldn't, and
    /// its files that couldn't. Each of its pictures and videos not kept is
    /// read, one at a time, and those kept are decoded off the task when the
    /// server draws them (`draws`).
    pub fn slack_extras(
        &mut self,
        ctx: &mut dyn Ctx,
        item: Option<&Item>,
        draws: bool,
    ) -> SlackExtras {
        let Some(item) = item.filter(|_| settings::is_on(Key::SLACK_THREADS)) else {
            return Default::default();
        };
        let ThreadRead {
            thread,
            failed,
            mut reading,
        } = self.slack_thread_of(ctx, item);
        let now = util::now_ms();
        let due = |asked: Option<&i64>| asked.is_none_or(|at| now - at >= SLACK_RETRY_MS);
        let running = tokio::runtime::Handle::try_current().is_ok() && !ctx.away();
        let mut pictures = HashMap::new();
        let mut kept = HashSet::new();
        // Every file is read, the chosen message's first; the first of them
        // decoded, fewer than are held, so holding them never lets one go
        // that is asked for again.
        let ts = item.data["ts"].as_str().unwrap_or("");
        let mut files: Vec<&slack_thread::SlackFile> = Vec::new();
        if let Some(t) = &thread {
            let own = t.messages.iter().filter(|m| m.ts == ts);
            let rest = t.messages.iter().filter(|m| m.ts != ts);
            files.extend(
                own.chain(rest)
                    .flat_map(|m| m.files.iter())
                    .filter(|f| f.drawn()),
            );
        }
        for f in &files {
            self.slack_asked(&f.id, now);
        }
        for (n, f) in files.into_iter().enumerate() {
            let on_disk = slack_thread::kept(f).is_some();
            // A picture whose file has gone (kept a week) is read again.
            if !on_disk && self.slack_pictures.remove(&f.id).is_some() {
                self.slack_picture_order.retain(|id| *id != f.id);
                self.slack_animations.remove(&f.id);
                self.slack_stilled.remove(&f.id);
            }
            // A GIF held still for lack of room is decoded again now and
            // then, playing once there is room.
            let retry = self.slack_stilled.get(&f.id).is_some_and(|(at, bytes)| {
                now - at > SLACK_ASKED_MS && self.slack_room(*bytes, now).0
            });
            if let Some(ready) = self.slack_pictures.get(&f.id) {
                pictures.insert(f.id.clone(), ready.clone());
                kept.insert(f.id.clone());
                if !retry {
                    continue;
                }
            }
            if on_disk {
                kept.insert(f.id.clone());
            }
            if !running {
                continue;
            }
            if on_disk {
                if draws
                    && n < SLACK_PICTURES / 2
                    && due(self.slack_undrawable.get(&f.id))
                    && self.slack_decoding.insert(f.id.clone())
                {
                    let (f, tx) = (f.clone(), ctx.queue());
                    tokio::task::spawn_blocking(move || {
                        let img = slack_thread::load(&f);
                        let _ = tx.send(Event::to::<Day>(DayEvent::SlackPicture(f.id, img)));
                    });
                }
            } else if self.slack_file_busy.as_ref() == Some(&f.id) {
                reading = true;
            } else if due(self.slack_fetching.get(&f.id)) {
                reading = true;
                if self.slack_file_busy.is_some() {
                    continue;
                }
                self.slack_file_busy = Some(f.id.clone());
                self.slack_fetching.insert(f.id.clone(), now);
                let (f, tx) = (f.clone(), ctx.queue());
                tokio::spawn(async move {
                    let state = Dirs::here().state;
                    let token = slack_api::client(&state).await;
                    let result = slack_thread::fetch(&state, &Claude, token, &f)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(Event::to::<Day>(DayEvent::SlackFile(f.id, result)));
                });
            }
        }
        // A GIF shows the frame the clock is at, the next one timed while
        // a view shows it (`slack_frame`).
        let (_, next) = slack_thread::step(&mut pictures, &self.slack_animations, util::now_ms());
        if let Some(wait) = next.filter(|_| draws) {
            self.slack_frame_later(ctx, wait);
        }
        let unread = thread
            .iter()
            .flat_map(|t| t.files())
            .filter_map(|f| {
                let why = self.slack_file_failed.get(&f.id)?;
                Some((f.id.clone(), why.clone()))
            })
            .collect();
        SlackExtras {
            reading,
            thread,
            pictures,
            failed,
            unread,
            kept,
        }
    }

    /// Each GIF a client's Slack view shows (its snapshot's pictures, which
    /// hold only what it draws) stepped to the frame the clock is at, the
    /// next step timed.
    fn slack_frame(&mut self, ctx: &mut dyn Ctx) {
        self.slack_frame_pending = false;
        let now = util::now_ms();
        let mut next: Option<u32> = None;
        for c in ctx.clients_mut().values_mut() {
            if let Some(m) = c.overlays.find_mut::<crate::mission::Mission>() {
                let (stepped, wait) =
                    slack_thread::step(&mut m.snap.slack_pictures, &self.slack_animations, now);
                for id in m.snap.slack_pictures.keys() {
                    self.slack_asked(id, now);
                }
                c.dirty |= stepped;
                if let Some(w) = wait {
                    next = Some(next.map_or(w, |n: u32| n.min(w)));
                }
            }
        }
        if let Some(wait) = next {
            self.slack_frame_later(ctx, wait);
        }
    }

    /// A GIF's frames held to play, within `SLACK_FRAMES_HELD` for all the
    /// GIFs together: the pictures no Slack view has asked for in
    /// `SLACK_ASKED_MS` are let go first, to be read again when asked for,
    /// and a GIF that still doesn't fit stays its first frame.
    fn slack_hold_frames(&mut self, id: String, frames: slack_thread::Animation) {
        let now = util::now_ms();
        let size = frames_bytes(&frames);
        let (room, stale) = self.slack_room(size, now);
        if !room {
            self.slack_stilled.insert(id, (now, size));
            return;
        }
        let mut held: usize = self.slack_animations.values().map(frames_bytes).sum();
        for old in stale {
            if held + size <= SLACK_FRAMES_HELD {
                break;
            }
            held -= self
                .slack_animations
                .remove(&old)
                .as_ref()
                .map_or(0, frames_bytes);
            self.slack_pictures.remove(&old);
            self.slack_picture_order.retain(|o| *o != old);
            self.slack_asked_at.remove(&old);
        }
        self.slack_stilled.remove(&id);
        self.slack_animations.insert(id, frames);
    }

    /// Whether frames of `size` bytes fit within `SLACK_FRAMES_HELD` once
    /// the GIFs no Slack view has asked for in `SLACK_ASKED_MS` are let go,
    /// and those GIFs, the least lately shown first.
    fn slack_room(&self, size: usize, now: i64) -> (bool, Vec<String>) {
        let held: usize = self.slack_animations.values().map(frames_bytes).sum();
        let stale: Vec<String> = self
            .slack_picture_order
            .iter()
            .filter(|old| self.slack_animations.contains_key(*old))
            .filter(|old| {
                self.slack_asked_at
                    .get(*old)
                    .is_none_or(|at| now - at > SLACK_ASKED_MS)
            })
            .cloned()
            .collect();
        let freed: usize = stale
            .iter()
            .filter_map(|old| self.slack_animations.get(old))
            .map(frames_bytes)
            .sum();
        (held - freed + size <= SLACK_FRAMES_HELD, stale)
    }

    /// A held picture a Slack view asked for or stepped: its time kept, and
    /// moved to the back of the order the oldest are let go in.
    fn slack_asked(&mut self, id: &str, now: i64) {
        if !self.slack_pictures.contains_key(id) {
            return;
        }
        self.slack_asked_at.insert(id.to_string(), now);
        if self.slack_picture_order.back().map(String::as_str) != Some(id) {
            self.slack_picture_order.retain(|o| o != id);
            self.slack_picture_order.push_back(id.to_string());
        }
    }

    /// A GIF's next frame, timed once.
    fn slack_frame_later(&mut self, ctx: &mut dyn Ctx, wait: u32) {
        if self.slack_frame_pending {
            return;
        }
        self.slack_frame_pending = true;
        ctx.send_later(
            std::time::Duration::from_millis(u64::from(wait.max(1))),
            Event::to::<Day>(DayEvent::SlackFrame),
        );
    }

    /// The messages of a Slack row's thread as kept, oldest first, each
    /// with where it was said and who said it, for the commands that read
    /// the view in front (`mission::view_text`).
    pub fn slack_thread_texts(&self, item: &Item) -> Vec<crate::mission::view_text::Text> {
        let get = |k: &str| item.data.get(k).and_then(Value::as_str).unwrap_or("");
        let Some(thread) = self.slack_threads.get(get("thread")) else {
            return Vec::new();
        };
        thread
            .messages
            .iter()
            .map(|m| crate::mission::view_text::Text {
                from: crate::mission::view_text::slack_from(get("where"), &m.from),
                text: [m.text.as_str()]
                    .into_iter()
                    .chain(m.links.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .collect()
    }
    /// After a look, the threads it found something new in, for the board's
    /// pane and reply counts, read in a task of their own, one such read at
    /// a time; not while you're
    /// away (the next look on your return reads them).
    fn read_wanted_threads(&mut self, ctx: &mut dyn Ctx) {
        // Asked for while a read runs: read again once it ends, since it
        // chose its threads before.
        if self.slack_wanted_busy {
            self.slack_wanted_again = true;
            return;
        }
        if !settings::is_on(Key::SLACK_THREADS)
            || ctx.away()
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        self.slack_wanted_busy = true;
        let tx = ctx.queue();
        // Those that failed lately wait, as a chosen thread does.
        let now = util::now_ms();
        let waiting: HashSet<String> = self
            .slack_thread_failed
            .iter()
            .filter(|(_, (at, _))| now - at < SLACK_RETRY_MS)
            .map(|(key, _)| key.clone())
            .collect();
        tokio::spawn(async move {
            let state = Dirs::here().state;
            let token = slack_api::client(&state).await;
            let result = slack_thread::read_wanted(&state, &Claude, token, &waiting, now)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(Event::to::<Day>(DayEvent::SlackThreadsRead(result)));
        });
    }

    /// A view showing `service`'s connector missing is in front, so while it
    /// stays it is asked about every `connector::SHOWN_CHECK_EVERY_MS`.
    pub fn connector_shown(&mut self, service: &str) {
        self.connector_shown
            .insert(service.to_string(), util::now_ms());
    }

    /// Asks Claude Code now whether `service` is connected, saying to
    /// `client` what it found.
    pub fn connector_check_now(&mut self, ctx: &mut dyn Ctx, client: ClientId, service: &str) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        self.ask_about_connector(ctx, service.to_string(), Some(client));
    }

    // The connectors down asked about again when `connector::Watch` says
    // so, one ask at a time, off the task; not while you are away, a change
    // to Claude Code's config kept for your return.
    fn connectors_tick(&mut self, ctx: &mut dyn Ctx, now: i64) {
        if self.connectors_busy > 0 {
            return;
        }
        let config = std::fs::metadata(connector::claude_config())
            .and_then(|m| m.modified())
            .ok();
        if ctx.away() {
            self.connectors.first_sight(config);
            return;
        }
        self.connector_shown
            .retain(|_, at| now - *at < SHOWN_FOR_MS);
        let shown: Vec<&str> = self.connector_shown.keys().map(String::as_str).collect();
        // A service not used on this computer is asked nothing, not even
        // whether its connector is connected.
        let down: Vec<_> = connector::down()
            .into_iter()
            .filter(|(service, _)| settings::connector_used_here(service))
            .collect();
        let services = self.connectors.due(&down, config, &shown, now);
        if services.is_empty() {
            return;
        }
        // Each on its own, so one that stalls holds up none of the others.
        self.connectors_busy = services.len();
        for service in services {
            self.ask_about_connector(ctx, service, None);
        }
    }

    // Asks Claude Code about one connector off the task, its answer kept on
    // the task as it comes (`DayEvent::Connector`).
    fn ask_about_connector(
        &mut self,
        ctx: &mut dyn Ctx,
        service: String,
        client: Option<ClientId>,
    ) {
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let at = util::now_ms();
            let connection = connector::check(&service).await;
            tx.send(Event::to::<Day>(DayEvent::Connector {
                service,
                at,
                connection,
                client,
            }));
        });
    }

    // Your Slack reminders read off the task, one read at a time, while
    // Settings' `slack_reminders` and the Slack view are on and there is a
    // sign-in (a small file, so no token is asked for on the task).
    fn read_reminders(&mut self, ctx: &mut dyn Ctx) {
        self.reminders_asked = Some(util::now_ms());
        if self.reminders_busy
            || !settings::is_on(Key::SLACK_REMINDERS)
            || !settings::is_on(Key::VIEW_SLACK)
            || tokio::runtime::Handle::try_current().is_err()
            || slack_user::signed_in(&Dirs::here().state).is_none()
        {
            return;
        }
        self.reminders_busy = true;
        let tx = ctx.queue();
        tokio::spawn(async move {
            let result = slack_user::look(&Dirs::here().state, util::now_ms()).await;
            let _ = tx.send(Event::to::<Day>(DayEvent::SlackReminders(result)));
        });
    }

    // Opens the connection for Slack messages as they're posted while
    // `slack_live::wanted` says so, and ends it once it doesn't.
    fn slack_live_tick(&mut self, ctx: &mut dyn Ctx, dirs: &Dirs) {
        // Closed while you're away, as the lookups pause; coming back opens
        // it and catches up.
        let wanted = slack_live::wanted(&dirs.state) && !ctx.away();
        // One that ended (no app-level token could be read) stays ended, asking the Keychain no more, until the
        // sign-in is stored again, the setting turned off and on, or you
        // come back from away.
        let signed = std::fs::metadata(slack_user::sign_in_file(&dirs.state))
            .and_then(|m| m.modified())
            .ok();
        let signed_again = self.slack_live.is_some() && signed != self.slack_live_signed;
        if wanted
            && signed_again
            && let Some(task) = self.slack_live.take()
        {
            task.abort();
            self.slack_live_up = false;
            self.slack_live_down = None;
        }
        let open = self.slack_live.is_some();
        match (open, wanted) {
            (false, true) => {
                self.slack_live_signed = signed;
                let tx = ctx.queue();
                self.slack_live = Some(tokio::spawn(slack_live::run(dirs.clone(), move |live| {
                    let _ = tx.send(Event::to::<Day>(DayEvent::SlackLive(live)));
                })));
            }
            (_, false) if self.slack_live.is_some() => {
                if let Some(task) = self.slack_live.take() {
                    task.abort();
                }
                self.slack_live_up = false;
                self.slack_live_down = None;
                self.slack_catch_up = false;
            }
            _ => {}
        }
    }

    // Every look starts here, so none goes out inside the wait Slack asked
    // for, nor sooner than its slowed looks' time apart (`slack_look::Pace`),
    // whatever asked for it.
    /// The Slack view's "Check Slack again" while its connector is up:
    /// the server's own look now, within its pace.
    pub fn slack_look_now(&mut self, ctx: &mut dyn Ctx) {
        self.look_at_slack(ctx);
    }

    fn look_at_slack(&mut self, ctx: &mut dyn Ctx) {
        let now = util::now_ms();
        let every = slack_look_every(&Dirs::here(), self.slack_live_up);
        if !self.slack_pace.may_look(now, every) {
            return;
        }
        // Counted only once a look starts, so a tick that finds one still
        // running looks again on the next tick after it ends.
        if self.slack_busy || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        self.slack_asked = Some(now);
        self.slack_busy = true;
        self.slack_catch_up = false;
        self.slack_pace.looked(now);
        let tx = ctx.queue();
        tokio::spawn(async move {
            let dirs = Dirs::here();
            let token = slack_api::client(&dirs.state).await;
            let by_token = matches!(token, Some(Ok(_)));
            let result = slack_look::look_slack(&dirs, &Claude, token, util::now_ms())
                .await
                .map_err(|e| e.to_string());
            let slowed = by_token
                .then(|| slack_api::look_slowed(&dirs.state))
                .flatten();
            let _ = tx.send(Event::to::<Day>(DayEvent::SlackLooked(result, slowed)));
        });
    }

    // The tabs' directories, each once.
    fn tab_dirs(ctx: &dyn Ctx) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for id in ctx.tabs().keys() {
            if let Some(p) = ctx.tab_path(*id)
                && !dirs.iter().any(|d| d == p)
            {
                dirs.push(p.to_path_buf());
            }
        }
        dirs
    }

    // Whether a tab keeps the Calendar or the Slack view (`name`): the tab
    // of that name with Claude in it, or any tab looping its skill
    // (calendar.js's `calendarLooping`, slack.js's `slackLooping`).
    fn keeps(ctx: &dyn Ctx, name: &str) -> bool {
        ctx.sidebar_all_tabs().iter().any(|t| {
            let called = ctx.tab_own_name(t.id).unwrap_or(&t.name);
            let claude = t.panes.iter().any(|p| ctx.runs_claude(*p));
            let looping = match &t.tab_loop {
                Some(crate::sidebar::model::TabLoop::Scheduled(s)) => Some(s.prompt.as_str()),
                _ => None,
            };
            if name == "Calendar" {
                calendar::keeps_calendar(called, claude, looping)
            } else {
                slack::keeps_slack(called, claude, looping)
            }
        })
    }

    // Once a minute: the standup when due, and whether a tab keeps the
    // Calendar and Slack views.
    fn minute(&mut self, ctx: &mut dyn Ctx, dirs: &Dirs, now: &Zoned) {
        let ms = now.timestamp().as_millisecond();
        self.calendar_kept = Self::keeps(ctx, "Calendar");
        self.slack_kept = Self::keeps(ctx, "Slack");
        // The standup, each weekday morning.
        if settings::is_on(Key::STANDUP_NOTE)
            && !self.busy.contains(&Job::Standup)
            && standup::standup_due(&dirs.notes, now, self.standup_tried)
        {
            self.standup_tried = ms;
            let parts = standup::Parts {
                github: settings::is_on(Key::GITHUB),
                linear: settings::is_on(Key::LINEAR),
                summary: settings::is_on(Key::STANDUP_SUMMARY),
            };
            let tab_dirs = Self::tab_dirs(ctx);
            self.spawn_note(ctx, Job::Standup, async move {
                let (dirs, now) = (Dirs::here(), util::local_now());
                match standup::write_standup(&dirs, &tab_dirs, parts, &now, &ClaudeAsk).await {
                    Ok(line) => vec![line],
                    Err(e) => vec![format!("standup: {e}")],
                }
            });
        }
    }

    fn spawn_note(
        &mut self,
        ctx: &mut dyn Ctx,
        job: Job,
        work: impl std::future::Future<Output = Vec<String>> + Send + 'static,
    ) {
        self.busy.push(job);
        let tx = ctx.queue();
        tokio::spawn(async move {
            let log = work.await;
            let _ = tx.send(Event::to::<Day>(DayEvent::Noted { job, log }));
        });
    }

    /// Whether the Calendar view needs a tab to keep it, as the starter
    /// Calendar routine is made (`starters::Was`): no feed (known to be
    /// none) and a day /today saved.
    pub(crate) fn calendar_needs_tab(&mut self) -> bool {
        let dirs = Dirs::here();
        self.feed.unconfigured() && self.saved.read(&dirs.state).is_some()
    }

    // ── The views and notifications ─────────────────────────────────────────

    // Works out the Calendar and Slack views and the notifications again,
    // drawing every client when a view changed.
    fn views(&mut self, ctx: &mut dyn Ctx, dirs: &Dirs, now: &Zoned) {
        let today = util::ymd(now);
        let ms = now.timestamp().as_millisecond();
        let tz = now.time_zone().clone();
        let saved = self.saved.read(&dirs.state).cloned();
        // Where today's events started when first seen, for the view's
        // "moved" chip, while the view is on.
        let moves = match calendar::read_day(&self.feed, saved.as_ref(), &today) {
            Some(day) if settings::is_on(Key::VIEW_CALENDAR) => {
                changes::moves(&dirs.state, &day, &today, &tz)
            }
            _ => Default::default(),
        };
        let calendar = calendar::calendar_view(&calendar::Look {
            feed: &self.feed,
            saved: saved.as_ref(),
            looping: self.calendar_kept,
            now,
            moves: &moves,
        });
        let background = settings::is_on(Key::SLACK_BACKGROUND);
        // What your own Slack sign-in adds, from two small files.
        let signed_in = slack_user::signed_in(&dirs.state);
        let reminders_on = settings::is_on(Key::SLACK_REMINDERS);
        let reminders = signed_in
            .as_ref()
            .filter(|_| reminders_on)
            .and_then(|_| slack_user::read_reminders(&dirs.state));
        let later = signed_in.as_ref().and_then(slack_user::SignIn::later);
        let needs_sign_in =
            signed_in.is_none() && (reminders_on || settings::is_on(Key::SLACK_MARK_READ));
        // Why a read through your own token went to the connector instead.
        let by_token = signed_in.is_some() && settings::is_on(Key::SLACK_TOKEN_READS);
        let slowed_down = background && self.slack_pace.slowed();
        let token_note = by_token
            .then(|| {
                let note = if slowed_down {
                    slack_api::note_while_slowed
                } else {
                    slack_api::note
                };
                note(
                    &dirs.state,
                    settings::is_on(Key::SLACK_THREADS),
                    background,
                    settings::is_on(Key::SEARCH_SLACK),
                )
            })
            .flatten();
        // The connector being down says nothing while the look reads
        // through your token.
        let reads_by_token = by_token && slack_api::look_works(&dirs.state);
        // Slack asking the look to slow down, said in place of the look's
        // rate limit (left out of the note above), after any other reason,
        // which says what to do.
        let slowed = slowed_down.then(|| {
            slack_look::slowed_note(
                self.slack_pace
                    .every(slack_look_every(dirs, self.slack_live_up)),
            )
        });
        // Why messages aren't coming as they're posted, while they should.
        let live_down = self
            .slack_live_down
            .as_ref()
            .filter(|_| self.slack_live.is_some())
            .map(|why| format!("Slack messages aren't coming as they're posted ({why}): checking on the schedule"));
        let note = [token_note, slowed, live_down]
            .into_iter()
            .flatten()
            .reduce(|said, more| format!("{said} · {more}"))
            .or_else(|| needs_sign_in.then(|| slack_user::NO_SIGN_IN.to_string()));
        let slack = slack::slack_view(&slack::Look {
            state: &dirs.state,
            background,
            looping: self.slack_kept,
            down: (background && !reads_by_token)
                .then(|| connector::connector_down("Slack"))
                .flatten(),
            now: ms,
            threads: &self.slack_threads,
            yours: slack::Yours {
                reminders: reminders.as_ref(),
                later: later.as_deref(),
                note: note.as_deref(),
                mark_failed: Some(&self.slack_mark_failed),
            },
        });
        if settings::is_on(Key::SLACK_THREADS) {
            self.slack_threads_changed(ctx, dirs);
        }
        let changed = calendar != self.calendar || slack != self.slack;
        self.calendar = calendar;
        self.slack = slack;
        if changed {
            for c in ctx.clients_mut().values_mut() {
                c.dirty = true;
            }
        }
        let on = settings::is_on(Key::SIDEBAR_NOTIFICATIONS);
        let day = calendar::read_day(&self.feed, saved.as_ref(), &today);
        // The meeting about to start, or just started, not one declined.
        let meeting = if on && settings::is_on(Key::NEXT_MEETING) {
            let gone = calendar::dismissed_meetings(&dirs.state);
            calendar::next_meeting(day.as_ref(), &gone, now)
                .map(|e| vec![calendar::meeting_notice(e, now)])
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        ctx.set_notices("meeting", meeting);
        let fresh = if on && settings::is_on(Key::VIEW_SLACK) {
            self.slack
                .items
                .iter()
                .filter(|i| i.data.get("old") == Some(&Value::Bool(false)))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        ctx.set_notices("slack", fresh);
        // Only with the Calendar view on, which is where they are looked at.
        let changed = match day.as_ref() {
            Some(day)
                if on
                    && settings::is_on(Key::CALENDAR_CHANGES)
                    && settings::is_on(Key::VIEW_CALENDAR) =>
            {
                changes::change_notices(&changes::calendar_changes(&dirs.state, day, &today, &tz))
            }
            _ => Vec::new(),
        };
        ctx.set_notices("calendar", changed);
        let notes = if on && settings::is_on(Key::NEW_NOTES) {
            new_notes::note_notices(&new_notes::new_notes(&dirs.state, &dirs.notes))
        } else {
            Vec::new()
        };
        ctx.set_notices("new-notes", notes);
    }
}

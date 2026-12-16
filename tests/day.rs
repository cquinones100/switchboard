//! Your day as the server keeps it, end to end in a temporary HOME: the
//! meeting notes from Fathom, the standup and today's to-do list written
//! into a notes directory of the test's own, the Slack look sorting what a
//! search found, and the day /today saves read back as the Calendar view.
//! Fathom, Slack and Claude are stand-ins that answer as they would, so
//! nothing here reaches the network or Claude. Ported from
//! test/tmux-sidebar.test.js.
//!
//! The environment is the process's, so every test holds `ENV` for its whole
//! run, and the file is a binary of its own, apart from tests/it, whose other
//! tests' threads a change to the environment would race.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use jiff::Zoned;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use switchboard::connector::ConnectorError;
use switchboard::day::calendar::{self, Feed, Look};
use switchboard::day::{
    Ask, AskOpts, Connector, Dirs, new_notes, slack, slack_look, slack_reply, slack_thread, standup,
};
use switchboard::util;

static ENV: Mutex<()> = Mutex::new(());

/// A temporary HOME holding the state, notes and config
/// directories. Holds `ENV` while it lives.
struct Home {
    _lock: MutexGuard<'static, ()>,
    root: PathBuf,
    dirs: Dirs,
}

impl Home {
    fn new(name: &str) -> Home {
        let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!(
            "sb-day-{name}-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        let dirs = Dirs {
            state: root.join("state"),
            notes: root.join("Notes"),
            config: root.join("config"),
        };
        for d in [&dirs.state, &dirs.notes, &dirs.config] {
            std::fs::create_dir_all(d).unwrap();
        }
        // SAFETY: every test holds ENV while it changes the environment.
        unsafe {
            std::env::set_var("HOME", &root);
            std::env::set_var("SWITCHBOARD_STATE_DIR", &dirs.state);
            std::env::set_var("SWITCHBOARD_SETTINGS", root.join("settings.json"));
        }
        Home {
            _lock: lock,
            root,
            dirs,
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ny() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

fn at(y: i16, m: i8, d: i8, h: i8) -> Zoned {
    jiff::civil::date(y, m, d)
        .at(h, 0, 0, 0)
        .to_zoned(ny())
        .unwrap()
}

/// A connector answering as `answer` says, noting each call.
struct Fake<F> {
    asked: Mutex<Vec<(String, Value)>>,
    answer: F,
}

impl<F: Fn(&str, &Value) -> String + Sync> Fake<F> {
    fn new(answer: F) -> Fake<F> {
        Fake {
            asked: Mutex::new(Vec::new()),
            answer,
        }
    }

    fn tools(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(t, _)| t.rsplit("__").next().unwrap_or(t).to_string())
            .collect()
    }
}

impl<F: Fn(&str, &Value) -> String + Sync> Connector for Fake<F> {
    fn call(
        &self,
        tool: &str,
        input: Value,
        _timeout: Option<Duration>,
    ) -> impl Future<Output = Result<String, ConnectorError>> + Send {
        let out = (self.answer)(tool, &input);
        self.asked.lock().unwrap().push((tool.to_string(), input));
        async move { Ok(out) }
    }
}

/// Claude, answering as `answer` says, noting each prompt and model.
struct FakeAsk<F> {
    asked: Mutex<Vec<(String, &'static str)>>,
    answer: F,
}

impl<F: Fn() -> anyhow::Result<String> + Sync> FakeAsk<F> {
    fn new(answer: F) -> FakeAsk<F> {
        FakeAsk {
            asked: Mutex::new(Vec::new()),
            answer,
        }
    }
}

impl<F: Fn() -> anyhow::Result<String> + Sync> Ask for FakeAsk<F> {
    fn ask(
        &self,
        prompt: String,
        opts: AskOpts,
    ) -> impl Future<Output = anyhow::Result<String>> + Send {
        self.asked.lock().unwrap().push((prompt, opts.model));
        let out = (self.answer)();
        async move { out }
    }
}

fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_standups_summary_is_asked_for_a_day_with_work_and_the_note_is_written_without_it_when_claude_cant()
 {
    let home = Home::new("standup");
    let dirs = &home.dirs;
    let repo = home.root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_AUTHOR_DATE", "2026-10-23T11:00:00-04:00")
            .env("GIT_COMMITTER_DATE", "2026-10-23T11:00:00-04:00")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    };
    if util::which("git").is_none() {
        eprintln!("skipped: no git");
        return;
    }
    git(&["init", "-q"]);
    git(&["config", "user.email", "me@example.com"]);
    git(&["config", "user.name", "Me"]);
    git(&["remote", "add", "origin", "https://github.com/o/repo.git"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Do a"]);
    let tabs = vec![repo.clone()];
    let parts = standup::Parts {
        github: false,
        linear: false,
        summary: true,
    };

    let claude = FakeAsk::new(|| Ok("I did a.".into()));
    util::block_on(standup::write_standup(
        dirs,
        &tabs,
        parts,
        &at(2026, 10, 26, 7),
        &claude,
    ))
    .unwrap();
    let asked = claude.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, "haiku");
    assert!(
        asked[0].0.contains("Commits in o/repo: Do a"),
        "{}",
        asked[0].0
    );
    assert!(
        read(dirs.notes.join("Standups/Standup 2026-10-26.md"))
            .contains("## Friday, Oct 23\n\nI did a.\n\n- Commits")
    );

    let down = FakeAsk::new(|| Err(anyhow::anyhow!("no Claude")));
    util::block_on(standup::write_standup(
        dirs,
        &tabs,
        parts,
        &at(2026, 10, 27, 7),
        &down,
    ))
    .unwrap();
    assert!(
        read(dirs.notes.join("Standups/Standup 2026-10-27.md"))
            .contains("## Monday, Oct 26\n\n- Nothing found"),
        "a day with nothing isn't summed up"
    );
    assert!(down.asked.lock().unwrap().is_empty());

    let off = standup::Parts {
        summary: false,
        ..parts
    };
    util::block_on(standup::write_standup(
        dirs,
        &tabs,
        off,
        &at(2026, 10, 28, 7),
        &down,
    ))
    .unwrap();
    assert!(
        down.asked.lock().unwrap().is_empty(),
        "not asked with the setting off"
    );

    std::fs::remove_file(dirs.notes.join("Standups/Standup 2026-10-26.md")).unwrap();
    util::block_on(standup::write_standup(
        dirs,
        &tabs,
        parts,
        &at(2026, 10, 26, 7),
        &down,
    ))
    .unwrap();
    assert!(
        read(dirs.notes.join("Standups/Standup 2026-10-26.md"))
            .contains("## Friday, Oct 23\n\n- Commits"),
        "written all the same without one"
    );
    let notes = new_notes::new_notes(&dirs.state, &dirs.notes);
    assert!(notes.iter().all(|n| n.source == "the standup") && notes.len() == 3);
}

#[test]
fn the_slack_look_searches_once_and_sorts_what_it_finds_as_slack_updates_does() {
    let home = Home::new("slack");
    let dirs = &home.dirs;
    std::fs::write(
        dirs.config.join("slack-updates.json"),
        r#"{"channels":["COPS"]}"#,
    )
    .unwrap();
    let now = util::now_ms();
    let secs = now / 1000;
    let result = |n: u32,
                  channel: &str,
                  place: &str,
                  from: &str,
                  user: &str,
                  ts: String,
                  thread: Option<&str>,
                  text: &str,
                  participants: &str| {
        format!(
            "### Result {n} of 6\nChannel: {place} (ID: {channel})\n{}From: {from} (ID: {user})\nTime: 2026-10-29 09:55:36 EDT\nMessage_ts: {ts}\nPermalink: [link](https://x.slack.com/archives/{channel}/p{}{})\nText: \n{text}\n\n---\n\n",
            if participants.is_empty() {
                String::new()
            } else {
                format!("Participants: {participants}\n")
            },
            ts.replace('.', ""),
            thread
                .map(|t| format!("?thread_ts={t}&cid={channel}"))
                .unwrap_or_default()
        )
    };
    let mine = format!("{}.000100", secs - 50);
    let page = [
        result(
            1,
            "DDEE",
            "DM",
            "Dee <dee@example.com>",
            "UDEE",
            format!("{}.000100", secs - 40),
            None,
            "did you see this?\nsecond line",
            "Me (ID: U0MEMEME1), Dee (ID: UDEE)",
        ),
        result(
            2,
            "CGEN",
            "#general",
            "Ada",
            "UADA",
            format!("{}.000100", secs - 30),
            None,
            "<@U0MEMEME1|Me> can you look",
            "",
        ),
        result(
            3,
            "CDEV",
            "#dev",
            "Me",
            "U0MEMEME1",
            mine.clone(),
            None,
            "my question",
            "",
        ),
        result(
            4,
            "CDEV",
            "#dev",
            "Lin",
            "ULIN",
            format!("{}.000100", secs - 20),
            Some(&mine),
            "an answer",
            "",
        ),
        result(
            5,
            "COPS",
            "#ops",
            "Bot",
            "UBOT2",
            format!("{}.000100", secs - 10),
            None,
            "deploy done",
            "",
        ),
        result(
            6,
            "CRANDOM",
            "#random",
            "Cy",
            "UCY",
            format!("{}.000100", secs - 5),
            None,
            "lunch?",
            "",
        ),
    ]
    .join("");
    let thread_mine = mine.clone();
    let slack = Fake::new(move |tool: &str, input: &Value| {
        if tool.ends_with("slack_read_user_profile") {
            "User ID: U0MEMEME1\nUsername: me".into()
        } else if tool.ends_with("slack_read_thread") {
            assert_eq!(input["channel_id"], "CDEV");
            assert_eq!(input["message_ts"], json!(thread_mine));
            json!({ "messages": format!("=== THREAD PARENT MESSAGE ===\nFrom: Me (U0MEMEME1)\nMessage TS: {thread_mine}\nmy question\nFiles: shot.png (ID: F1, image/png, 4 KB)\n\n=== THREAD REPLIES (1 total) ===\n\n--- Reply 1 of 1 ---\nFrom: Lin (ULIN)\nMessage TS: {}.000100\nan answer\n", secs - 20) }).to_string()
        } else {
            json!({ "results": format!("# Search Results for: \n\n## Messages (6 results)\n{page}") }).to_string()
        }
    });

    util::block_on(slack_look::look_slack(dirs, &slack, None, now)).unwrap();
    // The server reads the threads with something new after the look, in a
    // task of their own.
    util::block_on(slack_thread::read_wanted(
        &dirs.state,
        &slack,
        None,
        &Default::default(),
        now,
    ))
    .unwrap();
    assert_eq!(
        slack.tools(),
        [
            "slack_read_user_profile",
            "slack_search_public_and_private",
            "slack_read_thread"
        ],
        "one profile, one search for everything, then the thread with something new"
    );
    let threads: Value =
        serde_json::from_str(&read(dirs.state.join("slack-threads.json"))).unwrap();
    let thread = &threads[format!("CDEV:{mine}")];
    assert_eq!(thread["replies"], 1);
    assert_eq!(thread["messages"][0]["files"][0]["id"], "F1");
    assert_eq!(thread["messages"][1]["text"], "an answer");
    let saved: Value = serde_json::from_str(&read(dirs.state.join("slack.json"))).unwrap();
    let kind = |text: &str| {
        saved["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["text"] == text)
            .map(|i| i["kind"].as_str().unwrap().to_string())
    };
    assert_eq!(
        kind("did you see this?\nsecond line").as_deref(),
        Some("dm"),
        "its lines kept, for drawing as Slack does"
    );
    assert_eq!(kind("@Me can you look").as_deref(), Some("mention"));
    assert_eq!(
        kind("an answer").as_deref(),
        Some("thread"),
        "a reply in a thread you started"
    );
    assert_eq!(kind("deploy done").as_deref(), Some("channel"));
    assert_eq!(kind("lunch?"), None, "a channel not chosen is left out");
    assert_eq!(kind("my question"), None, "what you wrote isn't shown");
    let dm = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "dm")
        .unwrap();
    assert_eq!(dm["where"], "Dee");
    assert_eq!(dm["from"], "Dee", "names without their email");
    assert_eq!(
        saved["replied"][format!("CDEV:{mine}")],
        json!(mine),
        "but counts as having read that thread"
    );

    util::block_on(slack_look::look_slack(dirs, &slack, None, now + 60_000)).unwrap();
    util::block_on(slack_thread::read_wanted(
        &dirs.state,
        &slack,
        None,
        &Default::default(),
        now + 60_000,
    ))
    .unwrap();
    assert_eq!(
        slack
            .tools()
            .iter()
            .filter(|t| *t == "slack_read_user_profile")
            .count(),
        1,
        "your member ID is kept"
    );
    assert_eq!(
        slack
            .tools()
            .iter()
            .filter(|t| *t == "slack_read_thread")
            .count(),
        1,
        "a thread with nothing newer isn't read again"
    );
}

#[test]
fn the_calendar_view_shows_the_day_today_saved_and_says_when_it_is_out_of_date() {
    let home = Home::new("calendar");
    let dirs = &home.dirs;
    let now = at(2026, 11, 2, 12);
    let rfc = |h: i8| format!("2026-11-02T{h:02}:00:00-05:00");
    let day = json!({ "date": "2026-11-02", "events": [
        { "title": "Planning", "start": rfc(9), "end": rfc(10), "you": "going", "link": "https://calendar.example/1" },
        { "title": "Review", "start": rfc(13), "end": rfc(14), "you": "maybe", "join": "https://zoom.example/j/2" },
        { "title": "Bad link", "start": rfc(12), "end": rfc(12), "you": "going", "join": "javascript:alert(1)" },
        { "title": "Offsite", "allDay": true, "you": "nonsense" },
        { "title": 7 },
    ] });
    assert_eq!(
        calendar::save_today(&dirs.state, &day.to_string()).unwrap(),
        "Saved 4 events for mission control."
    );
    let saved: Value = serde_json::from_str(&read(dirs.state.join("calendar.json"))).unwrap();
    assert_eq!(
        saved["events"][2]["join"],
        Value::Null,
        "only https links are kept"
    );
    assert_eq!(saved["events"][3]["you"], "not answered");
    let mut cache = calendar::Saved::default();
    let feed = Feed::default();
    let view = calendar::calendar_view(&Look {
        feed: &feed,
        saved: cache.read(&dirs.state),
        looping: false,
        now: &now,
        moves: &Default::default(),
    });
    let titles: Vec<&str> = view.items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Offsite", "Planning", "Bad link", "Review"],
        "all day first, then by start"
    );
    assert_eq!(view.items[1].detail, "9 – 10 AM");
    assert_eq!(
        view.items[3].target,
        switchboard::items::Target::Url("https://zoom.example/j/2".into()),
        "Enter joins the call"
    );
    assert_eq!(view.items[0].group.as_deref(), Some("All day"));
    assert_eq!(view.error, None);

    let mut old = saved.clone();
    old["date"] = json!("2020-01-01");
    std::fs::write(dirs.state.join("calendar.json"), old.to_string()).unwrap();
    // A different modified time, so the cache reads it again.
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(dirs.state.join("calendar.json"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    let stale = calendar::calendar_view(&Look {
        feed: &feed,
        saved: cache.read(&dirs.state),
        looping: false,
        now: &now,
        moves: &Default::default(),
    });
    assert!(stale.items.is_empty());
    assert_eq!(
        stale.error.as_deref(),
        Some(
            "No calendar for today yet (last saved 2020-01-01): resume the Calendar routine in the Routines view to fetch it."
        )
    );
    assert!(calendar::calendar_stale(
        &feed,
        cache.read(&dirs.state),
        "2026-11-02",
        now.timestamp().as_millisecond()
    ));
    std::fs::remove_file(dirs.state.join("calendar.json")).unwrap();
    let none = calendar::calendar_view(&Look {
        feed: &feed,
        saved: cache.read(&dirs.state),
        looping: false,
        now: &now,
        moves: &Default::default(),
    });
    assert!(none.setup.is_some(), "nothing set up says how to set it up");
}

#[test]
fn a_reply_from_the_slack_view_goes_as_typed_to_its_thread_and_marks_it_read() {
    let home = Home::new("slack-reply");
    let dirs = &home.dirs;
    let now = util::now_ms();
    let secs = now / 1000;
    let root = format!("{}.000100", secs - 300);
    let reply_ts = format!("{}.000200", secs - 60);
    slack::save(
        &dirs.state,
        &json!({ "items": [{ "kind": "mention", "channel": "C3", "where": "#web-app",
            "user": "U1", "from": "Ben", "text": "@you can you look?",
            "ts": reply_ts, "thread": root }] }),
        now,
    )
    .unwrap();
    let threads = Default::default();
    let view = |at: i64| {
        slack::slack_view(&slack::Look {
            state: &dirs.state,
            background: true,
            looping: false,
            down: None,
            now: at,
            threads: &threads,
            yours: Default::default(),
        })
    };
    let item = view(now).items.remove(0);
    assert_eq!(item.data["answered"], json!(false));
    let replies = slack_reply::replies_of(&item);
    assert_eq!(replies.len(), 2, "its thread, then the channel");
    let sent_at = format!("{}.000300", secs - 1);
    let link = format!(
        "Message sent: https://x.slack.com/archives/C3/p{}",
        sent_at.replace('.', "")
    );
    let slack = Fake::new(|_, _| link.clone());

    // Nothing typed, nothing sent.
    assert!(util::block_on(slack_reply::send(&slack, &replies[0], " \n ")).is_err());
    assert!(slack.tools().is_empty());

    let typed = "On it: the refresh rebuilds the menu.\nFix up before 3:00.";
    let ts = util::block_on(slack_reply::send(&slack, &replies[0], typed)).unwrap();
    assert_eq!(ts.as_deref(), Some(sent_at.as_str()));
    let asked = slack.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, slack_reply::TOOL);
    assert_eq!(
        asked[0].1,
        json!({ "channel_id": "C3", "message": typed, "thread_ts": root })
    );

    let sent = replies[0].sent("UME", ts.as_deref(), typed);
    assert!(!sent.mine, "a channel lists none of yours");
    assert_eq!(
        sent.link, None,
        "its message had no link to tell the workspace"
    );
    slack::mark_replied(&dirs.state, &sent, now);
    assert_eq!(view(now).items.len(), 1);
    let item = view(now).items.remove(0);
    assert_eq!(item.data["answered"], json!(true), "read once you replied");
    assert!(item.title.ends_with("· seen"), "{}", item.title);
}

#[cfg(feature = "net")]
#[test]
fn with_your_own_token_the_look_and_its_threads_read_slack_without_the_connector_and_fall_back_when_slack_refuses()
 {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use switchboard::day::{slack_api, slack_user};
    use switchboard::demo::services::{Fake as Service, Reply, Service as Kind};

    let home = Home::new("slack-token");
    let dirs = &home.dirs;
    let now = util::now_ms();
    let secs = now / 1000;
    let thread_ts = format!("{}.000100", secs - 40);
    let reply_ts = format!("{}.000100", secs - 20);
    let refuse = Arc::new(AtomicBool::new(false));
    let (refusing, parent, reply) = (refuse.clone(), thread_ts.clone(), reply_ts.clone());
    let slack = Service::start(
        Kind::Slack {
            token: "xoxp-mine".into(),
        },
        move |request| {
            if refusing.load(Ordering::SeqCst) {
                return Some(Reply::json(
                    200,
                    json!({ "ok": false, "error": "token_revoked" }),
                ));
            }
            let body = match request.path().trim_start_matches("/api/") {
                "users.info" => {
                    json!({ "ok": true, "user": { "name": "lin", "real_name": "Lin" } })
                }
                "search.messages" => {
                    json!({ "ok": true, "messages": { "paging": { "pages": 1 }, "matches": [
                    { "channel": { "id": "CDEV", "name": "dev" }, "user": "ULIN", "ts": reply,
                      "text": "an answer",
                      "permalink": format!("https://x.slack.com/archives/CDEV/p1?thread_ts={parent}&cid=CDEV") },
                    { "channel": { "id": "CDEV", "name": "dev" }, "user": "U0MEMEME1", "ts": parent,
                      "text": "my question",
                      "permalink": "https://x.slack.com/archives/CDEV/p2" },
                ] } })
                }
                "conversations.replies" => json!({ "ok": true, "messages": [
                    { "user": "U0MEMEME1", "ts": parent, "text": "my question", "reply_count": 1 },
                    { "user": "ULIN", "ts": reply, "text": "an answer" },
                ] }),
                _ => return None,
            };
            Some(Reply::json(200, body))
        },
    );
    // SAFETY: the test holds ENV, through `home`.
    unsafe {
        std::env::set_var("SWITCHBOARD_SLACK_API", format!("{}/api", slack.url));
        std::env::set_var(slack_user::TOKEN_ENV, "xoxp-mine");
    }
    slack_user::save_sign_in(
        &dirs.state,
        &slack_user::SignIn {
            team: "T1".into(),
            url: "https://x.slack.com/".into(),
            user: "U0MEMEME1".into(),
            live: false,
        },
    )
    .unwrap();
    let connector = Fake::new(|_: &str, _: &Value| panic!("the connector isn't asked"));
    let token = util::block_on(slack_api::client(&dirs.state));
    assert!(matches!(token, Some(Ok(_))), "read through your own token");
    util::block_on(slack_look::look_slack(dirs, &connector, token, now)).unwrap();
    let token = util::block_on(slack_api::client(&dirs.state));
    util::block_on(slack_thread::read_wanted(
        &dirs.state,
        &connector,
        token,
        &Default::default(),
        now,
    ))
    .unwrap();
    assert!(connector.tools().is_empty());
    let saved: Value = serde_json::from_str(&read(dirs.state.join("slack.json"))).unwrap();
    let item = &saved["items"][0];
    assert_eq!(
        (
            item["kind"].as_str(),
            item["from"].as_str(),
            item["where"].as_str()
        ),
        (Some("thread"), Some("Lin"), Some("#dev")),
        "a reply in a thread you started, as the connector's look sorts it"
    );
    let threads: Value =
        serde_json::from_str(&read(dirs.state.join("slack-threads.json"))).unwrap();
    assert_eq!(threads[format!("CDEV:{thread_ts}")]["replies"], 1);
    let audit = std::fs::read_dir(dirs.state.join("requests"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "tsv"))
        .map(|e| read(e.path()))
        .collect::<String>();
    let counted = |source: &str| {
        audit
            .lines()
            .filter(|l| l.contains("\tSlack\tREST\t") && l.ends_with(source))
            .count()
    };
    assert_eq!(
        counted("Slack view: look"),
        4,
        "two searches (everyone's hour, your own day) and two names: {audit}"
    );
    assert_eq!(counted("Slack view: a thread"), 1, "{audit}");
    assert_eq!(slack_api::note(&dirs.state, true, true, true), None);

    // Slack refuses the token: the connector reads instead, and the view
    // says why.
    refuse.store(true, Ordering::SeqCst);
    let connector = Fake::new(|tool: &str, _: &Value| {
        assert!(tool.ends_with("slack_search_public_and_private"), "{tool}");
        json!({ "results": "" }).to_string()
    });
    std::fs::write(
        dirs.state.join("slack-look.json"),
        json!({ "me": "U0MEMEME1" }).to_string(),
    )
    .unwrap();
    let token = util::block_on(slack_api::client(&dirs.state));
    util::block_on(slack_look::look_slack(
        dirs,
        &connector,
        token,
        now + 60_000,
    ))
    .unwrap();
    assert_eq!(connector.tools(), ["slack_search_public_and_private"]);
    let note = slack_api::note(&dirs.state, true, true, true).unwrap();
    assert!(
        note.contains(
            "Slack refused your sign-in (token_revoked): run switchboard setup slack-user again"
        ),
        "{note}"
    );
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("SWITCHBOARD_SLACK_API");
        std::env::remove_var(slack_user::TOKEN_ENV);
    }
}

#[cfg(feature = "net")]
#[test]
fn messages_come_as_theyre_posted_over_socket_mode_acknowledged_and_taken_again_after_a_drop() {
    use futures_util::{SinkExt, StreamExt};
    use switchboard::day::{slack_live, slack_user};
    use switchboard::demo::services::{Fake as Service, Reply, Service as Kind};
    use tokio_tungstenite::tungstenite::Message as Ws;

    let home = Home::new("slack-live");
    let dirs = home.dirs.clone();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let socket_url = format!("ws://{}/", listener.local_addr().unwrap());
    // Slack's Web API: the socket's address for the app-level token, and
    // names for the user token, each refusing the other's.
    let slack = Service::start(Kind::Web, move |request| {
        let bearer = request.header("authorization").unwrap_or("");
        let (token, body) = match request.path().trim_start_matches("/api/") {
            "apps.connections.open" => ("xapp-mine", json!({ "ok": true, "url": socket_url })),
            "users.info" => (
                "xoxp-mine",
                json!({ "ok": true, "user": { "name": "lin", "real_name": "Lin" } }),
            ),
            "conversations.info" => (
                "xoxp-mine",
                json!({ "ok": true, "channel": { "id": "CDEV", "name": "dev" } }),
            ),
            _ => return None,
        };
        let body = if bearer == format!("Bearer {token}") {
            body
        } else {
            json!({ "ok": false, "error": "invalid_auth" })
        };
        Some(Reply::json(200, body))
    });
    // SAFETY: the test holds ENV, through `home`.
    unsafe {
        std::env::set_var("SWITCHBOARD_SLACK_API", format!("{}/api", slack.url));
        std::env::set_var(slack_user::TOKEN_ENV, "xoxp-mine");
        std::env::set_var(slack_live::APP_TOKEN_ENV, "xapp-mine");
    }
    let mut who = slack_user::SignIn {
        team: "T1".into(),
        url: "https://x.slack.com/".into(),
        user: "U0MEMEME1".into(),
        live: false,
    };
    // The Slack view is on, which the connection needs.
    std::fs::write(
        home.root.join("settings.json"),
        json!({ "view_slack": true }).to_string(),
    )
    .unwrap();
    switchboard::settings::reload_settings();
    slack_user::save_sign_in(&dirs.state, &who).unwrap();
    assert!(
        !slack_live::wanted(&dirs.state),
        "no connection without an app-level token"
    );
    who.live = true;
    slack_user::save_sign_in(&dirs.state, &who).unwrap();
    assert!(slack_live::wanted(&dirs.state));

    let secs = util::now_ms() / 1000;
    let message = |id: &str, event: Value| {
        json!({ "type": "events_api", "envelope_id": id,
                "payload": { "team_id": "T1", "api_app_id": "AMINE", "event": event,
                             "authorizations": [{ "team_id": "T1", "user_id": "U0MEMEME1", "is_bot": false }] } })
        .to_string()
    };
    let dm_ts = format!("{}.000100", secs - 5);
    let mention_ts = format!("{}.000200", secs - 2);
    let dm = message(
        "E1",
        json!({ "type": "message", "channel": "D0LIN", "channel_type": "im",
                "user": "ULIN", "text": "are you around?", "ts": dm_ts }),
    );
    let mention = message(
        "E2",
        json!({ "type": "message", "channel": "CDEV", "channel_type": "channel",
                "user": "ULIN", "text": "<@U0MEMEME1> the deploy is out", "ts": mention_ts }),
    );
    let (acks_tx, acks) = std::sync::mpsc::channel::<String>();
    // The first connection sends the DM and drops; the second, opened again
    // by itself, sends the mention.
    runtime.spawn(async move {
        for envelope in [dm, mention] {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket
                .send(Ws::text(json!({ "type": "hello" }).to_string()))
                .await
                .unwrap();
            socket.send(Ws::text(envelope)).await.unwrap();
            if let Some(Ok(Ws::Text(ack))) = socket.next().await {
                acks_tx.send(ack.to_string()).unwrap();
            }
            drop(socket);
        }
        std::future::pending::<()>().await
    });
    let (said_tx, said) = std::sync::mpsc::channel::<String>();
    let said_tx = std::sync::Mutex::new(said_tx);
    let live = runtime.spawn(slack_live::run(dirs.clone(), move |live| {
        let _ = said_tx.lock().unwrap().send(format!("{live:?}"));
    }));
    let wait = Duration::from_secs(30);
    let mut heard = Vec::new();
    while heard.len() < 5 {
        heard.push(
            said.recv_timeout(wait)
                .expect("the connection says what happens"),
        );
    }
    assert_eq!(heard[..2], ["Up", "Took(Ok(1))"], "{heard:?}");
    assert!(
        heard[2].starts_with("Down(\"connection closed; trying again in 1s"),
        "{heard:?}"
    );
    assert_eq!(heard[3..], ["Up", "Took(Ok(1))"], "{heard:?}");
    let acks: Vec<String> = (0..2).map(|_| acks.recv_timeout(wait).unwrap()).collect();
    assert_eq!(acks, [r#"{"envelope_id":"E1"}"#, r#"{"envelope_id":"E2"}"#]);

    let saved: Value = serde_json::from_str(&read(dirs.state.join("slack.json"))).unwrap();
    let items: Vec<(&str, &str, &str, &str)> = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap(),
                i["from"].as_str().unwrap(),
                i["where"].as_str().unwrap(),
                i["link"].as_str().unwrap(),
            )
        })
        .collect();
    let link = |channel: &str, ts: &str| {
        format!(
            "https://x.slack.com/archives/{channel}/p{}",
            ts.replace('.', "")
        )
    };
    assert_eq!(
        items,
        [
            ("mention", "Lin", "#dev", link("CDEV", &mention_ts).as_str()),
            ("dm", "Lin", "Lin", link("D0LIN", &dm_ts).as_str()),
        ],
        "each sorted as the look sorts it, newest first"
    );
    assert_eq!(
        saved["checked"], 0,
        "no look is marked, so the next one reads from where the last did"
    );
    live.abort();

    // Off in Settings, no connection is wanted.
    std::fs::write(
        home.root.join("settings.json"),
        json!({ "view_slack": true, "slack_live": false }).to_string(),
    )
    .unwrap();
    switchboard::settings::reload_settings();
    assert!(!slack_live::wanted(&dirs.state));
    std::fs::remove_file(home.root.join("settings.json")).unwrap();
    switchboard::settings::reload_settings();
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("SWITCHBOARD_SLACK_API");
        std::env::remove_var(slack_user::TOKEN_ENV);
        std::env::remove_var(slack_live::APP_TOKEN_ENV);
    }
}

#[cfg(feature = "net")]
#[test]
fn someone_reacting_to_your_message_over_socket_mode_adds_an_item_that_notifies() {
    use futures_util::{SinkExt, StreamExt};
    use switchboard::day::{slack_api, slack_live, slack_user};
    use switchboard::demo::services::{Fake as Service, Reply, Service as Kind};
    use tokio_tungstenite::tungstenite::Message as Ws;

    let home = Home::new("slack-reactions");
    let dirs = home.dirs.clone();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let socket_url = format!("ws://{}/", listener.local_addr().unwrap());
    let secs = util::now_ms() / 1000;
    let mine_ts = format!("{}.000100", secs - 60);
    let theirs_ts = format!("{}.000200", secs - 50);
    let history = mine_ts.clone();
    // A sign-in without reactions:read, which only reactions.list says.
    let slack = Service::start(Kind::Web, move |request| {
        let q = request.target.clone();
        let body = match request.path().trim_start_matches("/api/") {
            "apps.connections.open" => json!({ "ok": true, "url": socket_url }),
            "users.info" => json!({ "ok": true, "user": { "name": "lin", "real_name": "Lin" } }),
            "conversations.history" if q.contains(&format!("latest={history}")) => {
                json!({ "ok": true, "messages": [
                    { "user": "U0MEMEME1", "ts": history, "text": "shipping today\nafter lunch" }
                ] })
            }
            "reactions.list" => {
                json!({ "ok": false, "error": "missing_scope", "needed": "reactions:read" })
            }
            _ => return None,
        };
        Some(Reply::json(200, body))
    });
    // SAFETY: the test holds ENV, through `home`.
    unsafe {
        std::env::set_var("SWITCHBOARD_SLACK_API", format!("{}/api", slack.url));
        std::env::set_var(slack_user::TOKEN_ENV, "xoxp-mine");
        std::env::set_var(slack_live::APP_TOKEN_ENV, "xapp-mine");
    }
    let settings = |more: Value| {
        let mut all = json!({ "view_slack": true });
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        std::fs::write(home.root.join("settings.json"), all.to_string()).unwrap();
        switchboard::settings::reload_settings();
    };
    settings(json!({}));
    let who = slack_user::SignIn {
        team: "T1".into(),
        url: "https://x.slack.com/".into(),
        user: "U0MEMEME1".into(),
        live: true,
    };
    slack_user::save_sign_in(&dirs.state, &who).unwrap();

    let envelope = |id: &str, event: Value| {
        json!({ "type": "events_api", "envelope_id": id,
                "payload": { "team_id": "T1", "api_app_id": "AMINE", "event": event,
                             "authorizations": [{ "team_id": "T1", "user_id": "U0MEMEME1", "is_bot": false }] } })
        .to_string()
    };
    let reaction = |id: &str, by: &str, whose: &str, ts: &str, at: i64| {
        envelope(
            id,
            json!({ "type": "reaction_added", "user": by, "reaction": "tada", "item_user": whose,
                    "item": { "type": "message", "channel": "D0LIN", "ts": ts },
                    "event_ts": format!("{at}.000300") }),
        )
    };
    // A DM after the reactions, so once it is taken the ones before it are.
    let dm = |id: &str, at: i64| {
        envelope(
            id,
            json!({ "type": "message", "channel": "D0LIN", "channel_type": "im",
                    "user": "ULIN", "text": "done?", "ts": format!("{at}.000400") }),
        )
    };
    let first = vec![
        reaction("E1", "ULIN", "U0MEMEME1", &mine_ts, secs - 10),
        reaction("E2", "ULIN", "ULIN", &theirs_ts, secs - 9),
        reaction("E3", "U0MEMEME1", "U0MEMEME1", &mine_ts, secs - 8),
        dm("E4", secs - 7),
    ];
    let second = vec![
        reaction("E5", "ULIN", "U0MEMEME1", &mine_ts, secs - 6),
        dm("E6", secs - 5),
    ];
    let (go_tx, mut go) = tokio::sync::mpsc::unbounded_channel::<()>();
    runtime.spawn(async move {
        for (n, envelopes) in [first, second].into_iter().enumerate() {
            // The second connection waits for Settings to change.
            if n == 1 {
                go.recv().await;
            }
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket
                .send(Ws::text(json!({ "type": "hello" }).to_string()))
                .await
                .unwrap();
            let count = envelopes.len();
            for e in envelopes {
                socket.send(Ws::text(e)).await.unwrap();
            }
            for _ in 0..count {
                socket.next().await;
            }
            if n == 1 {
                std::future::pending::<()>().await;
            }
            drop(socket);
        }
    });
    let (said_tx, said) = std::sync::mpsc::channel::<String>();
    let said_tx = std::sync::Mutex::new(said_tx);
    let live = runtime.spawn(slack_live::run(dirs.clone(), move |live| {
        let _ = said_tx.lock().unwrap().send(format!("{live:?}"));
    }));
    let wait = Duration::from_secs(30);
    let took = |n: usize| {
        let mut heard = Vec::new();
        while heard
            .iter()
            .filter(|h: &&String| h.starts_with("Took"))
            .count()
            < n
        {
            heard.push(
                said.recv_timeout(wait)
                    .expect("the connection says what happens"),
            );
        }
        heard
    };
    let heard = took(2);
    assert_eq!(
        heard
            .iter()
            .filter(|h| h.starts_with("Took"))
            .collect::<Vec<_>>(),
        ["Took(Ok(1))", "Took(Ok(1))"],
        "your message's reaction and the DM, nothing for the others: {heard:?}"
    );
    let view = || {
        slack::slack_view(&slack::Look {
            state: &dirs.state,
            background: true,
            looping: false,
            down: None,
            now: util::now_ms(),
            threads: &Default::default(),
            yours: Default::default(),
        })
    };
    let items = view().items;
    let reacted = items
        .iter()
        .find(|i| i.data.get("reaction").is_some_and(|r| r.is_object()))
        .expect("the reaction is an item");
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(reacted.id, format!("D0LIN:{mine_ts}"), "your message's");
    assert!(
        reacted.title.contains("Lin reacted") && reacted.title.contains("to your message"),
        "{}",
        reacted.title
    );
    assert_eq!(reacted.detail, "shipping today after lunch");
    assert_eq!(reacted.data["old"], json!(false), "new, so it notifies");
    assert_eq!(reacted.data["message"]["channel"], "D0LIN", "in that DM");
    assert_eq!(reacted.time, Some((secs - 10) * 1000), "when it came");

    // Without reactions:read, the view says to add it.
    let deadline = std::time::Instant::now() + wait;
    loop {
        let note = slack_api::note(&dirs.state, true, true, true).unwrap_or_default();
        if note.contains("Add reactions:read") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{note}");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Off in Settings, a reaction adds nothing.
    settings(json!({ "slack_reactions": false }));
    go_tx.send(()).unwrap();
    let heard = took(1);
    assert_eq!(
        heard
            .iter()
            .filter(|h| h.starts_with("Took"))
            .collect::<Vec<_>>(),
        ["Took(Ok(1))"],
        "the DM alone: {heard:?}"
    );
    let saved: Value = serde_json::from_str(&read(dirs.state.join("slack.json"))).unwrap();
    let reaction_at: Vec<&str> = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.pointer("/reaction/at").and_then(Value::as_str))
        .collect();
    assert_eq!(
        reaction_at,
        [format!("{}.000300", secs - 10)],
        "the first kept"
    );
    assert!(
        !slack_api::note(&dirs.state, true, true, true)
            .unwrap_or_default()
            .contains("reactions:read"),
        "nothing said of the scope while it is off"
    );
    live.abort();

    // Dismissed, it goes, though it came after the message it is on.
    let reacted = view()
        .items
        .into_iter()
        .find(|i| i.data.get("reaction").is_some_and(|r| r.is_object()))
        .unwrap();
    let message: slack::Ref = serde_json::from_value(reacted.data["message"].clone()).unwrap();
    slack::dismiss(&dirs.state, &[message], util::now_ms());
    assert!(
        !view()
            .items
            .iter()
            .any(|i| i.data.get("reaction").is_some_and(|r| r.is_object())),
        "dismissed"
    );
    std::fs::remove_file(home.root.join("settings.json")).unwrap();
    switchboard::settings::reload_settings();
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("SWITCHBOARD_SLACK_API");
        std::env::remove_var(slack_user::TOKEN_ENV);
        std::env::remove_var(slack_live::APP_TOKEN_ENV);
    }
}

#[cfg(feature = "net")]
#[test]
fn the_reply_boxs_people_are_read_page_by_page_without_bots_or_the_deactivated_and_kept_a_day() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use switchboard::day::{slack_api, slack_reply, slack_user};
    use switchboard::demo::services::{Fake as Service, Reply, Service as Kind};

    let home = Home::new("slack-people");
    let dirs = &home.dirs;
    let asked = Arc::new(AtomicUsize::new(0));
    let counting = asked.clone();
    let slack = Service::start(
        Kind::Slack {
            token: "xoxp-mine".into(),
        },
        move |request| {
            if request.path().trim_start_matches("/api/") != "users.list" {
                return None;
            }
            counting.fetch_add(1, Ordering::SeqCst);
            let body = if request.target.contains("cursor=next") {
                json!({ "ok": true, "members": [
                    { "id": "U3", "name": "ben", "profile": { "display_name": "", "real_name": "Ben Okafor" } },
                    { "id": "U4", "name": "gone", "deleted": true, "profile": { "display_name": "Gone" } },
                    { "id": "B1", "name": "deploybot", "is_bot": true, "profile": { "display_name": "Deploys" } },
                    { "id": "USLACKBOT", "name": "slackbot", "profile": { "display_name": "Slackbot" } },
                ], "response_metadata": { "next_cursor": "" } })
            } else {
                json!({ "ok": true, "members": [
                    { "id": "U1", "name": "ada", "profile": { "display_name": "Ada", "real_name": "Ada Lovelace" } },
                    { "id": "U2", "name": "app", "is_app_user": true, "profile": { "display_name": "An app" } },
                ], "response_metadata": { "next_cursor": "next" } })
            };
            Some(Reply::json(200, body))
        },
    );
    // SAFETY: the test holds ENV, through `home`.
    unsafe {
        std::env::set_var("SWITCHBOARD_SLACK_API", format!("{}/api", slack.url));
        std::env::set_var(slack_user::TOKEN_ENV, "xoxp-mine");
    }
    slack_user::save_sign_in(
        &dirs.state,
        &slack_user::SignIn {
            team: "T1".into(),
            url: "https://x.slack.com/".into(),
            user: "U0MEMEME1".into(),
            live: false,
        },
    )
    .unwrap();

    let people = util::block_on(slack_reply::people(&dirs.state, "T1")).unwrap();
    let named: Vec<(&str, &str, &str, &str)> = people
        .iter()
        .map(|p| {
            (
                p.id.as_str(),
                p.name.as_str(),
                p.real.as_str(),
                p.handle.as_str(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            ("U1", "Ada", "Ada Lovelace", "ada"),
            ("U3", "Ben Okafor", "Ben Okafor", "ben"),
        ],
        "both pages, by name, with no bot, app or deactivated person"
    );
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert!(slack_api::people_file().starts_with(&home.root));

    // A second box within the day: kept, nothing asked.
    let again = util::block_on(slack_reply::people(&dirs.state, "T1")).unwrap();
    assert_eq!(again, people);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    let audit = std::fs::read_dir(dirs.state.join("requests"))
        .unwrap()
        .flatten()
        .map(|e| read(e.path()))
        .collect::<String>();
    assert_eq!(
        audit
            .lines()
            .filter(|l| l.ends_with("Slack view: people"))
            .count(),
        2,
        "{audit}"
    );

    // Past the day, or for another workspace, read again.
    let file = slack_api::people_file();
    let now = util::now_ms();
    assert!(slack_api::people_kept(&file, "T1", now + slack_api::PEOPLE_KEPT_MS).is_none());
    assert!(slack_api::people_kept(&file, "T2", now).is_none());
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("SWITCHBOARD_SLACK_API");
        std::env::remove_var(slack_user::TOKEN_ENV);
    }
}

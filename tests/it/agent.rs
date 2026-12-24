//! What Claude is doing, as the workspace shows it: `switchboard hook` run as
//! Claude Code's hooks run it, with a pane's SWITCHBOARD and SWITCHBOARD_PANE
//! and the hook's JSON on stdin, against a server of the test's own, and the
//! pane's state read back from `list` and the status line.
//!
//! A pane counts as running Claude when a process in front on its terminal
//! has a session file in `~/.claude/sessions`; the tests write one for the
//! pane's shell, in the test's own home, so the shell stands in for Claude.

use crate::common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::native::{NativeClient, tab_at};
use common::{TempDir, TestServer, stand_in};
use serde_json::{Value, json};
use switchboard::mux::native::wire::FromNative;

const ALT: &str = "\x1b";

/// Runs `switchboard hook <event>` with `input` on stdin, in the home and
/// state directory given, inside the pane `pane` of the server at `socket`
/// when both are given: (code, stdout, stderr).
fn run_hook(
    home: &Path,
    state: &Path,
    pane: Option<(&Path, &str)>,
    event: &str,
    input: &str,
) -> (i32, String, String) {
    let mut cmd = Command::new(common::BIN);
    cmd.args(["hook", event])
        .env("HOME", home)
        .env("SWITCHBOARD_STATE_DIR", state)
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .env_remove("SWITCHBOARD_SETTINGS")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some((socket, pane)) = pane {
        cmd.env("SWITCHBOARD", socket).env("SWITCHBOARD_PANE", pane);
    }
    // The JSON on a socket, as Claude Code hands a hook its input, written
    // and closed before the hook runs.
    let (mut ours, theirs) = UnixStream::pair().expect("a socket pair");
    cmd.stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
    let child = cmd.spawn().expect("switchboard runs");
    // A hook that has stopped reading is no reason to fail here.
    let _ = ours.write_all(input.as_bytes());
    drop(ours);
    let out = child.wait_with_output().expect("switchboard ends");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A hook in `pane`, which must succeed and say nothing.
pub fn hook(server: &TestServer, pane: &str, event: &str, input: Value) {
    let got = run_hook(
        &server.home,
        &server.state,
        Some((&server.socket(), pane)),
        event,
        &input.to_string(),
    );
    assert_eq!(
        got,
        (0, String::new(), String::new()),
        "hook {event}; server log: {}",
        server.log()
    );
}

/// Settings for the tests: no desktop notifications from them.
fn settings(server: &TestServer, extra: Value) {
    common::write_settings(&server.home, all_settings(extra));
}

/// The settings `settings` writes, `extra` over them.
fn all_settings(extra: Value) -> Value {
    let mut all = json!({"notifications": false});
    for (k, v) in extra.as_object().unwrap() {
        all[k] = v.clone();
    }
    all
}

/// A server started with what `settings` writes, so they hold from its
/// first draw.
fn start(extra: Value) -> TestServer {
    TestServer::start_with_settings(&all_settings(extra).to_string())
}

/// Writes a Claude session file for `pid`, as Claude Code does for each of
/// its processes.
pub fn session_file(home: &Path, pid: u64, session: Value) {
    let dir = home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let mut file = json!({"pid": pid, "entrypoint": "cli"});
    for (k, v) in session.as_object().unwrap() {
        file[k] = v.clone();
    }
    std::fs::write(dir.join(format!("{pid}.json")), file.to_string()).unwrap();
}

/// The first session's tabs.
fn tabs(list: &Value) -> Vec<Value> {
    list["sessions"][0]["tabs"].as_array().unwrap().clone()
}

/// A pane's entry in `list`, by id.
fn pane_of(list: &Value, id: &str) -> Value {
    tabs(list)
        .iter()
        .flat_map(|t| t["panes"].as_array().unwrap().clone())
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("no pane {id} in {list}"))
}

/// The first tab's first pane: its id and its shell's pid.
fn first_pane(server: &TestServer) -> (String, u64) {
    let pane = tabs(&server.list())[0]["panes"][0].clone();
    (
        pane["id"].as_str().unwrap().to_string(),
        pane["pid"].as_u64().unwrap(),
    )
}

/// Waits until `list` satisfies `pred`.
fn wait_list(server: &TestServer, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    loop {
        let list = server.list();
        if pred(&list) {
            return list;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {list}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_hook_marks_its_pane_and_the_sidebar_shows_it() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));

    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"hook_event_name": "UserPromptSubmit", "session_id": "s-1", "prompt": "/review-loop now"}),
    );
    let agent = pane_of(&server.list(), &pane)["agent"].clone();
    assert_eq!(agent["state"], "working");
    assert_eq!(agent["loop"], "review");
    assert!(agent["since"].as_i64().unwrap() > 0);
    // The sidebar's row, under the loop's heading.
    let side =
        |s: &[String]| -> Vec<String> { s.iter().map(|l| l.chars().take(34).collect()).collect() };
    client.wait_for("the working badge", |s| {
        side(s).iter().any(|l| l.contains("REVIEW LOOP"))
    });

    hook(
        &server,
        &pane,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test", "description": "Run the tests"}}),
    );
    assert_eq!(
        pane_of(&server.list(), &pane)["agent"]["activity"],
        "Run the tests"
    );

    // Finishing in the tab you're looking at isn't news, so look elsewhere.
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    hook(&server, &pane, "Stop", json!({"session_id": "s-1"}));
    let list = server.list();
    assert_eq!(pane_of(&list, &pane)["agent"]["state"], "done");
    assert_eq!(tabs(&list)[0]["agent"], "done");
    client.wait_for("the done badge", |s| {
        side(s).iter().any(|l| l.contains("✓ 1 home"))
    });

    // A prompt's notice after the turn ended is a late one, so a new turn.
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go on"}),
    );
    hook(
        &server,
        &pane,
        "Notification",
        json!({"notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash"}),
    );
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "waiting");
    assert_eq!(
        server.ok(&["show", "-t", &pane, "@agent_state"]).trim(),
        "waiting"
    );
    client.wait_for("the waiting badge", |s| {
        side(s).iter().any(|l| l.contains("● 1 home"))
    });

    hook(&server, &pane, "SessionEnd", json!({"reason": "exit"}));
    let list = server.list();
    assert_eq!(pane_of(&list, &pane)["agent"], Value::Null);
    assert_eq!(tabs(&list)[0]["agent"], Value::Null);
    client.wait_for("no badge", |s| {
        side(s).iter().any(|l| l.contains("○ 1 home"))
    });
}

#[test]
fn a_wait_no_prompt_keeps_up_ends_in_done_and_clears_once_seen() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    let now_ms = jiff::Timestamp::now().as_millisecond();
    // Idle, as Claude Code says once a turn is over.
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "late", "cwd": "/work", "status": "idle", "statusUpdatedAt": now_ms}),
    );
    wait_list(&server, "the pane read as Claude's", |l| {
        pane_of(l, &pane)["runs_claude"] == true
    });
    let first = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    let state = |server: &TestServer| pane_of(&server.list(), &pane)["agent"]["state"].clone();

    // A prompt on the screen keeps the wait, however long.
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        "clear; printf '\\342\\224\\200\\342\\224\\200\\nDo you want to proceed?\\n\\342\\235\\257 1. Yes\\n  2. No\\n\\nEsc to cancel\\n'",
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_list(&server, "the prompt shown", |_| {
        server
            .ok(&["capture-pane", "-t", &pane])
            .lines()
            .any(|l| l.trim() == "Esc to cancel")
    });
    hook(
        &server,
        &pane,
        "Notification",
        json!({"notification_type": "permission_prompt", "message": "Claude needs your permission"}),
    );
    assert_eq!(state(&server), "waiting");
    std::thread::sleep(Duration::from_millis(8_000) * common::patience());
    assert_eq!(state(&server), "waiting", "kept while the prompt shows");

    // With none on the screen, it is done within a few seconds.
    server.ok(&["send-keys", "-t", &pane, "-l", "clear"]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    let deadline = common::deadline(Duration::from_secs(15));
    while state(&server) != "done" {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for done: {}",
            server.list()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["wait"], Value::Null);

    // Seen, it leaves Needs you.
    server.ok(&["select-tab", "-t", &first]);
    wait_list(&server, "the pane seen", |l| {
        pane_of(l, &pane)["agent"]["state"].is_null()
    });
}

#[test]
fn a_finished_tab_clears_once_it_has_been_in_front() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let first = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    hook(&server, &pane, "Stop", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "done");
    server.ok(&["select-tab", "-t", &first]);
    wait_list(&server, "the finished mark seen", |l| {
        pane_of(l, &pane)["agent"].is_null()
    });

    // With done_clears at "prompt", it stays until the next prompt.
    settings(&server, json!({"done_clears": "prompt"}));
    let second = tabs(&server.list())[1]["id"].as_str().unwrap().to_string();
    server.ok(&["select-tab", "-t", &second]);
    hook(&server, &pane, "Stop", json!({}));
    server.ok(&["select-tab", "-t", &first]);
    std::thread::sleep(Duration::from_millis(1500) * common::patience());
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "done");
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
}

#[test]
fn a_tab_in_a_terminal_behind_another_window_needs_you_until_you_are_back() {
    let server = start(json!({}));
    let mut terminal = server.attach(100, 30);
    terminal.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let finish = || {
        hook(&server, &pane, "UserPromptSubmit", json!({}));
        hook(&server, &pane, "Stop", json!({}));
    };
    let state = || pane_of(&server.list(), &pane)["agent"]["state"].clone();
    // Its window in use, the terminal's tab is looked at as Claude finishes.
    finish();
    assert_eq!(state(), Value::Null);

    // The terminal goes behind the app, which shows another tab.
    server.ok(&["new-tab", "-d", "-n", "other"]);
    let mut app = NativeClient::attach(&server, 100, 30);
    app.go(tab_at(&server, 1));
    app.send(FromNative::Focus(true));
    app.settle();
    terminal.send(b"\x1b[O");
    // The server takes the terminal's report before a key sent after it.
    terminal.type_text("echo behind");
    terminal.wait_text("echo behind");
    finish();
    assert_eq!(state(), "done");
    assert_eq!(tabs(&server.list())[0]["stage"]["title"], "Needs you");
    let finished = tab_at(&server, 0);
    app.key("M-a");
    app.wait("the finished tab", |a| a.tab == Some(finished));
    wait_list(&server, "the tab seen in the app", |l| {
        pane_of(l, &pane)["agent"].is_null()
    });

    // Finished again with the app away, it is seen back at the terminal.
    app.go(tab_at(&server, 1));
    app.settle();
    finish();
    std::thread::sleep(Duration::from_millis(1500) * common::patience());
    assert_eq!(state(), "done");
    terminal.send(b"\x1b[I");
    wait_list(&server, "the tab seen in the terminal", |l| {
        pane_of(l, &pane)["agent"].is_null()
    });
}

#[test]
fn seen_marks_a_finished_tab_seen_from_away() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let first = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    // Another tab in front, as when you are away at the phone.
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    hook(&server, &pane, "Stop", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "done");
    server.ok(&["seen", "-t", &first]);
    assert!(pane_of(&server.list(), &pane)["agent"].is_null());

    // A tab working isn't finished, so seeing it changes nothing.
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    server.ok(&["seen", "-t", &first]);
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // With done_clears at "prompt", it stays until the next prompt.
    settings(&server, json!({"done_clears": "prompt"}));
    hook(&server, &pane, "Stop", json!({}));
    server.ok(&["seen", "-t", &first]);
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "done");

    // A reminder come due is done with, one still to come kept.
    server.ok(&["set", "-t", &first, "@remind_at", "1"]);
    server.ok(&["seen", "-t", &first]);
    assert_eq!(server.ok(&["show", "-t", &first, "@remind_at"]).trim(), "");
    server.ok(&["set", "-t", &first, "@remind_at", "99999999999"]);
    server.ok(&["seen", "-t", &first]);
    assert_eq!(
        server.ok(&["show", "-t", &first, "@remind_at"]).trim(),
        "99999999999"
    );
}

#[test]
fn a_claude_parked_behind_a_tool_still_marks_its_tab_and_is_seen_there() {
    let server = start(json!({}));
    // A stand-in lazygit to take the pane's place.
    stand_in::lazygit(&server.home.join("bin"));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let first = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    server.ok(&["press", "lazygit"]);
    wait_list(&server, "lazygit in the pane's place", |l| {
        tabs(l)[0]["panes"][0]["options"]["@in_place"] == "lazygit"
    });
    // The tab still shows what its Claude is doing behind it.
    assert_eq!(tabs(&server.list())[0]["agent"], "working");
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    hook(&server, &pane, "Stop", json!({}));
    assert_eq!(tabs(&server.list())[0]["agent"], "done");
    // Looking at the tab sees it finished, though lazygit is in front.
    server.ok(&["select-tab", "-t", &first]);
    wait_list(&server, "the finished mark seen behind lazygit", |l| {
        tabs(l)[0]["agent"].is_null()
    });
}

/// A line of a Claude transcript, said now, as Claude Code appends one.
fn say(file: &Path, entry: Value) {
    let mut entry = entry;
    entry["timestamp"] = json!(jiff::Timestamp::now().to_string());
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(f, "{entry}").unwrap();
}

#[test]
fn a_request_you_denied_hands_the_tab_back_as_idle_a_parked_claude_s_too() {
    let server = start(json!({}));
    stand_in::lazygit(&server.home.join("bin"));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "denied", "cwd": "/work"}),
    );
    let dir = server.home.join(".claude/projects/-work");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("denied.jsonl");
    let interrupted = json!({"type": "user", "message": {"content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]}});
    let request = json!({"tool_name": "Bash", "tool_input": {"command": "git push"}});

    say(
        &file,
        json!({"type": "user", "message": {"content": "push it"}}),
    );
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"prompt": "push it"}),
    );
    hook(&server, &pane, "PermissionRequest", request.clone());
    let agent = pane_of(&server.list(), &pane)["agent"].clone();
    assert_eq!(agent["state"], "waiting");
    assert_eq!(agent["wait"], "permission: Bash git push");
    // With no interruption, it waits, past the sidebar's next read.
    std::thread::sleep(Duration::from_millis(2_500) * common::patience());
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "waiting");

    // Denied: no hook runs, but the transcript says so.
    say(&file, interrupted.clone());
    let list = wait_list(&server, "the pane handed back", |l| {
        pane_of(l, &pane)["agent"]["state"].is_null()
    });
    assert_eq!(pane_of(&list, &pane)["agent"]["wait"], Value::Null);
    assert_eq!(tabs(&list)[0]["agent"], Value::Null);

    // Asked again, with lazygit in its place: denied from elsewhere (the
    // Slack relay), the parked Claude is handed back too.
    say(
        &file,
        json!({"type": "user", "message": {"content": "push it to a branch"}}),
    );
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    hook(&server, &pane, "PermissionRequest", request);
    server.ok(&["press", "lazygit"]);
    wait_list(&server, "lazygit in the pane's place", |l| {
        tabs(l)[0]["panes"][0]["options"]["@in_place"] == "lazygit"
    });
    assert_eq!(tabs(&server.list())[0]["agent"], "waiting");
    say(&file, interrupted);
    wait_list(&server, "the parked pane handed back", |l| {
        tabs(l)[0]["agent"].is_null()
    });
}

#[test]
fn a_request_auto_mode_allows_keeps_the_tab_working_until_a_prompt_reaches_you() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "auto"}));
    let test = json!({"tool_name": "Bash", "tool_use_id": "b1", "permission_mode": "auto",
        "tool_input": {"command": "cargo test", "description": "Run the tests"}});
    let state = |server: &TestServer| pane_of(&server.list(), &pane)["agent"].clone();

    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"prompt": "test it"}),
    );
    for event in ["PreToolUse", "PermissionRequest", "PostToolUse"] {
        hook(&server, &pane, event, test.clone());
        let agent = state(&server);
        assert_eq!(agent["state"], "working", "after {event}");
        assert_eq!(agent["wait"], Value::Null, "after {event}");
    }

    // A prompt that does reach you comes with its Notification.
    hook(&server, &pane, "PreToolUse", test.clone());
    hook(&server, &pane, "PermissionRequest", test.clone());
    hook(
        &server,
        &pane,
        "Notification",
        json!({"notification_type": "permission_prompt", "message": "Claude needs your permission"}),
    );
    let agent = state(&server);
    assert_eq!(agent["state"], "waiting");
    assert_eq!(agent["wait"], "permission: Bash cargo test");
}

#[test]
fn a_permission_request_with_no_tool_takes_the_transcripts_words() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "unnamed", "cwd": "/work"}),
    );
    let dir = server.home.join(".claude/projects/-work");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("unnamed.jsonl");
    say(
        &file,
        json!({"type": "user", "message": {"content": "wait a bit"}}),
    );
    say(
        &file,
        json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "sleep 30"}}]}}),
    );
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"prompt": "wait a bit"}),
    );
    hook(&server, &pane, "PermissionRequest", json!({}));
    let list = wait_list(&server, "the wait named from the transcript", |l| {
        pane_of(l, &pane)["agent"]["wait"] == "permission: Bash: sleep 30"
    });
    assert_eq!(pane_of(&list, &pane)["agent"]["state"], "waiting");
}

#[test]
fn work_you_interrupted_hands_the_tab_back_as_idle_until_the_next_prompt() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "escaped", "cwd": "/work"}),
    );
    let dir = server.home.join(".claude/projects/-work");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("escaped.jsonl");

    say(
        &file,
        json!({"type": "user", "message": {"content": "wait a while"}}),
    );
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"prompt": "wait a while"}),
    );
    hook(
        &server,
        &pane,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "sleep 120"}}),
    );
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // Esc mid-command: no hook runs, but the transcript says so.
    say(
        &file,
        json!({"type": "user", "message": {"content": [{"type": "text", "text": "[Request interrupted by user]"}]}}),
    );
    wait_list(&server, "the pane handed back", |l| {
        pane_of(l, &pane)["agent"]["state"].is_null()
    });

    // A prompt after it works on, the interruption still the transcript's
    // last entry, past the sidebar's next read.
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
    std::thread::sleep(Duration::from_millis(2_500) * common::patience());
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
}

#[test]
fn a_compact_you_typed_that_fails_hands_the_tab_back_as_idle() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    let now_ms = || jiff::Timestamp::now().as_millisecond();
    // Idle, as Claude Code said when the last turn ended.
    let before = now_ms();
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "compacted", "cwd": "/work", "status": "idle", "statusUpdatedAt": before}),
    );
    std::thread::sleep(Duration::from_millis(1_100));
    hook(&server, &pane, "PreCompact", json!({"trigger": "manual"}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
    // Claude Code's word from before it began doesn't end it, past the
    // sidebar's next read.
    std::thread::sleep(Duration::from_millis(2_500) * common::patience());
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // It fails, or you cancel it: no PostCompact runs, but Claude Code says
    // the session is idle again.
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "compacted", "cwd": "/work", "status": "idle", "statusUpdatedAt": now_ms()}),
    );
    wait_list(&server, "the pane handed back", |l| {
        pane_of(l, &pane)["agent"]["state"].is_null()
    });
}

#[test]
fn a_shell_command_typed_to_claude_shows_the_tab_working() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    let now_ms = || jiff::Timestamp::now().as_millisecond();
    // A `!` command runs no hook: only the session file says it is busy.
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "shell", "cwd": "/work", "status": "busy", "statusUpdatedAt": now_ms()}),
    );
    wait_list(&server, "the pane working on the command", |l| {
        let agent = &pane_of(l, &pane)["agent"];
        agent["state"] == "working" && agent["activity"] == "Running a shell command"
    });
    // It ends, with background work still running (`shell`): idle again,
    // with no done mark.
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "shell", "cwd": "/work", "status": "shell", "statusUpdatedAt": now_ms()}),
    );
    wait_list(&server, "the pane idle", |l| {
        pane_of(l, &pane)["agent"]["state"].is_null()
    });
}

#[test]
fn a_pane_not_running_claude_keeps_no_state() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, _) = first_pane(&server);
    // No session file for the pane's shell: whatever said it was Claude
    // isn't, and nothing is left behind.
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"], Value::Null);
}

#[test]
fn a_shell_holding_a_dead_claude_s_pid_drops_its_state() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    hook(&server, &pane, "UserPromptSubmit", json!({}));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // The file now dates from before the shell started: a Claude that had
    // the pid before it ended without saying so, and the shell got its pid.
    let file = server.home.join(format!(".claude/sessions/{pid}.json"));
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();
    let start = Instant::now();
    wait_list(&server, "the working state dropped", |l| {
        pane_of(l, &pane)["agent"].is_null()
    });
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    assert!(file.exists());
}

#[test]
fn a_headless_claudes_hooks_mark_nothing() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "tab"}));
    session_file(
        &server.home,
        999_998,
        json!({"sessionId": "loop", "entrypoint": "sdk-cli"}),
    );
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "loop"}),
    );
    assert_eq!(pane_of(&server.list(), &pane)["agent"], Value::Null);
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "tab"}),
    );
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
}

#[test]
fn a_backgrounded_conversation_marks_the_tab_it_came_from() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    // The tab's Claude parked job j1, which runs on with no pane of its own.
    session_file(
        &server.home,
        pid,
        json!({"sessionId": "tab", "parkedJobId": "j1"}),
    );
    session_file(
        &server.home,
        999_997,
        json!({"sessionId": "job", "jobId": "j1"}),
    );
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    let got = run_hook(
        &server.home,
        &server.state,
        None,
        "Stop",
        &json!({"session_id": "job"}).to_string(),
    );
    assert_eq!(got, (0, String::new(), String::new()));
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "done");
}

#[test]
fn a_second_claude_in_a_tab_gets_a_tab_of_its_own() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (first, first_pid) = first_pane(&server);
    let second = server.ok(&["split", "-t", &first]).trim().to_string();
    // Its shell at its prompt, so the shell is what is in front: while a
    // login profile runs a command (as a Linux computer's /etc/profile.d
    // may), that command is, and has no session file.
    client.wait_for("the second shell's prompt", |_| {
        server.ok(&["capture-pane", "-t", &second]).contains('$')
    });
    let second_pid = pane_of(&server.list(), &second)["pid"].as_u64().unwrap();
    session_file(&server.home, first_pid, json!({"sessionId": "a"}));
    session_file(&server.home, second_pid, json!({"sessionId": "b"}));
    hook(
        &server,
        &second,
        "SessionStart",
        json!({"source": "startup"}),
    );
    let list = server.list();
    let tabs = tabs(&list);
    assert_eq!(tabs.len(), 2, "{list}");
    assert_eq!(tabs[0]["panes"].as_array().unwrap().len(), 1);
    assert_eq!(tabs[0]["panes"][0]["id"], first.as_str());
    assert_eq!(tabs[1]["panes"][0]["id"], second.as_str());
    assert_eq!(tabs[1]["current"], true);
    // A session restarted by compaction is the same one going on: it stays.
    let third = server.ok(&["split", "-t", &first]).trim().to_string();
    let third_pid = pane_of(&server.list(), &third)["pid"].as_u64().unwrap();
    session_file(&server.home, third_pid, json!({"sessionId": "c"}));
    hook(
        &server,
        &third,
        "SessionStart",
        json!({"source": "compact"}),
    );
    assert_eq!(tab_count(&server), 2);
}

fn tab_count(server: &TestServer) -> usize {
    tabs(&server.list()).len()
}

#[test]
fn the_keys_go_to_what_needs_you_to_claude_and_pin() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s"}));
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    hook(
        &server,
        &pane,
        "PermissionRequest",
        json!({"tool_name": "Bash", "tool_input": {"command": "git push"}}),
    );
    assert_eq!(
        pane_of(&server.list(), &pane)["agent"]["wait"],
        "permission: Bash git push"
    );
    // M-a: to the waiting tab.
    client.type_text(&format!("{ALT}a"));
    wait_list(&server, "the waiting tab in front", |l| {
        tabs(l)[0]["current"] == true
    });
    // M-c: from a pane beside it, back into the pane running Claude.
    client.type_text(&format!("{ALT}L"));
    wait_list(&server, "a second pane focused", |l| {
        tabs(l)[0]["panes"].as_array().unwrap().len() == 2 && pane_of(l, &pane)["active"] == false
    });
    client.type_text(&format!("{ALT}c"));
    wait_list(&server, "Claude's pane focused", |l| {
        pane_of(l, &pane)["active"] == true
    });
    // M-f pins the tab, and again unpins it.
    client.type_text(&format!("{ALT}f"));
    wait_list(&server, "the tab pinned", |l| {
        tabs(l)[0]["options"]["@pinned"] == "1"
    });
    client.type_text(&format!("{ALT}f"));
    wait_list(&server, "the tab unpinned", |l| {
        tabs(l)[0]["options"].get("@pinned").is_none()
    });
}

#[test]
fn m_c_from_the_diff_pastes_what_its_cursor_is_on_into_claude_s_prompt_unsent() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    // The stand-in for Claude at its prompt, in bracketed paste mode,
    // printing each line it is given, with a draft typed and unsent. A
    // carriage return ends no line, as it sends nothing in Claude's
    // prompt, so one pasted would show as `^M`, never a line printed.
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        r#"stty -icrnl; printf '\033[?2004h'; while read -r l; do printf "got %s\n" "$l"; done"#,
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    session_file(&server.home, pid, json!({"sessionId": "s"}));
    wait_list(&server, "the pane read as Claude's", |l| {
        pane_of(l, &pane)["runs_claude"] == true
    });
    server.ok(&["send-keys", "-t", &pane, "-l", "draft "]);
    // The diff beside it, its cursor on an added line.
    let diff = server.ok(&["split", "-t", &pane]).trim().to_string();
    let here = |path: &str| {
        json!({
            "dir": "/repo",
            "about": "In the diff of x against origin/main",
            "places": [{"path": path, "lines": [3, 3], "within": "f", "name": "g"}],
        })
        .to_string()
    };
    server.ok(&["set", "-t", &diff, "@diff_here", &here("src/a.rs")]);
    wait_list(&server, "the diff focused", |l| {
        pane_of(l, &diff)["active"] == true
    });
    client.type_text(&format!("{ALT}c"));
    wait_list(&server, "Claude's pane focused", |l| {
        pane_of(l, &pane)["active"] == true
    });
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let shown = server.ok(&["capture-pane", "-t", &pane]);
        // The draft kept, the reference after it, and nothing sent: the
        // stand-in has printed no line.
        if shown.contains("draft ") && shown.contains("src/a.rs:3 in f, on g") {
            assert!(!shown.lines().any(|l| l.starts_with("got ")), "{shown}");
            break;
        }
        assert!(Instant::now() < deadline, "no paste: {shown}");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Claude working: M-c goes there and pastes nothing.
    server.ok(&["select-pane", "-t", &diff]);
    server.ok(&["set", "-t", &pane, "@agent_state", "working"]);
    server.ok(&["set", "-t", &diff, "@diff_here", &here("src/b.rs")]);
    wait_list(&server, "the diff focused again", |l| {
        pane_of(l, &diff)["active"] == true
    });
    client.type_text(&format!("{ALT}c"));
    wait_list(&server, "Claude's pane focused again", |l| {
        pane_of(l, &pane)["active"] == true
    });
    // Nothing to wait on: what a paste would have printed by now.
    std::thread::sleep(Duration::from_millis(300) * common::patience());
    let shown = server.ok(&["capture-pane", "-t", &pane]);
    assert!(!shown.contains("src/b.rs"), "{shown}");
}

#[test]
fn a_hook_outside_the_workspace_says_nothing_and_succeeds() {
    let dir = TempDir::new("sbt-hook");
    let home = dir.path().join("home");
    let state = dir.path().join("s");
    std::fs::create_dir_all(&home).unwrap();
    let silent = (0, String::new(), String::new());
    // No server at all, outside a pane and in one.
    assert_eq!(run_hook(&home, &state, None, "Stop", "{}"), silent);
    let missing = state.join("sock");
    assert_eq!(
        run_hook(&home, &state, Some((&missing, "%1")), "Stop", "{}"),
        silent
    );
    // JSON that can't be read, no event, and nothing on stdin.
    assert_eq!(
        run_hook(&home, &state, Some((&missing, "%1")), "Stop", "{not json"),
        silent
    );
    assert_eq!(run_hook(&home, &state, None, "", ""), silent);

    // (Hooks reach Claude outside the workspace only when Switchboard is set
    // up the old way, in ~/.claude; as a plugin, only its panes' run them.)

    // A server running, a pane it doesn't know.
    let server = TestServer::start();
    let got = run_hook(
        &server.home,
        &server.state,
        Some((&server.socket(), "%99")),
        "Stop",
        "{}",
    );
    assert_eq!(got, silent);
}

/// What `$CLAUDE_CODE_PLUGIN_DIRS` is in the first pane, as its shell
/// echoes it.
fn plugin_dirs_in_a_pane(server: &TestServer) -> String {
    let mut client = server.attach(120, 24);
    client.wait_text("$");
    let (pane, _) = first_pane(server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        "echo \"dirs=[$CLAUDE_CODE_PLUGIN_DIRS]\"",
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    let found = |text: &str| {
        text.lines()
            .find(|l| l.starts_with("dirs=["))
            .map(|l| l.trim_end().to_string())
    };
    client.wait_for("the echo", |_| {
        found(&server.ok(&["capture-pane", "-t", &pane])).is_some()
    });
    found(&server.ok(&["capture-pane", "-t", &pane])).unwrap()
}

#[test]
fn a_pane_s_claude_loads_switchboard_s_plugin_unless_the_policy_forbids_it() {
    // A server with a state directory of its own (a test's, or a worktree's
    // build run by hand) shares your home, so it leaves the plugin your
    // workspace's panes load as it is, though its panes name it.
    let own = TestServer::start();
    let plugin = own.home.join(".local/share/switchboard/claude/plugin");
    assert_eq!(
        plugin_dirs_in_a_pane(&own),
        format!("dirs=[{}]", plugin.display())
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(!plugin.exists(), "not written: {}", own.log());

    // Yours writes it as it starts.
    let server = TestServer::start_in_home();
    let plugin = server.home.join(".local/share/switchboard/claude/plugin");
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while !plugin.join(".claude-plugin/plugin.json").is_file() {
        assert!(Instant::now() < deadline, "no plugin: {}", server.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    let hooks = std::fs::read_to_string(plugin.join("hooks/hooks.json")).unwrap();
    assert!(hooks.contains("switchboard claude-context"), "{hooks}");
    assert!(plugin.join("skills/wt/SKILL.md").is_file());
    assert_eq!(
        plugin_dirs_in_a_pane(&server),
        format!("dirs=[{}]", plugin.display())
    );

    // Where Claude Code's managed settings turn sideloading off, which
    // would keep their Claude from starting, the panes name no plugin.
    let dir = TempDir::new("sbt-plugin-off");
    let file = dir.path().join("managed-settings.json");
    std::fs::write(&file, r#"{"disableSideloadFlags": true}"#).unwrap();
    let off = TestServer::start_with_env(&[(
        "SWITCHBOARD_CLAUDE_MANAGED_SETTINGS",
        file.to_str().unwrap(),
    )]);
    assert_eq!(plugin_dirs_in_a_pane(&off), "dirs=[]");
}

/// Stand-ins for the desktop's clipboard tools, first on the PATH, so a
/// copy reaches a file in the test's home (`copied`) rather than the real
/// clipboard.
fn stand_in_clipboard(server: &TestServer) {
    stand_in::desktop(
        &server.home.join("bin"),
        stand_in::CLIPBOARD,
        &server.home.join("clipboard-log"),
        &server.home.join("copied"),
    );
}

#[test]
fn m_y_copies_the_latest_reply_of_the_tabs_claude() {
    let server = start(json!({}));
    stand_in_clipboard(&server);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    client.type_text(&format!("{ALT}y"));
    client.wait_text("No Claude in this tab");
    client.type_text("\x1b");
    client.wait_for("the box closed", |s| {
        !s.iter().any(|l| l.contains("No Claude"))
    });

    // The pane's shell stands in for Claude, its transcript in the
    // project's directory, with a prompt and no reply yet.
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-y", "cwd": "/w"}));
    let project = server.home.join(".claude/projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    let transcript = project.join("s-y.jsonl");
    let prompt = json!({"type": "user", "message": {"content": "explain"}});
    std::fs::write(&transcript, format!("{prompt}\n")).unwrap();
    client.type_text(&format!("{ALT}y"));
    client.wait_text("Claude hasn't replied yet in this tab");
    client.type_text("\x1b");

    let said = [
        json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "text", "text": "It works\nlike this."}]}}),
        json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "text", "text": "And so."}]}}),
    ];
    std::fs::write(&transcript, format!("{prompt}\n{}\n{}\n", said[0], said[1])).unwrap();
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-y"}),
    );
    client.type_text(&format!("{ALT}y"));
    client.wait_text("Copied Claude's latest reply (4 lines), written while it is");
    // Copied through the terminal (OSC 52), as every copy is, whichever of
    // the desktop's clipboard programs this computer has, if any.
    let osc = format!(
        "\x1b]52;c;{}\x07",
        switchboard::util::base64(b"It works\nlike this.\n\nAnd so.")
    );
    client.wait_for("the reply copied", |_| true);
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while !String::from_utf8_lossy(&client.raw).contains(&osc) {
        assert!(Instant::now() < deadline, "not copied");
        client.wait_for("more drawn", |_| true);
        std::thread::sleep(Duration::from_millis(50));
    }
    client.type_text("\x1b");
}

#[test]
fn m_shift_a_walks_the_idle_tabs_wrapping_round() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    // The first two tabs' shells stand in for an idle Claude; the third
    // runs none, so it is no idle tab.
    server.ok(&["new-tab", "-n", "second"]);
    client.wait_text("2 second");
    server.ok(&["new-tab", "-n", "plain"]);
    client.wait_text("3 plain");
    for (n, t) in tabs(&server.list()).iter().take(2).enumerate() {
        let pid = t["panes"][0]["pid"].as_u64().unwrap();
        session_file(&server.home, pid, json!({"sessionId": format!("s-{n}")}));
    }
    wait_list(&server, "both sessions read", |l| {
        tabs(l)
            .iter()
            .take(2)
            .all(|t| t["panes"][0]["claude"]["session"].is_string())
    });
    let at = |n: usize| move |l: &Value| tabs(l)[n]["current"] == true;
    client.type_text(&format!("{ALT}A"));
    wait_list(&server, "the first idle tab", at(0));
    client.type_text(&format!("{ALT}A"));
    wait_list(&server, "the next one", at(1));
    client.type_text(&format!("{ALT}A"));
    wait_list(&server, "round to the first again", at(0));
}

/// `switchboard claude-context` as a SessionStart hook runs it in `pane`:
/// the context it adds.
fn context_in(server: &TestServer, pane: &str) -> String {
    let mut child = Command::new(common::BIN)
        .arg("claude-context")
        .env("HOME", &server.home)
        .env("SWITCHBOARD_STATE_DIR", &server.state)
        .env("SWITCHBOARD", server.socket())
        .env("SWITCHBOARD_PANE", pane)
        .env("CLAUDE_CODE_ENTRYPOINT", "cli")
        .env_remove("NOTES_DIR")
        .env_remove("SWITCHBOARD_SETTINGS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"session_id":"s1","hook_event_name":"SessionStart"}"#)
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty());
    let answer: Value = serde_json::from_slice(&out.stdout).expect("JSON");
    answer["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_session_starting_in_a_tab_with_a_note_is_pointed_at_it() {
    let server = start(json!({"tab_note_context": true}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, _) = first_pane(&server);
    let tab = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    let notes = server.home.join("Notes");
    std::fs::create_dir_all(notes.join("Plans")).unwrap();
    std::fs::write(notes.join("Plans/Design.md"), "# Design\n").unwrap();
    std::fs::write(notes.join("Last.md"), "# Last\n").unwrap();
    let pointed = |note: &Path| format!("This tab's note is `{}`", notes.join(note).display());

    // No note: the part alone.
    assert!(!context_in(&server, &pane).contains("This tab's note"));

    // The note last shown beside the tab, while it has none of its own.
    server.ok(&["set", "-t", &tab, "@tab_note_last", "Last.md"]);
    assert!(context_in(&server, &pane).contains(&pointed(Path::new("Last.md"))));

    // Its own note first; one whose file is gone, or outside the notes
    // directory, isn't pointed at.
    server.ok(&["set", "-t", &tab, "@tab_note", "Plans/Design.md"]);
    let context = context_in(&server, &pane);
    assert!(
        context.contains(&pointed(Path::new("Plans/Design.md"))),
        "{context}"
    );
    assert!(context.contains("before your first reply"));
    server.ok(&["set", "-t", &tab, "@tab_note", "../Gone.md"]);
    assert!(context_in(&server, &pane).contains(&pointed(Path::new("Last.md"))));

    // The setting off, as it is by default: the part alone.
    settings(&server, json!({}));
    assert!(!context_in(&server, &pane).contains("This tab's note"));
}

#[test]
fn a_session_starting_in_a_tab_is_told_its_number() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    server.ok(&["new-tab", "-n", "other"]);
    client.wait_text("2 other");
    let second = tabs(&server.list())[1].clone();
    let pane = second["panes"][0]["id"].as_str().unwrap().to_string();
    let context = context_in(&server, &pane);
    assert!(
        context.contains(&format!(
            "This session is in tab {}, other.",
            second["index"]
        )),
        "{context}"
    );
    assert!(context.contains("This session is in tab 2,"), "{context}");
}

/// A hook in `pane`, which must succeed, giving what it printed.
fn hook_says(server: &TestServer, pane: &str, event: &str, input: Value) -> String {
    let (code, out, err) = run_hook(
        &server.home,
        &server.state,
        Some((&server.socket(), pane)),
        event,
        &input.to_string(),
    );
    assert_eq!((code, err.as_str()), (0, ""), "hook {event}");
    out
}

#[test]
fn a_hands_free_tab_has_its_questions_answered_for_claude() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let tab = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    let ask = |header: &str| {
        json!({"session_id": "s-1", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
            {"header": header, "question": "Which way?", "options": [{"label": "A (Recommended)"}, {"label": "B"}]}
        ]}})
    };
    let asking_stop =
        json!({"session_id": "s-1", "last_assistant_message": "Built A.\n\nShould I do B too?"});

    // Unmarked, nothing is answered and the question waits on you.
    assert_eq!(hook_says(&server, &pane, "PreToolUse", ask("Way")), "");
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "waiting");
    assert_eq!(hook_says(&server, &pane, "Stop", asking_stop.clone()), "");

    server.ok(&["set", "-t", &tab, "@autopilot_handsfree", "1"]);
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go"}),
    );
    let denied: Value =
        serde_json::from_str(&hook_says(&server, &pane, "PreToolUse", ask("Way"))).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
    assert_eq!(
        pane_of(&server.list(), &pane)["agent"]["state"],
        "working",
        "a question answered for Claude waits on no one"
    );
    assert_eq!(
        hook_says(&server, &pane, "PreToolUse", ask("[always ask]")),
        "",
        "a question a skill marks always asked goes through"
    );
    assert_eq!(
        hook_says(&server, &pane, "PreToolUse", json!({"tool_name": "Bash"})),
        "",
        "other tools are left alone"
    );

    // A turn ending on a question carries on, three times an item.
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go"}),
    );
    assert_eq!(
        hook_says(
            &server,
            &pane,
            "Stop",
            json!({"session_id": "s-1", "last_assistant_message": "Waiting on the tests."})
        ),
        "",
        "a turn that asks nothing stops"
    );
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go"}),
    );
    for n in 1..=3 {
        let blocked: Value =
            serde_json::from_str(&hook_says(&server, &pane, "Stop", asking_stop.clone())).unwrap();
        assert_eq!(blocked["decision"], "block", "block {n}");
        assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");
    }
    assert_eq!(
        server.ok(&["show", "-t", &tab, "@autopilot_nudged"]).trim(),
        "3"
    );
    assert_eq!(
        hook_says(&server, &pane, "Stop", asking_stop.clone()),
        "",
        "the fourth stands"
    );
    // Finished in the tab in front, so seen at once: no longer working.
    assert_ne!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // Once landed, a stop stands whatever it asks.
    server.ok(&["set", "-t", &tab, "@autopilot_nudged", "0"]);
    server.ok(&["set", "-t", &tab, "@autopilot_autoland", "abc1234"]);
    assert_eq!(
        hook_says(&server, &pane, "Stop", asking_stop.clone()),
        "",
        "pushed"
    );
    server.ok(&["set", "-t", &tab, "-u", "@autopilot_autoland"]);
    server.ok(&["set", "-t", &tab, "@autopilot_pushed", "abc1234"]);
    assert_eq!(
        hook_says(&server, &pane, "PreToolUse", ask("Way")),
        "",
        "after the push, questions are asked as usual"
    );
    assert_eq!(
        hook_says(&server, &pane, "Stop", asking_stop.clone()),
        "",
        "pushed after asking"
    );
    server.ok(&["set", "-t", &tab, "-u", "@autopilot_pushed"]);
    server.ok(&["set", "-t", &tab, "@autopilot_left", "1"]);
    assert_eq!(
        hook_says(&server, &pane, "Stop", asking_stop),
        "",
        "back in the main clone"
    );
}

/// Waits until the file at `path` satisfies `pred`, giving its text.
fn wait_file(path: &Path, what: &str, pred: impl Fn(&str) -> bool) -> String {
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if pred(&text) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {text}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_hands_free_tab_s_choices_are_written_into_its_plan_by_the_server() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let tab = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    let notes = server.home.join("Notes");
    std::fs::create_dir_all(notes.join("Plans")).unwrap();
    let note = notes.join("Work.md");
    let plan = notes.join("Plans/Plan - X.md");
    std::fs::write(&note, "# Work\n\n- [ ] FEAT: Build X\n  - Seen today\n").unwrap();
    std::fs::write(
        &plan,
        "# Plan - X\n\n## Steps\n\n1. Build it.\n\n<!-- note-id: n-0123456789ab -->\n",
    )
    .unwrap();
    let plan_time = std::fs::metadata(&plan).unwrap().modified().unwrap();
    for (name, value) in [
        ("@autopilot", "1"),
        ("@autopilot_handsfree", "1"),
        ("@autopilot_item", "FEAT: Build X"),
        ("@tab_note", "Work.md"),
        ("@tab_plan_note", "Plans/Plan - X.md"),
    ] {
        server.ok(&["set", "-t", &tab, name, value]);
    }
    let ask = |header: &str, question: &str| {
        json!({"session_id": "s-1", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
            {"header": header, "question": question, "options": [{"label": "A"}, {"label": "B (Recommended)"}]}
        ]}})
    };

    let denied: Value = serde_json::from_str(&hook_says(
        &server,
        &pane,
        "PreToolUse",
        ask("Way", "Which way?"),
    ))
    .unwrap();
    let reason = denied["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("Chose: Which way? → B (Recommended)."),
        "{reason}"
    );
    assert!(reason.contains("don't write it"), "{reason}");
    let written = wait_file(&plan, "the decided line", |t| {
        t.contains("Decided hands-free")
    });
    assert_eq!(
        written,
        "# Plan - X\n\n## Steps\n\n1. Build it.\n- Decided hands-free: Which way? → B (Recommended)\n\n<!-- note-id: n-0123456789ab -->\n",
        "at the plan's end, its ID kept last"
    );
    // The time is put back a moment after the text is written.
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let now = std::fs::metadata(&plan).unwrap().modified().unwrap();
        if now == plan_time {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "its modified time kept: {now:?}, not {plan_time:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!std::fs::read_to_string(&note).unwrap().contains("Decided"));

    // Asked again as one that must be asked: the line is taken back.
    assert_eq!(
        hook_says(
            &server,
            &pane,
            "PreToolUse",
            ask("[always ask]", "Which way?")
        ),
        ""
    );
    wait_file(&plan, "the line taken back", |t| {
        !t.contains("Decided hands-free")
    });

    // With no plan, under the item in its note.
    std::fs::remove_file(&plan).unwrap();
    hook_says(&server, &pane, "PreToolUse", ask("Name", "Which name?"));
    wait_file(&note, "the line under the item", |t| {
        t == "# Work\n\n- [ ] FEAT: Build X\n  - Seen today\n  - Decided hands-free: Which name? → B (Recommended)\n"
    });
    // An item renamed under it: nowhere to write, which is said.
    std::fs::write(&note, "# Work\n\n- [ ] FEAT: Build Y\n").unwrap();
    hook_says(&server, &pane, "PreToolUse", ask("Again", "Which again?"));
    client.wait_text("Hands-free couldn't write");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Work\n\n- [ ] FEAT: Build Y\n"
    );
}

#[test]
fn a_tab_follows_the_directory_its_claude_works_in_and_never_a_removed_one() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, _) = first_pane(&server);
    let cwd_of = |list: &Value| pane_of(list, &pane)["cwd"].as_str().map(String::from);

    // Claude's hooks say where its Bash tool has moved to, which its own
    // process (here the shell in front) never follows.
    let moved = server.home.join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    let moved = moved.canonicalize().unwrap();
    hook(
        &server,
        &pane,
        "PostToolUse",
        json!({"session_id": "s-1", "cwd": moved, "tool_name": "Bash"}),
    );
    let said = moved.to_string_lossy().into_owned();
    wait_list(&server, "the reported directory", |l| {
        cwd_of(l).as_deref() == Some(&said)
    });

    // A directory removed under the pane is never shown: its nearest
    // ancestor that is still there is.
    let gone = moved.join("worktree");
    std::fs::create_dir_all(&gone).unwrap();
    hook(
        &server,
        &pane,
        "PostToolUse",
        json!({"session_id": "s-1", "cwd": gone, "tool_name": "Bash"}),
    );
    let gone_text = gone.to_string_lossy().into_owned();
    wait_list(&server, "the worktree", |l| {
        cwd_of(l).as_deref() == Some(&gone_text)
    });
    std::fs::remove_dir_all(&gone).unwrap();
    wait_list(&server, "the worktree's parent", |l| {
        cwd_of(l).as_deref() == Some(&said)
    });
}

#[test]
fn a_restart_keeps_the_directory_an_idle_claude_works_in_until_it_ends() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, _) = first_pane(&server);
    let cwd_of = |list: &Value| pane_of(list, &pane)["cwd"].as_str().map(String::from);
    let before = cwd_of(&server.list());

    // A program of its own process group in front, standing in for Claude.
    client.type_text("sh -c 'echo in-${0}front; read line; echo it-${0}ended' ''\r");
    client.wait_text("in-front");
    let moved = server.home.join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    let moved = moved.canonicalize().unwrap();
    hook(
        &server,
        &pane,
        "Stop",
        json!({"session_id": "s-1", "cwd": moved}),
    );
    let said = moved.to_string_lossy().into_owned();
    wait_list(&server, "the reported directory", |l| {
        cwd_of(l).as_deref() == Some(&said)
    });

    let upgrade = || {
        let (code, out, err) = server.run(&["upgrade"]);
        assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    };
    upgrade();
    let list = server.list();
    assert_eq!(
        cwd_of(&list).as_deref(),
        Some(said.as_str()),
        "kept with no hook since the restart"
    );
    assert_eq!(tabs(&list)[0]["path"], said, "the tab is named from it");

    // Ended without a SessionEnd: the shell in front again is in its own.
    client.type_text("\r");
    client.wait_text("it-ended");
    wait_list(&server, "the shell's own directory", |l| {
        cwd_of(l) == before
    });
    upgrade();
    assert_eq!(cwd_of(&server.list()), before);
}

#[test]
fn a_session_ending_hands_the_tab_back_to_its_program_s_directory() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, _) = first_pane(&server);
    let cwd_of = |list: &Value| pane_of(list, &pane)["cwd"].as_str().map(String::from);
    let before = cwd_of(&server.list());

    let moved = server.home.join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    let moved = moved.canonicalize().unwrap();
    hook(
        &server,
        &pane,
        "PostToolUse",
        json!({"session_id": "s-1", "cwd": moved, "tool_name": "Bash"}),
    );
    let said = moved.to_string_lossy().into_owned();
    wait_list(&server, "the reported directory", |l| {
        cwd_of(l).as_deref() == Some(&said)
    });
    hook(
        &server,
        &pane,
        "SessionEnd",
        json!({"session_id": "s-1", "cwd": moved, "reason": "exit"}),
    );
    wait_list(&server, "the shell's own directory", |l| {
        cwd_of(l) == before
    });
}

/// In a hands-free tab working a GitHub issue, only a decision marked
/// `[plan]` reaches the issue: its body gets it under `## Decided
/// hands-free` and one comment names it, once however often it is asked;
/// an unmarked one, or any with GitHub off, writes nothing.
#[cfg(feature = "net")]
#[test]
fn a_hands_free_decision_about_the_plan_is_written_to_its_issue_once() {
    use common::http::{Fake, Reply};
    use std::sync::{Arc, Mutex};
    let body = Arc::new(Mutex::new("Build it.\n".to_string()));
    let held = body.clone();
    let github = Fake::github("test-token", move |request| {
        let path = "/repos/acme/widgets/issues/12";
        match (request.method.as_str(), request.path()) {
            ("GET", p) if p == path => Some(Reply::json(
                200,
                json!({ "state": "open", "body": *held.lock().unwrap() }),
            )),
            ("PATCH", p) if p == path => {
                let new = request.json()["body"].as_str()?.to_string();
                *held.lock().unwrap() = new;
                Some(Reply::json(200, json!({})))
            }
            ("POST", p) if p == format!("{path}/comments") => {
                Some(Reply::json(201, json!({ "id": 1 })))
            }
            _ => None,
        }
    });
    let api = github.url.clone();
    let settings = |github: bool| json!({"notifications": false, "github": github});
    let server = TestServer::start_with_env_and_settings(
        &[("GH_TOKEN", "test-token"), ("SWITCHBOARD_GITHUB_API", &api)],
        &settings(false).to_string(),
    );
    // Autopilot works acme/widgets, whose tickets in repos.json are its
    // GitHub issues (git's files alone say which repository it is),
    // hands-free, so its check leaves the tab's hands-free mark alone.
    let repo = server.home.join("widgets");
    std::fs::create_dir_all(repo.join(".git/refs/heads")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        repo.join(".git/config"),
        "[remote \"origin\"]\n\turl = git@github.com:acme/widgets.git\n",
    )
    .unwrap();
    let config = server.home.join(".config/switchboard");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("repos.json"),
        json!({ "acme/widgets": { "tickets": "github", "issueLabel": "autopilot" } }).to_string(),
    )
    .unwrap();
    std::fs::write(
        server.state.join("autopilot.json"),
        json!({ "repo": repo.to_str().unwrap(), "handsFree": true, "landWithoutAsking": true })
            .to_string(),
    )
    .unwrap();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let tab = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    for (name, value) in [
        ("@autopilot", "1"),
        ("@autopilot_handsfree", "1"),
        ("@autopilot_issue", "acme/widgets#12"),
    ] {
        server.ok(&["set", "-t", &tab, name, value]);
    }
    let ask = |header: &str, question: &str| {
        json!({"session_id": "s-1", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
            {"header": header, "question": question, "options": [{"label": "A"}, {"label": "B (Recommended)"}]}
        ]}})
    };

    // GitHub off: denied as usual, nothing written.
    let denied: Value = serde_json::from_str(&hook_says(
        &server,
        &pane,
        "PreToolUse",
        ask("[plan] Off", "Wider while off?"),
    ))
    .unwrap();
    let reason = denied["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("Chose: Wider while off? → B (Recommended)."),
        "{reason}"
    );
    assert!(reason.contains("`[plan]`"), "{reason}");

    common::write_settings(&server.home, settings(true));
    hook_says(
        &server,
        &pane,
        "PreToolUse",
        ask("Test", "Which test first?"),
    );
    let count = |method: &str| github.seen().iter().filter(|r| r.method == method).count();
    // Asked until the server has read GitHub turned on (it reads the issue),
    // then once more, which finds the decision there already.
    let deadline = common::deadline(Duration::from_secs(10));
    while count("GET") == 0 {
        assert!(Instant::now() < deadline, "GitHub never asked");
        hook_says(
            &server,
            &pane,
            "PreToolUse",
            ask("[plan] Scope", "Widen it?"),
        );
        let asked = common::deadline(Duration::from_secs(1));
        while count("GET") == 0 && Instant::now() < asked {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    while count("POST") == 0 {
        assert!(Instant::now() < deadline, "no comment: {:?}", github.seen());
        std::thread::sleep(Duration::from_millis(50));
    }
    // A retry sent as GitHub was turned on may have written too: let it
    // settle, then asked again, the decision is there and nothing is written.
    std::thread::sleep(Duration::from_millis(200) * common::patience());
    let (gets, writes) = (count("GET"), count("PATCH") + count("POST"));
    hook_says(
        &server,
        &pane,
        "PreToolUse",
        ask("[plan] Scope", "Widen it?"),
    );
    while count("GET") == gets {
        assert!(Instant::now() < deadline, "not asked again");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(200) * common::patience());
    assert_eq!(
        count("PATCH") + count("POST"),
        writes,
        "{:?}",
        github.seen()
    );
    assert_eq!(
        *body.lock().unwrap(),
        "Build it.\n\n## Decided hands-free\n\n- Decided hands-free: Widen it? → B (Recommended)\n"
    );
    let posts = count("POST");
    assert!(
        github
            .seen()
            .iter()
            .filter(|r| r.method == "POST")
            .all(|r| r.text().contains("Widen it? → B (Recommended)")),
        "{:?}",
        github.seen()
    );

    // A box repeating that decision beside a new one: the comment names the
    // new one alone.
    let both = json!({"session_id": "s-1", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
        {"header": "[plan] Scope", "question": "Widen it?", "options": [{"label": "A"}, {"label": "B (Recommended)"}]},
        {"header": "[plan] Way", "question": "Which way?", "options": [{"label": "Left"}]},
    ]}});
    hook_says(&server, &pane, "PreToolUse", both);
    while count("POST") == posts {
        assert!(
            Instant::now() < deadline,
            "no second comment: {:?}",
            github.seen()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let comment = github
        .seen()
        .iter()
        .rfind(|r| r.method == "POST")
        .unwrap()
        .text();
    assert!(comment.contains("Which way? → Left"), "{comment}");
    assert!(!comment.contains("Widen it?"), "{comment}");
    assert!(
        body.lock()
            .unwrap()
            .ends_with("- Decided hands-free: Widen it? → B (Recommended)\n- Decided hands-free: Which way? → Left\n")
    );
}

/// A tool call's hook sent as the plugin's hooks module sends it
/// (src/setup/agent.js): HTTP on the server's own socket, with no process
/// started. Gives the status and the body of the answer.
fn hook_over_http(server: &TestServer, pane: &str, event: &str, input: Value) -> (u16, String) {
    use std::io::Read;
    let body = input.to_string();
    let mut stream = UnixStream::connect(server.socket()).expect("the server's socket");
    let wait = common::deadline(Duration::from_secs(5)) - Instant::now();
    stream.set_read_timeout(Some(wait)).unwrap();
    write!(
        stream,
        "POST /hook/{event} HTTP/1.1\r\nHost: switchboard\r\nX-Switchboard-Pane: {pane}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let (head, body) = answer.split_once("\r\n\r\n").expect("a whole response");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("a status");
    (status, body.to_string())
}

#[test]
fn a_tool_calls_hooks_reach_the_server_over_http_without_a_process() {
    let server = TestServer::start();
    settings(&server, json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    session_file(&server.home, pid, json!({"sessionId": "s-1"}));
    let tab = tabs(&server.list())[0]["id"].as_str().unwrap().to_string();
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go"}),
    );

    let bash = json!({"session_id": "s-1", "tool_name": "Bash", "tool_use_id": "b1",
        "tool_input": {"command": "cargo test", "description": "Run the tests"}});
    assert_eq!(
        hook_over_http(&server, &pane, "PreToolUse", bash),
        (200, String::new())
    );
    assert_eq!(
        pane_of(&server.list(), &pane)["agent"]["activity"],
        "Run the tests"
    );
    assert_eq!(
        hook_over_http(
            &server,
            &pane,
            "PostToolUse",
            json!({"session_id": "s-1", "tool_name": "Bash", "tool_use_id": "b1"})
        ),
        (200, String::new())
    );
    assert_eq!(pane_of(&server.list(), &pane)["agent"]["state"], "working");

    // Hands-free's deny comes back as the hook's JSON.
    server.ok(&["set", "-t", &tab, "@autopilot_handsfree", "1"]);
    hook(
        &server,
        &pane,
        "UserPromptSubmit",
        json!({"session_id": "s-1", "prompt": "go"}),
    );
    let ask = json!({"session_id": "s-1", "tool_name": "AskUserQuestion", "tool_use_id": "q1",
        "tool_input": {"questions": [{"header": "Way", "question": "Which way?",
            "options": [{"label": "A (Recommended)"}, {"label": "B"}]}]}});
    let (status, body) = hook_over_http(&server, &pane, "PreToolUse", ask);
    assert_eq!(status, 200);
    let denied: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");

    // The other events keep their command hook.
    assert_eq!(
        hook_over_http(&server, &pane, "Stop", json!({"session_id": "s-1"})).0,
        404
    );
    // The socket still serves its own protocol after an HTTP request.
    assert!(server.list()["sessions"].is_array());
}

/// What the pane's program was handed, as `cat -v` shows it: the shell
/// turned into `cat -v` in place (`exec`), so its pid, and a session file
/// written for it, stay in front, with the line discipline's own editing
/// off, so C-u is no line kill.
fn cat_in_place(server: &TestServer, pane: &str) {
    // Printed once the line discipline is set, as `cat ready`, which the
    // command's own echo doesn't hold.
    let ready = "stty -icanon; printf 'cat%s\\n' ' ready'; exec cat -v";
    server.ok(&["send-keys", "-t", pane, "-l", ready]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    wait_pane(server, pane, "cat ready");
}

/// Waits until the pane shows `text`.
fn wait_pane(server: &TestServer, pane: &str, text: &str) -> String {
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let shown = server.ok(&["capture-pane", "-t", pane]);
        if shown.contains(text) {
            return shown;
        }
        assert!(Instant::now() < deadline, "no {text}: {shown}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn c_m_u_and_c_m_d_page_a_claude_pane_and_reach_any_other_pane_as_they_are() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, pid) = first_pane(&server);
    cat_in_place(&server, &pane);
    session_file(&server.home, pid, json!({"sessionId": "s"}));
    wait_list(&server, "the pane read as Claude's", |l| {
        pane_of(l, &pane)["runs_claude"] == true
    });
    // PageUp's and PageDown's own bytes, never the keys pressed.
    client.type_text(&format!("{ALT}\x15"));
    wait_pane(&server, &pane, "^[[5~");
    client.type_text(&format!("{ALT}\x04"));
    let shown = wait_pane(&server, &pane, "^[[5~^[[6~");
    assert!(
        !shown.contains("^[^U") && !shown.contains("^[^D"),
        "{shown}"
    );

    // A pane not running Claude gets the keys themselves.
    let shell = server.ok(&["split", "-t", &pane]).trim().to_string();
    wait_list(&server, "the shell focused", |l| {
        pane_of(l, &shell)["active"] == true
    });
    client.wait_text("$");
    cat_in_place(&server, &shell);
    client.type_text(&format!("{ALT}\x15{ALT}\x04"));
    let shown = wait_pane(&server, &shell, "^[^U^[^D");
    assert!(!shown.contains("^[[5~"), "{shown}");
}

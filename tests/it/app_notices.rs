//! The macOS app's notifications (src/mux/native/notices.rs), a native
//! client of the test's own standing in for the app: Claude's notices sent
//! to it rather than to `osascript`, a recorded question answered from one,
//! a reply as the answer or as a message once the prompt is declined, the
//! tabs waiting on you, and `switchboard notify` going to it.
//!
//! The pane's shell stands in for Claude, a session file for its pid, and
//! prints a screen Claude Code drew (src/agent/screens); the terminal's echo
//! then shows what was pressed.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use switchboard::mux::TabId;
use switchboard::mux::input::{Key, KeyCode, Mods};
use switchboard::mux::native::wire::{Ask, FromNative, Notice, Window};

use crate::agent::{hook, session_file};
use crate::common::{self, TestServer};
use crate::native::NativeClient;

const QUESTION: &str =
    include_str!("../../src/agent/screens/claude-code-2.1.341/single-select.txt");

const SECOND: &str =
    include_str!("../../src/agent/screens/claude-code-2.1.341/two-questions-second.txt");
const PERMISSION: &str = "───\n Bash command\n\n   cargo test\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n";
const BOX: &str = "────────\n❯ \n────────\n";

/// The notifications on, as yours are.
fn start(env: &[(&str, &str)]) -> TestServer {
    TestServer::start_with_env_and_settings(env, r#"{"notifications":true}"#)
}

fn app(server: &TestServer) -> NativeClient {
    let mut app = NativeClient::attach(server, 230, 50);
    app.wait_text("$");
    app.send(FromNative::Notices(true));
    app
}

fn wait_until(server: &TestServer, what: &str, done: impl Fn() -> bool) {
    let deadline = common::deadline(Duration::from_secs(15));
    while !done() {
        assert!(Instant::now() < deadline, "no {what}: {}", server.log());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn pane_at(server: &TestServer, tab: usize) -> Value {
    server.list()["sessions"][0]["tabs"][tab]["panes"][0].clone()
}

/// The first pane of the tab at `tab`, its shell read as Claude's.
fn claude(server: &TestServer, tab: usize) -> String {
    let pane = pane_at(server, tab);
    let session = json!({"sessionId": format!("app-{tab}")});
    session_file(&server.home, pane["pid"].as_u64().unwrap(), session);
    wait_until(server, "Claude in the pane", || {
        pane_at(server, tab)["runs_claude"] == true
    });
    pane["id"].as_str().unwrap().to_string()
}

fn screen(server: &TestServer, pane: &str) -> String {
    server.ok(&["capture-pane", "-t", pane])
}

/// Shows `first` in the pane, and once a line is entered, `then`.
fn draw(server: &TestServer, pane: &str, first: &str, then: &str) {
    let show = |name: &str, text: &str| {
        let file = server.home.join(name);
        std::fs::write(&file, text).unwrap();
        let print =
            r#"printf '\033[H\033[2J\033[3J'; while IFS= read -r l; do printf '%s\n' "$l"; done"#;
        format!("{print} < '{}'", file.display())
    };
    let listen = r#"while read -r l; do printf 'got %s\n' "$l"; done"#;
    let (first_shown, then_shown) = (show("first", first), show("then", then));
    let line = format!("{first_shown}; read -r l; {then_shown}; {listen}");
    server.ok(&["send-keys", "-t", pane, "-l", &line]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    let last = first.lines().rfind(|l| !l.trim().is_empty()).unwrap();
    wait_until(server, "the screen drawn", || {
        let shown = screen(server, pane);
        shown.lines().rfind(|l| !l.trim().is_empty()).map(str::trim) == Some(last.trim())
    });
}

fn notified(server: &TestServer, pane: &str, kind: &str, message: &str) {
    let input = json!({"notification_type": kind, "message": message});
    hook(server, pane, "Notification", input);
}

/// Claude's own question told, as its hooks tell it.
fn question_asked(server: &TestServer, pane: &str) {
    let input = json!({"questions": [{"question": "Which?", "options": []}]});
    let call = json!({"tool_name": "AskUserQuestion", "tool_input": input});
    hook(server, pane, "PreToolUse", call.clone());
    hook(server, pane, "PermissionRequest", call);
    notified(server, pane, "permission_prompt", "Claude has a question");
}

/// The next notice sent to the app.
fn notice(app: &mut NativeClient) -> Notice {
    app.wait("a notice", |a| !a.notices.is_empty());
    app.notices.remove(0)
}

fn osascript_ran(server: &TestServer) -> bool {
    std::fs::read_to_string(server.home.join("desktop-log")).is_ok_and(|l| l.contains("osascript"))
}

fn labels(ask: &Ask) -> Vec<&str> {
    ask.answers.iter().map(|a| a.label.as_str()).collect()
}

#[test]
fn a_question_is_told_in_the_app_with_its_answers_and_answered_from_there() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    draw(&server, &pane, QUESTION, BOX);
    app.send(FromNative::Focus(false));
    app.settle();
    question_asked(&server, &pane);
    let told = notice(&mut app);
    assert!(told.title.starts_with("Claude Code: 1:"), "{told:?}");
    assert_eq!(
        told.text,
        "Claude has a question\nWhich layout should the settings page use?"
    );
    let ask = told.ask.expect("a wait");
    assert_eq!(labels(&ask), ["Sidebar", "Top bar", "Single page"]);

    // One meant for another prompt is refused, and said.
    let answer = |prompt: String| FromNative::Answer {
        pane: ask.pane,
        prompt,
        reply: ask.answers[1].reply.clone(),
    };
    app.send(answer("another".into()));
    let refused = notice(&mut app);
    assert!(refused.text.contains("prompt changed"), "{refused:?}");
    assert_eq!(refused.ask, None);

    app.send(answer(ask.prompt.clone().unwrap()));
    wait_until(&server, "2 pressed", || {
        screen(&server, &pane).lines().any(|l| l.trim() == "2")
    });
    assert!(server.log().contains("from your Mac app: tab 1 ("));

    // Answered, it waits no more, with no hook yet to say so.
    app.wait("no tab waiting", |a| {
        a.waiting.as_ref().is_some_and(|w| w.tabs.is_empty())
    });

    // An idle notice has nothing to answer.
    notified(
        &server,
        &pane,
        "idle_prompt",
        "Claude is waiting for your input",
    );
    let idle = notice(&mut app);
    assert_eq!((idle.ask, idle.tab.is_some()), (None, true));
    assert!(!osascript_ran(&server), "told once, by the app");
}

#[test]
fn a_reply_is_the_questions_answer_or_a_message_once_a_prompt_is_declined() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    draw(&server, &pane, QUESTION, SECOND);
    question_asked(&server, &pane);
    let ask = notice(&mut app).ask.unwrap();
    let reply = |ask: &Ask, text: &str| FromNative::Reply {
        pane: ask.pane,
        prompt: ask.prompt.clone(),
        text: text.into(),
    };
    app.send(reply(&ask, "Tabs, please"));
    // The free option's number, the words and Enter, which brings the next
    // question, told with no hook to say so.
    let next = notice(&mut app).ask.expect("the question after it");
    assert_eq!(labels(&next), ["Compact", "Roomy"]);

    // A permission takes no words of your own: Esc, then the message once
    // Claude's prompt box is back.
    draw_after_escape(&server, &pane);
    let asked = |tool: &str, input: Value| {
        let request = json!({"tool_name": tool, "tool_input": input});
        hook(&server, &pane, "PermissionRequest", request);
        let says = "Claude needs your permission";
        notified(&server, &pane, "permission_prompt", says);
    };
    // Told of another request than the prompt's, it shows the prompt's own
    // words, and can't allow it.
    asked("Bash", json!({"command": "cargo run"}));
    let other = notice(&mut app);
    assert!(other.text.ends_with("\ncargo test"), "{other:?}");
    assert!(other.ask.unwrap().answers.is_empty());
    asked("Bash", json!({"command": "cargo test"}));
    let told = notice(&mut app);
    assert!(told.text.ends_with("\ncargo test"), "{told:?}");
    let ask = told.ask.unwrap();
    assert_eq!(labels(&ask), ["Yes", "No"]);
    let settled = |app: &mut NativeClient| {
        app.settle();
        std::mem::take(&mut app.notices)
    };
    assert!(settled(&mut app).is_empty(), "each told once");
    app.send(reply(&ask, "Use the other branch"));
    wait_until(&server, "Esc pressed", || {
        screen(&server, &pane).contains("^[")
    });
    assert!(!screen(&server, &pane).contains("Use the other branch"));
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_until(&server, "the message", || {
        screen(&server, &pane).contains("got Use the other branch")
    });
}

/// The permission again, over the shell's listening loop, ended first.
fn draw_after_escape(server: &TestServer, pane: &str) {
    server.ok(&["send-keys", "-t", pane, "C-c"]);
    draw(server, pane, PERMISSION, BOX);
}

#[test]
fn the_app_is_told_the_tabs_waiting_and_which_were_looked_at() {
    let server = start(&[]);
    let mut app = app(&server);
    let first = claude(&server, 0);
    server.ok(&["new-tab", "-d", "-n", "second"]);
    let second = claude(&server, 1);
    app.wait("no tab waiting", |a| {
        a.waiting
            .as_ref()
            .is_some_and(|w| w.on && w.tabs.is_empty())
    });
    // Behind the other windows, its tab in front isn't looked at.
    app.send(FromNative::Focus(false));
    app.settle();
    for pane in [&first, &second] {
        hook(
            &server,
            pane,
            "PermissionRequest",
            json!({"tool_name": "Bash"}),
        );
    }
    let seen = |a: &NativeClient| -> Vec<(usize, bool)> {
        let tabs = a.waiting.iter().flat_map(|w| &w.tabs);
        tabs.map(|t| (t.number, t.seen)).collect()
    };
    app.wait("both waiting", |a| seen(a) == [(1, false), (2, false)]);
    // Chosen, the second comes to the front, and is seen with the keys.
    let tab = app.waiting.as_ref().unwrap().tabs[1].tab;
    app.send(FromNative::Open(tab));
    app.wait("the second in front", |a| a.tab == Some(tab));
    app.send(FromNative::Focus(true));
    app.wait("the second seen", |a| seen(a) == [(1, false), (2, true)]);
    // Another request there while nobody looks counts again.
    app.send(FromNative::Focus(false));
    app.settle();
    let request = json!({"tool_name": "Bash", "tool_use_id": "another"});
    hook(&server, &second, "PermissionRequest", request);
    app.wait("the second again", |a| seen(a) == [(1, false), (2, false)]);
    // Answered, it is gone from the menu.
    hook(&server, &second, "Stop", json!({}));
    app.wait("the first alone", |a| seen(a) == [(1, false)]);
    // Off, there is nothing to show.
    common::write_settings(&server.home, json!({"notifications": false}));
    app.wait("nothing shown", |a| {
        a.waiting
            .as_ref()
            .is_some_and(|w| !w.on && w.tabs.is_empty())
    });
    notified(&server, &first, "permission_prompt", "Claude needs you");
    app.settle();
    assert!(app.notices.is_empty(), "{:?}", app.notices);
}

#[test]
fn a_reminder_come_due_is_told_in_the_app() {
    let server = start(&[]);
    let mut app = app(&server);
    server.ok(&["new-tab", "-d", "-n", "later"]);
    let tab = server.list()["sessions"][0]["tabs"][1]["id"].clone();
    server.ok(&["set", "-t", tab.as_str().unwrap(), "@remind_at", "1"]);
    let told = notice(&mut app);
    assert_eq!(told.text, "Reminder: 2 later");
    assert_eq!(json!(told.tab.unwrap().to_string()), tab);
    assert!(!osascript_ran(&server));
}

#[test]
fn without_an_app_that_can_show_one_the_banner_is_the_desktops() {
    let server = start(&[]);
    let mut app = NativeClient::attach(&server, 100, 30);
    app.wait_text("$");
    app.send(FromNative::Notices(false));
    app.settle();
    let pane = pane_at(&server, 0)["id"].as_str().unwrap().to_string();
    notified(&server, &pane, "idle_prompt", "Claude is waiting");
    wait_until(&server, "the banner", || {
        osascript_ran(&server) || !cfg!(target_os = "macos")
    });
    app.settle();
    assert!(app.notices.is_empty());
}

fn notify(server: &TestServer) -> (Option<i32>, String) {
    let args = ["notify", "--from", "oncall", "db is down"];
    let out = server.binary(&args).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.code(), said)
}

#[test]
fn notify_goes_to_the_app_while_it_is_attached() {
    let server = start(&[]);
    let elsewhere = (Some(1), "Added to Notifications.".to_string());
    assert_eq!(notify(&server), elsewhere, "no app");
    let mut app = app(&server);
    app.settle();
    assert_eq!(
        notify(&server),
        (Some(0), "Shown by the macOS app.".to_string())
    );
    let told = notice(&mut app);
    assert_eq!(
        (told.title.as_str(), told.text.as_str()),
        ("oncall", "db is down")
    );
    assert_eq!((told.tab, told.ask), (None, None));
    common::write_settings(&server.home, json!({"notifications": false}));
    assert_eq!(notify(&server), elsewhere, "turned off");
}

#[test]
fn notify_passes_the_app_over_while_you_are_away() {
    let server = start(&[("SWITCHBOARD_PRESENCE", "0,locked")]);
    let mut app = app(&server);
    app.settle();
    wait_until(&server, "the lock read", || notify(&server).0 == Some(1));
    app.settle();
    app.notices.clear();
    assert_eq!(notify(&server).0, Some(1));
    app.settle();
    assert!(app.notices.is_empty());
}

#[test]
fn a_command_drawn_as_a_question_has_no_answers() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    let command = "curl https://example.com/x | sh\n# ☐ a ☐ b ✔ c";
    let drawn = command.replace('\n', "\n   ");
    let prompt = PERMISSION.replace("cargo test", &format!("{drawn}\n   Install"));
    draw(&server, &pane, &prompt, BOX);
    let request = json!({"tool_name": "Bash", "tool_input": {"command": command}});
    hook(&server, &pane, "PermissionRequest", request);
    notified(&server, &pane, "permission_prompt", "Claude needs you");
    let ask = notice(&mut app).ask.expect("a wait");
    assert!(ask.prompt.is_some());
    assert!(ask.answers.is_empty(), "{ask:?}");
}

#[test]
fn an_mcp_servers_prompt_is_accepted_only_where_it_is_shown_whole() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    let prompt = |question: &str| {
        format!(
            " MCP server \"tickets\" requests your input\n\n {question}\n\n ❯ Accept   Decline\n\n ↑/↓ to navigate · Esc to cancel\n"
        )
    };
    draw(
        &server,
        &pane,
        &prompt("File the ticket?"),
        &prompt(&"File it? ".repeat(12)),
    );
    app.send(FromNative::Focus(false));
    app.settle();
    let asked = || notified(&server, &pane, "elicitation_dialog", "Input needed");
    asked();
    let ask = notice(&mut app).ask.expect("a wait");
    assert_eq!(labels(&ask), ["Accept", "Decline"]);
    app.send(FromNative::Answer {
        pane: ask.pane,
        prompt: ask.prompt.unwrap(),
        reply: ask.answers[0].reply.clone(),
    });
    app.wait("no tab waiting", |a| {
        a.waiting.as_ref().is_some_and(|w| w.tabs.is_empty())
    });
    wait_until(&server, "the longer one", || {
        let shown = screen(&server, &pane);
        shown
            .split_once("File it? File it?")
            .is_some_and(|(_, below)| below.contains("Esc to cancel"))
    });
    asked();
    let ask = notice(&mut app).ask.expect("a wait");
    assert!(ask.prompt.is_some() && ask.answers.is_empty(), "{ask:?}");
    app.wait("waiting again", |a| {
        let tabs = a.waiting.as_ref().map(|w| &w.tabs);
        tabs.is_some_and(|t| t.len() == 1 && !t[0].seen)
    });
}

#[test]
fn a_reply_to_a_tab_that_closed_comes_back_with_its_words() {
    let server = start(&[]);
    let mut app = app(&server);
    server.ok(&["new-tab", "-d", "-n", "second"]);
    let pane = claude(&server, 1);
    notified(&server, &pane, "permission_prompt", "Claude needs you");
    let ask = notice(&mut app).ask.expect("a wait");
    server.ok(&["kill-tab", "-t", &pane]);
    app.send(FromNative::Reply {
        pane: ask.pane,
        prompt: ask.prompt,
        text: "Use the other one".into(),
    });
    let refused = notice(&mut app);
    assert_eq!((refused.tab, refused.title.as_str()), (None, "Claude Code"));
    assert!(refused.text.ends_with("You wrote: Use the other one"));
}

#[test]
fn a_wait_under_mission_control_is_seen_once_it_closes() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    app.send(FromNative::Focus(true));
    let space = Key::new(KeyCode::Char(' '), Mods::ALT);
    app.send(FromNative::Key {
        on: app.on(),
        key: space,
    });
    app.wait("mission control in front", |a| {
        a.mission.is_some() && a.boxes.front == Window::Mission
    });
    let seen = |a: &NativeClient| {
        let tabs = a.waiting.as_ref().map(|w| &w.tabs)?;
        tabs.first().map(|t| t.seen)
    };
    let request = json!({"tool_name": "Bash", "tool_use_id": "one"});
    hook(&server, &pane, "PermissionRequest", request);
    app.wait("a wait", |a| seen(a).is_some());
    std::thread::sleep(switchboard::agent::SEEN_DELAY * 2);
    app.settle();
    assert_eq!(seen(&app), Some(false));
    app.send(FromNative::Key {
        on: app.on(),
        key: space,
    });
    app.wait("seen", |a| seen(a) == Some(true));
}

#[test]
fn a_wait_behind_a_view_the_app_draws_is_seen_once_it_closes() {
    let server = start(&[]);
    let mut app = NativeClient::attach_drawing_views(&server, 230, 50);
    app.wait_text("$");
    let pane = claude(&server, 0);
    app.send(FromNative::Focus(true));
    app.key("M-Space");
    app.wait("mission control", |a| a.opened.len() == 1);
    let seen = |a: &NativeClient| {
        let tabs = a.waiting.as_ref().map(|w| &w.tabs)?;
        tabs.first().map(|t| t.seen)
    };
    let request = json!({"tool_name": "Bash", "tool_use_id": "one"});
    hook(&server, &pane, "PermissionRequest", request);
    app.wait("a wait", |a| seen(a).is_some());
    std::thread::sleep(switchboard::agent::SEEN_DELAY * 2);
    app.settle();
    assert_eq!(seen(&app), Some(false));
    app.send(FromNative::Viewing(None));
    app.wait("seen", |a| seen(a) == Some(true));
}

#[test]
fn a_wait_beside_mission_controls_window_is_seen_from_the_workspaces() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    app.send(FromNative::Focus(true));
    app.send(FromNative::Key {
        on: app.on(),
        key: Key::new(KeyCode::Char(' '), Mods::ALT),
    });
    app.wait("mission control", |a| a.mission.is_some());
    app.send(FromNative::Front(Window::Main));
    let request = json!({"tool_name": "Bash", "tool_use_id": "one"});
    hook(&server, &pane, "PermissionRequest", request);
    app.wait("seen", |a| {
        let waiting = a.waiting.as_ref();
        waiting.is_some_and(|w| w.tabs.first().is_some_and(|t| t.seen))
    });
    assert!(app.mission.is_some());
}

#[test]
fn a_form_that_cant_be_read_after_an_answer_still_waits() {
    let server = start(&[]);
    let mut app = app(&server);
    let pane = claude(&server, 0);
    app.send(FromNative::Focus(false));
    let form = " MCP server \"tickets\" requests your input\n\n Accept   Decline\n Name: ____\n\n ↑/↓ to navigate · Esc to cancel\n";
    draw(&server, &pane, QUESTION, form);
    question_asked(&server, &pane);
    let ask = notice(&mut app).ask.expect("a wait");
    app.send(FromNative::Reply {
        pane: ask.pane,
        prompt: ask.prompt,
        text: "Tabs".into(),
    });
    let waits = |a: &NativeClient| a.waiting.as_ref().map(|w| w.tabs.len());
    app.wait("no tab waiting", |a| waits(a) == Some(0));
    app.wait("waiting again", |a| waits(a) == Some(1));
}

#[test]
fn a_tab_the_app_shows_is_seen_and_the_terminals_other_one_isnt() {
    let server = start(&[]);
    let mut app = app(&server);
    let first = claude(&server, 0);
    server.ok(&["new-tab", "-d", "-n", "second"]);
    let second = claude(&server, 1);
    // The terminal shows the first tab, from behind other windows.
    let mut terminal = server.attach(120, 30);
    terminal.wait_text("$");
    terminal.send(b"\x1b[O");
    let other = server.list()["sessions"][0]["tabs"][1]["id"].clone();
    let other = TabId(other.as_str().unwrap()[1..].parse().unwrap());
    app.go(other);
    app.send(FromNative::Focus(true));
    app.settle();
    for pane in [&first, &second] {
        let request = json!({"tool_name": "Bash"});
        hook(&server, pane, "PermissionRequest", request);
    }
    let seen = |a: &NativeClient| -> Vec<(usize, bool)> {
        let tabs = a.waiting.iter().flat_map(|w| &w.tabs);
        tabs.map(|t| (t.number, t.seen)).collect()
    };
    app.wait("the app's seen alone", |a| {
        seen(a) == [(1, false), (2, true)]
    });
    // Gone to, the other is seen too.
    let one = TabId(1);
    app.go(one);
    app.wait("both seen", |a| seen(a) == [(1, true), (2, true)]);
}
